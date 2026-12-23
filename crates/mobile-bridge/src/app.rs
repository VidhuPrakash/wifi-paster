//! What the phone app needs from the core, with no Java in sight.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use wp_core::clipboard::{Clip, PushClipboard};
use wp_core::identity::{load_peers, remove_peer, Identity};
use wp_core::link::{join, new_pairing_code, Entry};
use wp_core::service::{Config, Host, How, Service};

pub const PORT: u16 = 47823;
/// The sender gives up after 60 s, so an unanswered offer is declined before that.
const OFFER_WAIT: Duration = Duration::from_secs(45);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Events for the app to read, and the offers waiting for its answer.
pub struct Bus {
    tx: mpsc::Sender<String>,
    rx: Mutex<mpsc::Receiver<String>>,
    waiting: Mutex<HashMap<u64, mpsc::Sender<bool>>>,
    next_id: AtomicU64,
    percent: AtomicU64,
    wait: Duration,
}

impl Bus {
    pub fn new(wait: Duration) -> Self {
        let (tx, rx) = mpsc::channel();
        Bus {
            tx,
            rx: Mutex::new(rx),
            waiting: Mutex::default(),
            next_id: AtomicU64::new(1),
            percent: AtomicU64::new(u64::MAX),
            wait,
        }
    }

    pub fn emit(&self, event: Value) {
        let _ = self.tx.send(event.to_string());
    }

    pub fn next(&self, wait: Duration) -> Option<String> {
        lock(&self.rx).recv_timeout(wait).ok()
    }

    /// Forget events left over from an earlier run.
    pub fn clear(&self) {
        while self.next(Duration::ZERO).is_some() {}
    }

    pub fn answer(&self, id: u64, accept: bool) {
        if let Some(reply) = lock(&self.waiting).remove(&id) {
            let _ = reply.send(accept);
        }
    }
}

impl Host for Bus {
    fn accept(&self, peer: &str, files: &[Entry]) -> bool {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (reply, answer) = mpsc::channel();
        lock(&self.waiting).insert(id, reply);
        let bytes = files.iter().fold(0u64, |a, e| a.saturating_add(e.size));
        let first = files.first().map(|e| e.path.as_str());
        self.emit(json!({"t": "offer", "id": id, "peer": peer, "files": files.len(), "bytes": bytes, "first": first}));
        let accept = answer.recv_timeout(self.wait).unwrap_or(false);
        lock(&self.waiting).remove(&id);
        self.emit(json!({"t": "answered", "id": id}));
        accept
    }

    fn progress(&self, done: u64, total: u64) {
        let percent = done.saturating_mul(100) / total.max(1);
        if self.percent.swap(percent, Ordering::SeqCst) != percent {
            self.emit(json!({"t": "progress", "percent": percent}));
        }
    }

    fn failed(&self, peer: &str, why: &str) {
        self.emit(json!({"t": "failed", "peer": peer, "why": why}));
    }

    fn received(&self, peer: &str, saved: &[PathBuf]) {
        self.emit(json!({"t": "received", "peer": peer, "paths": saved}));
    }
}

/// Rows of `1` (dark) and `0`, for the app to draw.
pub fn qr(text: &str) -> Result<String> {
    let code = qrcode::QrCode::new(text)?;
    let bits: Vec<char> = code
        .to_colors()
        .iter()
        .map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' })
        .collect();
    let rows: Vec<String> = bits
        .chunks(code.width())
        .map(|r| r.iter().collect())
        .collect();
    Ok(rows.join("\n"))
}

struct Running {
    service: Service,
    dir: PathBuf,
    name: String,
}

static RUNNING: Mutex<Option<Arc<Running>>> = Mutex::new(None);

fn bus() -> Arc<Bus> {
    static BUS: std::sync::OnceLock<Arc<Bus>> = std::sync::OnceLock::new();
    BUS.get_or_init(|| Arc::new(Bus::new(OFFER_WAIT))).clone()
}

fn running() -> Result<Arc<Running>> {
    lock(&RUNNING).clone().context("not running")
}

fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str> {
    request[key]
        .as_str()
        .with_context(|| format!("missing {key}"))
}

fn start(request: &Value) -> Result<()> {
    let mut slot = lock(&RUNNING);
    if slot.is_some() {
        return Ok(());
    }
    let dir = PathBuf::from(text(request, "dir")?);
    let name = text(request, "name")?.to_owned();
    bus().clear();
    let events = bus();
    let clipboard = PushClipboard::new(move |t| events.emit(json!({"t": "clip", "text": t})));
    let service = Service::start(Config {
        config_dir: dir.clone(),
        port: PORT,
        name: name.clone(),
        downloads: text(request, "downloads")?.into(),
        clipboard: Box::new(clipboard),
        discovery: true,
        host: bus(),
    })?;
    *slot = Some(Arc::new(Running { service, dir, name }));
    Ok(())
}

