mod autostart;

use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::io::Write;
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use wp_core::clipboard::{ClipboardBackend, FakeClipboard, SystemClipboard};
use wp_core::identity::{load_peers, remove_peer, Identity};
use wp_core::service::{Config, Service};
use wp_core::{discovery, files, link};

const USAGE: &str = "wifipaster: copy-paste and files between your devices on the same Wi-Fi

  start                         run in the background (also after reboot) until stopped
  stop                          stop it
  status                        is it running?
  pair                          show a one-time code for another device
  pair CODE [--ip ADDR]         join using the code shown on the other device
  devices                       list paired devices
  remove NAME                   forget a device
  send FILE... --to NAME        send files or folders";

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

fn home() -> Result<PathBuf> {
    env("HOME")
        .or_else(|| env("USERPROFILE"))
        .map(PathBuf::from)
        .context("no home folder")
}

fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = env("WP_CONFIG_DIR") {
        return Ok(dir.into());
    }
    Ok(if cfg!(windows) {
        PathBuf::from(env("APPDATA").context("APPDATA is not set")?).join("wifipaster")
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support/wifipaster")
    } else {
        home()?.join(".config/wifipaster")
    })
}

fn port() -> Result<u16> {
    env("WP_PORT").map_or(Ok(47823), |p| {
        p.parse().context("WP_PORT is not a port number")
    })
}

fn name() -> String {
    env("WP_NAME")
        .or_else(|| {
            let out = Command::new("hostname").output().ok()?;
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|n| !n.is_empty())
        })
        .unwrap_or_else(|| "device".into())
}

/// The background program holds this lock for as long as it lives.
fn running() -> Result<bool> {
    let dir = config_dir()?;
    fs::create_dir_all(&dir)?;
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("lock"))?;
    Ok(lock.try_lock().is_err())
}

