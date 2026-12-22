use crate::sync::DeviceId;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;

pub struct Identity {
    pub private: Vec<u8>,
    pub public: DeviceId,
}

/// Write a file only its owner can read, atomically.
pub(crate) fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp{}-{n}", std::process::id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(&tmp)?.write_all(data)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

impl Identity {
    pub fn load_or_create(dir: &Path) -> Result<Identity> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("key");
        if !path.exists() {
            let k = snow::Builder::new(crate::link::SESSION_PATTERN.parse()?).generate_keypair()?;
            write_private(&path, &[k.private, k.public].concat())?;
        }
        let bytes = std::fs::read(path)?;
        if bytes.len() != 64 {
            bail!("damaged key file");
        }
        Ok(Identity { private: bytes[..32].to_vec(), public: bytes[32..].try_into()? })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Peer {
    pub id: DeviceId,
    pub name: String,
    /// Last known address. Discovery may override it.
    pub addr: Option<SocketAddr>,
}

pub fn load_peers(dir: &Path) -> Vec<Peer> {
    std::fs::read(dir.join("peers.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn store(dir: &Path, peers: &[Peer]) -> Result<()> {
    write_private(&dir.join("peers.json"), &serde_json::to_vec_pretty(peers)?)
}

pub fn save_peer(dir: &Path, peer: &Peer) -> Result<()> {
    let mut peers = load_peers(dir);
    peers.retain(|p| p.id != peer.id);
    peers.push(peer.clone());
    store(dir, &peers)
}

/// Remove by name. Returns false if there is no such device.
pub fn remove_peer(dir: &Path, name: &str) -> Result<bool> {
    let mut peers = load_peers(dir);
    let before = peers.len();
    peers.retain(|p| p.name != name);
    store(dir, &peers)?;
    Ok(peers.len() != before)
}
