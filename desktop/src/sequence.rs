//! Command sequences: steps (send a command, wait, wait for a line) repeated N times or until stopped. The server
//! runs them, so they go on with every page closed, and every viewer sees the same progress.
//!
//! A console's sequences live in its shared setup (section `seq`: `{"list": [{name, repeat, stopOnFail, steps}]}`),
//! so they travel in presets and workspaces. A run is one thread per console. It never holds the lock while it
//! waits or writes to the port, and it reads the lines from the port's buffer (the reader thread is not touched).

use crate::state::{App, Shared, Slot};
use crate::util::{self, epoch_ms, strip_ansi};
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

/// How often a waiting step looks again (stop button, new lines)
const TICK: Duration = Duration::from_millis(50);
/// A send waits this long for the board to come back (a reboot through native USB drops the port for a moment)
const RECONNECT_WAIT: Duration = Duration::from_secs(10);
/// The progress goes to the viewers at most this often (and always when a run ends)
const STATE_EVERY: Duration = Duration::from_millis(250);
pub const MAX_STEPS: usize = 50;
const MAX_WAIT_MS: u64 = 3_600_000;

pub enum Step {
    Send(String),
    Wait(u64),
    /// A line matching `re` within `timeout` ms (counted from the last command sent)
    Until { re: Regex, text: String, timeout: u64 },
}

impl Step {
    fn label(&self) -> String {
        match self {
            Step::Send(c) => format!("send {c}"),
            Step::Wait(ms) => format!("wait {}", ms_label(*ms)),
            Step::Until { text, timeout, .. } => format!("wait for \"{text}\" ({})", ms_label(*timeout)),
        }
    }
}

fn ms_label(ms: u64) -> String {
    if ms.is_multiple_of(1000) { format!("{} s", ms / 1000) } else { format!("{ms} ms") }
}

pub struct Sequence {
    pub name: String,
    pub steps: Vec<Step>,
    /// Passes to run; 0 = until stopped
    pub repeat: u32,
    /// A pattern not seen ends the run; otherwise the pass counts as failed and the next one starts
    pub stop_on_fail: bool,
}

/// A sequence from the shared setup (the UI's shape)
pub fn parse(v: &Value) -> Result<Sequence, String> {
    let name = v["name"].as_str().unwrap_or("").trim().to_string();
    let raw = v["steps"].as_array().filter(|s| !s.is_empty()).ok_or("the sequence has no steps")?;
    if raw.len() > MAX_STEPS {
        return Err(format!("at most {MAX_STEPS} steps"));
    }
    let mut steps = Vec::new();
    for (i, s) in raw.iter().enumerate() {
        let n = i + 1;
        let ms = |k: &str| s[k].as_u64().filter(|ms| (1..=MAX_WAIT_MS).contains(ms));
        steps.push(match s["kind"].as_str().unwrap_or("") {
            "send" => Step::Send(s["cmd"].as_str().unwrap_or("").to_string()),
            "wait" => Step::Wait(ms("ms").ok_or(format!("step {n}: a wait of 1 ms to 1 h"))?),
            "until" => {
                let text = s["pattern"].as_str().unwrap_or("").to_string();
                if text.is_empty() {
                    return Err(format!("step {n}: the text to wait for is empty"));
                }
                let src = if s["regex"].as_bool().unwrap_or(false) { text.clone() } else { regex::escape(&text) };
                let re = RegexBuilder::new(&src)
                    .case_insensitive(!s["case"].as_bool().unwrap_or(false))
                    .build()
                    .map_err(|e| format!("step {n}: {e}"))?;
                Step::Until { re, text, timeout: ms("timeout").ok_or(format!("step {n}: a timeout of 1 ms to 1 h"))? }
            }
            k => return Err(format!("step {n}: unknown kind \"{k}\"")),
        });
    }
    Ok(Sequence {
        name,
        steps,
        repeat: v["repeat"].as_u64().unwrap_or(1).min(u32::MAX as u64) as u32,
        stop_on_fail: v["stopOnFail"].as_bool().unwrap_or(true),
    })
}

