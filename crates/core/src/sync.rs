use crate::clipboard::Clip;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub type DeviceId = [u8; 32];
pub const MAX_TEXT: usize = 1_048_576;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Update {
    pub counter: u64,
    pub device: DeviceId,
    pub text: String,
}

/// Decides what to send and what to accept. Latest (counter, device) wins.
pub struct SyncState {
    device: DeviceId,
    stamp: (u64, DeviceId),
    seen: Option<blake3::Hash>,
    current: String,
    last: Option<Update>,
}

/// A peer claiming to be further ahead than this is ignored.
const MAX_SKEW: u64 = 24 * 60 * 60 * 1000;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn hash(text: &str) -> blake3::Hash {
    blake3::hash(text.replace("\r\n", "\n").as_bytes())
}

impl SyncState {
    pub fn new(device: DeviceId, initial: Option<&Clip>) -> Self {
        SyncState {
            device,
            stamp: (0, [0; 32]),
            seen: initial.map(|c| hash(&c.text)),
            current: initial.map(|c| c.text.clone()).unwrap_or_default(),
            last: None,
        }
    }

    /// Counter of the newest update this device knows.
    pub fn counter(&self) -> u64 {
        self.stamp.0
    }

    /// Treat `text` as already on the clipboard, so it is not sent out.
    pub fn ignore(&mut self, text: &str) {
        self.seen = Some(hash(text));
    }

    /// A peer refused `u` because its clock is ahead. Re-stamp it, if it is still what we hold.
    pub fn catch_up(&mut self, theirs: u64, u: &Update) -> Option<Update> {
        // Only a peer whose clock is ahead; otherwise its copy really is newer.
        if self.current != u.text || theirs <= now() || theirs > now() + MAX_SKEW {
            return None;
        }
        let counter = theirs.max(self.stamp.0) + 1;
        self.stamp = (counter, self.device);
        self.last = Some(Update {
            counter,
            device: self.device,
            text: u.text.clone(),
        });
        self.last.clone()
    }

    /// The newest copy seen, for a device that was away when it happened.
    pub fn latest(&self) -> Option<Update> {
        self.last.clone()
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    /// After a restart: nothing up to `counter` is news.
    pub fn restore(&mut self, counter: u64) {
        self.stamp = (counter, [0xff; 32]);
    }

    /// Send the current text again even though it was already seen.
    pub fn forget(&mut self) {
        self.seen = None;
    }

    /// A clipboard read on this device. Returns what to send, if anything.
    pub fn local(&mut self, clip: &Clip) -> Option<Update> {
        // Wall clock keeps the counter ahead after a restart.
        self.local_at(clip, now())
    }

    /// Like `local`, for a copy made at `at` (milliseconds since 1970).
    pub fn local_at(&mut self, clip: &Clip, at: u64) -> Option<Update> {
        let h = hash(&clip.text);
        if self.seen == Some(h) {
            return None;
        }
        self.seen = Some(h);
        if clip.secret || clip.text.len() > MAX_TEXT {
            return None;
        }
        let counter = at.min(now()).max(self.stamp.0.saturating_add(1));
        self.stamp = (counter, self.device);
        self.current = clip.text.clone();
        self.last = Some(Update {
            counter,
            device: self.device,
            text: clip.text.clone(),
        });
        self.last.clone()
    }

    /// An update from a peer. Returns what to put on the clipboard, if anything.
    pub fn remote(&mut self, u: Update) -> Option<String> {
        if u.text.len() > MAX_TEXT
            || u.counter > now() + MAX_SKEW
            || (u.counter, u.device) <= self.stamp
        {
            return None;
        }
        self.stamp = (u.counter, u.device);
        self.seen = Some(hash(&u.text));
        self.current = u.text.clone();
        self.last = Some(u.clone());
        Some(u.text)
    }
}
