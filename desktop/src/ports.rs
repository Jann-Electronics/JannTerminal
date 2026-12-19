//! Life of a board connection: connect, the reader thread, unexpected drops, auto-reconnect after a replug
//! (even under a new COM name), crash capture and decoding.

use crate::chips::{Chip, Family};
use crate::crash::{self, ElfDecoder, short_path};
use crate::link::LinkState;
use crate::logs::RecOp;
use crate::serial::{
    Opened, PortEntry, SerialCfg, entry_of, find_by_usb_id, list_system_ports, open_serial, usb_id_in,
};
use crate::state::{App, CRASHES_KEPT, Conn, Entry, PortState, Shared, Slot, port_path};
use crate::util::{self, epoch_ms, now_fmt, stamp_s, strip_ansi, trim_eol};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// Safety cap for one crash block
const CRASH_MAX_LINES: usize = 120;
/// Close the block if "Rebooting..." never shows up
const CRASH_TIMEOUT: Duration = Duration::from_secs(3);

impl App {
    /// The ports the system lists (or the demo's simulated ones)
    pub fn list_ports(&self) -> Vec<PortEntry> {
        match &self.demo {
            Some(d) => d.ports(),
            None => list_system_ports(),
        }
    }

    /// The connection profile of a console's board on that port: `choice` (`auto` or a profile id), else the
    /// console's. Takes the state lock.
    pub fn resolve_link(
        &self,
        ports: &[PortEntry],
        device: &str,
        slot: Option<Slot>,
        choice: Option<&str>,
    ) -> LinkState {
        let (choice, esp) = {
            let s = self.s.lock();
            let choice = choice.map(str::to_string).unwrap_or_else(|| s.link_choice(slot));
            (choice, s.chip_of_slot(slot).family == Family::Esp32)
        };
        LinkState::resolve(&choice, entry_of(ports, device), esp)
    }

    /// Open a port with the lines at its connection profile's levels at rest (on connecting and on every
    /// reconnection). A USB CDC terminal never opens at 1200 baud: that restarts the board into its bootloader.
    /// Takes the state lock.
    pub fn open_link(
        &self,
        ports: &[PortEntry],
        device: &str,
        baud: u32,
        cfg: &SerialCfg,
        slot: Option<Slot>,
        choice: Option<&str>,
    ) -> Result<(Opened, LinkState), String> {
        let link = self.resolve_link(ports, device, slot, choice);
        if baud == 1200 && link.bars_1200() {
            return Err(format!(
                "{}: 1200 baud restarts the board into its bootloader (the speed does not matter on this port)",
                link.link.name()
            ));
        }
        let idle = link.link.idle();
        if let Some(opened) = self.demo.as_ref().and_then(|d| d.open(device, baud, idle)) {
            return Ok((opened, link));
        }
        open_serial(device, baud, cfg, idle).map(|o| (o, link))
    }
}

fn ok(msg: &str) -> Value {
    json!({ "ok": true, "msg": msg })
}

fn fail(msg: impl Into<String>) -> Value {
    json!({ "ok": false, "msg": msg.into() })
}

/// Install an opened port in its state and start its reader thread (state lock held)
pub fn start_conn(app: &Arc<App>, st: &mut PortState, (opened, link): (Opened, LinkState)) {
    st.link = Some(link);
    let id = app.next_id();
    let stop = Arc::new(AtomicBool::new(false));
    let key = st.port_path.clone();
    let (a, s2) = (app.clone(), stop.clone());
    let probe = Arc::new(crate::state::Probe::default());
    let p2 = probe.clone();
    let reader = opened.reader;
    let thread = thread::Builder::new()
        .name(format!("serial-{key}"))
        .spawn(move || reader_loop(a, key, id, reader, s2, p2))
        .expect("serial reader thread");
    st.conn = Some(Conn { id, io: Arc::new(opened.io), stop, thread: Some(thread), probe });
}

