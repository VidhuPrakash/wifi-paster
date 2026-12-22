//! The running peer: watches the clipboard, answers other devices.
use crate::clipboard::ClipboardBackend;
use crate::identity::{load_peers, save_peer, Identity, Peer};
use crate::link::{accept, connect, Message};
use crate::sync::{SyncState, Update};
use crate::{discovery, files};
use anyhow::Result;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(100);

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
            state: Mutex::new((SyncState::new(me.public, initial.as_ref()), config.clipboard)),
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
                let found = load_peers(&dir).into_iter().find(|p| discovery::hex(&p.id) == id);
                if let Some(mut peer) = found.filter(|p| p.addr != Some(addr)) {
                    peer.addr = Some(addr);
                    let _ = save_peer(&dir, &peer);
                }
            })?)
        } else {
            None
        };

        let server = inner.clone();
        let accepting = thread::spawn(move || {
            for stream in listener.incoming() {
                if server.stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    let server = server.clone();
                    thread::spawn(move || {
                        if let Err(e) = server.handle(stream) {
                            eprintln!("connection: {e:#}");
                        }
                    });
                }
            }
        });
        let watcher = inner.clone();
        let watching = thread::spawn(move || {
            while !watcher.stop.load(Ordering::SeqCst) {
                watcher.poll();
                thread::sleep(POLL);
            }
        });
        Ok(Service { inner, threads: vec![accepting, watching], mdns })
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
            let Some(clip) = state.1.read() else { return };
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
        session.send(&Message::Clip(update))?;
        session.recv()?;
        Ok(())
    }

    fn handle(&self, stream: TcpStream) -> Result<()> {
        let (mut session, peer) = accept(stream, &self.me, &self.dir, &self.name, self.port)?;
        if load_peers(&self.dir).iter().any(|p| p.id == peer.id && p.addr != peer.addr) {
            save_peer(&self.dir, &peer)?;
        }
        // A pairing connection ends here without a request.
        let Ok(message) = session.recv() else { return Ok(()) };
        match message {
            Message::Clip(update) => {
                let mut state = self.state.lock().unwrap();
                if let Some(text) = state.0.remote(update) {
                    state.1.write(&text)?;
                }
                drop(state);
                session.send(&Message::Done)?;
            }
            Message::Offer { files } => {
                session.set_timeout(Duration::from_secs(60))?;
                // Paired devices are trusted: a background service cannot prompt.
                let saved = files::receive_files(&mut session, files, &self.downloads, true, &mut |_, _| {})?;
                eprintln!("received {} item(s) from {}", saved.len(), peer.name);
            }
            _ => anyhow::bail!("unexpected request"),
        }
        Ok(())
    }
}
