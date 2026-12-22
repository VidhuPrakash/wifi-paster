use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};
use wp_core::clipboard::FakeClipboard;
use wp_core::identity::Identity;
use wp_core::link::{new_pairing_code, pair_connect};
use wp_core::service::{Config, Service};

fn start(dir: &Path, port: u16) -> Service {
    Service::start(Config {
        config_dir: dir.to_owned(),
        port,
        name: "node".into(),
        downloads: dir.join("downloads"),
        clipboard: Box::new(FakeClipboard::new(dir.join("clip"))),
        discovery: false,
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
