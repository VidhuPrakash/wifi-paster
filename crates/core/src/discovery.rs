//! Find devices with mDNS.
use crate::sync::DeviceId;
use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

const KIND: &str = "_wifipaster._tcp.local.";

/// Every address announced: with Docker, a VPN or two network cards, not all are reachable.
fn parse(event: ServiceEvent) -> Option<(String, Vec<SocketAddr>)> {
    let ServiceEvent::ServiceResolved(s) = event else {
        return None;
    };
    let port = s.get_port();
    let addrs = s
        .get_addresses_v4()
        .into_iter()
        .map(|ip| SocketAddr::new(ip.into(), port))
        .collect();
    Some((s.get_property_val_str("id")?.to_string(), addrs))
}

pub fn unhex(id: &str) -> Option<DeviceId> {
    data_encoding::HEXLOWER
        .decode(id.as_bytes())
        .ok()?
        .try_into()
        .ok()
}

pub fn hex(id: &DeviceId) -> String {
    data_encoding::HEXLOWER.encode(id)
}

/// Announce this device and call `found(hex id, address)` for every other one.
/// Runs until the returned daemon is shut down.
pub fn run(
    id: DeviceId,
    port: u16,
    found: impl Fn(String, SocketAddr) + Send + 'static,
) -> Result<ServiceDaemon> {
    let daemon = ServiceDaemon::new()?;
    let me = hex(&id);
    let instance = &me[..16];
    let info = ServiceInfo::new(
        KIND,
        instance,
        &format!("{instance}.local."),
        "",
        port,
        &[("id", me.as_str())][..],
    )?
    .enable_addr_auto();
    daemon.register(info)?;
    let events = daemon.browse(KIND)?;
    std::thread::spawn(move || {
        while let Ok(event) = events.recv() {
            if let Some((other, addrs)) = parse(event) {
                if other != me {
                    addrs
                        .into_iter()
                        .for_each(|addr| found(other.clone(), addr));
                }
            }
        }
    });
    Ok(daemon)
}

/// Every device visible within `wait`.
pub fn find(wait: Duration) -> Result<Vec<SocketAddr>> {
    let daemon = ServiceDaemon::new()?;
    let events = daemon.browse(KIND)?;
    let end = Instant::now() + wait;
    let mut out = Vec::new();
    while let Ok(event) = events.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Some((_, addrs)) = parse(event) {
            out.extend(addrs);
        }
    }
    let _ = daemon.shutdown();
    Ok(out)
}
