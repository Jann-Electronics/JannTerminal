//! HTTP + WebSocket API and the embedded web UI. Every page (the desktop window, other browsers, phones) is a
//! client of this server. Port ids are the device names (`COM5`, `ttyUSB0`).

use crate::chips;
use crate::crash::ElfDecoder;
use crate::flash::{self, FlashJob, FlashOp, norm_addr};
use crate::library;
use crate::link::{self, Action, Link};
use crate::logfile;
use crate::partitions::{self, SECTOR, sector_aligned};
use crate::logs::{CsvRec, CsvRule, RecOp};
use crate::ports::{connect_port, disconnect_port};
use crate::serial::{PortIo, SerialCfg};
use crate::state::{App, Client, CsvInfo, PortState, RecInfo, Slot, port_id_from_path, port_path};
use crate::util::{self, now_fmt, safe_name, take_chars};
use axum::extract::multipart::MultipartRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rust_embed::RustEmbed;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::mpsc;
use tower_http::cors::CorsLayer;

/// The Angular build of ui/ (`npm run build` → dist/), served at `/`. Debug builds read it from disk; release
/// builds carry it inside the executable.
#[derive(RustEmbed)]
#[folder = "../dist/"]
struct Ui;

type AppState = State<Arc<App>>;
type Q = Query<HashMap<String, String>>;
type Peer = ConnectInfo<SocketAddr>;

// ── query helpers (lenient, like FastAPI's coercion) ──

fn qs<'a>(q: &'a HashMap<String, String>, k: &str) -> &'a str {
    q.get(k).map(String::as_str).unwrap_or("")
}
fn qopt<'a>(q: &'a HashMap<String, String>, k: &str) -> Option<&'a str> {
    q.get(k).map(String::as_str)
}
fn qi(q: &HashMap<String, String>, k: &str) -> Option<i64> {
    q.get(k).and_then(|v| v.trim().parse::<f64>().ok()).map(|v| v as i64)
}
fn qf(q: &HashMap<String, String>, k: &str) -> Option<f64> {
    q.get(k).and_then(|v| v.trim().parse().ok())
}
fn qb(q: &HashMap<String, String>, k: &str) -> Option<bool> {
    q.get(k).map(|v| matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes" | "on"))
}

fn fail(msg: impl Into<String>) -> Value {
    json!({ "ok": false, "msg": msg.into() })
}

/// Run a handler body off the async runtime (it may open ports, sleep or wait for threads)
async fn blocking(f: impl FnOnce() -> Value + Send + 'static) -> Json<Value> {
    Json(tokio::task::spawn_blocking(f).await.unwrap_or_else(|_| fail("internal error")))
}

fn is_local(peer: &SocketAddr) -> bool {
    peer.ip().is_loopback()
}

pub fn router(app: Arc<App>) -> Router {
    let mut r = Router::new()
        .route("/api/ports/scan", get(scan_ports))
        .route("/api/host", get(host))
        .route("/api/state", get(get_state))
        .route("/api/chips", get(|| async { Json(chips::catalog()) }))
        .route("/api/setup", get(get_setup))
        .route("/api/settings", post(set_settings))
        .route("/api/auth", get(crate::access::status))
        .route("/api/auth/login", post(crate::access::login))
        .route("/api/auth/logout", post(crate::access::logout))
        .route("/api/auth/pin", post(crate::access::set_pin))
        .route("/api/auth/forget", post(crate::access::forget))
        .route("/api/devices", get(crate::access::devices))
        .route("/api/bench", get(bench))
        .route("/api/bench/reset", post(bench_reset))
        .route("/api/consoles", post(add_console))
        .route("/api/consoles/{slot}/close", post(close_console))
        .route("/api/slots/{slot}/label", post(set_label))
        .route("/api/slots/{slot}/setup", post(put_setup))
        .route("/api/slots/{slot}/log/start", post(log_start))
        .route("/api/slots/{slot}/log/stop", post(log_stop))
        .route("/api/slots/{slot}/log/open", post(log_open))
        .route("/api/slots/{slot}/seq/run", post(seq_run))
        .route("/api/slots/{slot}/seq/stop", post(seq_stop))
        .route("/api/slots/{slot}/csv/start", post(csv_start))
        .route("/api/slots/{slot}/csv/stop", post(csv_stop))
        .route("/api/slots/{slot}/elf", post(elf_upload))
        .route("/api/slots/{slot}/elf/path", post(elf_from_path))
        .route("/api/slots/{slot}/elf/clear", post(elf_clear))
        .route("/api/workspaces", get(|State(a): AppState| async move { Json(library::list_workspaces(&a)) }))
        .route("/api/workspaces/current", get(current_workspace))
        .route(
            "/api/workspaces/save",
            post(|State(a): AppState, q: Q| blocking(move || library::save_workspace(&a, qs(&q, "name")))),
        )
        .route(
            "/api/workspaces/load",
            post(|State(a): AppState, q: Q| blocking(move || library::load_workspace(&a, qs(&q, "name")))),
        )
        .route("/api/workspaces/apply", post(apply_workspace))
        .route(
            "/api/workspaces/delete",
            post(|State(a): AppState, q: Q| blocking(move || library::delete_workspace(&a, qs(&q, "name")))),
        )
        .route("/api/presets", get(|State(a): AppState| async move { Json(library::list_presets(&a)) }))
        .route("/api/presets/get", get(get_preset))
        .route("/api/presets/save", post(save_preset))
        .route("/api/presets/apply", post(apply_preset))
        .route(
            "/api/presets/delete",
            post(|State(a): AppState, q: Q| blocking(move || library::delete_preset(&a, qs(&q, "name")))),
        )
        .route("/api/ports/{port_id}/connect", post(connect))
        .route(
            "/api/ports/{port_id}/disconnect",
            post(|State(a): AppState, Path(p): Path<String>| blocking(move || disconnect_port(&a, &p))),
        )
        .route("/api/ports/{port_id}/lines", post(set_lines))
        .route("/api/ports/{port_id}/reset", post(reset_board))
        .route(
            "/api/ports/{port_id}/autobaud",
            post(|State(a): AppState, Path(p): Path<String>| blocking(move || crate::ports::autobaud(&a, &p))),
        )
        .route("/api/ports/{port_id}/send", post(send_command))
        .route("/api/ports/{port_id}/buffer", get(get_buffer))
        .route("/api/ports/{port_id}/crashes", get(get_crashes))
        .route("/api/ports/{port_id}/crashes/clear", post(clear_crashes))
        .route("/api/ports/{port_id}/clear", post(clear_buffer))
        .route("/api/ports/{port_id}/flash", post(flash_firmware))
        .route("/api/ports/{port_id}/flash/status", get(flash_status))
        .route("/api/ports/{port_id}/flash/erase", post(flash_erase))
        .route("/api/ports/{port_id}/flash/read", post(flash_read))
        .route("/api/ports/{port_id}/flash/read/data", get(flash_read_data))
        .route("/api/ports/{port_id}/flash/read/save", post(flash_read_save))
        .route("/api/ports/{port_id}/flash/partitions", post(flash_partitions))
        .route("/api/ports/{port_id}/flash/coredump", post(flash_coredump))
        .route("/mcp", post(crate::mcp::endpoint))
        .route("/ws/state", get(ws_state))
        .route("/ws/{port_id}", get(ws_port));
    if app.demo.is_some() {
        r = r.route("/__demo/{action}", post(demo_action));
    }
    r.fallback(static_file)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(axum::middleware::from_fn_with_state(app.clone(), crate::access::guard))
        .layer(CorsLayer::very_permissive())
        .with_state(app)
}

// ── ports ──

async fn scan_ports(State(app): AppState) -> Json<Value> {
    blocking(move || {
        let ports = app.list_ports();
        let s = app.s.lock();
        json!(
            ports
                .iter()
                .map(|p| json!({
                    "device": p.device, "description": p.description, "hwid": p.hwid,
                    "connected": s.ports.get(&p.device).is_some_and(PortState::is_connected),
                }))
                .collect::<Vec<_>>()
        )
    })
    .await
}

/// Best-effort outbound LAN IP of this machine (no data is sent)
pub fn local_ip() -> Option<IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip())
}

