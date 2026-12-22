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
