//! Session logs and chart CSV recordings.
//!
//! Disk I/O never runs on the serial reader threads: they only queue the lines, and a single writer thread
//! formats, writes and flushes them. A slow disk (antivirus, network drive…) can then never stall the serial
//! reading. The writer flushes at most once per second and closes the files cleanly on stop / app exit.

use crate::util::{self, stamp_ms, strip_ansi, trim_eol};
use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const FLUSH_EVERY: Duration = Duration::from_secs(1);

/// What a finished CSV recording wrote
#[derive(Debug, Clone, Default)]
pub struct CsvStats {
    pub rows: u64,
    /// Series that showed up after the header was written (not recorded)
    pub extra: Vec<String>,
}

pub enum RecOp {
    OpenLog {
        id: u64,
        file: File,
        /// Keep the board's ANSI color codes (an opened log shows its colors again)
        ansi: bool,
    },
    OpenCsv {
        id: u64,
        file: File,
        rec: Box<CsvRec>,
    },
    /// Lines for a session log, with the moment they were read
    Lines {
        id: u64,
        lines: Vec<String>,
        t: SystemTime,
    },
    /// One serial line for a CSV recording: it is matched and turned into a row here
    Csv {
        id: u64,
        line: String,
        t: SystemTime,
    },
    Close {
        id: u64,
        footer: Option<String>,
        done: Option<Sender<CsvStats>>,
    },
    /// Answered once everything queued before it is on disk
    Sync {
        done: Sender<()>,
    },
}

enum Sink {
    /// A session log; true: with the ANSI codes
    Log(BufWriter<File>, bool),
    Csv(BufWriter<File>, Box<CsvRec>),
}

impl Sink {
    fn file(&mut self) -> &mut BufWriter<File> {
        match self {
            Sink::Log(f, _) | Sink::Csv(f, _) => f,
        }
    }

    fn ansi(&self) -> bool {
        matches!(self, Sink::Log(_, true))
    }
}

/// One log file line: full timestamp + the text, without its ANSI codes unless `ansi`
pub fn rec_line(text: &str, t: SystemTime, ansi: bool) -> String {
    let text = if ansi { text.into() } else { strip_ansi(text) };
    format!("{} | {}\n", stamp_ms(t), trim_eol(&text))
}

/// The writer thread: owns every open log / CSV file
pub fn spawn_writer() -> Sender<RecOp> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new().name("log-writer".into()).spawn(move || writer(rx)).expect("log writer thread");
    tx
}