/// A console's run, running or ended (the last one stays until the next starts)
pub struct Run {
    pub name: String,
    pub running: bool,
    pub pass: u32,
    pub repeat: u32,
    pub fails: u32,
    /// 1-based step of the pass, and what it does
    pub step: usize,
    pub steps: usize,
    pub label: String,
    pub started: u64,
    pub ended: u64,
    /// How it ended: "done", "stopped" or the failure
    pub result: String,
    pub stop: Arc<AtomicBool>,
}

impl Run {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name, "running": self.running, "pass": self.pass, "repeat": self.repeat,
            "fails": self.fails, "step": self.step, "steps": self.steps, "label": self.label,
            "started": self.started, "ended": self.ended, "result": self.result,
        })
    }
}

/// Start a console's sequence (by name, from its shared setup)
pub fn start(app: &Arc<App>, slot: Slot, name: &str) -> Value {
    let mut s = app.s.lock();
    if !s.valid_slot(slot) {
        return json!({ "ok": false, "msg": "unknown console" });
    }
    if s.seq_runs.get(&slot).is_some_and(|r| r.running) {
        return json!({ "ok": false, "msg": "a sequence is already running in this console" });
    }
    if !connected(&s, slot) {
        return json!({ "ok": false, "msg": "connect the board first" });
    }
    let found = s
        .slot_setup
        .get(&slot)
        .and_then(|v| v.get("seq"))
        .and_then(|v| v["list"].as_array())
        .and_then(|l| l.iter().find(|q| q["name"].as_str().map(str::trim) == Some(name.trim())))
        .cloned();
    let Some(def) = found else { return json!({ "ok": false, "msg": format!("no sequence named \"{name}\"") }) };
    let seq = match parse(&def) {
        Ok(q) => q,
        Err(e) => return json!({ "ok": false, "msg": e }),
    };
    let stop = Arc::new(AtomicBool::new(false));
    s.seq_runs.insert(
        slot,
        Run {
            name: seq.name.clone(),
            running: true,
            pass: 1,
            repeat: seq.repeat,
            fails: 0,
            step: 1,
            steps: seq.steps.len(),
            label: seq.steps[0].label(),
            started: epoch_ms(SystemTime::now()),
            ended: 0,
            result: String::new(),
            stop: stop.clone(),
        },
    );
    app.rec_mark(&s, Some(slot), &format!("sequence \"{}\" started", seq.name));
    s.broadcast_state(None);
    drop(s);
    let a = app.clone();
    std::thread::Builder::new()
        .name(format!("seq-{slot}"))
        .spawn(move || run(&a, slot, seq, &stop))
        .map(|_| json!({ "ok": true }))
        .unwrap_or_else(|e| json!({ "ok": false, "msg": e.to_string() }))
}

/// Ask a console's run to stop (it ends at its next check, within a few ms)
pub fn stop(app: &App, slot: Slot) -> Value {
    let s = app.s.lock();
    match s.seq_runs.get(&slot).filter(|r| r.running) {
        Some(r) => {
            r.stop.store(true, Ordering::Relaxed);
            json!({ "ok": true })
        }
        None => json!({ "ok": false, "msg": "no sequence running" }),
    }
}

/// Every run stops (app exit)
pub fn stop_all(s: &Shared) {
    for r in s.seq_runs.values() {
        r.stop.store(true, Ordering::Relaxed);
    }
}

fn connected(s: &Shared, slot: Slot) -> bool {
    s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p)).is_some_and(|st| st.is_connected() && !st.flashing)
}

/// Why a step could not go on
enum Halt {
    Stopped,
    /// The pass failed (a pattern not seen): the run goes on unless it stops on a failure
    Failed(String),
    /// The run can't go on (the console closed, the board was disconnected)
    Fatal(String),
}