/// `link`: the connection profile for this opening (`auto` or an id), else the console's
pub fn connect_port(
    app: &Arc<App>,
    port_id: &str,
    baud: i64,
    slot: Option<Slot>,
    cfg: SerialCfg,
    link: Option<&str>,
) -> Value {
    let key = port_path(port_id);
    if crate::logfile::is_log(&key) {
        return fail("an opened log file can't be connected");
    }
    {
        let mut s = app.s.lock();
        let valid = slot.filter(|sl| s.valid_slot(*sl));
        if let Some(sl) = valid {
            // the console showed an opened log file: the board replaces it
            if let Some(old) = s.slot_to_port.get(&sl).filter(|p| crate::logfile::is_log(p)).cloned() {
                s.ports.remove(&old);
            }
            // free this port from any previous console and give it to the new one, so every viewer sees the
            // board in the same place
            s.slot_to_port.retain(|_, p| *p != key);
            s.slot_to_port.insert(sl, key.clone());
        }
        let st = s.ports.entry(key.clone()).or_insert_with(|| PortState::new(&key));
        if st.flashing {
            return fail("flashing in progress");
        }
        if valid.is_some() {
            st.slot = valid;
        }
        if st.is_connected() {
            return ok("already connected");
        }
        st.buffer.clear(); // start fresh on every new connection
        st.stats = crate::state::BoardStats::new(epoch_ms(SystemTime::now()));
        if !(50..=10_000_000).contains(&baud) {
            return fail(format!("invalid baud rate: {baud}"));
        }
    }
    let ports = app.list_ports();
    let slot = app.s.lock().ports.get(&key).and_then(|st| st.slot);
    let opened = match app.open_link(&ports, &key, baud as u32, &cfg, slot, link) {
        Ok(o) => o,
        Err(e) => return fail(e),
    };
    let mut s = app.s.lock();
    let Some(st) = s.ports.get_mut(&key) else { return fail("not found") };
    if st.is_connected() || st.flashing {
        return ok("already connected");
    }
    st.cfg = cfg;
    st.baud = baud as u32;
    st.want_connected = true;
    st.reconnecting = false;
    st.usb_id = usb_id_in(&ports, &key).or(st.usb_id.take());
    start_conn(app, st, opened);
    let slot = st.slot;
    let profile = st.link.map(|l| l.link.name()).unwrap_or_default();
    app.rec_mark(&s, slot, &format!("connected: {key} @ {baud} {} ({profile})", cfg.label()));
    s.broadcast_state(None);
    ok(&format!("connected @ {baud}"))
}

pub fn disconnect_port(app: &Arc<App>, port_id: &str) -> Value {
    let key = port_path(port_id);
    let conn = {
        let mut s = app.s.lock();
        let Some(st) = s.ports.get_mut(&key) else { return fail("not found") };
        if st.flashing {
            return fail("flashing in progress");
        }
        // explicit user disconnect: do NOT auto-reconnect this board
        st.want_connected = false;
        st.reconnecting = false;
        let conn = st.conn.take();
        st.buffer.clear(); // start fresh on the next connection
        let freed = st.slot.take();
        s.slot_to_port.retain(|_, p| *p != key);
        // an opened log file has nothing to reconnect: closing it drops it
        if crate::logfile::is_log(&key) {
            s.ports.remove(&key);
            s.broadcast_state(None);
            return json!({ "ok": true });
        }
        // the console's log keeps running (it belongs to the console): just mark the event
        app.rec_mark(&s, freed, &format!("disconnected: {key}"));
        s.broadcast_state(Some(json!({ "kind": "disconnected", "slot": freed, "reason": "disconnected by a user" })));
        conn
    };
    if let Some(c) = conn {
        c.shutdown();
    }
    json!({ "ok": true })
}