/// Server identity (hostname + local IP) for the header, so you know which machine / Pi you are on
async fn host(State(app): AppState) -> Json<Value> {
    if app.demo.is_some() {
        return Json(
            json!({ "hostname": "jann-bench", "ip": "192.168.1.50", "mdns_host": "jann-bench.local", "mdns_port": crate::demo::DEMO_PORT }),
        );
    }
    let mdns = app.mdns.lock().clone();
    Json(json!({
        "hostname": gethostname::gethostname().to_string_lossy(),
        "ip": local_ip().map(|i| i.to_string()).unwrap_or_else(|| "127.0.0.1".into()),
        // by-name access (mDNS); null if it could not be advertised (e.g. local-only mode)
        "mdns_host": mdns.as_ref().map(|m| m.0.clone()),
        "mdns_port": mdns.as_ref().map(|m| m.1),
    }))
}

async fn get_state(State(app): AppState) -> Json<Value> {
    Json(app.s.lock().build_state())
}

async fn connect(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let cfg = SerialCfg::new(
            qi(&q, "bytesize").unwrap_or(8),
            qopt(&q, "parity").unwrap_or("N"),
            qf(&q, "stopbits").unwrap_or(1.0),
            qopt(&q, "flow").unwrap_or("none"),
        );
        connect_port(&app, &port_id, qi(&q, "baud").unwrap_or(115200), qi(&q, "slot"), cfg, qopt(&q, "link"))
    })
    .await
}

/// Drive the DTR / RTS output lines of an open port
async fn set_lines(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let key = port_path(&port_id);
        let Some(io) = app.s.lock().ports.get(&key).and_then(|st| st.conn.as_ref().map(|c| c.io.clone())) else {
            return fail("not connected");
        };
        let dtr = qb(&q, "dtr").unwrap_or(io.dtr());
        let rts = qb(&q, "rts").unwrap_or(io.rts());
        if let Err(e) = io.set_lines(dtr, rts) {
            return fail(e.to_string());
        }
        let mut s = app.s.lock();
        s.broadcast_state(None);
        json!({ "ok": true, "lines": { "dtr": io.dtr(), "rts": io.rts() } })
    })
    .await
}

/// Reset the board the way its connection profile does it. mode=run: normal reboot; mode=boot: into the
/// bootloader (download mode).
async fn reset_board(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let key = port_path(&port_id);
        let boot = qs(&q, "mode") == "boot";
        let (io, profile, slot, baud, conn_id) = {
            let s = app.s.lock();
            let Some(st) = s.ports.get(&key).filter(|st| st.is_connected()) else { return fail("not connected") };
            if st.flashing {
                return fail("flashing in progress");
            }
            let Some(profile) = st.link else { return fail("not connected") };
            let c = st.conn.as_ref().unwrap();
            (c.io.clone(), profile, st.slot, st.baud, c.id)
        };
        let Some(action) = (if boot { profile.boot() } else { profile.reset() }) else {
            let what = if boot { "BOOT" } else { "RESET" };
            return fail(format!("{}: {what} is not available on this port", profile.link.name()));
        };
        let idle = profile.link.idle();
        let res = match action {
            Action::Lines(steps) => match link::run_lines(&io, steps, idle) {
                // native USB may drop while the chip resets: expected
                Err(_) if profile.link == Link::UsbJtag => Ok(()),
                other => other.map_err(|e| e.to_string()),
            },
            Action::Touch1200 => touch_1200(&app, &key, &io, baud, conn_id, idle),
        };
        if let Err(e) = res {
            return fail(e);
        }
        let mut s = app.s.lock();
        app.rec_mark(&s, slot, if boot { "reset into bootloader (download mode)" } else { "reset" });
        s.broadcast_state(None);
        json!({ "ok": true })
    })
    .await
}

/// How long a 1200 baud touch waits for the port to go away
const TOUCH_WAIT: Duration = Duration::from_secs(3);

/// The 1200 baud touch: line coding at 1200 (Arduino on ESP32, pico-sdk), then the lines off (Arduino on SAMD
/// and 32U4 restart when DTR drops at that speed). The board restarts into its bootloader and the port goes
/// away; the watcher waits for it. If the port stays, the board refused: its speed and lines are put back.
fn touch_1200(app: &App, key: &str, io: &PortIo, baud: u32, conn_id: u64, idle: (bool, bool)) -> Result<(), String> {
    io.set_baud(1200).map_err(|e| e.to_string())?;
    let _ = io.set_lines(false, false);
    let t0 = std::time::Instant::now();
    while t0.elapsed() < TOUCH_WAIT {
        std::thread::sleep(Duration::from_millis(100));
        let s = app.s.lock();
        if s.ports.get(key).is_none_or(|st| st.conn.as_ref().map(|c| c.id) != Some(conn_id)) {
            return Ok(());
        }
    }
    let _ = io.set_baud(baud);
    let _ = io.set_lines(idle.0, idle.1);
    Err("the board did not restart into its bootloader: its firmware may not allow it on this port".into())
}

