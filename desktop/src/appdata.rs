//! The app's own folders on this PC and "Delete app data and exit" (desktop window only, desktop.rs).
//!
//! Two folders, both directly inside the system's local data folder: the data folder (`Paths::data`, named
//! `util::DATA_DIR`) and the window's WebView2 data (cache + the page's localStorage), named after the app
//! identifier of tauri.conf.json. Session logs and CSV recordings (the Desktop) are never touched.
//!
//! The files are in use while the app runs (the WebView2 processes lock theirs and may outlive the window for a
//! moment), so the folders go on exit, after the window and the boards are closed and with every write to the
//! data folder stopped (`util::stop_writes`). What can be deleted goes right away; on Windows the rest is left
//! to this same exe started again with `WIPE_FLAG` (no console window), which waits for the app to end and
//! retries for a few seconds. Every folder is checked by `check` before it is deleted, in both processes.

use crate::util;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// Sentinel flag of the helper process: `<exe> --wipe-app-data <app pid> <folder>...`
pub const WIPE_FLAG: &str = "--wipe-app-data";

/// The only folder names that may be deleted (inside the local data folder)
const NAMES: [&str; 2] = [util::DATA_DIR, env!("JANN_IDENTIFIER")];

/// Total size in bytes of the files under `path` (links are not followed)
pub fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(path) else { return 0 };
    entries.flatten().map(|e| dir_size(&e.path())).sum()
}

/// Comparable form of a path (Windows paths are case-insensitive)
fn norm(p: &Path) -> PathBuf {
    if cfg!(windows) { PathBuf::from(p.to_string_lossy().to_lowercase()) } else { p.to_path_buf() }
}

/// Ok only for a folder named in `names` directly inside `base` that holds none of `keep` (home, Desktop, the
/// running exe…) and is not a link
fn check(path: &Path, base: &Path, names: &[&str], keep: &[PathBuf]) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("not deleting \"{}\": {why}", path.display()));
    if path.as_os_str().is_empty() {
        return refuse("empty path");
    }
    let plain = |p: &Path| {
        p.is_absolute()
            && p.components().all(|c| matches!(c, Component::Prefix(_) | Component::RootDir | Component::Normal(_)))
    };
    if !plain(path) || !plain(base) {
        return refuse("not a plain absolute path");
    }
    if path.parent().is_none_or(|p| p.parent().is_none()) || base.parent().is_none() {
        return refuse("a drive root or a top-level folder");
    }
    if path.parent().map(norm) != Some(norm(base)) {
        return refuse("not in the local data folder");
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !names.iter().any(|n| !n.is_empty() && norm(Path::new(n)) == norm(Path::new(&name))) {
        return refuse("not one of the app's folders");
    }
    if keep.iter().any(|k| norm(k).starts_with(norm(path))) {
        return refuse("it holds the user's files or the app itself");
    }
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink() || !m.is_dir()) {
        return refuse("not a plain folder");
    }
    Ok(())
}

/// `check` with the real places: the local data folder, the app's folder names; home, the Desktop, the logs
/// folder and the running exe must stay
pub fn check_target(path: &Path, logs: Option<&Path>) -> Result<(), String> {
    let Some(base) = dirs::data_local_dir() else { return Err("no local data folder".into()) };
    let keep: Vec<PathBuf> = [dirs::home_dir(), dirs::desktop_dir(), std::env::current_exe().ok(), logs.map(Path::to_path_buf)]
        .into_iter()
        .flatten()
        .collect();
    check(path, &base, &NAMES, &keep)
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Delete the folders that exist; returns the ones still there (locked files)
fn delete(targets: &[PathBuf]) -> Vec<PathBuf> {
    for t in targets.iter().filter(|t| exists(t)) {
        let _ = fs::remove_dir_all(t);
    }
    targets.iter().filter(|t| exists(t)).cloned().collect()
}

/// Delete until every folder is gone and stays gone for `quiet` (a process still closing may write a last file),
/// giving up after `max`. True if they are all gone.
fn delete_retrying(targets: &[PathBuf], max: Duration, quiet: Duration, step: Duration) -> bool {
    let start = Instant::now();
    let mut gone_since: Option<Instant> = None;
    loop {
        let gone = delete(targets).is_empty();
        if gone {
            if gone_since.get_or_insert_with(Instant::now).elapsed() >= quiet {
                return true;
            }
        } else {
            gone_since = None;
        }
        if start.elapsed() >= max {
            return gone;
        }
        thread::sleep(step);
    }
}

/// The app is closing (window, server writes and boards already stopped): delete the folders. On Windows what is
/// still locked (WebView2) is left to the helper process; elsewhere a direct delete is enough.
pub fn wipe_on_exit(targets: &[PathBuf], logs: &Path) {
    let targets: Vec<PathBuf> = targets.iter().filter(|t| check_target(t, Some(logs)).is_ok()).cloned().collect();
    let left = delete(&targets);
    #[cfg(windows)]
    if !left.is_empty() {
        // all of them: the helper also makes sure the deleted ones stay gone
        spawn_helper(&targets);
    }
    #[cfg(not(windows))]
    let _ = left;
}

/// Start this exe again as the helper: hidden (no console window), out of the folders, detached from this
/// process (and from its job when allowed, so closing a terminal does not take it down)
#[cfg(windows)]
fn spawn_helper(targets: &[PathBuf]) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let Ok(exe) = std::env::current_exe() else { return };
    let spawn = |flags: u32| {
        Command::new(&exe)
            .arg(WIPE_FLAG)
            .arg(std::process::id().to_string())
            .args(targets)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    if spawn(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).is_err() {
        let _ = spawn(CREATE_NO_WINDOW);
    }
}

/// Wait (bounded) until the process `pid` has ended
#[cfg(windows)]
fn wait_for_exit(pid: u32, max: Duration) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: plain Win32 calls on a handle owned here; a null handle means the process is already gone
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, max.as_millis().min(u32::MAX as u128) as u32);
            CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn wait_for_exit(_pid: u32, _max: Duration) {}

