//! The running peer: watches the clipboard, answers other devices.
use crate::clipboard::{Clip, ClipboardBackend};
use crate::identity::{load_peers, set_address, Identity, Peer};
use crate::link::{accept, connect, learn_address, Entry, Message};
use crate::sync::{SyncState, Update};
use crate::{discovery, files};
use anyhow::Result;
use std::collections::HashMap;
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

const POLL: Duration = Duration::from_millis(100);
/// Limits on connections that have not yet proved who they are.
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(5);
const MAX_OPEN: usize = 64;
const MAX_PER_ADDRESS: usize = 16;

/// What the program around the service gets to decide and hear about.
pub trait Host: Send + Sync {
    /// Take files offered by a paired device? May block while someone is asked.
    fn accept(&self, _peer: &str, _files: &[Entry]) -> bool {
        true
    }
    fn progress(&self, _done: u64, _total: u64) {}
    /// A copy did not reach a device, or files from it did not arrive.
    fn failed(&self, peer: &str, why: &str) {
        eprintln!("problem with {peer}: {why}");
    }
    fn received(&self, peer: &str, saved: &[PathBuf]) {
        eprintln!("received {} item(s) from {peer}", saved.len());
    }
}

/// What to do with a copy handed to `Service::copied`.
#[derive(Clone, Copy)]
pub enum How {
    /// Send it if it is new.
    Fresh,
    /// Only remember it, so that nothing older replaces it.
    Seen,
    /// Send it even if it was sent before.
    Again,
}

/// A copy fetched later than this after it was made may be older than one we cannot see.
const PULL_MAX_AGE: u64 = 10 * 60 * 1000;

/// Paired devices are trusted: a background service cannot prompt.
pub struct AutoAccept;
impl Host for AutoAccept {}

pub struct Config {
    pub config_dir: PathBuf,
    /// 0 picks any free port.
    pub port: u16,
    pub name: String,
    pub downloads: PathBuf,
    pub clipboard: Box<dyn ClipboardBackend>,
    pub discovery: bool,
    pub host: Arc<dyn Host>,
}

struct Inner {
    me: Identity,
    dir: PathBuf,
    name: String,
    port: u16,
    downloads: PathBuf,
    host: Arc<dyn Host>,
    state: Mutex<(SyncState, Box<dyn ClipboardBackend>)>,
    stop: AtomicBool,
}

pub struct Service {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
    mdns: Option<mdns_sd::ServiceDaemon>,
}

impl Service {
    pub fn start(mut config: Config) -> Result<Service> {
        let me = Identity::load_or_create(&config.config_dir)?;
        let listener = TcpListener::bind(("0.0.0.0", config.port))?;
        let port = listener.local_addr()?.port();
        let initial = config.clipboard.read();
        let watched = config.clipboard.watched();
        let mut sync = SyncState::new(me.public, initial.as_ref());
        if let Some(counter) = std::fs::read_to_string(config.config_dir.join("stamp"))
            .ok()
            .and_then(|s| s.parse().ok())
        {
            sync.restore(counter);
        }
        let inner = Arc::new(Inner {
            state: Mutex::new((sync, config.clipboard)),
            me,
            dir: config.config_dir,
            name: config.name,
            port,
            downloads: config.downloads,
            host: config.host,
            stop: AtomicBool::new(false),
        });

        let mdns = if config.discovery {
            let dir = inner.dir.clone();
            Some(discovery::run(inner.me.public, port, move |id, addr| {
                let dir = dir.clone();
                thread::spawn(move || {
                    if let (Some(id), Ok(me)) =
                        (discovery::unhex(&id), Identity::load_or_create(&dir))
                    {
                        learn_address(&me, &dir, &id, addr);
                    }
                });
            })?)
        } else {
            None
        };

        let server = inner.clone();
        let accepting = thread::spawn(move || {
            let open: Arc<Mutex<HashMap<IpAddr, usize>>> = Arc::default();
            for stream in listener.incoming() {
                if server.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else {
                    thread::sleep(POLL); // e.g. out of file handles: do not spin
                    continue;
                };
                let Ok(ip) = stream.peer_addr().map(|a| a.ip()) else {
                    continue;
                };
                {
                    let mut open = open.lock().unwrap();
                    if open.values().sum::<usize>() >= MAX_OPEN
                        || open.get(&ip).is_some_and(|n| *n >= MAX_PER_ADDRESS)
                    {
                        continue;
                    }
                    *open.entry(ip).or_default() += 1;
                }
                let (server, open) = (server.clone(), open.clone());
                thread::spawn(move || {
                    if let Err(e) = server.handle(stream) {
                        eprintln!("connection: {e:#}");
                    }
                    let mut open = open.lock().unwrap();
                    if let Some(n) = open.get_mut(&ip) {
                        *n -= 1;
                        if *n == 0 {
                            open.remove(&ip);
                        }
                    }
                });
            }
        });
        let watcher = inner.clone();
        let watching = thread::spawn(move || {
            while watched && !watcher.stop.load(Ordering::SeqCst) {
                watcher.poll();
                thread::sleep(POLL);
            }
        });
        Ok(Service {
            inner,
            threads: vec![accepting, watching],
            mdns,
        })
    }

    pub fn port(&self) -> u16 {
        self.inner.port
    }

