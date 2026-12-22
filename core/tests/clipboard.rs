use wp_core::clipboard::{ClipboardBackend, FakeClipboard, SystemClipboard};

#[test]
fn fake_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = FakeClipboard::new(dir.path().join("clip"));
    assert!(c.read().is_none());
    c.write("hi").unwrap();
    assert_eq!(c.read().unwrap().text, "hi");
}

/// Overwrites your real clipboard. Run by hand: cargo test -p wp-core -- --ignored
#[test]
#[ignore]
fn system_round_trip() {
    let mut c = SystemClipboard::new().unwrap();
    c.write("wifipaster-test").unwrap();
    assert_eq!(c.read().unwrap().text, "wifipaster-test");
}
