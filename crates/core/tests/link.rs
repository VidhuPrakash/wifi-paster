use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::thread;
use std::time::Duration;
use wp_core::identity::{load_peers, remove_peer, Identity, Peer};
use wp_core::link::{accept, connect, new_pairing_code, pair_connect, Entry, Message};

/// Serve every incoming connection with the identity in `dir`; echo one message.
fn serve(dir: &Path) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let dir = dir.to_owned();
    thread::spawn(move || {
        for s in l.incoming().flatten() {
            let me = Identity::load_or_create(&dir).unwrap();
            if let Ok((mut session, _)) = accept(s, &me, &dir, "server", addr.port()) {
                if let Ok(m) = session.recv() {
                    let _ = session.send(&m);
                }
            }
        }
    });
    addr
}

struct Pair {
    a: tempfile::TempDir,
    b: tempfile::TempDir,
    addr: SocketAddr,
}

fn setup() -> Pair {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let addr = serve(b.path());
    Pair { a, b, addr }
}

fn pair(p: &Pair, code: &str) -> anyhow::Result<Peer> {
    let me = Identity::load_or_create(p.a.path())?;
    pair_connect(&me, p.a.path(), code, p.addr, "client", 1)
}

fn code(p: &Pair) -> String {
    new_pairing_code(p.b.path(), Duration::from_secs(300)).unwrap()
}

#[test]
fn right_code_pairs_both_sides_and_messages_flow() {
    let p = setup();
    let peer = pair(&p, &code(&p)).unwrap();
    assert_eq!(peer.name, "server");
    assert_eq!(load_peers(p.b.path())[0].name, "client");
    let me = Identity::load_or_create(p.a.path()).unwrap();
    let mut s = connect(&me, &load_peers(p.a.path())[0], p.addr).unwrap();
    let big = "x".repeat(300_000);
    s.send(&Message::Offer {
        files: vec![Entry {
            path: big.clone(),
            size: 1,
        }],
    })
    .unwrap();
    assert!(matches!(s.recv().unwrap(), Message::Offer { files } if files[0].path == big));
}

#[test]
fn wrong_reused_and_expired_codes_fail() {
    let p = setup();
    let good = code(&p);
    assert!(pair(&p, "AAAAAAAAAAAAAAAAAAAAAAAAAA").is_err());
    pair(&p, &good).unwrap();
    assert!(pair(&p, &good).is_err(), "reused");
    let old = new_pairing_code(p.b.path(), Duration::ZERO).unwrap();
    assert!(pair(&p, &old).is_err(), "expired");
}

#[test]
fn unknown_and_removed_peers_are_refused() {
    let p = setup();
    let peer = pair(&p, &code(&p)).unwrap();
    let stranger = tempfile::tempdir().unwrap();
    let them = Identity::load_or_create(stranger.path()).unwrap();
    assert!(connect(&them, &peer, p.addr).is_err());
    let me = Identity::load_or_create(p.a.path()).unwrap();
    connect(&me, &peer, p.addr).unwrap();
    assert!(remove_peer(p.b.path(), "client").unwrap());
    assert!(connect(&me, &peer, p.addr).is_err());
}

#[test]
fn reconnects_on_a_new_port_without_a_code() {
    let p = setup();
    let peer = pair(&p, &code(&p)).unwrap();
    let new_addr = serve(p.b.path());
    let me = Identity::load_or_create(p.a.path()).unwrap();
    connect(&me, &peer, new_addr).unwrap();
}

#[cfg(unix)]
#[test]
fn key_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    Identity::load_or_create(d.path()).unwrap();
    let mode = std::fs::metadata(d.path().join("key"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

fn peer(id: u8, name: &str) -> Peer {
    Peer {
        id: [id; 32],
        name: name.into(),
        addr: None,
    }
}

#[test]
fn same_names_stay_distinct_and_saves_do_not_get_lost() {
    let d = tempfile::tempdir().unwrap();
    wp_core::identity::save_peer(d.path(), &peer(1, "ubuntu")).unwrap();
    wp_core::identity::save_peer(d.path(), &peer(2, "ubuntu")).unwrap();
    let names: Vec<_> = load_peers(d.path()).into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["ubuntu", "ubuntu-2"]);
    thread::scope(|s| {
        for i in 3..23 {
            let dir = d.path();
            s.spawn(move || wp_core::identity::save_peer(dir, &peer(i, &format!("n{i}"))).unwrap());
        }
    });
    assert_eq!(load_peers(d.path()).len(), 22);
}

#[test]
fn address_update_never_brings_back_a_removed_device() {
    let d = tempfile::tempdir().unwrap();
    wp_core::identity::set_address(d.path(), &[9; 32], "127.0.0.1:1".parse().unwrap()).unwrap();
    assert!(load_peers(d.path()).is_empty());
}

#[test]
fn only_an_address_that_proves_the_key_is_remembered() {
    let p = setup();
    let real = pair(&p, &code(&p)).unwrap();
    let me = Identity::load_or_create(p.a.path()).unwrap();
    let liar = tempfile::tempdir().unwrap();
    wp_core::link::learn_address(&me, p.a.path(), &real.id, serve(liar.path()));
    assert_eq!(load_peers(p.a.path())[0].addr, Some(p.addr));
    let moved = serve(p.b.path());
    wp_core::link::learn_address(&me, p.a.path(), &real.id, moved);
    assert_eq!(load_peers(p.a.path())[0].addr, Some(moved));
}
