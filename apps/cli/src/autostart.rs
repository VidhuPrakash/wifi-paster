//! Register the program to run at login, per user. Only Linux has been run.
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

fn call(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| program.to_string())?;
    if !status.success() {
        bail!("`{program} {}` failed", args.join(" "));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn unit() -> Result<PathBuf> {
    Ok(super::home()?.join(".config/systemd/user/wifipaster.service"))
}

#[cfg(target_os = "linux")]
pub fn enable(exe: &Path) -> Result<()> {
    let path = unit()?;
    std::fs::create_dir_all(path.parent().context("bad unit path")?)?;
    let text = format!(
        "[Unit]\nDescription=wifipaster clipboard and file sync\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n\
         [Service]\nExecStart=\"{}\" run\nRestart=on-failure\nRestartSec=5\n\n\
         [Install]\nWantedBy=graphical-session.target\n",
        exe.display()
    );
    std::fs::write(path, text)?;
    call("systemctl", &["--user", "daemon-reload"])?;
    call("systemctl", &["--user", "enable", "wifipaster.service"])?;
    call("systemctl", &["--user", "restart", "wifipaster.service"])
}

#[cfg(target_os = "linux")]
pub fn disable() -> Result<()> {
    if unit()?.exists() {
        call(
            "systemctl",
            &["--user", "disable", "--now", "wifipaster.service"],
        )?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn plist() -> Result<PathBuf> {
    Ok(super::home()?.join("Library/LaunchAgents/wifipaster.plist"))
}

#[cfg(target_os = "macos")]
pub fn enable(exe: &Path) -> Result<()> {
    let path = plist()?;
    std::fs::create_dir_all(path.parent().context("bad plist path")?)?;
    let exe = exe
        .display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
         <key>Label</key><string>wifipaster</string>\
         <key>ProgramArguments</key><array><string>{exe}</string><string>run</string></array>\
         <key>RunAtLoad</key><true/></dict></plist>\n"
    );
    std::fs::write(&path, text)?;
    call("launchctl", &["load", "-w", &path.display().to_string()])
}

#[cfg(target_os = "macos")]
pub fn disable() -> Result<()> {
    let path = plist()?;
    if path.exists() {
        call("launchctl", &["unload", "-w", &path.display().to_string()])?;
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn enable(exe: &Path) -> Result<()> {
    let run = format!("\"{}\" run", exe.display());
    call(
        "schtasks",
        &[
            "/Create",
            "/F",
            "/SC",
            "ONLOGON",
            "/TN",
            "wifipaster",
            "/TR",
            &run,
        ],
    )?;
    call("schtasks", &["/Run", "/TN", "wifipaster"])
}

#[cfg(windows)]
pub fn disable() -> Result<()> {
    if Command::new("schtasks")
        .args(["/Query", "/TN", "wifipaster"])
        .status()?
        .success()
    {
        call("schtasks", &["/Delete", "/F", "/TN", "wifipaster"])?;
    }
    Ok(())
}