fn run(app: &Arc<App>, slot: Slot, seq: Sequence, stop: &AtomicBool) {
    let mut last_state = Instant::now();
    // lines after this seq are the board's answer: set when a command is sent, and after a match
    let mut mark = port_seq(app, slot).unwrap_or(0);
    let mut pass: u32 = 1;
    let mut fails: u32 = 0;
    let result = 'outer: loop {
        for (i, step) in seq.steps.iter().enumerate() {
            progress(app, slot, pass, fails, i + 1, &step.label(), &mut last_state);
            let r = match step {
                Step::Send(cmd) => send(app, slot, cmd, stop).map(|seq_no| mark = seq_no),
                Step::Wait(ms) => pause(app, Duration::from_millis(*ms), stop),
                Step::Until { re, text, timeout } => until(app, slot, re, text, *timeout, &mut mark, stop),
            };
            match r {
                Ok(()) => {}
                Err(Halt::Stopped) => break 'outer "stopped".to_string(),
                Err(Halt::Fatal(e)) => break 'outer e,
                Err(Halt::Failed(e)) => {
                    fails += 1;
                    let e = format!("pass {pass}, step {}: {e}", i + 1);
                    if seq.stop_on_fail {
                        break 'outer e;
                    }
                    rec_mark(app, slot, &format!("sequence \"{}\": {e}", seq.name));
                    break; // the next pass
                }
            }
        }
        if seq.repeat != 0 && pass >= seq.repeat {
            break if fails == 0 { "done".to_string() } else { format!("done, {fails} of {pass} passes failed") };
        }
        pass += 1;
    };
    let mut s = app.s.lock();
    if let Some(r) = s.seq_runs.get_mut(&slot) {
        r.running = false;
        r.fails = fails;
        r.ended = epoch_ms(SystemTime::now());
        r.result = result.clone();
    }
    app.rec_mark(&s, Some(slot), &format!("sequence \"{}\": {result}", seq.name));
    util::log(format!("B{} sequence \"{}\": {result}", slot + 1, seq.name));
    s.broadcast_state(None);
}

fn progress(app: &App, slot: Slot, pass: u32, fails: u32, step: usize, label: &str, last: &mut Instant) {
    let mut s = app.s.lock();
    let Some(r) = s.seq_runs.get_mut(&slot) else { return };
    r.pass = pass;
    r.fails = fails;
    r.step = step;
    r.label = label.to_string();
    if last.elapsed() >= STATE_EVERY {
        *last = Instant::now();
        s.broadcast_state(None);
    }
}

fn rec_mark(app: &App, slot: Slot, text: &str) {
    let s = app.s.lock();
    app.rec_mark(&s, Some(slot), text);
}

/// The port's last line number, if the console still has its board
fn port_seq(app: &App, slot: Slot) -> Option<u64> {
    let s = app.s.lock();
    s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p)).map(|st| st.seq)
}

/// Stop asked, the app closing, or the console gone
fn check(app: &App, slot: Slot, stop: &AtomicBool) -> Result<(), Halt> {
    if stop.load(Ordering::Relaxed) || app.shutting_down.load(Ordering::Relaxed) {
        return Err(Halt::Stopped);
    }
    let s = app.s.lock();
    if !s.valid_slot(slot) {
        return Err(Halt::Fatal("the console was closed".into()));
    }
    let st = s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p));
    // a board disconnected by the user (not one coming back by itself) ends the run
    if !st.is_some_and(|st| st.is_connected() || st.reconnecting || st.flashing) {
        return Err(Halt::Fatal("the board was disconnected".into()));
    }
    Ok(())
}

fn pause(app: &App, d: Duration, stop: &AtomicBool) -> Result<(), Halt> {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) || app.shutting_down.load(Ordering::Relaxed) {
            return Err(Halt::Stopped);
        }
        sleep(TICK.min(end.saturating_duration_since(Instant::now())));
    }
    Ok(())
}