/// The board dropped (USB removed): mark it disconnected and tell the viewers (state lock held)
fn handle_disconnect(app: &App, s: &mut Shared, key: &str, reason: &str) {
    let Some(st) = s.ports.get_mut(key) else { return };
    st.conn = None;
    // if the user still wants this board the watcher retries: the UI shows "reconnecting"
    st.reconnecting = st.want_connected;
    // the buffer stays, so the last lines can be read after the unplug; the console keeps the board too
    st.broadcast(&json!({ "type": "disconnected", "reason": reason }));
    let (slot, reconnecting, path) = (st.slot, st.reconnecting, st.port_path.clone());
    app.rec_mark(s, slot, &format!("{path}: {reason}"));
    s.broadcast_state(Some(json!({
        "kind": if reconnecting { "reconnecting" } else { "disconnected" }, "slot": slot, "reason": reason,
    })));
}

fn reader_loop(
    app: Arc<App>,
    key: String,
    conn_id: u64,
    mut reader: Box<dyn crate::serial::LinkReader>,
    stop: Arc<AtomicBool>,
    probe: Arc<crate::state::Probe>,
) {
    let mut remainder: Vec<u8> = Vec::new();
    let mut last_tick = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let chunk = match reader.poll() {
            Ok(Some(c)) => c,
            Ok(None) => {
                if last_tick.elapsed() >= Duration::from_millis(100) {
                    last_tick = Instant::now();
                    crash_tick(&app, &key, conn_id);
                }
                continue;
            }
            Err(e) => {
                if !stop.load(Ordering::SeqCst) {
                    let mut s = app.s.lock();
                    let mine = s
                        .ports
                        .get(&key)
                        .is_some_and(|st| st.conn.as_ref().map(|c| c.id) == Some(conn_id) && !st.flashing);
                    if mine {
                        util::log(format!("{key}: read error: {e}"));
                        handle_disconnect(&app, &mut s, &key, "device unplugged");
                    }
                }
                break;
            }
        };
        let t_read = SystemTime::now(); // arrival time of this chunk
        if probe.on.load(Ordering::Relaxed) {
            probe.buf.lock().extend_from_slice(&chunk);
        }
        remainder.extend_from_slice(&chunk);
        let Some(last_nl) = remainder.iter().rposition(|b| *b == b'\n') else { continue };
        let tail = remainder.split_off(last_nl + 1);
        let complete = std::mem::replace(&mut remainder, tail);
        let raw_lines: Vec<&[u8]> = complete[..complete.len() - 1].split(|b| *b == b'\n').collect();
        if !process_lines(&app, &key, conn_id, &raw_lines, t_read) {
            break;
        }
    }
}

