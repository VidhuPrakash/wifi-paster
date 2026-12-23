use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};
use wp_core::clipboard::{Clip, FakeClipboard, PushClipboard};
use wp_core::files::send_to;
use wp_core::identity::Identity;
use wp_core::link::{new_pairing_code, pair_connect};
use wp_core::service::{AutoAccept, Config, Host, How, Service};

fn start(dir: &Path, port: u16) -> Service {
    Service::start(Config {
        config_dir: dir.to_owned(),
        port,
        name: "node".into(),
        downloads: dir.join("downloads"),
        clipboard: Box::new(FakeClipboard::new(dir.join("clip"))),
        discovery: false,
        host: Arc::new(AutoAccept),
    })
    .unwrap()
}

fn wait_for(dir: &Path, want: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        if std::fs::read_to_string(dir.join("clip")).is_ok_and(|t| t == want) {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn copy_travels_both_ways_and_survives_a_restart() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let sa = start(a.path(), 0);
    let sb = start(b.path(), 0);
    let code = new_pairing_code(b.path(), Duration::from_secs(60)).unwrap();
    let me = Identity::load_or_create(a.path()).unwrap();
    let addr = format!("127.0.0.1:{}", sb.port()).parse().unwrap();
    pair_connect(&me, a.path(), &code, addr, "a", sa.port()).unwrap();

    std::fs::write(a.path().join("clip"), "one").unwrap();
    assert!(wait_for(b.path(), "one"));
    std::fs::write(b.path().join("clip"), "two").unwrap();
    assert!(wait_for(a.path(), "two"));

    let port = sb.port();
    drop(sb);
    let _sb = start(b.path(), port);
    std::fs::write(a.path().join("clip"), "three").unwrap();
    assert!(wait_for(b.path(), "three"));
}

/// Clipboard whose writes fail, as when another program holds it.
struct Stuck;
impl wp_core::clipboard::ClipboardBackend for Stuck {
    fn read(&mut self) -> Option<wp_core::clipboard::Clip> {
        Some(wp_core::clipboard::Clip {
            text: "old".into(),
            secret: false,
        })
    }
    fn write(&mut self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("busy")
    }
}

#[test]
fn failed_write_does_not_send_the_old_text_back() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let sa = start(a.path(), 0);
    let sb = Service::start(Config {
        config_dir: b.path().to_owned(),
        port: 0,
        name: "stuck".into(),
        downloads: b.path().join("downloads"),
        clipboard: Box::new(Stuck),
        discovery: false,
        host: Arc::new(AutoAccept),
    })
    .unwrap();
    let code = new_pairing_code(b.path(), Duration::from_secs(60)).unwrap();
    let me = Identity::load_or_create(a.path()).unwrap();
    let addr = format!("127.0.0.1:{}", sb.port()).parse().unwrap();
    pair_connect(&me, a.path(), &code, addr, "a", sa.port()).unwrap();
    std::fs::write(a.path().join("clip"), "fresh").unwrap();
    sleep(Duration::from_millis(600));
    assert_eq!(
        std::fs::read_to_string(a.path().join("clip")).unwrap(),
        "fresh"
    );
}

