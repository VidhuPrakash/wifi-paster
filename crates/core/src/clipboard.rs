#[cfg(not(target_os = "android"))]
use anyhow::anyhow;
use anyhow::Result;
#[cfg(not(target_os = "android"))]
use clipboard_rs::{Clipboard, ClipboardContext};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Clip {
    pub text: String,
    pub secret: bool,
}

pub trait ClipboardBackend: Send {
    fn read(&mut self) -> Option<Clip>;
    fn write(&mut self, text: &str) -> Result<()>;
    /// False once the clipboard cannot come back without a restart.
    fn alive(&self) -> bool {
        true
    }
    /// False if changes are announced with `Service::clipboard_changed` instead of polled.
    fn watched(&self) -> bool {
        true
    }
}

type OnWrite = dyn Fn(&str) + Send + Sync;

/// Clipboard the host app pushes into, for phones: the system will not let us watch it.
#[derive(Clone)]
pub struct PushClipboard {
    slot: Arc<Mutex<Option<Clip>>>,
    on_write: Arc<OnWrite>,
}

impl PushClipboard {
    pub fn new(on_write: impl Fn(&str) + Send + Sync + 'static) -> Self {
        PushClipboard {
            slot: Arc::default(),
            on_write: Arc::new(on_write),
        }
    }

    /// What the phone's clipboard holds now.
    pub fn set(&self, clip: Clip) {
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(clip);
    }
}

impl ClipboardBackend for PushClipboard {
    fn read(&mut self) -> Option<Clip> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn write(&mut self, text: &str) -> Result<()> {
        self.set(Clip {
            text: text.to_owned(),
            secret: false,
        });
        (self.on_write)(text);
        Ok(())
    }
    fn watched(&self) -> bool {
        false
    }
}

/// Clipboard backed by a file, for tests and two instances on one machine.
pub struct FakeClipboard(PathBuf);

impl FakeClipboard {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        FakeClipboard(path.into())
    }
}

impl ClipboardBackend for FakeClipboard {
    fn read(&mut self) -> Option<Clip> {
        std::fs::read_to_string(&self.0).ok().map(|text| Clip {
            text,
            secret: false,
        })
    }
    fn write(&mut self, text: &str) -> Result<()> {
        // rename, so a reader never sees a half-written file
        let tmp = self.0.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        Ok(std::fs::rename(tmp, &self.0)?)
    }
}

#[cfg(not(target_os = "android"))]
pub use system::SystemClipboard;

#[cfg(not(target_os = "android"))]
mod system {
    use super::*;

    /// Marks password managers put on secret clips (Linux, Windows, macOS).
    const SECRET_MARKS: [&str; 3] = [
        "x-kde-passwordManagerHint",
        "ExcludeClipboardContentFromMonitorProcessing",
        "org.nspasteboard.ConcealedType",
    ];

    /// If the marks cannot be read, assume secret.
    fn is_secret(formats: Option<Vec<String>>) -> bool {
        formats.is_none_or(|f| f.iter().any(|f| SECRET_MARKS.contains(&f.as_str())))
    }

    pub struct SystemClipboard {
        context: ClipboardContext,
        failures: u32,
        dead: bool,
    }

    /// About 30 seconds of polling.
    const RECONNECT_AFTER: u32 = 300;

    fn open() -> Result<ClipboardContext> {
        ClipboardContext::new().map_err(|e| anyhow!("clipboard: {e}"))
    }

    impl SystemClipboard {
        pub fn new() -> Result<Self> {
            Ok(SystemClipboard {
                context: open()?,
                failures: 0,
                dead: false,
            })
        }
    }

    impl ClipboardBackend for SystemClipboard {
        fn read(&mut self) -> Option<Clip> {
            let text = self.context.get_text();
            let formats = self.context.available_formats().ok();
            if text.is_err() && formats.is_none() {
                self.failures += 1;
                if self.failures >= RECONNECT_AFTER {
                    self.failures = 0;
                    match open() {
                        Ok(context) => self.context = context,
                        Err(_) => self.dead = true,
                    }
                }
                return None;
            }
            self.failures = 0;
            let text = text.ok().filter(|t| !t.is_empty())?;
            Some(Clip {
                text,
                secret: is_secret(formats),
            })
        }
        fn write(&mut self, text: &str) -> Result<()> {
            self.context
                .set_text(text.to_owned())
                .map_err(|e| anyhow!("clipboard: {e}"))
        }
        fn alive(&self) -> bool {
            !self.dead
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn unreadable_marks_count_as_secret() {
            assert!(is_secret(None));
            assert!(is_secret(Some(vec!["x-kde-passwordManagerHint".into()])));
            assert!(!is_secret(Some(vec!["UTF8_STRING".into()])));
        }
    }
}