/// Buffer, broadcast and feed a chunk of complete lines. False if this connection is no longer the port's.
fn process_lines(app: &App, key: &str, conn_id: u64, raw_lines: &[&[u8]], t_read: SystemTime) -> bool {
    let ts = now_fmt("%H:%M:%S");
    let t = epoch_ms(t_read);
    let mut s = app.s.lock();
    let Some(st) = s.ports.get(key) else { return false };
    if st.conn.as_ref().map(|c| c.id) != Some(conn_id) {
        return false;
    }
    let slot = st.slot;
    let chip = s.chip_of_slot(slot);
    let csv_ids: Vec<u64> = s.csv_recs.iter().filter(|(_, r)| Some(r.slot) == slot).map(|(id, _)| *id).collect();
    let mut crash_jobs = Vec::new();
    let mut booted = false;
    let mut texts = Vec::with_capacity(raw_lines.len());
    let max = s.settings.buffer;
    let st = s.ports.get_mut(key).unwrap();
    for raw in raw_lines {
        let mut bytes = raw.to_vec();
        bytes.push(b'\n');
        let full = String::from_utf8_lossy(&bytes).into_owned();
        let entry =
            Entry { seq: st.next_seq(), ts: ts.clone(), t, line: trim_eol(&full).to_string(), raw: full.clone() };
        st.broadcast(&json!({
            "type": "line", "seq": entry.seq, "ts": entry.ts, "t": entry.t, "line": entry.line, "raw": entry.raw,
        }));
        st.push(entry, max);
        st.stats.lines += 1;
        if let Some(reason) = chip.boot_reason(&full) {
            st.stats.boot(t, reason);
            booted = true;
        } else if chip.brownout(&full) {
            st.stats.brownouts += 1;
        }
        if let Some(lines) = crash_feed(st, chip, &full) {
            st.stats.crashes += 1;
            crash_jobs.push(lines);
        }
        for id in &csv_ids {
            app.log_op(RecOp::Csv { id: *id, line: full.clone(), t: t_read });
        }
        texts.push(String::from_utf8_lossy(raw).into_owned());
    }
    if let Some(last) = texts.iter().rev().find(|l| !l.trim().is_empty()) {
        st.stats.last_line(t, &strip_ansi(last));
    }
    let port = st.port_path.clone();
    app.rec_write(&s, slot, texts);
    if booted {
        s.broadcast_state(None); // the boot count and uptime in every viewer's status bar
    }
    drop(s);
    for lines in crash_jobs {
        let _ = app.bt.send(CrashJob { port: port.clone(), slot, lines, t: SystemTime::now(), info: None, source: "serial" });
    }
    true
}

// ── autobaud ──

/// The speeds tried, after the current one: the usual ones first (74880: the ESP8266 / ESP32 ROM's)
pub const AUTOBAUD_RATES: [u32; 10] = [115200, 921600, 460800, 230400, 74880, 57600, 38400, 19200, 9600, 1500000];
/// How long each speed listens
const AUTOBAUD_LISTEN: Duration = Duration::from_millis(700);
/// Below this many bytes a speed tells nothing (the board is quiet)
const AUTOBAUD_MIN_BYTES: usize = 16;

/// How much of `data` reads as text (0..1): printable ASCII, line breaks, tabs and ANSI escapes. `None`: too
/// few bytes to tell.
pub fn text_score(data: &[u8]) -> Option<f64> {
    if data.len() < AUTOBAUD_MIN_BYTES {
        return None;
    }
    let good = data.iter().filter(|&&b| (0x20..0x7f).contains(&b) || matches!(b, b'\r' | b'\n' | b'\t' | 0x1b)).count();
    Some(good as f64 / data.len() as f64)
}

