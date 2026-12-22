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

/// Overwrites your real clipboard. Text plus the password-manager mark must read as secret.
#[test]
#[ignore]
fn system_text_with_secret_mark() {
    use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext};
    let mut reader = SystemClipboard::new().unwrap();
    let owner = ClipboardContext::new().unwrap();
    let text = || ClipboardContent::Text("wifipaster-pw".into());
    owner.set(vec![text()]).unwrap();
    assert!(!reader.read().unwrap().secret, "control without the mark");
    let mark = ClipboardContent::Other("x-kde-passwordManagerHint".into(), b"secret".to_vec());
    owner.set(vec![text(), mark]).unwrap();
    let clip = reader.read().unwrap();
    assert_eq!(clip.text, "wifipaster-pw");
    assert!(clip.secret);
}
