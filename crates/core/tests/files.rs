use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;
use wp_core::files::{receive_files, safe_path, send_files};
use wp_core::identity::Identity;
use wp_core::link::{accept, new_pairing_code, pair_connect, Entry, Message, Session};

/// Two paired ends of one encrypted connection.
fn sessions() -> (Session, Session) {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let code = new_pairing_code(b.path(), Duration::from_secs(60)).unwrap();
    let server = thread::spawn(move || {
        let me = Identity::load_or_create(b.path()).unwrap();
        let s = l.accept().unwrap().0;
        let peer = accept(s, &me, b.path(), "b", 1).unwrap().0;
        // second connection: the one the test uses
        let s = l.accept().unwrap().0;
        drop(peer);
        accept(s, &me, b.path(), "b", 1).unwrap().0
    });
    let me = Identity::load_or_create(a.path()).unwrap();
    let peer = pair_connect(&me, a.path(), &code, addr, "a", 1).unwrap();
    let client = wp_core::link::connect(&me, &peer, addr).unwrap();
    (client, server.join().unwrap())
}

fn receive(
    mut s: Session,
    dest: PathBuf,
    ok: bool,
) -> thread::JoinHandle<anyhow::Result<Vec<PathBuf>>> {
    thread::spawn(move || {
        let Message::Offer { files } = s.recv()? else {
            anyhow::bail!("no offer")
        };
        receive_files(&mut s, files, &dest, ok, &mut |_, _| {})
    })
}

fn listing(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

#[test]
fn hostile_names_are_refused() {
    let root = Path::new("/tmp/root");
    for bad in [
        "../x",
        "a/../../x",
        "/etc/passwd",
        "CON.txt",
        "lpt1",
        "a\\b",
        "c:x",
        "",
        "a//b",
        "dot.",
        ".",
    ] {
        assert!(safe_path(root, bad).is_none(), "{bad}");
    }
    assert_eq!(
        safe_path(root, "dir/a b.txt"),
        Some(root.join("dir").join("a b.txt"))
    );
}

#[test]
fn large_and_many_small_files_arrive_intact_without_overwriting() {
    let (src, dest) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let big: Vec<u8> = (0..20_000_000u32).map(|i| (i % 251) as u8).collect();
    fs::write(src.path().join("a.txt"), &big).unwrap();
    fs::create_dir_all(src.path().join("many/sub")).unwrap();
    for i in 0..500 {
        fs::write(src.path().join(format!("many/sub/{i}")), i.to_string()).unwrap();
    }
    fs::write(dest.path().join("a.txt"), "keep me").unwrap();

    let (mut c, s) = sessions();
    let server = receive(s, dest.path().to_owned(), true);
    send_files(
        &mut c,
        &[src.path().join("a.txt"), src.path().join("many")],
        &mut |_, _| {},
    )
    .unwrap();
    server.join().unwrap().unwrap();

    assert_eq!(
        fs::read_to_string(dest.path().join("a.txt")).unwrap(),
        "keep me"
    );
    assert_eq!(fs::read(dest.path().join("a (1).txt")).unwrap(), big);
    assert_eq!(
        fs::read_to_string(dest.path().join("many/sub/499")).unwrap(),
        "499"
    );
    assert_eq!(listing(dest.path()), ["a (1).txt", "a.txt", "many"]);
}

#[test]
fn cut_connection_leaves_nothing_behind() {
    let dest = tempfile::tempdir().unwrap();
    let (mut c, s) = sessions();
    let server = receive(s, dest.path().to_owned(), true);
    c.send(&Message::Offer {
        files: vec![Entry {
            path: "f".into(),
            size: 1_000_000,
        }],
    })
    .unwrap();
    assert!(matches!(c.recv().unwrap(), Message::Accept));
    c.write_frame(&[7; 1000]).unwrap();
    drop(c);
    assert!(server.join().unwrap().is_err());
    assert!(listing(dest.path()).is_empty());
}

#[test]
fn declined_offer_sends_nothing() {
    let (src, dest) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fs::write(src.path().join("f"), "data").unwrap();
    let (mut c, s) = sessions();
    let server = receive(s, dest.path().to_owned(), false);
    let mut sent = 0;
    assert!(send_files(&mut c, &[src.path().join("f")], &mut |d, _| sent = d).is_err());
    server.join().unwrap().unwrap();
    assert_eq!(sent, 0);
    assert!(listing(dest.path()).is_empty());
}
