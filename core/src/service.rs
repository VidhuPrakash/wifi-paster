//! The running peer: watches the clipboard, answers other devices.
use crate::clipboard::ClipboardBackend;
use crate::identity::{load_peers, set_address, Identity, Peer};
use crate::link::{accept, connect, learn_address, Message};
use crate::sync::{SyncState, Update};
use crate::{discovery, files};
use anyhow::Result;
use std::collections::HashMap;
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(100);
/// Limits on connections that have not yet proved who they are.
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(5);
const MAX_OPEN: usize = 64;
const MAX_PER_ADDRESS: usize = 16;

pub struct Config {
    pub config_dir: PathBuf,
    /// 0 picks any free port.
    pub port: u16,
    pub name: String,
    pub downloads: PathBuf,
    pub clipboard: Box<dyn ClipboardBackend>,
    pub discovery: bool,
}

struct Inner {
    me: Identity,
    dir: PathBuf,
    name: String,
    port: u16,
    downloads: PathBuf,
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
        let inner = Arc::new(Inner {
            state: Mutex::new((
                SyncState::new(me.public, initial.as_ref()),
                config.clipboard,
            )),
            me,
            dir: config.config_dir,
            name: config.name,
            port,
            downloads: config.downloads,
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
            while !watcher.stop.load(Ordering::SeqCst) {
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
            state.0.local(&clip)
        };
        let Some(update) = update else { return };
        for peer in load_peers(&self.dir) {
            let (inner, update) = (self.clone(), update.clone());
            thread::spawn(move || {
                if let Err(e) = inner.push(&peer, update) {
                    eprintln!("could not reach {}: {e:#}", peer.name);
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
                let mut state = self.state.lock().unwrap();
                let reply = match state.0.remote(update) {
                    Some(text) => {
                        if let Err(e) = state.1.write(&text) {
                            // Keep what is really on the clipboard from being sent back.
                            if let Some(now) = state.1.read() {
                                state.0.ignore(&now.text);
                            }
                            return Err(e);
                        }
                        Message::Done
                    }
                    None => Message::Behind {
                        counter: state.0.counter(),
                    },
                };
                drop(state);
                session.send(&reply)?;
            }
            Message::Offer { files } => {
                session.set_timeout(Duration::from_secs(60))?;
                // Paired devices are trusted: a background service cannot prompt.
                let saved = files::receive_files(
                    &mut session,
                    files,
                    &self.downloads,
                    true,
                    &mut |_, _| {},
                )?;
                eprintln!("received {} item(s) from {}", saved.len(), peer.name);
            }
            _ => anyhow::bail!("unexpected request"),
        }
        Ok(())
    }
}
