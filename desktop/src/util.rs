//! Paths of the user data folder, the diagnostic log and time formatting.

use chrono::{DateTime, Local};
use regex::Regex;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Name of the per-user data folder (inside the system's local data folder)
pub const DATA_DIR: &str = "JANN Terminal";

/// Where the app keeps its files. Everything the app writes lives under `data` (a packaged app cannot write
/// next to the executable), except session logs and CSV recordings, which go to `logs` (the Desktop).
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    /// The per-user folders: `%LOCALAPPDATA%\JANN Terminal` (Windows), `~/.local/share/JANN Terminal` (Linux),
    /// `~/Library/Application Support/JANN Terminal` (macOS); logs on the real Desktop folder (asked to the
    /// system, since it may be redirected, e.g. to OneDrive, or localized).
    pub fn user() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let data = dirs::data_local_dir().unwrap_or_else(|| home.clone()).join(DATA_DIR);
        let logs = dirs::desktop_dir().filter(|d| d.is_dir()).unwrap_or(home);
        Self::at(data, logs)
    }

    pub fn at(data: PathBuf, logs: PathBuf) -> Self {
        let _ = fs::create_dir_all(data.join("uploads"));
        Self { data, logs }
    }

    pub fn uploads(&self) -> PathBuf {
        self.data.join("uploads")
    }
    pub fn elf_dir(&self) -> PathBuf {
        self.uploads().join("elf")
    }
    pub fn setup_file(&self) -> PathBuf {
        self.data.join("slot-setup.json")
    }
    /// The PIN and the sessions (hashes only)
    pub fn access_file(&self) -> PathBuf {
        self.data.join("access.json")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.data.join("settings.json")
    }
    pub fn consoles_file(&self) -> PathBuf {
        self.data.join("consoles.json")
    }
    pub fn elf_conf(&self) -> PathBuf {
        self.data.join("elf-slots.json")
    }
    pub fn workspaces(&self) -> PathBuf {
        self.data.join("workspaces")
    }
    pub fn presets(&self) -> PathBuf {
        self.data.join("presets")
    }
    /// Exists once the desktop window has told the user where the data lives (first-run notice)
    #[cfg_attr(not(feature = "desktop"), allow(dead_code))]
    pub fn notice_marker(&self) -> PathBuf {
        self.data.join("data-notice.seen")
    }
}

static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();
static WRITES_STOPPED: AtomicBool = AtomicBool::new(false);

/// The app data is being deleted on exit: from now on nothing is written to the data folder (the log, state
/// saves, uploads), or it would come straight back
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub fn stop_writes() {
    WRITES_STOPPED.store(true, Ordering::SeqCst);
}

pub fn writes_stopped() -> bool {
    WRITES_STOPPED.load(Ordering::SeqCst)
}

/// The diagnostic log (`jann-terminal.log` in the data folder): the windowed exe has no console.
/// Set the log file. Over `LOG_MAX` bytes it starts fresh (simpler than keeping a tail, and the log is only for
/// diagnosing recent runs). Also deletes the firmware files older versions left in `uploads/` (now flashed from
/// memory); the `elf` subfolder is left alone.
pub fn init_log(paths: &Paths) {
    let path = paths.data.join("jann-terminal.log");
    cap_log(&path, LOG_MAX);
    let _ = LOG_FILE.set(path);
    if let Ok(dir) = fs::read_dir(paths.uploads()) {
        for e in dir.flatten() {
            if e.file_type().is_ok_and(|t| t.is_file()) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

const LOG_MAX: u64 = 1024 * 1024;

/// Empty the log when it is over `max` bytes
fn cap_log(path: &Path, max: u64) {
    if fs::metadata(path).is_ok_and(|m| m.len() > max) {
        let _ = fs::write(path, "");
    }
}

/// Delete the files directly in `dir` that are not in `keep` (full paths) and older than `min_age`. Subfolders
/// and errors are ignored.
pub fn prune_dir(dir: &Path, keep: &[&str], min_age: std::time::Duration) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let Ok(meta) = e.metadata() else { continue };
        let young = meta.modified().ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age < min_age);
        if !meta.is_file() || young || keep.iter().any(|k| Path::new(k) == p) {
            continue;
        }
        let _ = fs::remove_file(&p);
    }
}

pub fn log(msg: impl AsRef<str>) {
    let Some(path) = LOG_FILE.get() else { return };
    if writes_stopped() {
        return;
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {}", Local::now().format("%H:%M:%S"), msg.as_ref());
    }
}

/// Write a file atomically (temp file + rename): a crash never leaves it half written.
pub fn write_atomic(path: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    if writes_stopped() {
        return Err(std::io::Error::other("app data is being deleted"));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)
}

/// ANSI escape sequences (colors, cursor), removed from the text written to logs and CSV
pub static ANSI_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap());

pub fn strip_ansi(text: &str) -> std::borrow::Cow<'_, str> {
    ANSI_RE.replace_all(text, "")
}

/// `text` without its trailing line break (`\r`, `\n` or both)
pub fn trim_eol(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

pub fn epoch_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn epoch_secs(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// `2026-10-31 14:05:09.123` in local time (logs, CSV rows)
pub fn stamp_ms(t: SystemTime) -> String {
    DateTime::<Local>::from(t).format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

/// `2026-10-31 14:05:09` in local time (crash reports)
pub fn stamp_s(t: SystemTime) -> String {
    DateTime::<Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Local time with a strftime format (`%H:%M:%S`, `%Y%m%d-%H%M%S`…)
pub fn now_fmt(fmt: &str) -> String {
    Local::now().format(fmt).to_string()
}

/// A user-given name made safe as a file name: runs of other characters become `_`
pub fn safe_name(name: &str, keep: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in name.chars() {
        if c.is_alphanumeric() || c == '_' || keep.contains(c) {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('_');
            in_run = true;
        }
    }
    out
}

/// The first `n` characters
pub fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_and_line_ends() {
        assert_eq!(strip_ansi("\x1b[0;32mI (12) app: hi\x1b[0m"), "I (12) app: hi");
        assert_eq!(trim_eol("abc\r\n"), "abc");
        assert_eq!(trim_eol("abc"), "abc");
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("my log: test/1", ".-"), "my_log_test_1");
        assert_eq!(safe_name("bench A.json", " .-"), "bench A.json");
        assert_eq!(safe_name("a//b", ".-"), "a_b");
    }

    #[test]
    fn prunes_unreferenced_files() {
        let dir = std::env::temp_dir().join(format!("jann-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        for n in ["keep.elf", "old.elf", "sub/inner.elf"] {
            fs::write(dir.join(n), "x").unwrap();
        }
        let keep = dir.join("keep.elf").to_string_lossy().into_owned();
        // too young: nothing goes
        prune_dir(&dir, &[&keep], std::time::Duration::from_secs(3600));
        assert!(dir.join("old.elf").exists());
        prune_dir(&dir, &[&keep], std::time::Duration::ZERO);
        assert!(dir.join("keep.elf").exists());
        assert!(!dir.join("old.elf").exists());
        assert!(dir.join("sub/inner.elf").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn caps_log() {
        let p = std::env::temp_dir().join(format!("jann-log-{}.log", std::process::id()));
        fs::write(&p, "0123456789").unwrap();
        cap_log(&p, 20);
        assert_eq!(fs::metadata(&p).unwrap().len(), 10);
        cap_log(&p, 5);
        assert_eq!(fs::metadata(&p).unwrap().len(), 0);
        let _ = fs::remove_file(&p);
    }
}
