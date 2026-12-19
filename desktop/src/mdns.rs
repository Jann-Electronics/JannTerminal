//! mDNS: the app is reachable by name from phones and other machines without knowing the IP, e.g.
//! `http://<hostname>.local:<port>/`. Useful on a headless PC (no screen to read the IP).
//!
//! Every instance advertises the plain `<hostname>.local` (it points at this same machine); instances are told
//! apart by their port, which has to be in the URL anyway. The service name is unique per port so the records
//! do not collide. Best-effort: a failure is logged and ignored.

use crate::state::App;
use crate::util;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::sync::OnceLock;

/// Keeps the responder alive for the whole process
static DAEMON: OnceLock<ServiceDaemon> = OnceLock::new();

pub fn advertise(app: &App, port: u16) {
    let hostname = gethostname::gethostname().to_string_lossy().split('.').next().unwrap_or("").to_string();
    let Some(ip) = crate::server::local_ip() else {
        util::log("mDNS advertise failed: no network address");
        return;
    };
    let res = (|| -> Result<(), mdns_sd::Error> {
        let daemon = ServiceDaemon::new()?;
        let info = ServiceInfo::new(
            "_http._tcp.local.",
            &format!("JANN Terminal ({port})"),
            &format!("{hostname}.local."),
            ip,
            port,
            &[("path", "/")][..],
        )?;
        daemon.register(info)?;
        let _ = DAEMON.set(daemon);
        Ok(())
    })();
    match res {
        Ok(()) => {
            *app.mdns.lock() = Some((format!("{hostname}.local"), port));
            util::log(format!("mDNS advertised: http://{hostname}.local:{port}/ ({ip})"));
        }
        Err(e) => util::log(format!("mDNS advertise failed: {e}")),
    }
}
