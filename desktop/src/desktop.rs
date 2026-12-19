//! The desktop window (Tauri). It shows the same page every other viewer gets, from the app's own local
//! server, and adds what a browser can't do: native "Open" / "Save as" dialogs and the app data commands.
//!
//! The window itself (splash, main window and the page's own title bar) is window.rs.
//!
//! The page calls these commands through `invoke` (ui/src/app/core/desktop.ts). Tauri counts the local
//! server as a remote origin: capabilities/default.json allows it.
//!
//! "App data" (the page's settings, desktop window only): the app's folders on this PC, their size, open them,
//! or delete them all as the app exits (appdata.rs). Only these commands can do that: they don't exist over
//! HTTP, so phones and browsers on the LAN can't. The same holds for the MCP panel (claude.rs): it registers
//! the MCP bridge in Claude Code and Claude Desktop on this PC.

use crate::appdata;
use crate::state::App;
use crate::util;
use crate::window::{self, Frame, MainWindow};
use base64::Engine;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Manager, RunEvent, State, Window};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

struct Desktop {
    /// Start folder of the "Save as" dialogs
    logs: PathBuf,
    app: Arc<App>,
    /// Set by `app_data_wipe`: the folders to delete on exit
    wipe: Mutex<Option<Vec<PathBuf>>>,
    /// The local server's port (the MCP bridge talks to it)
    port: u16,
}

/// A filter from a pywebview-style description: "CSV files (*.csv)", "Log files (*.log;*.txt)"
fn filter(kind: &str) -> (String, Vec<String>) {
    match kind.rsplit_once('(') {
        Some((name, exts)) => {
            let exts = exts
                .trim_end_matches(')')
                .split(';')
                .map(|e| e.trim().trim_start_matches("*.").to_string())
                .filter(|e| !e.is_empty())
                .collect();
            (name.trim().to_string(), exts)
        }
        None => (kind.to_string(), vec!["*".into()]),
    }
}

fn dialog(app: &AppHandle, window: &Window, kind: &str) -> FileDialogBuilder<tauri::Wry> {
    let (name, exts) = filter(kind);
    let exts: Vec<&str> = exts.iter().map(String::as_str).collect();
    app.dialog().file().set_parent(window).add_filter(name, &exts).add_filter("All files", &["*"])
}

fn save_dialog(app: &AppHandle, window: &Window, filename: &str, kind: &str) -> Option<PathBuf> {
    let logs = app.state::<Desktop>().logs.clone();
    let _ = std::fs::create_dir_all(&logs);
    dialog(app, window, kind).set_directory(logs).set_file_name(filename).blocking_save_file()?.into_path().ok()
}

fn path_string(p: Option<PathBuf>) -> String {
    p.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

// The dialogs block until the user answers: `async` runs them off the main thread (the window keeps painting)

/// Native "Open" dialog to choose the firmware .elf. "" if cancelled.
#[tauri::command(async)]
fn pick_elf_path(app: AppHandle, window: Window) -> String {
    path_string(dialog(&app, &window, "ELF files (*.elf)").blocking_pick_file().and_then(|f| f.into_path().ok()))
}

/// Native "Save as" only (the server writes the file). "" if cancelled.
#[tauri::command(async)]
fn pick_save_path(app: AppHandle, window: Window, filename: String, kind: Option<String>) -> String {
    path_string(save_dialog(&app, &window, &filename, kind.as_deref().unwrap_or("CSV files (*.csv)")))
}

/// Native "Save as" to choose the session log file. "" if cancelled.
#[tauri::command(async)]
fn pick_log_path(app: AppHandle, window: Window, filename: String) -> String {
    path_string(save_dialog(&app, &window, &filename, "Log files (*.log;*.txt)"))
}

/// Native "Save as" + write `content` there (exports such as chart CSV). The path, or "" if cancelled.
#[tauri::command(async)]
fn save_text_file(app: AppHandle, window: Window, filename: String, content: String, kind: Option<String>) -> String {
    let Some(path) = save_dialog(&app, &window, &filename, kind.as_deref().unwrap_or("CSV files (*.csv)")) else {
        return String::new();
    };
    match std::fs::write(&path, content) {
        Ok(()) => {
            util::log(format!("exported: {}", path.display()));
            path.to_string_lossy().into_owned()
        }
        Err(e) => {
            util::log(format!("save_text_file error: {e}"));
            String::new()
        }
    }
}

/// Native "Save as" + write a base64 data URL (chart PNG). The path, or "" if cancelled.
#[tauri::command(async)]
fn save_data_url(app: AppHandle, window: Window, filename: String, data_url: String, kind: Option<String>) -> String {
    let Some(path) = save_dialog(&app, &window, &filename, kind.as_deref().unwrap_or("PNG image (*.png)")) else {
        return String::new();
    };
    let data = data_url.split_once(',').map(|(_, b)| b).unwrap_or("");
    let res = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| e.to_string())
        .and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
    match res {
        Ok(()) => {
            util::log(format!("exported: {}", path.display()));
            path.to_string_lossy().into_owned()
        }
        Err(e) => {
            util::log(format!("save_data_url error: {e}"));
            String::new()
        }
    }
}