/// Write the command with the console's line ending (waiting for the board if it is coming back). Returns the
/// port's line number just before it, so a following wait looks only at the answer.
fn send(app: &App, slot: Slot, cmd: &str, stop: &AtomicBool) -> Result<u64, Halt> {
    let t0 = Instant::now();
    let (io, ending, seq_no) = loop {
        check(app, slot, stop)?;
        {
            let s = app.s.lock();
            let st = s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p));
            if let Some((st, c)) = st.filter(|st| !st.flashing).and_then(|st| Some((st, st.conn.as_ref()?))) {
                let ending = s
                    .slot_setup
                    .get(&slot)
                    .and_then(|v| v.get("serial"))
                    .and_then(|v| v.get("lineEnding"))
                    .and_then(Value::as_str)
                    .map(crate::server::unescape)
                    .unwrap_or_else(|| "\r\n".into());
                break (c.io.clone(), ending, st.seq);
            }
        }
        if t0.elapsed() > RECONNECT_WAIT {
            return Err(Halt::Fatal("the board did not come back".into()));
        }
        sleep(TICK);
    };
    io.write(format!("{cmd}{ending}").as_bytes()).map_err(|e| Halt::Fatal(format!("send failed: {e}")))?;
    let mut s = app.s.lock();
    if let Some(st) = s.slot_to_port.get(&slot).cloned().and_then(|p| s.ports.get_mut(&p)) {
        st.broadcast(&json!({ "type": "echo", "cmd": cmd, "origin": "seq", "from": "sequence" }));
    }
    Ok(seq_no)
}

/// Wait for a line matching `re` after `mark` (moved past the match)
fn until(
    app: &App,
    slot: Slot,
    re: &Regex,
    text: &str,
    timeout: u64,
    mark: &mut u64,
    stop: &AtomicBool,
) -> Result<(), Halt> {
    let end = Instant::now() + Duration::from_millis(timeout);
    loop {
        check(app, slot, stop)?;
        {
            let s = app.s.lock();
            if let Some(st) = s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p)) {
                // a fresh connection starts its numbers again: look at everything it has
                if st.seq < *mark {
                    *mark = 0;
                }
                let hit = st.buffer.iter().find(|e| e.seq > *mark && re.is_match(&strip_ansi(&e.line)));
                if let Some(e) = hit {
                    *mark = e.seq;
                    return Ok(());
                }
                *mark = st.seq; // every line up to here was looked at
            }
        }
        if Instant::now() >= end {
            return Err(Halt::Failed(format!("\"{text}\" not seen in {}", ms_label(timeout))));
        }
        sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_ui_shape() {
        let q = parse(&json!({
            "name": " reboot loop ", "repeat": 3, "stopOnFail": false,
            "steps": [
                { "kind": "send", "cmd": "sys -reboot" },
                { "kind": "until", "pattern": "READY", "timeout": 10000 },
                { "kind": "wait", "ms": 500 },
                { "kind": "until", "pattern": "rpm=\\d+", "regex": true, "case": true, "timeout": 2000 },
            ]
        }))
        .unwrap();
        assert_eq!(q.name, "reboot loop");
        assert_eq!((q.repeat, q.stop_on_fail, q.steps.len()), (3, false, 4));
        let Step::Until { re, .. } = &q.steps[1] else { panic!() };
        assert!(re.is_match("I (12) app: ready"), "plain text, any case");
        let Step::Until { re, .. } = &q.steps[3] else { panic!() };
        assert!(re.is_match("rpm=1500") && !re.is_match("RPM=1500"), "regex, case-sensitive");
        assert_eq!(q.steps[1].label(), "wait for \"READY\" (10 s)");
        assert_eq!(q.steps[2].label(), "wait 500 ms");
    }

    #[test]
    fn rejects_bad_steps() {
        let bad = |steps: Value| parse(&json!({ "name": "x", "steps": steps })).err().unwrap();
        assert!(bad(json!([])).contains("no steps"));
        assert!(bad(json!([{ "kind": "wait", "ms": 0 }])).contains("step 1"));
        assert!(bad(json!([{ "kind": "send", "cmd": "a" }, { "kind": "until", "pattern": "", "timeout": 5 }])).contains("step 2"));
        assert!(bad(json!([{ "kind": "until", "pattern": "(", "regex": true, "timeout": 5 }])).contains("step 1"));
        assert!(bad(json!([{ "kind": "jump" }])).contains("unknown"));
    }
}
