//! Encrypted connections. Pairing uses a one-time code; later sessions use pinned keys.
use crate::identity::{load_peers, save_peer, set_address, write_private, Identity, Peer};
use crate::sync::Update;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const SESSION_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const PAIR_PATTERN: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2s";
const PAIR: u8 = b'P';
const SESSION: u8 = b'S';
pub const MAX_FRAME: usize = 65535 - 16;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// Relative path with `/` separators.
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Message {
    Hello {
        name: String,
        port: u16,
    },
    Clip(Update),
    /// Ask for the newest copy. Answered with `Clip` or `Done`.
    Pull,
    Offer {
        files: Vec<Entry>,
    },
    Accept,
    Decline,
    Done,
    /// The update was older than what the receiver holds.
    Behind {
        counter: u64,
    },
}

pub struct Session {
    stream: TcpStream,
    noise: snow::TransportState,
    buf: Vec<u8>,
}

fn write_packet(s: &mut TcpStream, data: &[u8]) -> Result<()> {
    let mut packet = Vec::with_capacity(data.len() + 2);
    packet.extend_from_slice(&u16::try_from(data.len())?.to_be_bytes());
    packet.extend_from_slice(data);
    Ok(s.write_all(&packet)?)
}

fn read_packet(s: &mut TcpStream) -> Result<Vec<u8>> {
    let mut len = [0; 2];
    s.read_exact(&mut len).context("connection closed")?;
    let mut data = vec![0; u16::from_be_bytes(len) as usize];
    s.read_exact(&mut data).context("connection closed")?;
    Ok(data)
}

fn handshake(mut s: TcpStream, mut hs: snow::HandshakeState) -> Result<(Session, [u8; 32])> {
    let mut buf = vec![0; 65535];
    while !hs.is_handshake_finished() {
        if hs.is_my_turn() {
            let n = hs.write_message(&[], &mut buf)?;
            write_packet(&mut s, &buf[..n])?;
        } else {
            let data = read_packet(&mut s)?;
            hs.read_message(&data, &mut buf)?;
        }
    }
    let remote = hs
        .get_remote_static()
        .context("no remote key")?
        .try_into()?;
    let noise = hs.into_transport_mode()?;
    Ok((
        Session {
            stream: s,
            noise,
            buf,
        },
        remote,
    ))
}

impl Session {
    pub fn write_frame(&mut self, data: &[u8]) -> Result<()> {
        let n = self.noise.write_message(data, &mut self.buf)?;
        write_packet(&mut self.stream, &self.buf[..n])
    }

    pub fn read_frame(&mut self) -> Result<Vec<u8>> {
        let data = read_packet(&mut self.stream)?;
        let n = self.noise.read_message(&data, &mut self.buf)?;
        Ok(self.buf[..n].to_vec())
    }

    pub fn send(&mut self, m: &Message) -> Result<()> {
        let body = serde_json::to_vec(m)?;
        if body.len() > MAX_MESSAGE {
            bail!("message too large");
        }
        let mut all = (body.len() as u32).to_be_bytes().to_vec();
        all.extend(body);
        all.chunks(MAX_FRAME).try_for_each(|c| self.write_frame(c))
    }

    pub fn recv(&mut self) -> Result<Message> {
        let mut all = self.read_frame()?;
        let len = u32::from_be_bytes(all.get(..4).context("short message")?.try_into()?) as usize;
        if len > MAX_MESSAGE {
            bail!("message too large");
        }
        while all.len() < len + 4 {
            all.extend(self.read_frame()?);
        }
        Ok(serde_json::from_slice(&all[4..])?)
    }

