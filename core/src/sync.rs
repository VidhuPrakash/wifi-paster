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
        }
    }

    pub fn current(&self) -> &str {
        &self.current
    }

    /// A clipboard read on this device. Returns what to send, if anything.
    pub fn local(&mut self, clip: &Clip) -> Option<Update> {
        let h = hash(&clip.text);
        if self.seen == Some(h) {
            return None;
        }
        self.seen = Some(h);
        if clip.secret || clip.text.len() > MAX_TEXT {
            return None;
        }
        // Wall clock keeps the counter ahead after a restart.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let counter = now.max(self.stamp.0.saturating_add(1));
        self.stamp = (counter, self.device);
        self.current = clip.text.clone();
        Some(Update { counter, device: self.device, text: clip.text.clone() })
    }

    /// An update from a peer. Returns what to put on the clipboard, if anything.
    pub fn remote(&mut self, u: Update) -> Option<String> {
        if u.text.len() > MAX_TEXT || (u.counter, u.device) <= self.stamp {
            return None;
        }
        self.stamp = (u.counter, u.device);
        self.seen = Some(hash(&u.text));
        self.current = u.text.clone();
        Some(u.text)
    }
}
