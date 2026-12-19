//! JANN Terminal: serial monitor, plotter and flasher for ESP32 boards.
//!
//! Copyright (C) 2026 JANN Electronics. Free software under the GNU General Public License v3.0; see LICENSE.
//!
//! Modes:
//! - desktop (default): the local server + the app window (Tauri). The server also listens on the network, so
//!   phones and other PCs can open the same session.
//! - `--server` (or JANN_HEADLESS=1): only the server, on the whole network (e.g. a headless Raspberry Pi).
//! - `--demo`: the server with simulated boards (see demo.rs).
//! - `--mcp`: the MCP bridge over stdio for Claude (see mcp.rs); no window, no server.
//!
//! Environment: JANN_PORT (default 8081), JANN_LOCAL_ONLY=1 (desktop: listen on 127.0.0.1 only),
//! JANN_BROWSER=1 (desktop: open the system browser instead of the window), JANN_NATIVE_TITLEBAR=1 (keep the
//! system title bar).

// The desktop app has no console window
#![cfg_attr(all(not(debug_assertions), feature = "desktop"), windows_subsystem = "windows")]

mod access;
#[cfg(feature = "desktop")]
mod appdata;
mod chips;
#[cfg(feature = "desktop")]
mod claude;
mod coredump;
mod crash;
mod demo;
#[cfg(feature = "desktop")]
mod desktop;
mod flash;
mod library;
mod link;
mod logfile;
mod logs;
mod mcp;
mod mdns;
mod partitions;
mod ports;
mod sequence;
mod serial;
mod server;
mod state;
mod util;
#[cfg(feature = "desktop")]
mod window;

use state::App;
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

/// Instances on the same machine take the next free port: up to this many more
const PORT_TRIES: u16 = 20;

fn env_is(name: &str, value: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == value)
}

/// App exit: free the boards and finish every session log / CSV cleanly (bounded wait)
pub fn shutdown(app: &App) {
    sequence::stop_all(&app.s.lock());
    ports::close_all_ports(app);
    {
        let mut s = app.s.lock();
        for slot in s.slot_rec.keys().copied().collect::<Vec<_>>() {
            app.rec_stop(&mut s, slot);
        }
        for id in s.csv_recs.keys().copied().collect::<Vec<_>>() {
            app.csv_stop(&mut s, id);
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.log_op(logs::RecOp::Sync { done: tx });
    let _ = rx.recv_timeout(Duration::from_secs(3));
}

/// The windowed exe on Windows has no console: when run from a terminal (`--server`, `--demo`), print there
fn attach_console() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
}

fn serve(app: Arc<App>, listener: TcpListener) -> std::io::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async move {
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let router = server::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
    })
}

/// The first port from `port` on that can be bound (several app instances on one machine)
fn bind_free(host: &str, port: u16) -> std::io::Result<TcpListener> {
    let mut last = None;
    for p in port..=port.saturating_add(PORT_TRIES) {
        match TcpListener::bind((host, p)) {
            Ok(l) => {
                if p != port {
                    util::log(format!("port {port} busy, using {p} (multi-instance)"));
                }
                return Ok(l);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free port")))
}

fn open_browser(url: &str) {
    let cmd = if cfg!(windows) {
        std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = cmd {
        util::log(format!("could not open the browser: {e}"));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // "Delete app data and exit" helper (appdata.rs): before anything touches the data folder
    #[cfg(feature = "desktop")]
    if args.get(1).is_some_and(|a| a == appdata::WIPE_FLAG) {
        appdata::helper_main(&args[2..]);
        return;
    }
    let has = |a: &str| args.iter().any(|x| x == a);
    // stdout belongs to the MCP protocol: before anything prints or opens a port
    if has("--mcp") {
        mcp::run_bridge();
        return;
    }
    let demo_mode = has("--demo");
    let headless = demo_mode || has("--server") || env_is("JANN_HEADLESS", "1") || !cfg!(feature = "desktop");
    if headless {
        attach_console();
    }

    let paths = if demo_mode {
        // a fresh, isolated data folder: the user's real setup is never touched
        let dir = std::env::temp_dir().join(format!("jann-demo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("logs");
        let _ = std::fs::create_dir_all(&logs);
        util::Paths::at(dir, logs)
    } else {
        util::Paths::user()
    };
    util::init_log(&paths);
    flash::init_logger();
    util::log(format!("start {} | data={}", env!("JANN_VERSION"), paths.data.display()));

    let demo = demo_mode.then(demo::Demo::new);
    let app = App::new(paths, demo.clone());
    ports::spawn_watcher(app.clone());
    match &demo {
        Some(d) => d.start(&app),
        None => {
            let a = app.clone();
            std::thread::spawn(move || server::elf_restore(&a));
        }
    }

    let default_port = if demo_mode { demo::DEMO_PORT } else { 8081 };
    let port = std::env::var("JANN_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(default_port);

    if headless {
        let listener = match TcpListener::bind(("0.0.0.0", port)) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("JANN Terminal: cannot listen on port {port}: {e}");
                std::process::exit(1);
            }
        };
        if !demo_mode {
            mdns::advertise(&app, port);
        }
        // it listens on every interface (0.0.0.0): print the addresses a browser can open
        println!("JANN Terminal {} on port {port}", if demo_mode { "demo" } else { "server" });
        println!("  This computer: http://127.0.0.1:{port}/");
        if let Some(ip) = server::local_ip() {
            println!("  Network:       http://{ip}:{port}/");
        }
        if let Err(e) = serve(app.clone(), listener) {
            eprintln!("JANN Terminal: server error: {e}");
        }
        shutdown(&app);
        return;
    }

    // Desktop: the server listens on the network (phones), the window points at 127.0.0.1
    let host = if env_is("JANN_LOCAL_ONLY", "1") { "127.0.0.1" } else { "0.0.0.0" };
    let listener = match bind_free(host, port) {
        Ok(l) => l,
        Err(e) => {
            util::log(format!("cannot listen: {e}"));
            return;
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    if host == "0.0.0.0" {
        mdns::advertise(&app, port);
    }
    let a = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = serve(a, listener) {
            util::log(format!("server error: {e}"));
        }
    });
    let url = format!("http://127.0.0.1:{port}/");
    util::log(format!("server on {host}:{port}"));

    #[cfg(feature = "desktop")]
    if !env_is("JANN_BROWSER", "1") {
        // the page draws its own title bar on Windows (VS Code style); elsewhere the system one stays
        let custom_frame = cfg!(windows) && !env_is("JANN_NATIVE_TITLEBAR", "1");
        desktop::run(app, url, custom_frame);
        return;
    }

    open_browser(&url);
    println!("JANN Terminal running at {url} (Ctrl+C to quit)");
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let _ = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        if let Ok(rt) = rt {
            rt.block_on(async {
                let _ = tokio::signal::ctrl_c().await;
            });
        }
        let _ = tx.send(());
    });
    let _ = rx.recv();
    shutdown(&app);
}