/// Find the speed the board talks at: the open port listens at each speed in turn (changed in place, so the
/// board is not reset) and keeps the one that reads as clean text with line breaks. The board must be printing
/// something meanwhile. Nothing clear: the speed it had is put back.
pub fn autobaud(app: &Arc<App>, port_id: &str) -> Value {
    let key = port_path(port_id);
    let (io, probe, current, slot) = {
        let s = app.s.lock();
        let Some(st) = s.ports.get(&key).filter(|st| st.is_connected()) else { return fail("not connected") };
        if st.flashing {
            return fail("flashing in progress");
        }
        if let Some(l) = st.link.filter(|l| !l.link.autobaud(l.secondary)) {
            return fail(format!("{}: the speed does not matter on this port", l.link.name()));
        }
        let c = st.conn.as_ref().unwrap();
        (c.io.clone(), c.probe.clone(), st.baud, st.slot)
    };
    let mut rates = vec![current];
    rates.extend(AUTOBAUD_RATES.iter().copied().filter(|r| *r != current));
    let mut tried = Vec::new();
    let mut best: Option<(u32, f64)> = None;
    for &rate in &rates {
        if app.shutting_down.load(Ordering::Relaxed) {
            break;
        }
        if io.set_baud(rate).is_err() {
            tried.push(json!({ "baud": rate, "score": null, "error": true }));
            continue;
        }
        probe.buf.lock().clear();
        probe.on.store(true, Ordering::Relaxed);
        thread::sleep(AUTOBAUD_LISTEN);
        probe.on.store(false, Ordering::Relaxed);
        let data = std::mem::take(&mut *probe.buf.lock());
        let score = text_score(&data);
        tried.push(json!({ "baud": rate, "bytes": data.len(), "score": score }));
        if let Some(sc) = score
            && data.contains(&b'\n')
            && best.is_none_or(|(_, b)| sc > b)
        {
            best = Some((rate, sc));
            if sc >= 0.98 {
                break; // clean text: no need to go on
            }
        }
    }
    let found = best.filter(|(_, sc)| *sc >= 0.9).map(|(r, _)| r);
    let rate = found.unwrap_or(current);
    let _ = io.set_baud(rate);
    let mut s = app.s.lock();
    if let Some(st) = s.ports.get_mut(&key) {
        st.baud = rate;
    }
    match found {
        Some(r) => app.rec_mark(&s, slot, &format!("speed found: {r} baud")),
        None => app.rec_mark(&s, slot, "speed not found"),
    }
    s.broadcast_state(None);
    drop(s);
    util::log(format!("{key}: autobaud {}", found.map_or("not found".to_string(), |r| r.to_string())));
    match found {
        Some(r) => json!({ "ok": true, "baud": r, "tried": tried }),
        None if tried.iter().all(|t| t["score"].is_null()) => json!({
            "ok": false, "baud": current, "tried": tried,
            "msg": "the board sent nothing: reset it or make it print, then try again",
        }),
        None => json!({ "ok": false, "baud": current, "tried": tried, "msg": "no speed gave clear text" }),
    }
}

// ── crash capture ──

pub struct CrashJob {
    pub port: String,
    pub slot: Option<Slot>,
    /// The crash block as printed (a serial panic), or the report's text (a core dump)
    pub lines: Vec<String>,
    pub t: SystemTime,
    /// Already parsed (a core dump read from the flash); none: parse `lines`
    pub info: Option<crash::CrashInfo>,
    /// "serial", "coredump", or "log" (in an opened log file)
    pub source: &'static str,
}

/// Collect the lines of a crash, as the chip profile defines it (ESP32: "Guru Meditation…" until
/// "Rebooting..."). Cheap when no crash is in progress: one regex search. Returns a finished block.
pub(crate) fn crash_feed(st: &mut PortState, chip: &Chip, line: &str) -> Option<Vec<String>> {
    if !chip.caps.crash {
        st.crash_lines = None;
        return None;
    }
    let text = trim_eol(line).to_string();
    match &mut st.crash_lines {
        None => {
            if chip.crash_start(&text) {
                st.crash_lines = Some(vec![text]);
                st.crash_t0 = Instant::now();
            }
            None
        }
        Some(lines) => {
            let end = chip.crash_end(&text);
            lines.push(text);
            if end || lines.len() >= CRASH_MAX_LINES { st.crash_lines.take() } else { None }
        }
    }
}

/// Reader idle tick: close a crash block whose end marker never came
fn crash_tick(app: &App, key: &str, conn_id: u64) {
    let mut s = app.s.lock();
    let Some(st) = s.ports.get_mut(key) else { return };
    if st.conn.as_ref().map(|c| c.id) != Some(conn_id)
        || st.crash_lines.is_none()
        || st.crash_t0.elapsed() <= CRASH_TIMEOUT
    {
        return;
    }
    let lines = st.crash_lines.take().unwrap_or_default();
    let job = CrashJob {
        port: st.port_path.clone(),
        slot: st.slot,
        lines,
        t: SystemTime::now(),
        info: None,
        source: "serial",
    };
    drop(s);
    let _ = app.bt.send(job);
}

