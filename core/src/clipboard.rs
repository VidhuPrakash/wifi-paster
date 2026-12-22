use anyhow::{anyhow, Result};
use clipboard_rs::{Clipboard, ClipboardContext};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Clip {
    pub text: String,
    pub secret: bool,
}

pub trait ClipboardBackend: Send {
    fn read(&mut self) -> Option<Clip>;
    fn write(&mut self, text: &str) -> Result<()>;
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
        std::fs::read_to_string(&self.0).ok().map(|text| Clip { text, secret: false })
    }
    fn write(&mut self, text: &str) -> Result<()> {
        // rename, so a reader never sees a half-written file
        let tmp = self.0.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        Ok(std::fs::rename(tmp, &self.0)?)
    }
}

/// Marks password managers put on secret clips (Linux, Windows, macOS).
const SECRET_MARKS: [&str; 3] = [
    "x-kde-passwordManagerHint",
    "ExcludeClipboardContentFromMonitorProcessing",
    "org.nspasteboard.ConcealedType",
];

pub struct SystemClipboard(ClipboardContext);

impl SystemClipboard {
    pub fn new() -> Result<Self> {
        ClipboardContext::new().map(SystemClipboard).map_err(|e| anyhow!("clipboard: {e}"))
    }
}

impl ClipboardBackend for SystemClipboard {
    fn read(&mut self) -> Option<Clip> {
        let text = self.0.get_text().ok().filter(|t| !t.is_empty())?;
        let formats = self.0.available_formats().unwrap_or_default();
        let secret = formats.iter().any(|f| SECRET_MARKS.contains(&f.as_str()));
        Some(Clip { text, secret })
    }
    fn write(&mut self, text: &str) -> Result<()> {
        self.0.set_text(text.to_owned()).map_err(|e| anyhow!("clipboard: {e}"))
    }
}
