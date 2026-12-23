//! Drives the real program: two instances on one machine with stand-in clipboards.
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Output goes to a file: a background child must not hold our pipes open.
fn wp(dir: &Path, port: u16, args: &[&str]) -> (bool, String) {
    let log = dir.join("out.log");
    let file = std::fs::File::create(&log).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_wifipaster"))
        .args(args)
        .env("WP_CONFIG_DIR", dir)
        .env("WP_PORT", port.to_string())
        .env(
            "WP_CLIPBOARD",
            format!("fake:{}", dir.join("clip").display()),
        )
        .env("WP_DOWNLOADS", dir.join("downloads"))
        .env("WP_NAME", format!("node{port}"))
        .env("WP_NO_AUTOSTART", "1")
        .stdin(Stdio::null())
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .status()
        .unwrap();
    (status.success(), std::fs::read_to_string(log).unwrap())
}

fn ok(dir: &Path, port: u16, args: &[&str]) -> String {
    let (success, text) = wp(dir, port, args);
    assert!(success, "{args:?}: {text}");
    text
}

/// Stops the background program even if the test fails.
struct Node<'a>(&'a Path, u16);
impl Drop for Node<'_> {
    fn drop(&mut self) {
        wp(self.0, self.1, &["stop"]);
    }
}

#[test]
fn start_pair_sync_send_stop() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (a, b) = (a.path(), b.path());
    let (pa, pb) = (47901, 47902);
    assert!(ok(a, pa, &["status"]).contains("stopped"));
    ok(a, pa, &["start"]);
    let _a = Node(a, pa);
    ok(b, pb, &["start"]);
    let _b = Node(b, pb);
    assert!(ok(a, pa, &["status"]).contains("running"));
    assert!(ok(a, pa, &["start"]).contains("already running"));

    let code = ok(b, pb, &["pair"])
        .lines()
        .find_map(|l| l.strip_prefix("Code: ").map(str::to_string))
        .unwrap();
    ok(a, pa, &["pair", &code, "--ip", &format!("127.0.0.1:{pb}")]);
    assert!(ok(a, pa, &["devices"]).contains("node47902"));

    std::fs::write(a.join("clip"), "hello").unwrap();
    let end = Instant::now() + Duration::from_secs(3);
    while std::fs::read_to_string(b.join("clip")).unwrap_or_default() != "hello" {
        assert!(Instant::now() < end, "clipboard did not arrive");
        std::thread::sleep(Duration::from_millis(20));
    }

    std::fs::create_dir(a.join("folder")).unwrap();
    std::fs::write(a.join("folder/inner"), "in").unwrap();
    std::fs::write(a.join("one"), "1").unwrap();
    let (one, folder) = (a.join("one"), a.join("folder"));
    let out = ok(
        a,
        pa,
        &[
            "send",
            one.to_str().unwrap(),
            folder.to_str().unwrap(),
            "--to",
            "node47902",
        ],
    );
    assert!(out.contains("100%"), "{out}");
    assert_eq!(
        std::fs::read_to_string(b.join("downloads/one")).unwrap(),
        "1"
    );
    assert_eq!(
        std::fs::read_to_string(b.join("downloads/folder/inner")).unwrap(),
        "in"
    );

    #[cfg(target_os = "linux")]
    send_through_the_file_window(a, b, pa);

    ok(a, pa, &["stop"]);
    assert!(ok(a, pa, &["status"]).contains("stopped"));
    assert!(ok(a, pa, &["remove", "node47902"]).contains("removed"));
    assert!(!wp(a, pa, &["send", "x", "--to", "node47902"]).0);
}

/// A stand-in `zenity` on PATH plays the person choosing files.
#[cfg(target_os = "linux")]
fn send_through_the_file_window(a: &Path, b: &Path, port: u16) {
    use std::os::unix::fs::PermissionsExt;
    let bin = a.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let dialog = |script: String| {
        let path = bin.join("zenity");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let send = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_wifipaster"))
            .args(args)
            .env("WP_CONFIG_DIR", a)
            .env("WP_PORT", port.to_string())
            .env("PATH", &bin)
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8(text).unwrap())
    };

    std::fs::write(a.join("picked one"), "p1").unwrap();
    std::fs::write(a.join("picked two"), "p2").unwrap();
    let (one, two) = (a.join("picked one"), a.join("picked two"));
    dialog(format!(
        "printf '%s\\n' '{}' '{}'",
        one.display(),
        two.display()
    ));
    // One paired device: no --to needed.
    let (success, text) = send(&["send"]);
    assert!(success, "{text}");
    for (name, body) in [("picked one", "p1"), ("picked two", "p2")] {
        let got = std::fs::read_to_string(b.join("downloads").join(name)).unwrap();
        assert_eq!(got, body);
    }

    dialog("exit 1".into());
    let (success, text) = send(&["send", "--to", "node47902"]);
    assert!(!success && text.contains("no files chosen"), "{text}");

    // An unknown device is refused before any window opens.
    dialog(format!("touch '{}'", a.join("opened").display()));
    assert!(!send(&["send", "--to", "nobody"]).0);
    assert!(!a.join("opened").exists());
}

#[test]
fn start_reports_failure_when_the_port_is_taken() {
    let d = tempfile::tempdir().unwrap();
    let _taken = std::net::TcpListener::bind("0.0.0.0:47903").unwrap();
    let (success, text) = wp(d.path(), 47903, &["start"]);
    assert!(!success, "{text}");
}