fn frame(dec: Option<&ElfDecoder>, kind: &str, addr: u64) -> Value {
    let mut f = json!({ "kind": kind, "addr": format!("0x{addr:08x}"), "func": null, "file": null, "line": 0 });
    if let Some(r) = dec.and_then(|d| d.lookup(addr)) {
        f["func"] = json!(r.func.filter(|n| n != "??"));
        if let Some(file) = r.file.filter(|n| n != "??") {
            f["file"] = json!(short_path(&file));
            f["line"] = json!(r.line);
        }
    }
    f
}

/// Decodes finished crash blocks into a report (the first lookup in a compile unit can be slow, which must
/// never stall serial reading): sent to every viewer of the port (the UI shows it in a modal) and written to
/// the session log.
pub fn spawn_crash_worker(app: Arc<App>, rx: Receiver<CrashJob>) {
    thread::Builder::new()
        .name("bt-decoder".into())
        .spawn(move || {
            while let Ok(job) = rx.recv() {
                decode_crash(&app, job);
            }
        })
        .expect("crash decoder thread");
}

fn decode_crash(app: &App, mut job: CrashJob) {
    let (chip, elf) = {
        let s = app.s.lock();
        (s.chip_of_slot(job.slot), job.slot.and_then(|sl| s.slot_elf.get(&sl).cloned()))
    };
    let info = job.info.take().unwrap_or_else(|| crash::parse_crash(&job.lines));
    let mut dec = if chip.caps.elf { elf.clone() } else { None };
    if let Some(d) = &dec
        && d.stale()
    {
        d.load(); // firmware rebuilt: pick up the new .elf
        app.s.lock().broadcast_state(None);
    }
    if dec.as_ref().is_some_and(|d| d.meta().status != "ready") {
        dec = None;
    }
    let d = dec.as_deref();
    let mut frames: Vec<Value> = info.pc.iter().map(|(k, a)| frame(d, k, *a)).collect();
    frames.extend(info.backtrace.iter().enumerate().map(|(i, a)| frame(d, &format!("#{i}"), *a)));
    let elf_meta = elf.as_ref().map(|e| e.meta());
    let elf_match = match (&elf_meta, &info.elf_sha) {
        (Some(m), Some(sha)) if !m.sha256.is_empty() => json!(m.sha256.starts_with(sha.as_str())),
        _ => Value::Null,
    };
    let text = job.lines.iter().map(|l| strip_ansi(l).into_owned()).collect::<Vec<_>>().join("\n");

    let mut s = app.s.lock();
    s.crash_uid += 1;
    let report = json!({
        "id": s.crash_uid,
        "time": stamp_s(job.t),
        "port": job.port,
        "reason": info.reason,
        "fault_addr": info.fault_addr,
        "corrupted": info.corrupted,
        "frames": frames,
        "elf": elf.as_ref().map(|e| e.name.clone()),
        "elf_status": elf_meta.as_ref().map(|m| m.status),
        // true / false when the firmware printed its ELF hash; null otherwise
        "elf_match": elf_match,
        "text": text,
        "source": job.source,
    });
    if let Some(st) = s.ports.get_mut(&job.port) {
        if st.crashes.len() >= CRASHES_KEPT {
            st.crashes.pop_front();
        }
        st.crashes.push_back(report.clone());
        st.broadcast(&json!({ "type": "crash", "report": report }));
    }
    // session log: the decoded stack as one block after the crash (not for a crash read back from a log file)
    if dec.is_some() && job.source != "log" {
        let mut out = vec!["--- decoded backtrace ---".to_string()];
        for f in &frames {
            let file = f["file"].as_str().map(|file| format!(" at {file}:{}", f["line"])).unwrap_or_default();
            out.push(format!(
                "  {:>4} {}: {}{file}",
                f["kind"].as_str().unwrap_or(""),
                f["addr"].as_str().unwrap_or(""),
                f["func"].as_str().unwrap_or("??")
            ));
        }
        app.rec_write(&s, job.slot, out);
    }
}

// ── auto-reconnect ──

