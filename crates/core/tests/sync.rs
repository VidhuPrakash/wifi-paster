use wp_core::clipboard::Clip;
use wp_core::sync::{SyncState, Update};

fn clip(t: &str) -> Clip {
    Clip {
        text: t.into(),
        secret: false,
    }
}
const A: [u8; 32] = [1; 32];
const B: [u8; 32] = [2; 32];

#[test]
fn nothing_sent_on_launch() {
    assert!(SyncState::new(A, Some(&clip("old")))
        .local(&clip("old"))
        .is_none());
}

#[test]
fn no_echo_even_if_line_endings_change() {
    let mut b = SyncState::new(B, None);
    let u = SyncState::new(A, None).local(&clip("x\ny")).unwrap();
    assert_eq!(b.remote(u), Some("x\ny".into()));
    assert!(b.local(&clip("x\r\ny")).is_none());
}

#[test]
fn simultaneous_copies_converge() {
    let (mut a, mut b) = (SyncState::new(A, None), SyncState::new(B, None));
    let (ua, ub) = (a.local(&clip("A")).unwrap(), b.local(&clip("B")).unwrap());
    a.remote(ub);
    b.remote(ua);
    assert_eq!(a.current(), b.current());
}

#[test]
fn restarted_device_is_not_ignored() {
    let mut b = SyncState::new(B, None);
    let mut a = SyncState::new(A, None);
    for t in ["1", "2", "3"] {
        b.remote(a.local(&clip(t)).unwrap());
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
    let u = SyncState::new(A, None)
        .local(&clip("after restart"))
        .unwrap();
    assert!(b.remote(u).is_some());
}

#[test]
fn secret_and_oversize_never_sent() {
    let mut a = SyncState::new(A, None);
    assert!(a
        .local(&Clip {
            text: "pw".into(),
            secret: true
        })
        .is_none());
    assert!(a.local(&clip(&"x".repeat(1_048_577))).is_none());
}

#[test]
fn oversize_from_peer_is_dropped() {
    let u = Update {
        counter: 1,
        device: A,
        text: "x".repeat(1_048_577),
    };
    assert!(SyncState::new(B, None).remote(u).is_none());
}

#[test]
fn a_device_with_a_slow_clock_catches_up() {
    let (mut a, mut b) = (SyncState::new(A, None), SyncState::new(B, None));
    let ahead = a.local(&clip("seed")).unwrap().counter + 3_600_000;
    b.remote(Update {
        counter: ahead,
        device: B,
        text: "from an hour ahead".into(),
    });
    let u = a.local(&clip("new")).unwrap();
    assert!(b.remote(u.clone()).is_none());
    let again = a.catch_up(b.counter(), &u).unwrap();
    assert_eq!(b.remote(again), Some("new".into()));
}

#[test]
fn absurd_counter_from_a_peer_is_ignored() {
    let mut b = SyncState::new(B, None);
    assert!(b
        .remote(Update {
            counter: u64::MAX,
            device: A,
            text: "x".into()
        })
        .is_none());
}

#[test]
fn catch_up_does_not_beat_a_peer_that_is_simply_newer() {
    let mut a = SyncState::new(A, None);
    let u = a.local(&clip("older")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let newer = SyncState::new(B, None)
        .local(&clip("newer"))
        .unwrap()
        .counter;
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(a.catch_up(newer, &u).is_none());
}