fn writer(rx: Receiver<RecOp>) {
    let mut sinks: HashMap<u64, Sink> = HashMap::new();
    let mut dirty: Vec<u64> = Vec::new();
    let mut last_flush = Instant::now();
    loop {
        let op = match rx.recv_timeout(FLUSH_EVERY) {
            Ok(op) => Some(op),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let idle = op.is_none();
        if let Some(op) = op {
            match op {
                RecOp::OpenLog { id, file, ansi } => {
                    sinks.insert(id, Sink::Log(BufWriter::new(file), ansi));
                }
                RecOp::OpenCsv { id, file, rec } => {
                    sinks.insert(id, Sink::Csv(BufWriter::new(file), rec));
                }
                RecOp::Lines { id, lines, t } => {
                    if let Some(sink) = sinks.get_mut(&id) {
                        let ansi = sink.ansi();
                        let f = sink.file();
                        let res: std::io::Result<()> =
                            lines.iter().try_for_each(|l| f.write_all(rec_line(l, t, ansi).as_bytes()));
                        match res {
                            Ok(()) => mark(&mut dirty, id),
                            Err(e) => util::log(format!("log write error: {e}")),
                        }
                    }
                }
                RecOp::Csv { id, line, t } => {
                    if let Some(Sink::Csv(f, rec)) = sinks.get_mut(&id) {
                        match rec.write_line(f, &line, t) {
                            Ok(true) => mark(&mut dirty, id),
                            Ok(false) => {}
                            Err(e) => util::log(format!("csv write error: {e}")),
                        }
                    }
                }
                RecOp::Close { id, footer, done } => {
                    dirty.retain(|d| *d != id);
                    let mut stats = CsvStats::default();
                    if let Some(mut sink) = sinks.remove(&id) {
                        if let Some(text) = footer {
                            let ansi = sink.ansi();
                            let _ = sink.file().write_all(rec_line(&text, SystemTime::now(), ansi).as_bytes());
                        }
                        if let Err(e) = sink.file().flush() {
                            util::log(format!("log close error: {e}"));
                        }
                        if let Sink::Csv(_, rec) = &sink {
                            stats = CsvStats { rows: rec.rows, extra: rec.extra.clone() };
                        }
                    }
                    if let Some(done) = done {
                        let _ = done.send(stats);
                    }
                }
                RecOp::Sync { done } => {
                    for id in dirty.drain(..) {
                        if let Some(sink) = sinks.get_mut(&id) {
                            let _ = sink.file().flush();
                        }
                    }
                    let _ = done.send(());
                }
            }
        }
        if !dirty.is_empty() && (idle || last_flush.elapsed() >= FLUSH_EVERY) {
            for id in dirty.drain(..) {
                if let Some(sink) = sinks.get_mut(&id)
                    && let Err(e) = sink.file().flush()
                {
                    util::log(format!("log flush error: {e}"));
                }
            }
            last_flush = Instant::now();
        }
    }
}

fn mark(dirty: &mut Vec<u64>, id: u64) {
    if !dirty.contains(&id) {
        dirty.push(id);
    }
}

// ── Chart CSV recording ──
// A filter's chart values recorded to a CSV as they arrive (server side, so it keeps going whatever the UI
// does). Same rules as the page: the filter selects the lines and every key:number / key=number after the
// filter word is a value.

static AUTO_NUM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([A-Za-z_][A-Za-z0-9_]*)\s*[:=]\s*(-?[0-9]+(?:\.[0-9]+)?)").unwrap());

#[derive(Debug, Clone, PartialEq)]
pub struct CsvRule {
    pub pattern: String,
    pub regex: bool,
    pub case: bool,
    pub word: bool,
}

pub struct CsvRec {
    rule: CsvRule,
    re: Option<FancyRegex>,
    /// Fixed by the first row (CSV header)
    columns: Option<Vec<String>>,
    extra: Vec<String>,
    rows: u64,
    t0: f64,
    path: String,
}

impl CsvRec {
    pub fn new(rule: CsvRule, path: &str) -> Self {
        let re = if rule.regex || rule.word {
            let src =
                if rule.regex { rule.pattern.clone() } else { format!(r"\b{}\b", fancy_regex::escape(&rule.pattern)) };
            let src = if rule.case { src } else { format!("(?i){src}") };
            // an invalid regex matches nothing
            Some(FancyRegex::new(&src).unwrap_or_else(|_| FancyRegex::new(r"(?!x)x").unwrap()))
        } else {
            None
        };
        Self { rule, re, columns: None, extra: vec![], rows: 0, t0: 0.0, path: path.to_string() }
    }

    fn matches(&self, plain: &str) -> bool {
        let p = &self.rule.pattern;
        if p.is_empty() {
            return true;
        }
        if let Some(re) = &self.re {
            return re.is_match(plain).unwrap_or(false);
        }
        if self.rule.case { plain.contains(p.as_str()) } else { plain.to_lowercase().contains(&p.to_lowercase()) }
    }

    /// key → value pairs after the filter word, in order of appearance (a repeated key keeps its first place)
    fn values(&self, plain: &str) -> Vec<(String, String)> {
        let p = &self.rule.pattern;
        let mut text = plain;
        if !p.is_empty() && !self.rule.regex {
            let found = if self.rule.case {
                plain.find(p.as_str()).map(|i| i + p.len())
            } else {
                let (lp, lpat) = (plain.to_lowercase(), p.to_lowercase());
                // byte offsets are only valid if lowercasing kept the lengths
                lp.find(&lpat).filter(|_| lp.len() == plain.len()).map(|i| i + lpat.len())
            };
            if let Some(rest) = found.and_then(|i| plain.get(i..)) {
                text = rest;
            }
        }
        let mut out: Vec<(String, String)> = Vec::new();
        for c in AUTO_NUM_RE.captures_iter(text) {
            let (k, v) = (c[1].to_string(), c[2].to_string());
            match out.iter_mut().find(|(ok, _)| *ok == k) {
                Some(slot) => slot.1 = v,
                None => out.push((k, v)),
            }
        }
        out
    }

    /// One serial line → maybe one CSV row. True if a row was written.
    pub fn write_line(&mut self, f: &mut impl Write, line: &str, t: SystemTime) -> std::io::Result<bool> {
        let stripped = strip_ansi(line);
        let plain = trim_eol(&stripped);
        if !self.matches(plain) {
            return Ok(false);
        }
        let vals = self.values(plain);
        if vals.is_empty() {
            return Ok(false);
        }
        let secs = util::epoch_secs(t);
        let columns = match &self.columns {
            Some(c) => c.clone(),
            None => {
                let cols: Vec<String> = vals.iter().map(|(k, _)| k.clone()).collect();
                self.t0 = secs;
                write!(f, "time,elapsed_s,{}\r\n", cols.join(","))?;
                self.columns = Some(cols.clone());
                cols
            }
        };
        for (k, _) in &vals {
            if !columns.contains(k) && !self.extra.contains(k) {
                self.extra.push(k.clone());
                util::log(format!("csv {}: new series '{k}' not in the header, not recorded", self.path));
            }
        }
        let cells: Vec<&str> =
            columns.iter().map(|c| vals.iter().find(|(k, _)| k == c).map(|(_, v)| v.as_str()).unwrap_or("")).collect();
        write!(f, "{},{:.3},{}\r\n", stamp_ms(t), secs - self.t0, cells.join(","))?;
        self.rows += 1;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(pattern: &str, regex: bool, case: bool, word: bool) -> CsvRec {
        CsvRec::new(CsvRule { pattern: pattern.into(), regex, case, word }, "test.csv")
    }

    fn run(r: &mut CsvRec, lines: &[&str]) -> String {
        let mut out = Vec::new();
        for l in lines {
            r.write_line(&mut out, l, SystemTime::now()).unwrap();
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn header_comes_from_the_first_row() {
        let mut r = rec("env", false, false, false);
        let out =
            run(&mut r, &["I (1) env: temp=23.40 hum=48.1", "I (2) imu: ax=1", "I (3) env: hum=47 temp=23.5 x=1"]);
        let rows: Vec<&str> = out.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(rows[0], "time,elapsed_s,temp,hum");
        assert!(rows[1].ends_with(",23.40,48.1"));
        assert!(rows[2].ends_with(",23.5,47"));
        assert_eq!(r.rows, 2);
        assert_eq!(r.extra, vec!["x".to_string()]);
    }

    #[test]
    fn values_after_the_filter_word_only() {
        let r = rec("Current:", false, true, false);
        let v = r.values("D (99) id=3 IMotor: Channel 0 -> Current: 0.06 A - Raw: 480");
        assert_eq!(v, vec![("Raw".to_string(), "480".to_string())]);
    }

    #[test]
    fn word_and_regex_modes() {
        assert!(rec("env", false, false, true).matches("I (1) ENV: t=1"));
        assert!(!rec("env", false, false, true).matches("I (1) environment: t=1"));
        assert!(rec(r"t(?=emp)", true, true, false).matches("temp=1"));
        assert!(!rec("([", true, true, false).matches("anything"));
        assert!(rec("", false, false, false).matches("anything"));
    }

    #[test]
    fn log_lines_have_a_timestamp_and_no_colors() {
        let l = rec_line("\x1b[0;32mI (5) app: ok\x1b[0m\r", SystemTime::now(), false);
        assert!(l.ends_with(" | I (5) app: ok\n"));
        assert_eq!(l.len(), "2026-10-31 14:05:09.123 | I (5) app: ok\n".len());
        let l = rec_line("\x1b[0;32mI (5) app: ok\x1b[0m\r", SystemTime::now(), true);
        assert!(l.ends_with(" | \x1b[0;32mI (5) app: ok\x1b[0m\n"));
    }
}