/// A console's connection profile (or its chip, which the detection uses) changed: if its board is connected,
/// the lines go to the new profile's levels at rest
fn relink(app: &Arc<App>, slot: Slot, chip_changed: bool) {
    let found = {
        let s = app.s.lock();
        let choice = s.link_choice(Some(slot));
        s.port_of_slot(slot).filter(|st| st.is_connected() && !st.flashing).and_then(|st| {
            let old = st.link?;
            let same = if old.auto { choice == link::AUTO } else { choice == old.link.id() };
            let io = st.conn.as_ref()?.io.clone();
            (!same || (chip_changed && old.auto)).then(|| (st.port_path.clone(), old, io))
        })
    };
    let Some((key, old, io)) = found else { return };
    let new = app.resolve_link(&app.list_ports(), &key, Some(slot), None);
    if new == old {
        return;
    }
    let (dtr, rts) = new.link.idle();
    let _ = io.set_lines(dtr, rts);
    let mut s = app.s.lock();
    if let Some(st) = s.ports.get_mut(&key).filter(|st| st.is_connected()) {
        st.link = Some(new);
    }
    app.rec_mark(&s, Some(slot), &format!("connection profile: {}", new.link.name()));
    s.broadcast_state(None);
}

fn line_ending(name: &str) -> Option<&'static str> {
    Some(match name.to_lowercase().as_str() {
        "crlf" => "\r\n",
        "lf" => "\n",
        "cr" => "\r",
        "none" => "",
        _ => return None,
    })
}

/// Write a command like the page does: with the console's line ending (or `line_ending` = crlf | lf | cr |
/// none) and an echo to every viewer
async fn send_command(State(app): AppState, Path(port_id): Path<String>, ConnectInfo(peer): Peer, q: Q) -> Json<Value> {
    blocking(move || {
        let key = port_path(&port_id);
        let (io, ending) = {
            let s = app.s.lock();
            let Some(st) = s.ports.get(&key).filter(|st| st.is_connected()) else { return fail("not connected") };
            if st.flashing {
                return fail("flashing in progress");
            }
            let ending = match qopt(&q, "line_ending") {
                Some(le) => match line_ending(le) {
                    Some(e) => e.to_string(),
                    None => return fail("line_ending must be crlf, lf, cr or none"),
                },
                None => st
                    .slot
                    .and_then(|sl| s.slot_setup.get(&sl))
                    .and_then(|v| v.get("serial"))
                    .and_then(|v| v.get("lineEnding"))
                    .and_then(Value::as_str)
                    .unwrap_or("\r\n")
                    .to_string(),
            };
            (st.conn.as_ref().unwrap().io.clone(), ending)
        };
        let cmd = qs(&q, "cmd");
        if let Err(e) = io.write(format!("{cmd}{ending}").as_bytes()) {
            return fail(e.to_string());
        }
        let mut s = app.s.lock();
        let Some(st) = s.ports.get_mut(&key) else { return fail("not connected") };
        let origin = qopt(&q, "origin").unwrap_or("api");
        st.broadcast(&json!({ "type": "echo", "cmd": cmd, "origin": origin, "from": peer.ip().to_string() }));
        json!({ "ok": true, "seq": st.seq })
    })
    .await
}

async fn get_buffer(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    let since = qi(&q, "since").unwrap_or(-1);
    let limit = qi(&q, "limit").unwrap_or(0);
    let s = app.s.lock();
    let Some(st) = s.ports.get(&port_path(&port_id)) else { return Json(json!([])) };
    let out: Vec<&crate::state::Entry> = st.buffer.iter().filter(|e| since < 0 || e.seq as i64 > since).collect();
    let start = if limit > 0 { out.len().saturating_sub(limit as usize) } else { 0 };
    Json(json!(out[start..]))
}

async fn get_crashes(State(app): AppState, Path(port_id): Path<String>) -> Json<Value> {
    let s = app.s.lock();
    Json(json!(
        s.ports.get(&port_path(&port_id)).map(|st| st.crashes.iter().cloned().collect::<Vec<_>>()).unwrap_or_default()
    ))
}

/// Forget the stored crash reports (so a reconnecting viewer doesn't get them replayed)
async fn clear_crashes(State(app): AppState, Path(port_id): Path<String>) -> Json<Value> {
    if let Some(st) = app.s.lock().ports.get_mut(&port_path(&port_id)) {
        st.crashes.clear();
    }
    Json(json!({ "ok": true }))
}

async fn clear_buffer(State(app): AppState, Path(port_id): Path<String>) -> Json<Value> {
    if let Some(st) = app.s.lock().ports.get_mut(&port_path(&port_id)) {
        st.buffer.clear();
        st.broadcast(&json!({ "type": "cleared" }));
    }
    Json(json!({ "ok": true }))
}

// ── consoles, setup ──

async fn add_console(State(app): AppState, q: Q) -> Json<Value> {
    blocking(move || library::add_console(&app, qs(&q, "preset"))).await
}

async fn close_console(State(app): AppState, Path(slot): Path<Slot>) -> Json<Value> {
    blocking(move || library::close_console(&app, slot)).await
}

/// The editable name of a console (shared between viewers)
async fn set_label(State(app): AppState, Path(slot): Path<Slot>, q: Q) -> Json<Value> {
    let mut s = app.s.lock();
    if s.valid_slot(slot) {
        s.slot_labels.insert(slot, qs(&q, "label").to_string());
        app.consoles_save(&s);
        s.broadcast_state(None);
    }
    Json(json!({ "ok": true }))
}

/// The server settings: `?buffer=N` lines kept per console (one of 1000, 2000, 5000, 10000, 20000)
async fn set_settings(State(app): AppState, q: Q) -> Json<Value> {
    let mut s = app.s.lock();
    if let Some(b) = qopt(&q, "buffer")
        && !b.parse().is_ok_and(|n| app.set_buffer(&mut s, n))
    {
        return Json(fail("invalid buffer size"));
    }
    Json(json!({ "ok": true, "buffer": s.settings.buffer }))
}

// ── command sequences ──

/// Run one of the console's sequences (`?name=`, from its shared setup)
async fn seq_run(State(app): AppState, Path(slot): Path<Slot>, q: Q) -> Json<Value> {
    let name = qs(&q, "name").to_string();
    blocking(move || crate::sequence::start(&app, slot, &name)).await
}

