//! The shared state: consoles, ports, setups, recordings. The server owns it, so every viewer (this PC, other
//! windows, phones on the LAN) sees the same thing.
//!
//! Everything lives in one `Mutex<Shared>`. Rule: never do blocking I/O (opening or closing a port, waiting for
//! a thread, sleeping) while holding it; take what is needed out of the lock and do it after.

use crate::crash::ElfDecoder;
use crate::demo::Demo;
use crate::logs::{CsvRule, RecOp};
use crate::partitions::Partition;
use crate::serial::{PortIo, SerialCfg};
use crate::util::{self, Paths, write_atomic};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime};
use tokio::sync::mpsc::UnboundedSender;

pub type Slot = i64;

pub const MAX_CONSOLES: usize = 8;
/// Lines kept per console (a server setting): the choices and the default
pub const BUFFER_CHOICES: [usize; 5] = [1000, 2000, 5000, 10000, 20000];
pub const BUFFER_DEFAULT: usize = 5000;
/// Crash reports kept per port
pub const CRASHES_KEPT: usize = 10;
/// Sections of a console's shared setup
pub const SETUP_SECTIONS: [&str; 8] = ["filters", "highlights", "quick", "seq", "alerts", "serial", "view", "chip"];

/// A WebSocket viewer: messages go through its channel to the socket task
#[derive(Clone)]
pub struct Client {
    pub id: u64,
    pub tx: UnboundedSender<String>,
    /// Who opened it (a new PIN or a signed-out session closes it)
    pub auth: crate::access::Auth,
}

/// Send to every client; the ones whose socket is gone are dropped
pub fn send_all(clients: &mut Vec<Client>, msg: &str) {
    clients.retain(|c| c.tx.send(msg.to_string()).is_ok());
}

/// What happened to a board since it was connected (or the counters were reset): the bench summary
#[derive(Default)]
pub struct BoardStats {
    /// Epoch ms: connected by the user, or the counters reset
    pub since: u64,
    pub boots: u32,
    /// Boots by reset reason ("POWERON", "SW_CPU_RESET"…)
    pub reasons: BTreeMap<String, u32>,
    /// Epoch ms of the last boot line (0: none seen)
    pub last_boot: u64,
    /// The last resets, newest first: (epoch ms, reason)
    pub recent: VecDeque<(u64, String)>,
    pub crashes: u32,
    pub brownouts: u32,
    pub reconnects: u32,
    pub lines: u64,
    /// The last non-empty line (no ANSI codes) and when it came
    pub last_line: Option<(u64, String)>,
}

/// Resets listed in the status bar tooltip
const RECENT_BOOTS: usize = 5;
/// Characters kept of the last line
const LAST_LINE_MAX: usize = 200;

impl BoardStats {
    pub fn new(since: u64) -> Self {
        Self { since, ..Default::default() }
    }

    pub fn boot(&mut self, t: u64, reason: String) {
        self.boots += 1;
        self.last_boot = t;
        *self.reasons.entry(reason.clone()).or_default() += 1;
        self.recent.push_front((t, reason));
        self.recent.truncate(RECENT_BOOTS);
    }

    pub fn last_line(&mut self, t: u64, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.last_line = Some((t, text.chars().take(LAST_LINE_MAX).collect()));
        }
    }

    /// For the state of every viewer (status bar): changes only on a boot
    pub fn brief(&self) -> Value {
        json!({
            "since": self.since, "boots": self.boots, "last_boot": self.last_boot,
            "recent": self.recent.iter().map(|(t, r)| json!({ "t": t, "reason": r })).collect::<Vec<_>>(),
        })
    }

    /// Everything, for the bench summary
    pub fn full(&self) -> Value {
        let mut v = self.brief();
        if let Value::Object(m) = &mut v {
            m.insert("reasons".into(), json!(self.reasons));
            m.insert("crashes".into(), json!(self.crashes));
            m.insert("brownouts".into(), json!(self.brownouts));
            m.insert("reconnects".into(), json!(self.reconnects));
            m.insert("lines".into(), json!(self.lines));
            m.insert("last_line".into(), self.last_line.as_ref().map(|(t, l)| json!({ "t": t, "text": l })).into());
        }
        v
    }
}

/// A buffered serial line
#[derive(Clone, Serialize)]
pub struct Entry {
    /// Monotonic id per port: a viewer that reattaches sends the last one it painted
    pub seq: u64,
    pub ts: String,
    /// Arrival on the host (epoch ms), so a client that gets the line later keeps its real timing
    pub t: u64,
    pub line: String,
    pub raw: String,
}