    /// A copy made on a clipboard that is not watched, at `at` (milliseconds since 1970).
    pub fn copied(&self, clip: Clip, at: u64, how: How) {
        let update = {
            let mut state = self.inner.state.lock().unwrap();
            if matches!(how, How::Again) {
                state.0.forget();
            }
            let update = state.0.local_at(&clip, at);
            self.inner.remember(&state.0);
            update
        };
        if let (Some(update), How::Fresh | How::Again) = (update, how) {
            self.inner.send_to_all(update);
        }
    }

    /// Fetch the newest copy from every paired device, e.g. after sleeping.
    pub fn pull(&self) {
        for peer in load_peers(&self.inner.dir) {
            let inner = self.inner.clone();
            thread::spawn(move || {
                if let Err(e) = inner.pull_from(&peer) {
                    eprintln!("could not reach {}: {e:#}", peer.name);
                }
            });
        }
    }

    /// Block for as long as the service runs.
    pub fn wait(mut self) {
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if self.threads.is_empty() {
            return;
        }
        self.inner.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.inner.port)); // unblock accept
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        if let Some(mdns) = self.mdns.take() {
            let _ = mdns.shutdown();
        }
    }
}

impl Inner {
    fn poll(self: &Arc<Self>) {
        let update = {
            let mut state = self.state.lock().unwrap();
            let clip = state.1.read();
            if !state.1.alive() {
                eprintln!("the clipboard is gone, exiting so the system can restart the service");
                std::process::exit(1);
            }
            let Some(clip) = clip else { return };
            let update = state.0.local(&clip);
            if update.is_some() {
                self.remember(&state.0);
            }
            update
        };
        if let Some(update) = update {
            self.send_to_all(update);
        }
    }

    /// So a restart does not take an old copy for a new one.
    fn remember(&self, state: &SyncState) {
        let _ = std::fs::write(self.dir.join("stamp"), state.counter().to_string());
    }

    fn send_to_all(self: &Arc<Self>, update: Update) {
        for peer in load_peers(&self.dir) {
            let (inner, update) = (self.clone(), update.clone());
            thread::spawn(move || {
                if let Err(e) = inner.push(&peer, update) {
                    inner.host.failed(&peer.name, &format!("{e:#}"));
                }
            });
        }
    }

    fn push(&self, peer: &Peer, update: Update) -> Result<()> {
        let Some(addr) = peer.addr else { return Ok(()) };
        let mut session = connect(&self.me, peer, addr)?;
        session.send(&Message::Clip(update.clone()))?;
        if let Message::Behind { counter } = session.recv()? {
            let again = self.state.lock().unwrap().0.catch_up(counter, &update);
            if let Some(again) = again {
                let mut session = connect(&self.me, peer, addr)?;
                session.send(&Message::Clip(again))?;
                session.recv()?;
            }
        }
        Ok(())
    }

    fn pull_from(&self, peer: &Peer) -> Result<()> {
        let Some(addr) = peer.addr else { return Ok(()) };
        let mut session = connect(&self.me, peer, addr)?;
        session.send(&Message::Pull)?;
        if let Message::Clip(update) = session.recv()? {
            if update.counter.saturating_add(PULL_MAX_AGE) > now_ms() {
                self.apply(update)?;
            }
        }
        Ok(())
    }

    /// Put a peer's copy on the clipboard if it is newer than ours. False if it is not.
    fn apply(&self, update: Update) -> Result<bool> {
        let mut state = self.state.lock().unwrap();
        let Some(text) = state.0.remote(update) else {
            return Ok(false);
        };
        if let Err(e) = state.1.write(&text) {
            // Keep what is really on the clipboard from being sent back.
            if let Some(now) = state.1.read() {
                state.0.ignore(&now.text);
            }
            return Err(e);
        }
        self.remember(&state.0);
        Ok(true)
    }

    fn handle(&self, stream: TcpStream) -> Result<()> {
        // Cut off anyone who has not finished the handshake in time, however slowly they send.
        let socket = stream.try_clone()?;
        let (proved, waiting) = mpsc::channel::<()>();
        thread::spawn(move || {
            if waiting.recv_timeout(HANDSHAKE_DEADLINE) == Err(mpsc::RecvTimeoutError::Timeout) {
                let _ = socket.shutdown(Shutdown::Both);
            }
        });
        let (mut session, peer) = accept(stream, &self.me, &self.dir, &self.name, self.port)?;
        drop(proved);
        if let Some(addr) = peer.addr {
            set_address(&self.dir, &peer.id, addr)?;
        }
        // A pairing connection ends here without a request.
        let Ok(message) = session.recv() else {
            return Ok(());
        };
        match message {
            Message::Clip(update) => {
                let reply = if self.apply(update)? {
                    Message::Done
                } else {
                    let counter = self.state.lock().unwrap().0.counter();
                    Message::Behind { counter }
                };
                session.send(&reply)?;
            }
            Message::Pull => {
                let latest = self.state.lock().unwrap().0.latest();
                session.send(&latest.map_or(Message::Done, Message::Clip))?;
            }
            Message::Offer { files } => {
                session.set_timeout(Duration::from_secs(60))?;
                let accept = self.host.accept(&peer.name, &files);
                let saved = files::receive_files(
                    &mut session,
                    files,
                    &self.downloads,
                    accept,
                    &mut |done, total| self.host.progress(done, total),
                )
                .inspect_err(|e| self.host.failed(&peer.name, &format!("{e:#}")))?;
                if accept {
                    self.host.received(&peer.name, &saved);
                }
            }
            _ => anyhow::bail!("unexpected request"),
        }
        Ok(())
    }
}