async fn seq_stop(State(app): AppState, Path(slot): Path<Slot>) -> Json<Value> {
    Json(crate::sequence::stop(&app, slot))
}

// ── bench summary ──

/// Every console and what happened to its board since it was connected: boots by reason, crashes, brownouts,
/// reconnects, lines and the last one. `now` is the server's clock (the times are epoch ms).
async fn bench(State(app): AppState) -> Json<Value> {
    let s = app.s.lock();
    let boards: Vec<Value> = s
        .consoles
        .iter()
        .map(|&slot| {
            let st = s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p)).filter(|st| st.log_file.is_none());
            json!({
                "slot": slot,
                "name": s.slot_labels.get(&slot).filter(|l| !l.is_empty()).cloned().unwrap_or(format!("B{}", slot + 1)),
                "port": st.map(|st| port_id_from_path(&st.port_path)),
                "chip": s.chip_id_of_slot(Some(slot)),
                "connected": st.is_some_and(|st| st.is_connected()),
                "reconnecting": st.is_some_and(|st| st.reconnecting),
                "stats": st.map(|st| st.stats.full()),
            })
        })
        .collect();
    Json(json!({ "now": util::epoch_ms(SystemTime::now()), "boards": boards }))
}

/// Start the counters again, of one console (`?slot=`) or of every one
async fn bench_reset(State(app): AppState, q: Q) -> Json<Value> {
    let only: Option<Slot> = qopt(&q, "slot").and_then(|v| v.parse().ok());
    let now = util::epoch_ms(SystemTime::now());
    let mut s = app.s.lock();
    let keys: Vec<String> =
        s.slot_to_port.iter().filter(|(sl, _)| only.is_none_or(|o| o == **sl)).map(|(_, p)| p.clone()).collect();
    for k in keys {
        if let Some(st) = s.ports.get_mut(&k) {
            st.stats = crate::state::BoardStats::new(now);
        }
    }
    s.broadcast_state(None);
    Json(json!({ "ok": true }))
}

/// The shared setup of every console (sections that were ever saved)
async fn get_setup(State(app): AppState) -> Json<Value> {
    let s = app.s.lock();
    Json(Value::Object(s.slot_setup.iter().map(|(k, v)| (k.to_string(), Value::Object(v.clone()))).collect()))
}

/// Replace some sections of a console's setup and tell every viewer.
/// Body: {"sections": {name: data, ...}, "origin": "<client id>"}
async fn put_setup(State(app): AppState, Path(slot): Path<Slot>, body: Option<Json<Value>>) -> Json<Value> {
    let Some(Json(body)) = body else { return Json(fail("invalid body")) };
    let mut s = app.s.lock();
    if !s.valid_slot(slot) {
        return Json(fail("invalid slot"));
    }
    let sections = crate::state::Shared::setup_sections(&body["sections"]);
    if sections.is_empty() {
        return Json(fail("nothing to save"));
    }
    s.slot_setup.entry(slot).or_default().extend(sections.clone());
    app.setup_save(&s);
    s.broadcast_json(&json!({ "type": "setup", "slot": slot, "sections": sections, "origin": body["origin"] }));
    drop(s);
    if sections.contains_key("serial") || sections.contains_key("chip") {
        let chip_changed = sections.contains_key("chip");
        tokio::task::spawn_blocking(move || relink(&app, slot, chip_changed));
    }
    Json(json!({ "ok": true }))
}

// ── session logs, CSV ──

/// Where a log / CSV goes: a custom path only from this same machine (the server listens on the LAN and must
/// not let other hosts write arbitrary files), else `<logs dir>/<name>.<ext>`
fn record_path(
    app: &App,
    peer: &SocketAddr,
    slot: Slot,
    path: &str,
    name: &str,
    exts: &[&str],
    ext: &str,
) -> Result<PathBuf, String> {
    if !path.is_empty() {
        if !is_local(peer) {
            return Err("custom path only allowed from the local app".into());
        }
        let p = PathBuf::from(path);
        let ok_ext = p.extension().is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !p.is_absolute() || !ok_ext {
            return Err(format!(
                "file must be an absolute {} path",
                exts.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join("/")
            ));
        }
        return Ok(p);
    }
    let base = safe_name(name, ".-").trim_matches(['.', '_']).to_string();
    let base = if base.is_empty() { format!("B{}_{}", slot + 1, now_fmt("%Y%m%d-%H%M%S")) } else { base };
    Ok(app.paths.logs.join(format!("{}.{ext}", take_chars(&base, 120))))
}

/// Start saving the whole session of a console to a file. It can start before any port is chosen; if a port is
/// already there, its buffered lines are written first, then every new line as it arrives.
async fn log_start(State(app): AppState, Path(slot): Path<Slot>, ConnectInfo(peer): Peer, q: Q) -> Json<Value> {
    blocking(move || {
        if !app.s.lock().valid_slot(slot) {
            return fail("invalid slot");
        }
        let p = match record_path(&app, &peer, slot, qs(&q, "path"), qs(&q, "name"), &["log", "txt"], "log") {
            Ok(p) => p,
            Err(e) => return fail(e.replace("custom path", "custom log path").replace("file must", "log file must")),
        };
        if p.exists() && !p.is_file() {
            return fail("not a regular file");
        }
        app.rec_stop(&mut app.s.lock(), slot);
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // append: never truncates an existing file
        let file = match OpenOptions::new().create(true).append(true).open(&p) {
            Ok(f) => f,
            Err(e) => return fail(e.to_string()),
        };
        let id = app.next_id();
        let mut s = app.s.lock();
        let label = s.slot_labels.get(&slot).cloned().unwrap_or_default();
        let mut lines = vec![format!("--- log started: B{} {label} ---", slot + 1).replace("  ", " ")];
        if let Some(st) = s.port_of_slot(slot) {
            lines.push(format!("--- port: {} @ {} ---", st.port_path, st.baud));
            lines.extend(st.buffer.iter().map(|e| e.raw.clone()));
        }
        app.log_op(RecOp::OpenLog { id, file, ansi: qs(&q, "ansi") == "1" });
        app.log_op(RecOp::Lines { id, lines, t: SystemTime::now() });
        let path = p.to_string_lossy().into_owned();
        s.slot_rec.insert(slot, RecInfo { id, path: path.clone() });
        util::log(format!("log started: {path}"));
        s.broadcast_state(None);
        json!({ "ok": true, "path": path })
    })
    .await
}

