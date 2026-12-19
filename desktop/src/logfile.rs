//! Opening a saved session log: the file becomes a read-only console. It is a port of its own (`log-<n>`) that
//! is never opened: its buffer is the file's lines, with the times they were read, so every viewer gets it
//! through the same stream as a board (search, filters, charts, crashes) and it goes away when it is closed.
//!
//! A line of a session log is `2026-10-31 14:05:09.123 | text` (`logs::rec_line`). A log saved with its colors
//! keeps the board's ANSI codes; one saved without them gets the ESP-IDF log level colors back.

use crate::ports::{CrashJob, crash_feed};
use crate::state::{App, Entry, PortState, Slot};
use crate::util::{self, ANSI_RE, epoch_ms};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The port ids (and paths) of opened logs
pub const PREFIX: &str = "log-";

pub fn is_log(key: &str) -> bool {
    key.starts_with(PREFIX)
}

/// What a console shows of an opened file
#[derive(Clone)]
pub struct LogInfo {
    pub name: String,
    /// Lines in the file
    pub total: usize,
}

/// A line of the file: when it was read (epoch ms) and the text as it came
pub struct Line {
    pub t: u64,
    pub text: String,
}

static STAMP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}) \| ").unwrap());
/// An ESP-IDF log line: level, then the time since boot in parentheses
static IDF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([EWI]) \(\d+\)").unwrap());

/// The lines of a log file. Lines without a timestamp (another tool's log, a plain text file) take the one
/// before them, or `fallback`. Plain ESP-IDF lines get the colors the board prints them with, unless the file
/// already has colors.
pub fn parse(text: &str, fallback: u64) -> Vec<Line> {
    let colored = ANSI_RE.is_match(text);
    let mut t = fallback;
    let mut lines = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        let body = match STAMP_RE.captures(raw) {
            Some(c) => {
                if let Some(ms) = epoch_of(&c[1]) {
                    t = ms;
                }
                &raw[c[0].len()..]
            }
            None => raw,
        };
        let text = if colored { body.to_string() } else { idf_color(body) };
        lines.push(Line { t, text });
    }
    // a trailing empty line is the file's last line break, not a line
    if lines.last().is_some_and(|l| l.text.is_empty()) {
        lines.pop();
    }
    lines
}

/// Show a log file in a console that has no board: its last lines (as many as a console keeps) become the
/// console's buffer, and the crashes in them are decoded with the console's .elf. Returns the new port id.
pub fn open(app: &App, slot: Slot, name: &str, data: &[u8]) -> Value {
    let text = String::from_utf8_lossy(data);
    let mut lines = parse(&text, epoch_ms(SystemTime::now()));
    let total = lines.len();
    if total == 0 {
        return json!({ "ok": false, "msg": "the file is empty" });
    }
    let key = format!("{PREFIX}{}", app.next_id());
    let mut s = app.s.lock();
    if !s.valid_slot(slot) {
        return json!({ "ok": false, "msg": "unknown console" });
    }
    if s.slot_to_port.get(&slot).and_then(|p| s.ports.get(p)).is_some_and(|st| st.is_connected() || st.flashing) {
        return json!({ "ok": false, "msg": "disconnect the board first" });
    }
    // another log open in this console: the new one replaces it
    if let Some(old) = s.slot_to_port.remove(&slot).filter(|p| is_log(p)) {
        s.ports.remove(&old);
    }
    let chip = s.chip_of_slot(Some(slot));
    let mut st = PortState::new(&key);
    st.slot = Some(slot);
    st.log_file = Some(LogInfo { name: name.to_string(), total });
    let mut jobs = Vec::new();
    let max = s.settings.buffer;
    for l in lines.drain(total.saturating_sub(max)..) {
        let raw = format!("{}\r\n", l.text);
        if let Some(block) = crash_feed(&mut st, chip, &raw) {
            jobs.push((block, l.t));
        }
        let ts = DateTime::<Local>::from(UNIX_EPOCH + Duration::from_millis(l.t)).format("%H:%M:%S").to_string();
        let seq = st.next_seq();
        st.push(Entry { seq, ts, t: l.t, line: l.text, raw }, max);
    }
    s.slot_to_port.insert(slot, key.clone());
    s.ports.insert(key.clone(), st);
    s.broadcast_state(None);
    drop(s);
    util::log(format!("log opened in B{}: {name} ({total} lines)", slot + 1));
    for (lines, t) in jobs {
        let t = UNIX_EPOCH + Duration::from_millis(t);
        let _ = app.bt.send(CrashJob { port: key.clone(), slot: Some(slot), lines, t, info: None, source: "log" });
    }
    json!({ "ok": true, "port": key, "total": total, "shown": total.min(max) })
}

/// `2026-10-31 14:05:09.123` in local time → epoch ms
fn epoch_of(stamp: &str) -> Option<u64> {
    let naive = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S%.3f").ok()?;
    let local = Local.from_local_datetime(&naive).earliest()?;
    u64::try_from(local.timestamp_millis()).ok()
}

/// An ESP-IDF error, warning or info line in its color (what `esp_log` prints with colors on)
fn idf_color(line: &str) -> String {
    let Some(c) = IDF_RE.captures(line) else { return line.to_string() };
    let color = match &c[1] {
        "E" => "31",
        "W" => "33",
        _ => "32",
    };
    format!("\x1b[0;{color}m{line}\x1b[0m")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_session_log_format() {
        let text = "2026-10-31 14:05:09.123 | --- log started: B1 Motor ---\n\
                    2026-10-31 14:05:09.500 | I (12) app: ready\r\n\
                    no stamp here\n\
                    2026-10-31 14:05:10.000 | E (40) pid: overflow\n";
        let lines = parse(text, 7);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].text, "--- log started: B1 Motor ---");
        assert_eq!(lines[1].text, "\x1b[0;32mI (12) app: ready\x1b[0m");
        assert_eq!(lines[1].t - lines[0].t, 377);
        assert_eq!(lines[2].text, "no stamp here");
        assert_eq!(lines[2].t, lines[1].t);
        assert_eq!(lines[3].text, "\x1b[0;31mE (40) pid: overflow\x1b[0m");
        assert_eq!(lines[3].t - lines[1].t, 500);
    }

    #[test]
    fn a_colored_log_keeps_its_own_colors() {
        let text = "2026-10-31 14:05:09.123 | \x1b[0;33mW (1) wifi: slow\x1b[0m\n\
                    2026-10-31 14:05:09.200 | I (2) app: plain stays plain\n";
        let lines = parse(text, 0);
        assert_eq!(lines[0].text, "\x1b[0;33mW (1) wifi: slow\x1b[0m");
        assert_eq!(lines[1].text, "I (2) app: plain stays plain");
    }

    #[test]
    fn any_text_file_opens() {
        let lines = parse("hello\r\nworld", 42);
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["hello", "world"]);
        assert!(lines.iter().all(|l| l.t == 42));
        assert!(is_log("log-3") && !is_log("COM3"));
    }
}