#[test]
fn a_trickling_stranger_is_cut_off() {
    use std::io::{Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let s = start(dir.path(), 0);
    let mut c = std::net::TcpStream::connect(("127.0.0.1", s.port())).unwrap();
    c.write_all(b"S\xff\xff").unwrap();
    c.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let started = Instant::now();
    let closed = (0..12).any(|_| {
        let gone = c.write_all(&[0]).is_err();
        match c.read(&mut [0; 1]) {
            Ok(0) => true,
            Err(e) if e.kind() != std::io::ErrorKind::WouldBlock => true,
            _ => gone,
        }
    });
    assert!(closed, "still open after {:?}", started.elapsed());
}

/// Pair `a` (joining) with `b` (showing the code).
fn pair(a: &Path, sa: &Service, b: &Path, sb: &Service) {
    let code = new_pairing_code(b, Duration::from_secs(60)).unwrap();
    let me = Identity::load_or_create(a).unwrap();
    let addr = format!("127.0.0.1:{}", sb.port()).parse().unwrap();
    pair_connect(&me, a, &code, addr, "a", sa.port()).unwrap();
}

fn text(t: &str) -> Clip {
    Clip {
        text: t.into(),
        secret: false,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn phone(dir: &Path, written: Arc<Mutex<Vec<String>>>) -> Service {
    Service::start(Config {
        config_dir: dir.to_owned(),
        port: 0,
        name: "phone".into(),
        downloads: dir.join("downloads"),
        clipboard: Box::new(PushClipboard::new(move |t| {
            written.lock().unwrap().push(t.to_owned())
        })),
        discovery: false,
        host: Arc::new(AutoAccept),
    })
    .unwrap()
}

#[test]
fn a_pushed_clipboard_sends_resends_and_receives() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let written: Arc<Mutex<Vec<String>>> = Arc::default();
    let sa = phone(a.path(), written.clone());
    let sb = start(b.path(), 0);
    pair(a.path(), &sa, b.path(), &sb);

    sa.copied(text("from phone"), now_ms(), How::Fresh);
    assert!(wait_for(b.path(), "from phone"));

    // Lost on the other side: only an explicit resend brings it back.
    std::fs::remove_file(b.path().join("clip")).unwrap();
    sa.copied(text("from phone"), now_ms(), How::Fresh);
    assert!(!wait_for(b.path(), "from phone"));
    sa.copied(text("from phone"), now_ms(), How::Again);
    assert!(wait_for(b.path(), "from phone"));

    std::fs::write(b.path().join("clip"), "from pc").unwrap();
    let end = Instant::now() + Duration::from_secs(2);
    while written.lock().unwrap().is_empty() && Instant::now() < end {
        sleep(Duration::from_millis(20));
    }
    assert_eq!(*written.lock().unwrap(), ["from pc"]);
}

#[test]
fn an_older_copy_elsewhere_does_not_replace_what_the_phone_copied_later() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let written: Arc<Mutex<Vec<String>>> = Arc::default();
    let sa = phone(a.path(), written.clone());
    let sb = start(b.path(), 0);
    pair(a.path(), &sa, b.path(), &sb);
    let port = sa.port();
    drop(sa);
    std::fs::write(b.path().join("clip"), "computer, first").unwrap();
    sleep(Duration::from_millis(400));
    let sa = Service::start(Config {
        config_dir: a.path().to_owned(),
        port,
        name: "phone".into(),
        downloads: a.path().join("downloads"),
        clipboard: Box::new(PushClipboard::new({
            let written = written.clone();
            move |t| written.lock().unwrap().push(t.to_owned())
        })),
        discovery: false,
        host: Arc::new(AutoAccept),
    })
    .unwrap();
    sa.copied(text("phone, later"), now_ms(), How::Seen);
    sa.pull();
    sleep(Duration::from_millis(600));
    assert!(written.lock().unwrap().is_empty());
}

#[test]
fn a_device_that_was_away_can_pull_the_last_copy() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let sa = start(a.path(), 0);
    let sb = start(b.path(), 0);
    pair(a.path(), &sa, b.path(), &sb);
    let port = sb.port();
    drop(sb);
    std::fs::write(a.path().join("clip"), "missed").unwrap();
    sleep(Duration::from_millis(400));
    let sb = start(b.path(), port);
    sb.pull();
    assert!(wait_for(b.path(), "missed"));
}

struct Gate {
    open: bool,
    got: Mutex<Vec<PathBuf>>,
}
impl Host for Gate {
    fn accept(&self, _: &str, _: &[wp_core::link::Entry]) -> bool {
        self.open
    }
    fn received(&self, _: &str, saved: &[PathBuf]) {
        self.got.lock().unwrap().extend_from_slice(saved);
    }
}

#[test]
fn the_host_decides_whether_files_are_taken() {
    for open in [false, true] {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let sa = start(a.path(), 0);
        let gate = Arc::new(Gate {
            open,
            got: Mutex::default(),
        });
        let sb = Service::start(Config {
            config_dir: b.path().to_owned(),
            port: 0,
            name: "gate".into(),
            downloads: b.path().join("downloads"),
            clipboard: Box::new(FakeClipboard::new(b.path().join("clip"))),
            discovery: false,
            host: gate.clone(),
        })
        .unwrap();
        pair(a.path(), &sa, b.path(), &sb);
        let file = a.path().join("note.txt");
        std::fs::write(&file, "hi").unwrap();
        let sent = send_to(a.path(), "gate", &[file], &mut |_, _| {});
        assert_eq!(sent.is_ok(), open, "{sent:?}");
        sleep(Duration::from_millis(200));
        assert_eq!(gate.got.lock().unwrap().len(), usize::from(open));
        assert_eq!(b.path().join("downloads/note.txt").exists(), open);
    }
}

#[test]
fn a_copy_that_cannot_be_delivered_is_reported() {
    struct Ears(Mutex<Vec<String>>);
    impl Host for Ears {
        fn failed(&self, peer: &str, _: &str) {
            self.0.lock().unwrap().push(peer.to_owned());
        }
    }
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let ears = Arc::new(Ears(Mutex::default()));
    let sa = Service::start(Config {
        config_dir: a.path().to_owned(),
        port: 0,
        name: "a".into(),
        downloads: a.path().join("downloads"),
        clipboard: Box::new(FakeClipboard::new(a.path().join("clip"))),
        discovery: false,
        host: ears.clone(),
    })
    .unwrap();
    let sb = start(b.path(), 0);
    pair(a.path(), &sa, b.path(), &sb);
    drop(sb);
    std::fs::write(a.path().join("clip"), "lost").unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while ears.0.lock().unwrap().is_empty() && Instant::now() < end {
        sleep(Duration::from_millis(20));
    }
    assert_eq!(*ears.0.lock().unwrap(), ["node"]);
}