/// Show a saved log file (multipart `file`) in a console with no board: read-only, until it is closed (the
/// console's disconnect) or a board is connected there
async fn log_open(
    State(app): AppState,
    Path(slot): Path<Slot>,
    form: Result<Multipart, MultipartRejection>,
) -> Json<Value> {
    let Ok(mut form) = form else { return Json(fail("no file provided")) };
    let mut file = None;
    while let Ok(Some(field)) = form.next_field().await {
        if field.name() != Some("file") {
            continue;
        }
        let name = safe_name(field.file_name().unwrap_or("log.txt"), ".-");
        match field.bytes().await {
            Ok(b) => file = Some((name, b)),
            Err(e) => return Json(fail(e.to_string())),
        }
    }
    let Some((name, data)) = file else { return Json(fail("no file provided")) };
    blocking(move || logfile::open(&app, slot, &name, &data)).await
}

async fn log_stop(State(app): AppState, Path(slot): Path<Slot>) -> Json<Value> {
    let mut s = app.s.lock();
    let path = app.rec_stop(&mut s, slot);
    s.broadcast_state(None);
    Json(json!({ "ok": true, "path": path }))
}

/// Record a filter's chart values to a CSV as they arrive. Same path rules as the session log.
async fn csv_start(State(app): AppState, Path(slot): Path<Slot>, ConnectInfo(peer): Peer, q: Q) -> Json<Value> {
    blocking(move || {
        if !app.s.lock().valid_slot(slot) {
            return fail("invalid slot");
        }
        let custom = !qs(&q, "path").is_empty();
        let mut p = match record_path(&app, &peer, slot, qs(&q, "path"), qs(&q, "name"), &["csv", "txt"], "csv") {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        if custom && p.exists() {
            return fail("file already exists: choose a new name");
        }
        if !custom {
            let base = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut n = 2;
            while p.exists() {
                p = app.paths.logs.join(format!("{base}_{n}.csv"));
                n += 1;
            }
        }
        let rule = CsvRule {
            pattern: qs(&q, "pattern").to_string(),
            regex: qb(&q, "regex").unwrap_or(false),
            case: qb(&q, "case").unwrap_or(false),
            word: qb(&q, "word").unwrap_or(false),
        };
        // one recording per filter rule and console
        {
            let mut s = app.s.lock();
            let same: Vec<u64> =
                s.csv_recs.iter().filter(|(_, r)| r.slot == slot && r.rule == rule).map(|(id, _)| *id).collect();
            for id in same {
                app.csv_stop(&mut s, id);
            }
        }
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let file = match File::create_new(&p) {
            Ok(f) => f,
            Err(e) => return fail(e.to_string()),
        };
        let path = p.to_string_lossy().into_owned();
        let id = app.next_id();
        app.log_op(RecOp::OpenCsv { id, file, rec: Box::new(CsvRec::new(rule.clone(), &path)) });
        let mut s = app.s.lock();
        s.csv_recs.insert(id, CsvInfo { slot, rule, path: path.clone() });
        util::log(format!("csv started: {path}"));
        s.broadcast_state(None);
        json!({ "ok": true, "id": id, "path": path })
    })
    .await
}

async fn csv_stop(State(app): AppState, q: Q) -> Json<Value> {
    blocking(move || {
        let stopped = {
            let mut s = app.s.lock();
            let r = qi(&q, "id").and_then(|id| app.csv_stop(&mut s, id as u64));
            s.broadcast_state(None);
            r
        };
        let Some((info, done)) = stopped else { return fail("not recording") };
        let stats = done.recv_timeout(Duration::from_secs(3)).unwrap_or_default();
        json!({ "ok": true, "path": info.path, "rows": stats.rows, "extra": stats.extra })
    })
    .await
}

// ── .elf ──

/// Attach an .elf to a console and index it in the background
fn elf_attach(app: &Arc<App>, slot: Slot, path: &str) {
    let dec = ElfDecoder::new(path);
    {
        let mut s = app.s.lock();
        if let Some(old) = s.slot_elf.insert(slot, dec.clone()) {
            old.close();
        }
        app.elf_save_conf(&s);
        s.broadcast_state(None);
    }
    let app = app.clone();
    let path = path.to_string();
    std::thread::spawn(move || {
        dec.load();
        let m = dec.meta();
        util::log(format!("elf slot {slot}: {} {} {path}", m.status, m.error));
        app.s.lock().broadcast_state(None);
    });
}

/// Re-attach the .elf files each console had in the previous session
pub fn elf_restore(app: &Arc<App>) {
    let Ok(text) = std::fs::read_to_string(app.paths.elf_conf()) else { return };
    let Ok(Value::Object(conf)) = serde_json::from_str::<Value>(&text) else { return };
    for (k, path) in conf {
        let (Ok(slot), Some(path)) = (k.parse::<Slot>(), path.as_str()) else { continue };
        let attach = {
            let s = app.s.lock();
            s.valid_slot(slot) && !s.slot_elf.contains_key(&slot) && std::path::Path::new(path).is_file()
        };
        if attach {
            elf_attach(app, slot, path);
        }
    }
    app.elf_restored.store(true, std::sync::atomic::Ordering::SeqCst);
    app.elf_prune(&app.s.lock());
}

/// Attach a firmware .elf (uploaded copy) to a console for backtrace decoding
async fn elf_upload(
    State(app): AppState,
    Path(slot): Path<Slot>,
    form: Result<Multipart, MultipartRejection>,
) -> Json<Value> {
    let mut file: Option<(String, Vec<u8>)> = None;
    let mut form = form.ok();
    while let Some(Ok(Some(field))) = match form.as_mut() {
        Some(f) => Some(f.next_field().await),
        None => None,
    } {
        if field.name() == Some("file") {
            let name = field.file_name().unwrap_or("").to_string();
            match field.bytes().await {
                Ok(b) => file = Some((name, b.to_vec())),
                Err(e) => return Json(fail(e.to_string())),
            }
        }
    }
    blocking(move || {
        if !app.s.lock().valid_slot(slot) {
            return fail("invalid slot");
        }
        let Some((name, data)) = file.filter(|(n, _)| n.to_lowercase().ends_with(".elf")) else {
            return fail("expected an .elf file");
        };
        if util::writes_stopped() {
            return fail("the app is closing");
        }
        let dir = app.paths.elf_dir();
        let _ = std::fs::create_dir_all(&dir);
        let dest = dir.join(format!("slot{slot}-{}", safe_name(&name, ".-")));
        if let Err(e) = std::fs::write(&dest, data) {
            return fail(e.to_string());
        }
        elf_attach(&app, slot, &dest.to_string_lossy());
        json!({ "ok": true, "name": name })
    })
    .await
}

/// Attach an .elf by its path on this machine (desktop app). Kept as a live reference: after a rebuild the new
/// .elf is re-read automatically.
async fn elf_from_path(State(app): AppState, Path(slot): Path<Slot>, ConnectInfo(peer): Peer, q: Q) -> Json<Value> {
    blocking(move || {
        if !app.s.lock().valid_slot(slot) {
            return fail("invalid slot");
        }
        if !is_local(&peer) {
            return fail("only allowed from the local app");
        }
        let p = PathBuf::from(qs(&q, "path"));
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("elf")) || !p.is_file() {
            return fail("not an .elf file");
        }
        elf_attach(&app, slot, &p.to_string_lossy());
        json!({ "ok": true, "name": p.file_name().map(|n| n.to_string_lossy().into_owned()) })
    })
    .await
}