    pub fn set_timeout(&self, t: Duration) -> Result<()> {
        self.stream.set_read_timeout(Some(t))?;
        Ok(self.stream.set_write_timeout(Some(t))?)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Create a one-time code that `accept` will honour until it expires.
pub fn new_pairing_code(dir: &Path, ttl: Duration) -> Result<String> {
    std::fs::create_dir_all(dir)?;
    let mut raw = [0; 16];
    getrandom::fill(&mut raw).map_err(|e| anyhow!("random: {e}"))?;
    let code = data_encoding::BASE32_NOPAD.encode(&raw);
    write_private(
        &dir.join("pairing"),
        format!("{code} {}", now() + ttl.as_secs()).as_bytes(),
    )?;
    Ok(code)
}

fn active_code(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("pairing")).ok()?;
    let (code, expires) = text.split_once(' ')?;
    (now() < expires.parse().ok()?).then(|| code.to_string())
}

fn psk(code: &str) -> [u8; 32] {
    blake3::derive_key(
        "wifipaster pairing v1",
        code.trim().to_ascii_uppercase().as_bytes(),
    )
}

fn open(addr: SocketAddr) -> Result<TcpStream> {
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    prepare(&s)?;
    Ok(s)
}

fn prepare(s: &TcpStream) -> Result<()> {
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    Ok(s.set_write_timeout(Some(Duration::from_secs(10)))?)
}

pub fn pair_connect(
    me: &Identity,
    dir: &Path,
    code: &str,
    addr: SocketAddr,
    name: &str,
    port: u16,
) -> Result<Peer> {
    let mut s = open(addr)?;
    s.write_all(&[PAIR])?;
    let key = psk(code);
    let hs = snow::Builder::new(PAIR_PATTERN.parse()?)
        .local_private_key(&me.private)?
        .psk(3, &key)?
        .build_initiator()?;
    let (mut session, id) = handshake(s, hs)?;
    session.send(&Message::Hello {
        name: name.into(),
        port,
    })?;
    let Message::Hello { name, port } = session.recv().context("pairing refused")? else {
        bail!("unexpected reply");
    };
    let mut peer = Peer {
        id,
        name,
        addr: Some(SocketAddr::new(addr.ip(), port)),
    };
    peer.name = save_peer(dir, &peer)?;
    Ok(peer)
}

/// Pair using a code shown on another device, at `ip` or wherever it is found.
pub fn join(
    me: &Identity,
    dir: &Path,
    code: &str,
    ip: Option<&str>,
    name: &str,
    port: u16,
) -> Result<Peer> {
    let mut last = anyhow!("no device found. Try the address shown on the other device");
    let mut try_at = |addr| {
        pair_connect(me, dir, code, addr, name, port)
            .map_err(|e| last = e.context(format!("could not pair with {addr}")))
            .ok()
    };
    if let Some(ip) = ip {
        let addr = ip
            .parse()
            .or_else(|_| format!("{ip}:{port}").parse())
            .context("the address must look like 192.168.1.20")?;
        if let Some(peer) = try_at(addr) {
            return Ok(peer);
        }
    }
    // A scanned address can be wrong (VPN, two networks), so search too.
    for addr in crate::discovery::find(Duration::from_secs(3))? {
        if let Some(peer) = try_at(addr) {
            return Ok(peer);
        }
    }
    Err(last)
}

/// Remember an address heard on the network, only if the device there proves its key.
pub fn learn_address(me: &Identity, dir: &Path, id: &[u8; 32], addr: SocketAddr) {
    let known = load_peers(dir)
        .into_iter()
        .find(|p| &p.id == id && p.addr != Some(addr));
    if let Some(peer) = known {
        if connect(me, &peer, addr).is_ok() {
            let _ = set_address(dir, id, addr);
        }
    }
}

/// Connect to a paired device.
pub fn connect(me: &Identity, peer: &Peer, addr: SocketAddr) -> Result<Session> {
    let mut s = open(addr)?;
    s.write_all(&[SESSION])?;
    let hs = snow::Builder::new(SESSION_PATTERN.parse()?)
        .local_private_key(&me.private)?
        .build_initiator()?;
    let (mut session, id) = handshake(s, hs)?;
    if id != peer.id {
        bail!("a different device answered");
    }
    session.recv().context("refused: not paired")?;
    Ok(session)
}

/// Answer one incoming connection: either a new pairing or a paired device.
pub fn accept(
    mut s: TcpStream,
    me: &Identity,
    dir: &Path,
    name: &str,
    port: u16,
) -> Result<(Session, Peer)> {
    prepare(&s)?;
    let ip = s.peer_addr()?.ip();
    let mut mode = [0];
    s.read_exact(&mut mode)?;
    let hello = Message::Hello {
        name: name.into(),
        port,
    };
    match mode[0] {
        PAIR => {
            let key = psk(&active_code(dir).context("not pairing right now")?);
            let hs = snow::Builder::new(PAIR_PATTERN.parse()?)
                .local_private_key(&me.private)?
                .psk(3, &key)?
                .build_responder()?;
            let (mut session, id) = handshake(s, hs)?;
            let Message::Hello { name, port } = session.recv()? else {
                bail!("unexpected message");
            };
            std::fs::remove_file(dir.join("pairing"))?; // single use
            let peer = Peer {
                id,
                name,
                addr: Some(SocketAddr::new(ip, port)),
            };
            save_peer(dir, &peer)?;
            session.send(&hello)?;
            Ok((session, peer))
        }
        SESSION => {
            let hs = snow::Builder::new(SESSION_PATTERN.parse()?)
                .local_private_key(&me.private)?
                .build_responder()?;
            let (mut session, id) = handshake(s, hs)?;
            let mut peer = load_peers(dir)
                .into_iter()
                .find(|p| p.id == id)
                .context("unknown device")?;
            session.send(&hello)?;
            peer.addr = peer.addr.map(|a| SocketAddr::new(ip, a.port()));
            Ok((session, peer))
        }
        _ => bail!("not a wifipaster connection"),
    }
}
