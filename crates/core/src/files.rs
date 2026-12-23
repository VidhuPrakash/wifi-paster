//! File and folder transfer over an encrypted session.
//! Offer, Accept, then each file as frames followed by its blake3 hash, then Done.
use crate::identity::{load_peers, Identity};
use crate::link::connect;
use crate::link::{Entry, Message, Session, MAX_FRAME};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub type Progress<'a> = &'a mut dyn FnMut(u64, u64);

/// Join a received relative path to `root`, or None if it could escape or is not portable.
pub fn safe_path(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for part in rel.split('/') {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.ends_with(|c: char| c.is_ascii_digit()));
        if part.is_empty()
            || reserved
            || part.ends_with(['.', ' '])
            || part
                .chars()
                .any(|c| c.is_control() || "<>:\"\\|?*".contains(c))
        {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// `name`, or `name (n).ext` if that is taken.
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    std::iter::once(name.to_string())
        .chain((1..).map(|n| format!("{stem} ({n}){ext}")))
        .find(|c| !taken(c))
        .expect("endless iterator")
}

/// Walk `path` into `out` as (name on the wire, size, source). Symlinks are skipped.
fn walk(path: &Path, rel: String, out: &mut Vec<(Entry, PathBuf)>) -> Result<()> {
    let meta = fs::symlink_metadata(path).with_context(|| path.display().to_string())?;
    if meta.is_file() {
        out.push((
            Entry {
                path: rel,
                size: meta.len(),
            },
            path.to_owned(),
        ));
    } else if meta.is_dir() {
        for item in fs::read_dir(path)? {
            let item = item?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|n| anyhow!("unreadable name {n:?}"))?;
            walk(&item.path(), format!("{rel}/{name}"), out)?;
        }
    }
    Ok(())
}

// ponytail: empty folders are not sent; add a folder entry type if anyone misses them.
pub fn send_files(s: &mut Session, paths: &[PathBuf], progress: Progress) -> Result<()> {
    let mut list = Vec::new();
    let mut names = HashSet::new();
    for path in paths {
        let path = fs::canonicalize(path).with_context(|| path.display().to_string())?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("path has no usable name")?;
        let name = free_name(name, |c| names.contains(c));
        names.insert(name.clone());
        walk(&path, name, &mut list)?;
    }
    if list.is_empty() {
        bail!("nothing to send");
    }
    s.send(&Message::Offer {
        files: list.iter().map(|(e, _)| e.clone()).collect(),
    })?;
    if !matches!(s.recv()?, Message::Accept) {
        bail!("the other device declined");
    }
    let total = list.iter().map(|(e, _)| e.size).sum();
    let mut done = 0;
    let mut buf = vec![0; MAX_FRAME];
    for (entry, source) in &list {
        let mut file = fs::File::open(source)?.take(entry.size);
        let mut hash = blake3::Hasher::new();
        let mut left = entry.size;
        while left > 0 {
            let n = file.read(&mut buf)?;
            if n == 0 {
                bail!("{} changed while sending", source.display());
            }
            hash.update(&buf[..n]);
            s.write_frame(&buf[..n])?;
            left -= n as u64;
            done += n as u64;
            progress(done, total);
        }
        s.write_frame(hash.finalize().as_bytes())?;
    }
    if !matches!(
        s.recv().context("the other device did not confirm")?,
        Message::Done
    ) {
        bail!("transfer failed");
    }
    Ok(())
}

/// Send to the paired device called `to`.
pub fn send_to(dir: &Path, to: &str, paths: &[PathBuf], progress: Progress) -> Result<()> {
    let me = Identity::load_or_create(dir)?;
    let peer = load_peers(dir)
        .into_iter()
        .find(|p| p.name == to)
        .with_context(|| format!("no paired device {to:?}"))?;
    let addr = peer.addr.context("no address known for that device yet")?;
    let mut session = connect(&me, &peer, addr)?;
    session.set_timeout(Duration::from_secs(60))?;
    send_files(&mut session, paths, progress)
}

/// Removes the staging folder however the transfer ends.
struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Handle an offer already read from `s`. Nothing appears in `dest` unless every file verifies.
pub fn receive_files(
    s: &mut Session,
    files: Vec<Entry>,
    dest: &Path,
    accept: bool,
    progress: Progress,
) -> Result<Vec<PathBuf>> {
    if !accept {
        s.send(&Message::Decline)?;
        return Ok(Vec::new());
    }
    fs::create_dir_all(dest)?;
    let mut id = [0; 8];
    getrandom::fill(&mut id).map_err(|e| anyhow!("random: {e}"))?;
    let staging = Staging(dest.join(format!(
        ".wifipaster-{}.part",
        data_encoding::HEXLOWER.encode(&id)
    )));
    let targets = files
        .iter()
        .map(|e| {
            safe_path(&staging.0, &e.path)
                .with_context(|| format!("refused file name {:?}", e.path))
        })
        .collect::<Result<Vec<_>>>()?;
    let total = files.iter().fold(0u64, |a, e| a.saturating_add(e.size));
    fs::create_dir(&staging.0)?;
    s.send(&Message::Accept)?;

    let mut done = 0;
    for (entry, target) in files.iter().zip(targets) {
        fs::create_dir_all(target.parent().context("bad path")?)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let mut hash = blake3::Hasher::new();
        let mut left = entry.size;
        while left > 0 {
            let data = s.read_frame()?;
            if data.is_empty() || data.len() as u64 > left {
                bail!("bad data from sender");
            }
            hash.update(&data);
            file.write_all(&data)?;
            left -= data.len() as u64;
            done += data.len() as u64;
            progress(done, total);
        }
        if s.read_frame()? != hash.finalize().as_bytes() {
            bail!("{} arrived damaged", entry.path);
        }
    }

    // One transfer at a time picks names, so two cannot choose the same free one.
    static NAMING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _naming = NAMING.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = Vec::new();
    for item in fs::read_dir(&staging.0)? {
        let item = item?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| anyhow!("unreadable name"))?;
        let free = free_name(&name, |c| fs::symlink_metadata(dest.join(c)).is_ok());
        fs::rename(item.path(), dest.join(&free))?;
        saved.push(dest.join(free));
    }
    s.send(&Message::Done)?;
    Ok(saved)
}