async fn elf_clear(State(app): AppState, Path(slot): Path<Slot>) -> Json<Value> {
    let mut s = app.s.lock();
    if let Some(dec) = s.slot_elf.remove(&slot) {
        dec.close();
    }
    app.elf_save_conf(&s);
    s.broadcast_state(None);
    Json(json!({ "ok": true }))
}

// ── workspaces, presets ──

async fn current_workspace(State(app): AppState, q: Q) -> Json<Value> {
    Json(library::workspace_doc(&app.s.lock(), qs(&q, "name")))
}

/// Load a workspace document sent by the page (imported file)
async fn apply_workspace(State(app): AppState, body: Option<Json<Value>>) -> Json<Value> {
    let Some(Json(doc)) = body else { return Json(fail("invalid file")) };
    if doc["type"] != "workspace" {
        return Json(fail("not a JANN Terminal workspace"));
    }
    blocking(move || library::apply_workspace(&app, &doc)).await
}

async fn get_preset(State(app): AppState, q: Q) -> Json<Value> {
    Json(library::preset_read(&app, qs(&q, "name")).unwrap_or_else(|| fail("preset not found")))
}

async fn save_preset(State(app): AppState, body: Option<Json<Value>>) -> Json<Value> {
    let Some(Json(body)) = body else { return Json(fail("invalid body")) };
    Json(library::save_preset(&app, &body))
}

async fn apply_preset(State(app): AppState, q: Q) -> Json<Value> {
    let Some(slot) = qi(&q, "slot") else { return Json(fail("unknown console")) };
    Json(library::apply_preset(&app, qs(&q, "name"), slot))
}

// ── flashing ──

async fn flash_firmware(
    State(app): AppState,
    Path(port_id): Path<String>,
    q: Q,
    form: Result<Multipart, MultipartRejection>,
) -> Json<Value> {
    let mut files: HashMap<String, (String, Vec<u8>)> = HashMap::new();
    // no form at all: the checks below answer "no file provided"
    let mut form = form.ok();
    while let Some(Ok(Some(field))) = match form.as_mut() {
        Some(f) => Some(f.next_field().await),
        None => None,
    } {
        let name = field.name().unwrap_or("").to_string();
        let fname = field.file_name().unwrap_or("").to_string();
        match field.bytes().await {
            Ok(b) if !b.is_empty() || !fname.is_empty() => {
                files.insert(name, (fname, b.to_vec()));
            }
            Ok(_) => {}
            Err(e) => return Json(fail(e.to_string())),
        }
    }
    blocking(move || {
        let (key, prof) = match flash_target(&app, &port_id, &q) {
            Ok(t) => t,
            Err(e) => return e,
        };
        // the files stay in memory: nothing is written to disk
        let mut files = files;
        let mut pairs = vec![];
        if qopt(&q, "mode").unwrap_or("single") == "single" {
            let Some((fname, data)) = files.remove("file") else { return fail("no file provided") };
            let raw = qopt(&q, "single_addr");
            let Some(addr) = norm_addr(raw, prof.default_addr("app")) else {
                return fail(format!("invalid address: {}", raw.unwrap_or("")));
            };
            let fname = if fname.is_empty() { "firmware.bin".to_string() } else { safe_name(&fname, ".-") };
            pairs.push((Some(addr), fname, data));
        } else {
            for name in ["bootloader", "partitions", "otadata", "app", "filesystem"] {
                let Some((_, data)) = files.remove(name) else { continue };
                let raw = qopt(&q, &format!("{name}_addr"));
                let default = prof.default_addr(name);
                // no address given and none in the profile (the bootloader): the detected chip's
                let auto = default.is_none() && raw.is_none_or(|r| r.trim().is_empty());
                let addr = if auto { None } else { norm_addr(raw, default) };
                if addr.is_none() && !auto {
                    return fail(format!("invalid {name} address: {}", raw.unwrap_or("")));
                }
                pairs.push((addr, format!("{name}.bin"), data));
            }
            if pairs.is_empty() {
                return fail("no files provided");
            }
        }
        let op = FlashOp::Write(pairs);
        flash::start(&app, FlashJob { port_id: port_id.clone(), port_path: key, chip: prof, baud: flash_baud(&q), op });
        json!({ "ok": true, "msg": "flash started" })
    })
    .await
}

/// What every job on a board's flash checks first: not busy already, a chip profile that can flash, a port the
/// system lists (the id comes from the URL). The port's path and the profile.
fn flash_target(
    app: &App,
    port_id: &str,
    q: &HashMap<String, String>,
) -> Result<(String, &'static chips::Chip), Value> {
    let key = port_path(port_id);
    let prof = {
        let s = app.s.lock();
        let st = s.ports.get(&key);
        if st.is_some_and(|st| st.flashing) {
            return Err(fail("already flashing"));
        }
        let chip = qs(q, "chip");
        if !chip.is_empty() { chips::get(Some(chip)) } else { s.chip_of_slot(st.and_then(|st| st.slot)) }
    };
    if !prof.caps.flash {
        return Err(fail(format!("{}: flashing not supported", prof.name)));
    }
    if !app.list_ports().iter().any(|p| p.device == key) {
        return Err(fail(format!("port not found: {port_id}")));
    }
    Ok((key, prof))
}

fn flash_baud(q: &HashMap<String, String>) -> u32 {
    qi(q, "baud").filter(|b| *b > 0).unwrap_or(460800) as u32
}