/// One request from the app, one JSON answer.
pub fn call(request: &Value) -> Result<Value> {
    let done = json!({});
    Ok(match text(request, "op")? {
        "start" => start(request).map(|()| done)?,
        "stop" => {
            lock(&RUNNING).take();
            done
        }
        "next" => {
            let wait = Duration::from_millis(request["ms"].as_u64().unwrap_or(500));
            match bus().next(wait) {
                Some(event) => serde_json::from_str(&event)?,
                None => done,
            }
        }
        "answer" => {
            let id = request["id"].as_u64().context("missing id")?;
            bus().answer(id, request["accept"].as_bool().unwrap_or(false));
            done
        }
        "clipboard" => {
            let clip = Clip {
                text: text(request, "text")?.to_owned(),
                secret: request["secret"].as_bool().unwrap_or(true),
            };
            let how = match request["how"].as_str() {
                Some("again") => How::Again,
                Some("seen") => How::Seen,
                _ => How::Fresh,
            };
            let at = request["at"].as_u64().unwrap_or(u64::MAX);
            running()?.service.copied(clip, at, how);
            done
        }
        "pull" => {
            running()?.service.pull();
            done
        }
        "devices" => {
            let app = running()?;
            let names: Vec<String> = load_peers(&app.dir).into_iter().map(|p| p.name).collect();
            json!({ "devices": names })
        }
        "remove" => {
            remove_peer(&running()?.dir, text(request, "name")?)?;
            done
        }
        "pair" => {
            // Do not hold the service while on the network, or "stop" cannot close it.
            let (dir, name) = {
                let app = running()?;
                (app.dir.clone(), app.name.clone())
            };
            let me = Identity::load_or_create(&dir)?;
            let ip = request["ip"].as_str().filter(|s| !s.is_empty());
            let peer = join(&me, &dir, text(request, "code")?, ip, &name, PORT)?;
            json!({ "name": peer.name })
        }
        "code" => {
            let app = running()?;
            let code = new_pairing_code(&app.dir, Duration::from_secs(300))?;
            let ip = request["ip"].as_str().unwrap_or("");
            let link = format!("wifipaster:{code}@{ip}:{PORT}");
            json!({ "code": code, "qr": qr(&link)? })
        }
        "send" => {
            let dir = running()?.dir.clone();
            let paths: Vec<PathBuf> = request["paths"]
                .as_array()
                .context("missing paths")?
                .iter()
                .filter_map(|p| p.as_str().map(PathBuf::from))
                .collect();
            let events = bus();
            wp_core::files::send_to(&dir, text(request, "to")?, &paths, &mut |a, b| {
                events.progress(a, b)
            })?;
            done
        }
        op => return Err(anyhow!("unknown request {op:?}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::link::Entry;
    use wp_core::service::Host;

    fn entry() -> Vec<Entry> {
        vec![Entry {
            path: "a.txt".into(),
            size: 7,
        }]
    }

    #[test]
    fn an_offer_waits_for_the_answer_and_times_out_as_no() {
        let bus = Arc::new(Bus::new(Duration::from_millis(300)));
        for (reply, want) in [(Some(true), true), (Some(false), false), (None, false)] {
            let asking = bus.clone();
            let ask = std::thread::spawn(move || asking.accept("pc", &entry()));
            let event: serde_json::Value =
                serde_json::from_str(&bus.next(Duration::from_secs(1)).unwrap()).unwrap();
            assert_eq!(event["t"], "offer");
            assert_eq!(
                (event["peer"].as_str(), event["bytes"].as_u64()),
                (Some("pc"), Some(7))
            );
            if let Some(reply) = reply {
                bus.answer(event["id"].as_u64().unwrap(), reply);
            }
            assert_eq!(ask.join().unwrap(), want);
            assert!(bus
                .next(Duration::from_secs(1))
                .unwrap()
                .contains("answered"));
        }
    }

    #[test]
    fn progress_is_reported_once_per_percent() {
        let bus = Bus::new(Duration::from_secs(1));
        for done in 0..=1000 {
            bus.progress(done, 1000);
        }
        let mut n = 0;
        while bus.next(Duration::from_millis(10)).is_some() {
            n += 1;
        }
        assert_eq!(n, 101);
    }

    #[test]
    fn qr_is_a_square_of_bits() {
        let rows: Vec<_> = qr("wifipaster:ABC")
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|r| r.len() == rows.len()));
    }
}