/// The helper process (`WIPE_FLAG`, args after it): wait for the app to end, then delete the folders it was
/// given. Each one is checked again; nothing else is written or read.
pub fn helper_main(args: &[String]) {
    let pid = args.first().and_then(|p| p.parse::<u32>().ok());
    let targets: Vec<PathBuf> =
        args.iter().skip(1).map(PathBuf::from).filter(|p| check_target(p, None).is_ok()).collect();
    if targets.is_empty() {
        return;
    }
    if let Some(pid) = pid {
        wait_for_exit(pid, Duration::from_secs(15));
    }
    delete_retrying(&targets, Duration::from_secs(20), Duration::from_secs(2), Duration::from_millis(250));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("jann-wipe-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fill(dir: &Path) {
        fs::create_dir_all(dir.join("sub/deep")).unwrap();
        fs::write(dir.join("a.json"), "12345").unwrap();
        fs::write(dir.join("sub/deep/b.bin"), [0u8; 100]).unwrap();
    }

    #[test]
    fn guards_the_paths() {
        let base = tmp("guard");
        let names = ["JANN Terminal", "com.example.app"];
        let ok = base.join("JANN Terminal");
        fs::create_dir_all(&ok).unwrap();
        let chk = |p: &Path, keep: &[PathBuf]| check(p, &base, &names, keep);
        assert!(chk(&ok, &[]).is_ok());
        assert!(chk(&base.join("com.example.app"), &[]).is_ok(), "may not exist yet");
        assert!(chk(&base.join("jann terminal"), &[]).is_ok() == cfg!(windows), "case only matters off Windows");
        assert!(chk(Path::new(""), &[]).is_err());
        assert!(chk(Path::new("JANN Terminal"), &[]).is_err(), "relative");
        assert!(chk(&base, &[]).is_err(), "the base itself");
        assert!(chk(&base.join("Other"), &[]).is_err(), "another name");
        assert!(chk(&ok.join("JANN Terminal"), &[]).is_err(), "deeper");
        assert!(chk(&base.join("x").join("..").join("JANN Terminal"), &[]).is_err(), "..");
        let root = PathBuf::from(if cfg!(windows) { r"C:\" } else { "/" });
        assert!(check(&root, &base, &names, &[]).is_err(), "a root");
        assert!(check(&root.join("JANN Terminal"), &root, &names, &[]).is_err(), "inside a root");
        assert!(chk(&ok, &[ok.join("app.exe")]).is_err(), "holds the exe");
        assert!(chk(&ok, &[ok.clone()]).is_err(), "is a kept folder");
        assert!(chk(&ok, &[base.join("Desktop")]).is_ok(), "a sibling is fine");
        fs::write(base.join("com.example.app"), "file").unwrap();
        assert!(chk(&base.join("com.example.app"), &[]).is_err(), "a file");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn real_places_refuse_temp_folders() {
        let dir = tmp("real");
        assert!(check_target(&dir, None).is_err());
        assert!(check_target(&dir.join(util::DATA_DIR), None).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes_and_deletes_only_the_targets() {
        let base = tmp("delete");
        let (a, b, other) = (base.join("JANN Terminal"), base.join("com.example.app"), base.join("Other"));
        for d in [&a, &b, &other] {
            fill(d);
        }
        assert_eq!(dir_size(&a), 105);
        assert_eq!(dir_size(&base.join("missing")), 0);
        let missing = base.join("never");
        assert!(delete(&[a.clone(), b.clone(), missing]).is_empty());
        assert!(!a.exists() && !b.exists());
        assert_eq!(dir_size(&other), 105, "a sibling stays");
        let _ = fs::remove_dir_all(&base);
    }

    /// A file held open without delete sharing (like WebView2's) blocks the delete until it is released
    #[cfg(windows)]
    #[test]
    fn retries_until_unlocked() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = tmp("locked");
        let dir = base.join("JANN Terminal");
        fill(&dir);
        let f = fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("a.json")).unwrap();
        assert_eq!(delete(&[dir.clone()]), vec![dir.clone()]);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            drop(f);
        });
        let ms = Duration::from_millis;
        assert!(delete_retrying(&[dir.clone()], Duration::from_secs(5), ms(200), ms(50)));
        assert!(!dir.exists());
        t.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn gives_up_after_max() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = tmp("giveup");
        let dir = base.join("JANN Terminal");
        fill(&dir);
        let f = fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("a.json")).unwrap();
        let ms = Duration::from_millis;
        let start = Instant::now();
        assert!(!delete_retrying(&[dir.clone()], ms(300), ms(100), ms(50)));
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(dir.join("a.json").exists(), "the locked file is still there");
        drop(f);
        let _ = fs::remove_dir_all(&base);
    }
}