/// Start a flash tool job after the common checks
fn start_flash_op(app: &Arc<App>, port_id: &str, q: &HashMap<String, String>, op: FlashOp) -> Value {
    let (key, prof) = match flash_target(app, port_id, q) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let kind = op.kind();
    flash::start(app, FlashJob { port_id: port_id.to_string(), port_path: key, chip: prof, baud: flash_baud(q), op });
    json!({ "ok": true, "msg": format!("{kind} started") })
}

/// Erase the whole flash (`what=all`) or one region: `offset` and `size` in hex, multiples of a sector; `label`
/// names it in the output (the partition's name)
async fn flash_erase(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let op = if qs(&q, "what") == "all" {
            FlashOp::EraseAll
        } else {
            let (Some(offset), Some(size)) = (norm_addr(qopt(&q, "offset"), None), norm_addr(qopt(&q, "size"), None))
            else {
                return fail("an offset and a size (hex) are needed");
            };
            if !sector_aligned(offset, size) {
                return fail("the offset and the size must be multiples of 0x1000");
            }
            let label = safe_name(qs(&q, "label"), "._-");
            let what = if label.is_empty() { "region".to_string() } else { format!("partition {label}") };
            FlashOp::Erase { offset, size, what }
        };
        start_flash_op(&app, &port_id, &q, op)
    })
    .await
}

/// Read a region into the server's memory (`offset` in hex, default 0; no `size` = up to the end of the flash).
/// `name` is the file name offered to save it.
async fn flash_read(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let Some(offset) = norm_addr(qopt(&q, "offset"), Some("0")) else { return fail("invalid offset") };
        let size = match qopt(&q, "size").map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(raw) => match norm_addr(Some(raw), None) {
                Some(v) => Some(v),
                None => return fail(format!("invalid size: {raw}")),
            },
        };
        if !offset.is_multiple_of(SECTOR) || size.is_some_and(|s| !sector_aligned(offset, s)) {
            return fail("the offset and the size must be multiples of 0x1000");
        }
        let op = FlashOp::Read { offset, size, name: read_name(qs(&q, "name"), &port_id) };
        start_flash_op(&app, &port_id, &q, op)
    })
    .await
}

/// A safe `.bin` file name for a read: the one asked for, else `flash-<port>-<time>.bin`
fn read_name(asked: &str, port_id: &str) -> String {
    let asked = asked.trim();
    let asked = asked.strip_suffix(".bin").unwrap_or(asked);
    let base = safe_name(asked, ".-").trim_matches(['.', '_']).to_string();
    let base = if base.is_empty() {
        format!("flash-{}-{}", safe_name(port_id, "-"), now_fmt("%Y%m%d-%H%M%S"))
    } else {
        base
    };
    format!("{}.bin", take_chars(&base, 120))
}

/// Read the partition table (`offset` in hex, default 0x8000)
async fn flash_partitions(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let fallback = format!("{:x}", partitions::TABLE_OFFSET);
        let Some(offset) = norm_addr(qopt(&q, "offset"), Some(&fallback)) else { return fail("invalid offset") };
        if !offset.is_multiple_of(SECTOR) {
            return fail("the offset must be a multiple of 0x1000");
        }
        start_flash_op(&app, &port_id, &q, FlashOp::Partitions { offset })
    })
    .await
}

/// Read the core dump partition (found through the table at `table`, default 0x8000) and decode it: the report
/// goes to the console's crashes like a serial one, and the partition stays to save as a .bin (`name`)
async fn flash_coredump(State(app): AppState, Path(port_id): Path<String>, q: Q) -> Json<Value> {
    blocking(move || {
        let fallback = format!("{:x}", partitions::TABLE_OFFSET);
        let Some(table) = norm_addr(qopt(&q, "table"), Some(&fallback)) else { return fail("invalid table offset") };
        if !table.is_multiple_of(SECTOR) {
            return fail("the table offset must be a multiple of 0x1000");
        }
        let asked = qs(&q, "name");
        let name = read_name(if asked.is_empty() { "coredump" } else { asked }, &port_id);
        start_flash_op(&app, &port_id, &q, FlashOp::CoreDump { table, name })
    })
    .await
}

/// The last region read, as a download (browsers and phones)
async fn flash_read_data(State(app): AppState, Path(port_id): Path<String>) -> Response {
    let s = app.s.lock();
    match s.flash_reads.get(&port_id) {
        Some(r) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}\"", r.name)),
            ],
            r.data.clone(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "nothing read from this board").into_response(),
    }
}

/// Save the last region read to a path chosen in the desktop window's "Save as" (same machine only, `.bin`)
async fn flash_read_save(
    State(app): AppState,
    Path(port_id): Path<String>,
    ConnectInfo(peer): Peer,
    q: Q,
) -> Json<Value> {
    blocking(move || {
        if !is_local(&peer) {
            return fail("saving to a path is only allowed from the local app");
        }
        let path = PathBuf::from(qs(&q, "path"));
        if !path.is_absolute() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bin")) {
            return fail("the file must be an absolute .bin path");
        }
        let Some(data) = app.s.lock().flash_reads.get(&port_id).map(|r| r.data.clone()) else {
            return fail("nothing read from this board");
        };
        match util::write_atomic(&path, &data) {
            Ok(()) => {
                util::log(format!("flash backup saved: {}", path.display()));
                json!({ "ok": true, "path": path.to_string_lossy() })
            }
            Err(e) => fail(e.to_string()),
        }
    })
    .await
}

async fn flash_status(State(app): AppState, Path(port_id): Path<String>) -> Json<Value> {
    let s = app.s.lock();
    let mut v = match s.flash_status.get(&port_id) {
        Some(st) => json!(st),
        None => json!({ "running": false, "output": [], "success": null, "op": null }),
    };
    // what the tools brought back last, for a panel opened later or on another device
    v["partitions"] = json!(s.flash_parts.get(&port_id));
    v["read"] = match s.flash_reads.get(&port_id) {
        Some(r) => json!({ "name": r.name, "offset": r.offset, "size": r.data.len() }),
        None => Value::Null,
    };
    Json(v)
}

#[cfg(test)]
mod flash_tool_tests {
    use super::read_name;

    #[test]
    fn read_names_are_safe_bin_files() {
        assert_eq!(read_name("backup.bin", "COM5"), "backup.bin");
        assert_eq!(read_name("nvs", "COM5"), "nvs.bin");
        assert_eq!(read_name("../../evil name", "COM5"), "evil_name.bin");
        assert!(read_name("", "COM5").starts_with("flash-COM5-"));
        assert!(read_name("  ", "ttyUSB0").ends_with(".bin"));
    }
}


// ── WebSockets ──