/// The app's own folders: "data" (`Paths::data`: setup, workspaces, presets, .elf copies, the diagnostic log) and
/// "webview" (Tauri's local data folder: WebView2 cache and the page's localStorage). Resolved like the app
/// itself does, never from the page.
fn app_folders(handle: &AppHandle, d: &Desktop) -> Vec<(&'static str, PathBuf)> {
    let mut v = vec![("data", d.app.paths.data.clone())];
    match handle.path().app_local_data_dir() {
        Ok(p) => v.push(("webview", p)),
        Err(e) => util::log(format!("webview data folder: {e}")),
    }
    v
}

/// The app's folders on this PC (the ones that exist) with their size, and where logs / CSV go (kept)
#[tauri::command]
async fn app_data_info(app: AppHandle) -> Value {
    let d = app.state::<Desktop>();
    let folders = app_folders(&app, &d);
    let logs = d.logs.to_string_lossy().into_owned();
    // walking the folders may take a moment: off the async runtime
    let list = tauri::async_runtime::spawn_blocking(move || {
        folders
            .iter()
            .filter(|(_, p)| p.is_dir())
            .map(|(kind, p)| json!({ "kind": kind, "path": p.to_string_lossy(), "bytes": appdata::dir_size(p) }))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    json!({ "folders": list, "logs": logs })
}

/// Show one of the app's folders ("data" | "webview") in the file manager
#[tauri::command]
fn app_data_open(app: AppHandle, d: State<'_, Desktop>, kind: String) -> bool {
    let Some((_, path)) = app_folders(&app, &d).into_iter().find(|(k, p)| *k == kind && p.is_dir()) else {
        return false;
    };
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    match std::process::Command::new(opener).arg(&path).spawn() {
        Ok(_) => true,
        Err(e) => {
            util::log(format!("open {}: {e}", path.display()));
            false
        }
    }
}

/// First-run notice (where the app keeps its data): true only the first time for this user. The marker in the
/// data folder is created right then, so other windows, instances and later runs don't show it again.
#[tauri::command]
fn app_data_notice(d: State<'_, Desktop>) -> bool {
    !util::writes_stopped()
        && std::fs::OpenOptions::new().write(true).create_new(true).open(d.app.paths.notice_marker()).is_ok()
}

/// "Delete app data and exit": check both folders, stop every write to the data folder and close the app; the
/// folders are deleted as it exits (`RunEvent::Exit`). "" if accepted, else why not (nothing changed then).
#[tauri::command]
fn app_data_wipe(app: AppHandle, d: State<'_, Desktop>) -> String {
    let targets: Vec<PathBuf> = app_folders(&app, &d).into_iter().map(|(_, p)| p).collect();
    if let Some(e) = targets.iter().find_map(|t| appdata::check_target(t, Some(&d.logs)).err()) {
        util::log(&e);
        return e;
    }
    util::log(format!("deleting the app data on exit: {targets:?}"));
    util::stop_writes();
    *d.wipe.lock() = Some(targets);
    app.exit(0);
    String::new()
}

/// Is the MCP bridge registered in Claude Code and Claude Desktop (claude.rs)
#[tauri::command(async)]
fn claude_status(d: State<'_, Desktop>) -> Value {
    crate::claude::status(d.port)
}

/// Register the MCP bridge in "code" or "desktop": the new status, or why not
#[tauri::command(async)]
fn claude_register(d: State<'_, Desktop>, target: String) -> Result<Value, String> {
    crate::claude::register(&target, d.port)
}

/// Open the window on `url` and run until it is closed. `custom_frame`: the page draws the title bar.
pub fn run(app: Arc<App>, url: String, custom_frame: bool) {
    let logs = app.paths.logs.clone();
    let port = url.trim_end_matches('/').rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(8081);
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Desktop { logs, app: app.clone(), wipe: Mutex::new(None), port })
        .manage(Frame { custom: custom_frame, log: |m| util::log(m) })
        .invoke_handler(tauri::generate_handler![
            window::window_frame,
            window::window_cmd,
            window::window_maximized,
            window::window_theme,
            pick_elf_path,
            pick_save_path,
            pick_log_path,
            save_text_file,
            save_data_url,
            app_data_info,
            app_data_open,
            app_data_notice,
            app_data_wipe,
            claude_status,
            claude_register
        ])
        .setup(move |a| {
            // page_drops: the .bin and .elf drop zones
            window::open(a, &url, MainWindow { size: (1280.0, 800.0), min_size: (480.0, 400.0), page_drops: true })
        })
        .build(tauri::generate_context!());
    match built {
        Ok(tauri_app) => tauri_app.run(move |handle, event| {
            if let RunEvent::Exit = event {
                util::log("window closed");
                crate::shutdown(&app);
                // "Delete app data and exit": the window is gone and the boards are closed
                let d = handle.state::<Desktop>();
                if let Some(targets) = d.wipe.lock().take() {
                    appdata::wipe_on_exit(&targets, &d.logs);
                }
            }
        }),
        Err(e) => {
            util::log(format!("window error: {e}"));
            crate::shutdown(&app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_filters() {
        assert_eq!(filter("CSV files (*.csv)"), ("CSV files".into(), vec!["csv".to_string()]));
        assert_eq!(filter("Log files (*.log;*.txt)"), ("Log files".into(), vec!["log".to_string(), "txt".to_string()]));
    }
}