/// Background loop: reconnect boards that dropped (USB replug). A board qualifies when the user still wants
/// it connected, it is not open and not flashing. It is found by USB identity, so it works even if the system
/// gives it another COM name.
pub fn spawn_watcher(app: Arc<App>) {
    thread::Builder::new()
        .name("port-watcher".into())
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_secs(1));
                if app.shutting_down.load(Ordering::SeqCst) {
                    continue;
                }
                watch_once(&app);
            }
        })
        .expect("port watcher thread");
}

fn watch_once(app: &Arc<App>) {
    let wanted: Vec<(String, Option<String>, u32, SerialCfg)> = {
        let s = app.s.lock();
        s.ports
            .values()
            .filter(|st| st.want_connected && !st.is_connected() && !st.flashing)
            .map(|st| (st.port_path.clone(), st.usb_id.clone(), st.baud, st.cfg))
            .collect()
    };
    if wanted.is_empty() {
        return;
    }
    let ports = app.list_ports();
    for (key, usb_id, baud, cfg) in wanted {
        let mut device = usb_id.as_deref().and_then(|id| find_by_usb_id(&ports, id));
        // no usable USB identity (no USB info or no serial number): fall back to the original name
        if device.is_none()
            && usb_id.as_deref().is_none_or(|id| id.contains('?'))
            && ports.iter().any(|p| p.device == key)
        {
            device = Some(key.clone());
        }
        let Some(device) = device else { continue };
        let slot = app.s.lock().ports.get(&key).and_then(|st| st.slot);
        let Ok(opened) = app.open_link(&ports, &device, baud, &cfg, slot, None) else { continue };
        let mut s = app.s.lock();
        let still_wanted = s.ports.get(&key).is_some_and(|st| st.want_connected && !st.is_connected() && !st.flashing);
        if !still_wanted || app.shutting_down.load(Ordering::SeqCst) {
            continue; // `opened` is dropped (closed) here
        }
        let mut st = s.ports.remove(&key).unwrap();
        // the board may have come back under a new COM name: keep the state in sync
        if device != key {
            st.port_path = device.clone();
            for p in s.slot_to_port.values_mut() {
                if *p == key {
                    *p = device.clone();
                }
            }
        }
        st.reconnecting = false;
        st.stats.reconnects += 1;
        st.usb_id = usb_id_in(&ports, &device).or(st.usb_id.take());
        start_conn(app, &mut st, opened);
        st.broadcast(&json!({ "type": "reconnected" }));
        let slot = st.slot;
        s.ports.insert(device.clone(), st);
        s.broadcast_state(Some(json!({ "kind": "reconnected", "slot": slot })));
        util::log(format!("auto-reconnected {device} (slot {slot:?})"));
    }
}

/// App exit: release every serial port so the boards are free for other tools. want_connected goes off first
/// so the watcher does not reopen a port while it closes.
pub fn close_all_ports(app: &App) {
    if app.shutting_down.swap(true, Ordering::SeqCst) {
        return;
    }
    let conns: Vec<(String, Conn)> = {
        let mut s = app.s.lock();
        s.ports
            .values_mut()
            .filter_map(|st| {
                st.want_connected = false;
                st.reconnecting = false;
                st.conn.take().map(|c| (st.port_path.clone(), c))
            })
            .collect()
    };
    for (path, c) in conns {
        c.shutdown();
        util::log(format!("closed {path} on exit"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_scores() {
        assert_eq!(text_score(b"short"), None, "too few bytes to tell");
        let clean = b"I (1234) app: ready\r\n\x1b[0;32mI (1240) wifi: connected\x1b[0m\r\n";
        assert!(text_score(clean).unwrap() > 0.99);
        let garbage: Vec<u8> = clean.iter().map(|b| if *b == b'\n' { b'\n' } else { (b.wrapping_mul(37) ^ 0xc3) | 0x80 }).collect();
        assert!(text_score(&garbage).unwrap() < 0.2);
    }
}