/// An open serial connection and its reader thread
pub struct Conn {
    pub id: u64,
    pub io: Arc<PortIo>,
    pub stop: Arc<AtomicBool>,
    pub thread: Option<JoinHandle<()>>,
    /// The raw bytes the reader hands over while the speed is being found (autobaud)
    pub probe: Arc<Probe>,
}

/// Raw bytes for autobaud: the reader copies each chunk here only while `on` (no lock otherwise)
#[derive(Default)]
pub struct Probe {
    pub on: AtomicBool,
    pub buf: Mutex<Vec<u8>>,
}

impl Conn {
    /// Stop the reader and wait until it released the port (so it can be opened again right away). The lines
    /// go off first, RTS before DTR: on a USB CDC in the firmware the other order is a step of its restart into
    /// the bootloader. Never call it holding the state lock: the reader takes it.
    pub fn shutdown(mut self) {
        let _ = self.io.set_lines(false, false);
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take()
            && t.thread().id() != std::thread::current().id()
        {
            let _ = t.join();
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub struct PortState {
    pub port_path: String,
    pub baud: u32,
    /// Frame / flow settings (applied on connect and on every auto-reopen)
    pub cfg: SerialCfg,
    pub buffer: VecDeque<Entry>,
    pub clients: Vec<Client>,
    pub flashing: bool,
    /// Console where this board lives
    pub slot: Option<Slot>,
    /// USB identity (vid:pid:serial), captured on connect. Survives a replug even if Windows reassigns the COM
    /// name, so the watcher can reconnect the same physical board.
    pub usb_id: Option<String>,
    /// The user wants this board connected: true on connect, false on an explicit disconnect. The watcher only
    /// auto-reconnects when it is true.
    pub want_connected: bool,
    /// The board dropped unexpectedly and the watcher is retrying ("reconnecting" indicator)
    pub reconnecting: bool,
    /// The connection profile the port opened with (set again on every opening)
    pub link: Option<crate::link::LinkState>,
    pub seq: u64,
    /// Lines of the crash being collected (None = no crash in progress)
    pub crash_lines: Option<Vec<String>>,
    pub crash_t0: Instant,
    pub crashes: VecDeque<Value>,
    pub conn: Option<Conn>,
    /// An opened log file instead of a board (`logfile`): never connected
    pub log_file: Option<crate::logfile::LogInfo>,
    pub stats: BoardStats,
}

impl PortState {
    pub fn new(port_path: &str) -> Self {
        Self {
            port_path: port_path.to_string(),
            baud: 115200,
            cfg: SerialCfg::default(),
            buffer: VecDeque::new(),
            clients: vec![],
            flashing: false,
            slot: None,
            usb_id: None,
            want_connected: false,
            reconnecting: false,
            link: None,
            seq: 0,
            crash_lines: None,
            crash_t0: Instant::now(),
            crashes: VecDeque::new(),
            conn: None,
            log_file: None,
            stats: BoardStats::new(util::epoch_ms(SystemTime::now())),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.conn.is_some()
    }

    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Buffer a line, keeping at most `max` (the oldest go first)
    pub fn push(&mut self, entry: Entry, max: usize) {
        self.buffer.push_back(entry);
        self.trim(max);
    }

    pub fn trim(&mut self, max: usize) {
        while self.buffer.len() > max {
            self.buffer.pop_front();
        }
    }

    /// A JSON message to every viewer of this port
    pub fn broadcast(&mut self, msg: &Value) {
        if !self.clients.is_empty() {
            send_all(&mut self.clients, &msg.to_string());
        }
    }

    /// Current DTR / RTS output state of an open port
    pub fn lines(&self) -> Value {
        match &self.conn {
            Some(c) => json!({ "dtr": c.io.dtr(), "rts": c.io.rts() }),
            None => Value::Null,
        }
    }
}

pub struct RecInfo {
    pub id: u64,
    pub path: String,
}

pub struct CsvInfo {
    pub slot: Slot,
    pub rule: CsvRule,
    pub path: String,
}

#[derive(Clone, Serialize)]
pub struct FlashStatus {
    pub running: bool,
    pub output: Vec<String>,
    pub success: Option<bool>,
    /// The job's kind: "write", "erase", "read" or "partitions"
    pub op: &'static str,
}

/// The last region read from a board's flash, kept in memory until a viewer saves it (or the next read, or the
/// console closes)
pub struct FlashRead {
    pub name: String,
    pub offset: u32,
    /// shared, so a download does not copy it under the lock
    pub data: axum::body::Bytes,
}

/// The server settings (`settings.json`), the same for every viewer
#[derive(Clone, Copy)]
pub struct Settings {
    /// Lines kept per console, one of `BUFFER_CHOICES`
    pub buffer: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { buffer: BUFFER_DEFAULT }
    }
}

#[derive(Default)]
pub struct Shared {
    /// Console ids, in display order. Consoles are dynamic: the app starts with one and the user adds or closes
    /// them; ids are reused only after a console is closed.
    pub consoles: Vec<Slot>,
    pub slot_to_port: HashMap<Slot, String>,
    /// Editable board names
    pub slot_labels: HashMap<Slot, String>,
    /// Session logs belong to the console, not to the port: they can start before choosing a port and survive
    /// connect / disconnect / COM changes.
    pub slot_rec: HashMap<Slot, RecInfo>,
    /// Viewers of the global state channel
    pub state_clients: Vec<Client>,
    pub slot_setup: BTreeMap<Slot, Map<String, Value>>,
    pub ports: HashMap<String, PortState>,
    pub csv_recs: BTreeMap<u64, CsvInfo>,
    pub slot_elf: HashMap<Slot, Arc<ElfDecoder>>,
    pub flash_status: HashMap<String, FlashStatus>,
    /// By port id: the last flash read, and the last partition table read
    pub flash_reads: HashMap<String, FlashRead>,
    pub flash_parts: HashMap<String, Vec<Partition>>,
    pub crash_uid: u64,
    pub settings: Settings,
    /// Each console's command sequence: running, or the last one that ended
    pub seq_runs: HashMap<Slot, crate::sequence::Run>,
}

impl Shared {
    pub fn valid_slot(&self, slot: Slot) -> bool {
        self.consoles.contains(&slot)
    }

    pub fn elf_info(&self, slot: Slot) -> Value {
        match self.slot_elf.get(&slot) {
            Some(dec) => {
                let m = dec.meta();
                json!({ "name": dec.name, "status": m.status, "error": m.error })
            }
            None => Value::Null,
        }
    }

    pub fn csv_of(&self, slot: Slot) -> Vec<Value> {
        self.csv_recs
            .iter()
            .filter(|(_, r)| r.slot == slot)
            .map(|(id, r)| {
                json!({
                    "id": id, "pattern": r.rule.pattern, "regex": r.rule.regex,
                    "case": r.rule.case, "word": r.rule.word, "path": r.path,
                })
            })
            .collect()
    }

    /// Snapshot of every console (same shape for REST and WS)
    pub fn build_state(&self) -> Value {
        let slots: Vec<Value> = self
            .consoles
            .iter()
            .map(|&slot| {
                let port_path = self.slot_to_port.get(&slot);
                let st = port_path.and_then(|p| self.ports.get(p));
                json!({
                    "slot": slot,
                    "port": port_path.map(|p| port_id_from_path(p)),
                    "connected": st.is_some_and(|s| s.is_connected()),
                    "baud": st.map(|s| s.baud),
                    "cfg": st.map(|s| s.cfg.to_json()),
                    "lines": st.map(|s| s.lines()).unwrap_or(Value::Null),
                    "link": st.filter(|s| s.is_connected()).and_then(|s| s.link).map(|l| l.to_json()),
                    "flashing": st.is_some_and(|s| s.flashing),
                    "reconnecting": st.is_some_and(|s| s.reconnecting),
                    "log": st.and_then(|s| s.log_file.as_ref().map(|l| json!({
                        "name": l.name, "total": l.total, "shown": s.buffer.len(),
                    }))),
                    "label": self.slot_labels.get(&slot).cloned().unwrap_or_default(),
                    "recording": self.slot_rec.get(&slot).map(|r| r.path.clone()),
                    "elf": self.elf_info(slot),
                    "csv": self.csv_of(slot),
                    "stats": st.filter(|s| s.log_file.is_none()).map(|s| s.stats.brief()),
                    "seq": self.seq_runs.get(&slot).map(|r| r.to_json()),
                })
            })
            .collect();
        // `now`: the server's clock, so a viewer whose clock differs still shows the right uptimes
        json!({ "slots": slots, "buffer": self.settings.buffer, "now": util::epoch_ms(SystemTime::now()) })
    }

    /// The current state to every viewer. `event` (optional) says what changed, e.g.
    /// {"kind":"disconnected","slot":0,"reason":"..."}, so viewers can show a console notice.
    pub fn broadcast_state(&mut self, event: Option<Value>) {
        if self.state_clients.is_empty() {
            return;
        }
        let mut payload = json!({ "type": "state" });
        if let (Value::Object(p), Value::Object(s)) = (&mut payload, self.build_state()) {
            p.extend(s);
            if let Some(ev) = event {
                p.insert("event".into(), ev);
            }
        }
        send_all(&mut self.state_clients, &payload.to_string());
    }

    /// A message to every viewer of the state channel
    pub fn broadcast_json(&mut self, payload: &Value) {
        send_all(&mut self.state_clients, &payload.to_string());
    }

    /// The setup sections of a slot that the server keeps (unknown keys dropped)
    pub fn setup_sections(v: &Value) -> Map<String, Value> {
        v.as_object()
            .map(|o| {
                o.iter()
                    .filter(|(k, _)| SETUP_SECTIONS.contains(&k.as_str()))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Port where a console's board is, by console
    pub fn port_of_slot(&self, slot: Slot) -> Option<&PortState> {
        self.slot_to_port.get(&slot).and_then(|p| self.ports.get(p))
    }

    /// A value of a console's serial settings (its shared setup)
    pub fn serial_opt(&self, slot: Option<Slot>, key: &str) -> Option<&str> {
        self.slot_setup.get(&slot?)?.get("serial")?.get(key)?.as_str()
    }

    /// The connection profile a console asks for: `auto` or a profile id
    pub fn link_choice(&self, slot: Option<Slot>) -> String {
        self.serial_opt(slot, "link").unwrap_or(crate::link::AUTO).to_string()
    }

    /// The chip id a console works with (its shared setup)
    pub fn chip_id_of_slot(&self, slot: Option<Slot>) -> Option<String> {
        let slot = slot?;
        self.slot_setup.get(&slot)?.get("chip")?.get("id")?.as_str().map(str::to_string)
    }

    pub fn chip_of_slot(&self, slot: Option<Slot>) -> &'static crate::chips::Chip {
        crate::chips::get(self.chip_id_of_slot(slot).as_deref())
    }
}

/// The full port path for the current OS
pub fn port_path(port_id: &str) -> String {
    if crate::logfile::is_log(port_id) {
        port_id.to_string()
    } else if cfg!(windows) {
        port_id.to_uppercase()
    } else {
        format!("/dev/{port_id}")
    }
}

/// What the frontend uses as port id (inverse of `port_path`)
pub fn port_id_from_path(port_path: &str) -> String {
    if cfg!(windows) { port_path.to_string() } else { port_path.replacen("/dev/", "", 1) }
}

/// Process-wide services around the shared state
pub struct App {
    pub s: Mutex<Shared>,
    pub paths: Paths,
    pub rec: Sender<RecOp>,
    pub bt: Sender<crate::ports::CrashJob>,
    pub shutting_down: AtomicBool,
    /// mDNS name this instance answers to (e.g. "jann-tower.local") and its port
    pub mdns: Mutex<Option<(String, u16)>>,
    pub demo: Option<Arc<Demo>>,
    /// The previous session's .elf files are re-attached: from now on unreferenced copies can be deleted
    pub elf_restored: AtomicBool,
    /// The PIN, the sessions and the devices connected (its own lock: every request reads it). Never lock it
    /// while holding `s`.
    pub access: Mutex<crate::access::Access>,
    ids: AtomicU64,
}

impl App {
    pub fn new(paths: Paths, demo: Option<Arc<Demo>>) -> Arc<Self> {
        let rec = crate::logs::spawn_writer();
        let (bt, bt_rx) = std::sync::mpsc::channel();
        let app = Arc::new(Self {
            s: Mutex::new(Shared::default()),
            paths,
            rec,
            bt,
            shutting_down: AtomicBool::new(false),
            mdns: Mutex::new(None),
            demo,
            elf_restored: AtomicBool::new(false),
            access: Mutex::new(Default::default()),
            ids: AtomicU64::new(1),
        });
        app.access_load();
        crate::ports::spawn_crash_worker(app.clone(), bt_rx);
        {
            let mut s = app.s.lock();
            app.setup_load(&mut s);
            app.consoles_load(&mut s);
            app.settings_load(&mut s);
        }
        app
    }

    /// A process-wide unique id (connections, clients, recordings)
    pub fn next_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }

    pub fn log_op(&self, op: RecOp) {
        let _ = self.rec.send(op);
    }

    /// Freshly read serial lines for the log of the port's console (cheap: never touches the disk)
    pub fn rec_write(&self, s: &Shared, slot: Option<Slot>, lines: Vec<String>) {
        if let Some(rec) = slot.and_then(|sl| s.slot_rec.get(&sl)) {
            self.log_op(RecOp::Lines { id: rec.id, lines, t: SystemTime::now() });
        }
    }

    /// An event marker (connect, disconnect…) in the console's log
    pub fn rec_mark(&self, s: &Shared, slot: Option<Slot>, text: &str) {
        self.rec_write(s, slot, vec![format!("--- {text} ---")]);
    }

    /// Stop the console's session log (closed in order, after any line already queued). Returns its path.
    pub fn rec_stop(&self, s: &mut Shared, slot: Slot) -> Option<String> {
        let rec = s.slot_rec.remove(&slot)?;
        self.log_op(RecOp::Close { id: rec.id, footer: Some("--- log stopped ---".into()), done: None });
        Some(rec.path)
    }

    /// Stop a CSV recording; the receiver gets what it wrote once it is closed
    pub fn csv_stop(
        &self,
        s: &mut Shared,
        id: u64,
    ) -> Option<(CsvInfo, std::sync::mpsc::Receiver<crate::logs::CsvStats>)> {
        let info = s.csv_recs.remove(&id)?;
        let (tx, rx) = std::sync::mpsc::channel();
        self.log_op(RecOp::Close { id, footer: None, done: Some(tx) });
        Some((info, rx))
    }

    // ── persistence ──

    fn setup_load(&self, s: &mut Shared) {
        let Ok(text) = std::fs::read_to_string(self.paths.setup_file()) else { return };
        let Ok(Value::Object(data)) = serde_json::from_str::<Value>(&text) else { return };
        for (k, v) in data {
            if let (Ok(slot), true) = (k.parse::<Slot>(), v.is_object()) {
                s.slot_setup.insert(slot, Shared::setup_sections(&v));
            }
        }
    }

    pub fn setup_save(&self, s: &Shared) {
        let data: Map<String, Value> =
            s.slot_setup.iter().map(|(k, v)| (k.to_string(), Value::Object(v.clone()))).collect();
        if let Err(e) = write_atomic(&self.paths.setup_file(), Value::Object(data).to_string()) {
            util::log(format!("setup save error: {e}"));
        }
    }

    /// Restore the console list + names. First run: one console, plus any former fixed slot (B2..B4) that had
    /// a setup saved.
    fn consoles_load(&self, s: &mut Shared) {
        if let Ok(text) = std::fs::read_to_string(self.paths.consoles_file())
            && let Ok(data) = serde_json::from_str::<Value>(&text)
        {
            let ids: Vec<Slot> = data["consoles"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok())).collect())
                .unwrap_or_default();
            if !ids.is_empty() {
                s.consoles = ids.into_iter().take(MAX_CONSOLES).collect();
            } else {
                s.consoles = vec![0];
            }
            if let Some(labels) = data["labels"].as_object() {
                for (k, v) in labels {
                    if let Ok(slot) = k.parse::<Slot>()
                        && s.consoles.contains(&slot)
                    {
                        s.slot_labels.insert(slot, v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()));
                    }
                }
            }
            return;
        }
        let has_setup = |v: &Map<String, Value>| {
            let nonempty = |k: &str| {
                v.get(k).is_some_and(|x| !x.is_null() && x != &json!([]) && x != &json!({}) && x != &json!(""))
            };
            nonempty("filters")
                || nonempty("highlights")
                || v.get("quick")
                    .and_then(|q| q.get("cmds"))
                    .is_some_and(|c| c.as_array().is_some_and(|a| !a.is_empty()))
        };
        let mut ids: Vec<Slot> = vec![0];
        ids.extend(s.slot_setup.iter().filter(|(_, v)| has_setup(v)).map(|(k, _)| *k));
        ids.sort();
        ids.dedup();
        s.consoles = ids.into_iter().take(MAX_CONSOLES).collect();
    }

    fn settings_load(&self, s: &mut Shared) {
        let Ok(text) = std::fs::read_to_string(self.paths.settings_file()) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
        if let Some(n) = v["buffer"].as_u64().map(|n| n as usize).filter(|n| BUFFER_CHOICES.contains(n)) {
            s.settings.buffer = n;
        }
    }

    /// Lines kept per console: every buffer is trimmed now (the oldest lines go), viewers follow the state
    pub fn set_buffer(&self, s: &mut Shared, n: usize) -> bool {
        if !BUFFER_CHOICES.contains(&n) {
            return false;
        }
        s.settings.buffer = n;
        for st in s.ports.values_mut() {
            st.trim(n);
        }
        let doc = json!({ "buffer": n });
        if let Err(e) = write_atomic(&self.paths.settings_file(), doc.to_string()) {
            util::log(format!("settings save error: {e}"));
        }
        s.broadcast_state(None);
        true
    }

    pub fn consoles_save(&self, s: &Shared) {
        let labels: Map<String, Value> = s
            .slot_labels
            .iter()
            .filter(|(k, _)| s.consoles.contains(k))
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect();
        let doc = json!({ "consoles": s.consoles, "labels": labels });
        if let Err(e) = write_atomic(&self.paths.consoles_file(), doc.to_string()) {
            util::log(format!("consoles save error: {e}"));
        }
    }

    pub fn elf_save_conf(&self, s: &Shared) {
        let conf: Map<String, Value> = s.slot_elf.iter().map(|(k, v)| (k.to_string(), json!(v.path))).collect();
        if let Err(e) = write_atomic(&self.paths.elf_conf(), Value::Object(conf).to_string()) {
            util::log(format!("elf conf save error: {e}"));
        }
        self.elf_prune(s);
    }

    /// Delete the uploaded .elf copies no console uses anymore. Only files inside `elf_dir()`: an .elf attached
    /// by path is the user's own file and never a candidate. Waits for `elf_restore` so a copy is not removed
    /// before it is re-attached.
    pub fn elf_prune(&self, s: &Shared) {
        if !self.elf_restored.load(Ordering::SeqCst) {
            return;
        }
        let keep: Vec<&str> = s.slot_elf.values().map(|d| d.path.as_str()).collect();
        // a minute of grace: an upload writes its copy before attaching it
        util::prune_dir(&self.paths.elf_dir(), &keep, std::time::Duration::from_secs(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(seq: u64) -> Entry {
        Entry { seq, ts: String::new(), t: 0, line: format!("line {seq}"), raw: format!("line {seq}\n") }
    }

    #[test]
    fn board_stats_count_boots_by_reason() {
        let mut st = BoardStats::new(1000);
        for (t, r) in [(2000, "POWERON"), (3000, "SW_CPU_RESET"), (4000, "SW_CPU_RESET")] {
            st.boot(t, r.into());
        }
        for t in 5..12 {
            st.boot(t * 1000, "TG1WDT_SYS_RESET".into());
        }
        st.last_line(13000, "  I (5) app: ready \r");
        st.last_line(14000, "   ");
        let v = st.full();
        assert_eq!(v["boots"], 10);
        assert_eq!(v["last_boot"], 11000);
        assert_eq!(v["reasons"]["SW_CPU_RESET"], 2);
        assert_eq!(v["reasons"]["TG1WDT_SYS_RESET"], 7);
        assert_eq!(v["recent"].as_array().unwrap().len(), RECENT_BOOTS, "only the last resets");
        assert_eq!(v["recent"][0]["t"], 11000, "newest first");
        assert_eq!(v["last_line"]["text"], "I (5) app: ready", "an empty line does not replace it");
        assert_eq!(v["since"], 1000);
    }

    #[test]
    fn the_buffer_size_is_kept_and_trims() {
        let dir = std::env::temp_dir().join(format!("jann-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = App::new(Paths::at(dir.clone(), dir.clone()), None);
        {
            let mut s = app.s.lock();
            assert_eq!(s.settings.buffer, BUFFER_DEFAULT);
            let mut st = PortState::new("COM9");
            for i in 1..=3000 {
                st.push(entry(i), s.settings.buffer);
            }
            s.ports.insert("COM9".into(), st);
            assert!(!app.set_buffer(&mut s, 1234), "not one of the choices");
            assert!(app.set_buffer(&mut s, 1000));
            let buf = &s.ports["COM9"].buffer;
            assert_eq!(buf.len(), 1000);
            assert_eq!(buf.front().unwrap().seq, 2001, "the oldest lines go");
            assert_eq!(s.build_state()["buffer"], 1000);
        }
        // a new start reads it back
        let again = App::new(Paths::at(dir.clone(), dir.clone()), None);
        assert_eq!(again.s.lock().settings.buffer, 1000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