/// Global state channel: the snapshot on connect, then every change (connect, disconnect, rename) live
/// Each page has one: it is also how the page shows in the device list (`welcome` tells it its id, and it sends
/// `{"type":"view","slot":n}` when it looks at another console).
async fn ws_state(
    State(app): AppState,
    axum::Extension(auth): axum::Extension<crate::access::Auth>,
    headers: axum::http::HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let ua = crate::access::user_agent(&headers);
    ws.on_upgrade(move |socket| async move {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = app.next_id();
        app.access.lock().add_page(id, auth, &ua);
        {
            let mut s = app.s.lock();
            let _ = tx.send(json!({ "type": "welcome", "id": id }).to_string());
            let mut snap = json!({ "type": "state" });
            if let (Value::Object(m), Value::Object(st)) = (&mut snap, s.build_state()) {
                m.extend(st);
            }
            let _ = tx.send(snap.to_string());
            s.state_clients.push(Client { id, tx, auth });
        }
        let a = app.clone();
        pump(socket, rx, move |text| {
            let Ok(msg) = serde_json::from_str::<Value>(&text) else { return };
            if msg["type"] == "view"
                && let Some(d) = a.access.lock().devices.get_mut(&id)
            {
                d.watching = msg["slot"].as_i64();
            }
        })
        .await;
        app.s.lock().state_clients.retain(|c| c.id != id);
        app.access.lock().devices.remove(&id);
    })
}

/// A port's channel: the buffer replay (only what the client has not painted yet: a viewer that reattaches
/// after a replug passes ?since=<last seq>), past crash reports, then live lines. Commands come back on it.
async fn ws_port(
    State(app): AppState,
    axum::Extension(auth): axum::Extension<crate::access::Auth>,
    Path(port_id): Path<String>,
    ConnectInfo(peer): Peer,
    q: Q,
    ws: WebSocketUpgrade,
) -> Response {
    let since = qi(&q, "since").unwrap_or(-1);
    ws.on_upgrade(move |socket| async move {
        let key = port_path(&port_id);
        let (tx, rx) = mpsc::unbounded_channel();
        let id = app.next_id();
        {
            let mut s = app.s.lock();
            let st = s.ports.entry(key.clone()).or_insert_with(|| PortState::new(&key));
            for e in st.buffer.iter().filter(|e| since < 0 || e.seq as i64 > since) {
                let msg =
                    json!({ "type": "history", "seq": e.seq, "ts": e.ts, "t": e.t, "line": e.line, "raw": e.raw });
                let _ = tx.send(msg.to_string());
            }
            for rep in &st.crashes {
                let _ = tx.send(json!({ "type": "crash", "replay": true, "report": rep }).to_string());
            }
            st.clients.push(Client { id, tx, auth });
        }
        let from = peer.ip().to_string();
        let a = app.clone();
        pump(socket, rx, move |text| {
            let Ok(msg) = serde_json::from_str::<Value>(&text) else { return };
            if msg["type"] != "cmd" {
                return;
            }
            let a = a.clone();
            let from = from.clone();
            // the port may have been renamed (replug under a new COM): find this client's port
            tokio::task::spawn_blocking(move || ws_command(&a, id, &msg, &from));
        })
        .await;
        let mut s = app.s.lock();
        for st in s.ports.values_mut() {
            st.clients.retain(|c| c.id != id);
        }
    })
}

/// Unescape `\r`, `\n`, `\t`, `\\` (line endings may come written as escapes)
pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn ws_command(app: &App, client: u64, msg: &Value, from: &str) {
    let cmd = msg["cmd"].as_str().unwrap_or("");
    let ending = unescape(msg["lineEnding"].as_str().unwrap_or("\r\n"));
    let io = {
        let s = app.s.lock();
        s.ports
            .values()
            .find(|st| st.clients.iter().any(|c| c.id == client))
            .and_then(|st| st.conn.as_ref().map(|c| c.io.clone()))
    };
    let Some(io) = io else { return };
    if io.write(format!("{cmd}{ending}").as_bytes()).is_err() {
        return;
    }
    let mut s = app.s.lock();
    if let Some(st) = s.ports.values_mut().find(|st| st.clients.iter().any(|c| c.id == client)) {
        st.broadcast(&json!({ "type": "echo", "cmd": cmd, "origin": msg["origin"], "from": from }));
    }
}

/// Forward the client's channel to the socket and hand incoming text to `on_text`, until either side closes
async fn pump(mut socket: WebSocket, mut rx: mpsc::UnboundedReceiver<String>, mut on_text: impl FnMut(String)) {
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(text) => if socket.send(Message::Text(text.into())).await.is_err() { break },
                None => break,
            },
            inc = socket.recv() => match inc {
                Some(Ok(Message::Text(t))) => on_text(t.to_string()),
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
}

// ── demo ──

async fn demo_action(State(app): AppState, Path(action): Path<String>, q: Q) -> Json<Value> {
    let Some(demo) = app.demo.clone() else { return Json(fail("not in demo mode")) };
    let port = qopt(&q, "port").map(str::to_string);
    let on = qopt(&q, "on").unwrap_or("1") == "1";
    blocking(move || {
        match action.as_str() {
            "crash" => demo.inject_crash(port.as_deref().unwrap_or("COM5")),
            "boot" => demo.inject_boot(port.as_deref().unwrap_or("COM5")),
            "pause" => demo.set_paused(port.as_deref().unwrap_or("COM7"), on),
            _ => return fail("unknown demo action"),
        }
        json!({ "ok": true })
    })
    .await
}

// ── web UI ──

async fn static_file(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match Ui::get(path) {
        Some(file) => {
            let mime = file.metadata.mimetype().to_string();
            // index.html must never be cached: it names the hashed bundles of the current build
            let cache = if path == "index.html" { "no-cache" } else { "public, max-age=3600" };
            ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache.to_string())], file.data.into_owned())
                .into_response()
        }
        None if path == "index.html" => {
            Html("<h1>UI not found — build it: npm run build</h1>").into_response()
        }
        None => (StatusCode::NOT_FOUND, Json(json!({ "detail": "Not Found" }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_line_endings() {
        assert_eq!(unescape("\\r\\n"), "\r\n");
        assert_eq!(unescape("\r\n"), "\r\n");
        assert_eq!(unescape("a\\qb\\"), "a\\qb\\");
    }

    #[test]
    fn named_line_endings() {
        assert_eq!(line_ending("CRLF"), Some("\r\n"));
        assert_eq!(line_ending("none"), Some(""));
        assert_eq!(line_ending("x"), None);
    }
}