fn wait_until(want: bool) -> Result<bool> {
    let end = Instant::now() + Duration::from_secs(5);
    while running()? != want {
        if Instant::now() > end {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(true)
}

fn run() -> Result<()> {
    let dir = config_dir()?;
    fs::create_dir_all(&dir)?;
    let lock = fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("lock"))?;
    lock.try_lock().map_err(|_| anyhow!("already running"))?;
    fs::write(dir.join("pid"), std::process::id().to_string())?;
    let ready = dir.join("ready");
    let fake = env("WP_CLIPBOARD");
    let clipboard: Box<dyn ClipboardBackend> = match &fake {
        Some(v) => Box::new(FakeClipboard::new(
            v.strip_prefix("fake:")
                .context("WP_CLIPBOARD must be fake:PATH")?,
        )),
        None => Box::new(SystemClipboard::new()?),
    };
    let service = Service::start(Config {
        port: port()?,
        name: name(),
        downloads: match env("WP_DOWNLOADS") {
            Some(d) => d.into(),
            None => home()?.join("Downloads"),
        },
        clipboard,
        discovery: fake.is_none(),
        config_dir: dir,
    })?;
    fs::write(ready, "")?;
    service.wait();
    Ok(())
}

fn start() -> Result<()> {
    if running()? {
        println!("already running");
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let log = config_dir()?.join("log");
    // Written by the service once its port and clipboard are open.
    let ready = config_dir()?.join("ready");
    let _ = fs::remove_file(&ready);
    if env("WP_NO_AUTOSTART").is_some() {
        let out = fs::File::create(&log)?;
        let mut command = Command::new(exe);
        command
            .arg("run")
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn()?;
    } else {
        autostart::enable(&exe)?;
    }
    let end = Instant::now() + Duration::from_secs(5);
    while !ready.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    if !ready.exists() || !running()? {
        let why = fs::read_to_string(&log).unwrap_or_default();
        bail!("did not start. {why}(on Linux see: journalctl --user -u wifipaster)");
    }
    println!("started");
    Ok(())
}

fn stop() -> Result<()> {
    if env("WP_NO_AUTOSTART").is_none() {
        autostart::disable()?;
    }
    if running()? {
        let pid = fs::read_to_string(config_dir()?.join("pid"))?;
        let status = if cfg!(windows) {
            Command::new("taskkill")
                .args(["/F", "/PID", pid.trim()])
                .status()?
        } else {
            Command::new("kill").arg(pid.trim()).status()?
        };
        if !status.success() || !wait_until(false)? {
            bail!("could not stop process {}", pid.trim());
        }
    }
    println!("stopped");
    Ok(())
}

/// This machine's address on the local network. Sends nothing.
fn local_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

fn show_code() -> Result<()> {
    if !running()? {
        bail!("not running. Run `wifipaster start` first");
    }
    let code = link::new_pairing_code(&config_dir()?, Duration::from_secs(300))?;
    println!("Code: {code}");
    let ip = local_ip().unwrap_or_else(|| "THIS-IP".into());
    println!("On the other device, within 5 minutes, run:\n  wifipaster pair {code}");
    println!("If it is not found, add: --ip {ip}:{}", port()?);
    Ok(())
}

fn join(code: &str, ip: Option<&str>) -> Result<()> {
    if !running()? {
        bail!("not running. Run `wifipaster start` first");
    }
    let dir = config_dir()?;
    let me = Identity::load_or_create(&dir)?;
    let targets: Vec<SocketAddr> = match ip {
        Some(ip) => vec![ip
            .parse()
            .or_else(|_| {
                format!("{ip}:{}", port()?)
                    .parse()
                    .map_err(anyhow::Error::from)
            })
            .context("--ip must look like 192.168.1.20")?],
        None => discovery::find(Duration::from_secs(3))?,
    };
    let mut last = anyhow!("no device found. Try --ip with the address shown on the other device");
    for addr in targets {
        match link::pair_connect(&me, &dir, code, addr, &name(), port()?) {
            Ok(peer) => {
                println!("paired with {}", peer.name);
                return Ok(());
            }
            Err(e) => last = e.context(format!("could not pair with {addr}")),
        }
    }
    Err(last)
}

fn send(args: &[String]) -> Result<()> {
    let [paths @ .., flag, to] = args else {
        bail!("usage: send FILE... --to NAME")
    };
    if flag != "--to" || paths.is_empty() {
        bail!("usage: send FILE... --to NAME");
    }
    let dir = config_dir()?;
    let me = Identity::load_or_create(&dir)?;
    let peer = load_peers(&dir)
        .into_iter()
        .find(|p| &p.name == to)
        .with_context(|| format!("no paired device {to:?}"))?;
    let addr = peer.addr.context("no address known for that device yet")?;
    let mut session = link::connect(&me, &peer, addr)?;
    session.set_timeout(Duration::from_secs(60))?;
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let started = Instant::now();
    let (mut shown, mut bytes) = (u64::MAX, 0);
    files::send_files(&mut session, &paths, &mut |done, total| {
        bytes = total;
        let percent = done * 100 / total.max(1);
        if percent != shown {
            shown = percent;
            print!("\r{percent}%");
            let _ = std::io::stdout().flush();
        }
    })?;
    let speed = bytes as f64 / 1_000_000.0 / started.elapsed().as_secs_f64().max(0.001);
    println!("\r100% sent {bytes} bytes to {to} ({speed:.1} MB/s)");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["start"] => start(),
        ["stop"] => stop(),
        ["run"] => run(),
        ["status"] => {
            println!("{}", if running()? { "running" } else { "stopped" });
            Ok(())
        }
        ["pair"] => show_code(),
        ["pair", code] => join(code, None),
        ["pair", code, "--ip", ip] => join(code, Some(ip)),
        ["devices"] => {
            for p in load_peers(&config_dir()?) {
                let addr = p.addr.map_or("address unknown".into(), |a| a.to_string());
                println!("{}  {addr}", p.name);
            }
            Ok(())
        }
        ["remove", name] => {
            if !remove_peer(&config_dir()?, name)? {
                bail!("no paired device {name:?}");
            }
            println!("removed {name}");
            Ok(())
        }
        ["send", ..] => send(&args[1..]),
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}
