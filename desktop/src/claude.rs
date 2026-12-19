//! The MCP panel of the desktop window, its Claude part: is this app's MCP bridge registered in Claude Code and Claude Desktop,
//! and register it. Both entries launch this same executable with `--mcp` (mcp.rs), for every project.
//!
//! - Claude Code: through its own CLI (`claude mcp add jann --scope user`), found on the PATH, in ~/.local/bin or
//!   inside the VS Code extension. Its state file (~/.claude.json) is only read.
//! - Claude Desktop: its config file (claude_desktop_config.json), edited in place: only the `jann` entry
//!   changes, a copy of the previous file is kept next to it, and an unreadable file is never overwritten.
//!
//! Desktop window only (desktop.rs commands): this changes the configuration of other programs on this PC, so it
//! does not exist over HTTP.

use crate::util;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const SERVER_NAME: &str = "jann";
const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_default()
}

/// How a client launches the bridge: this executable with --mcp, plus JANN_URL when the app is not on the
/// default port (another instance took 8081)
fn launch(port: u16) -> (String, Vec<String>, Option<String>) {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let url = format!("http://127.0.0.1:{port}");
    (exe, vec!["--mcp".into()], (url != crate::mcp::DEFAULT_URL).then_some(url))
}

/// The same command, written the same way (Windows paths compare without case or slash differences)
fn same_command(entry: &Value, exe: &str, args: &[String]) -> bool {
    let norm = |s: &str| if cfg!(windows) { s.replace('/', "\\").to_lowercase() } else { s.to_string() };
    let e_args: Vec<&str> =
        entry["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    entry["command"].as_str().is_some_and(|c| norm(c) == norm(exe)) && e_args == args
}

fn command_text(entry: &Value) -> Option<String> {
    let cmd = entry["command"].as_str()?;
    let args: Vec<&str> =
        entry["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    Some(std::iter::once(cmd).chain(args).collect::<Vec<_>>().join(" "))
}

fn read_json(path: &Path) -> Option<Map<String, Value>> {
    serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok()?.as_object().cloned()
}

// ── Claude Code ──

/// A program on the PATH (with the Windows extensions)
fn which(name: &str) -> Option<PathBuf> {
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT").unwrap_or(".EXE;.CMD;.BAT".into()).split(';').map(|e| e.to_lowercase()).collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .find_map(|dir| exts.iter().map(|e| dir.join(format!("{name}{e}"))).find(|p| p.is_file()))
}

/// The Claude Code CLI: on the PATH, from the native installer (~/.local/bin) or the newest VS Code extension's
fn find_claude() -> Option<PathBuf> {
    if let Some(p) = which("claude") {
        return Some(p);
    }
    let local = home().join(".local").join("bin").join(format!("claude{EXE}"));
    if local.is_file() {
        return Some(local);
    }
    let mut found: Vec<PathBuf> = vec![];
    for editor in [".vscode", ".vscode-insiders", ".cursor", ".windsurf"] {
        let Ok(rd) = std::fs::read_dir(home().join(editor).join("extensions")) else { continue };
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("anthropic.claude-code-") {
                let bin = e.path().join("resources").join("native-binary").join(format!("claude{EXE}"));
                if bin.is_file() {
                    found.push(bin);
                }
            }
        }
    }
    // the folder name carries the version: the newest sorts last once the numbers are compared
    found.into_iter().max_by_key(|p| {
        p.to_string_lossy()
            .rsplit("claude-code-")
            .next()
            .unwrap_or("")
            .split(|c: char| !c.is_ascii_digit())
            .take(3)
            .map(|n| n.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    })
}

/// The user-scope entry in Claude Code's state file
fn code_entry() -> Option<Value> {
    read_json(&home().join(".claude.json"))?.get("mcpServers")?.get(SERVER_NAME).cloned()
}

fn run_claude(claude: &Path, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(claude);
    cmd.args(args).current_dir(home()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashes over the app
    }
    let child = cmd.spawn().map_err(|e| format!("could not run Claude Code: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let out = rx
        .recv_timeout(Duration::from_secs(60))
        .map_err(|_| "Claude Code did not answer in time".to_string())?
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(if out.stderr.is_empty() { &out.stdout } else { &out.stderr }).trim().to_string();
    Err(if err.is_empty() { "Claude Code returned an error".into() } else { err.chars().take(400).collect() })
}

fn register_code(port: u16) -> Result<(), String> {
    let claude = find_claude().ok_or("Claude Code was not found on this PC")?;
    let (exe, args, url) = launch(port);
    if code_entry().is_some() {
        run_claude(&claude, &["mcp", "remove", SERVER_NAME, "--scope", "user"])?;
    }
    let env = url.map(|u| format!("JANN_URL={u}"));
    let mut all = vec!["mcp", "add", SERVER_NAME, "--scope", "user"];
    if let Some(e) = &env {
        all.extend(["-e", e.as_str()]);
    }
    all.extend(["--", exe.as_str()]);
    all.extend(args.iter().map(String::as_str));
    run_claude(&claude, &all)?;
    util::log(format!("MCP registered in Claude Code: {exe}"));
    Ok(())
}

// ── Claude Desktop ──

/// Claude Desktop's folder: the usual one, or (Windows) the one of the Microsoft Store package
fn desktop_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        let roaming = dirs::config_dir()?.join("Claude");
        if roaming.is_dir() {
            return Some(roaming);
        }
        let packages = dirs::data_local_dir()?.join("Packages");
        let store = std::fs::read_dir(packages).ok()?.flatten().find_map(|e| {
            let dir = e.path().join("LocalCache").join("Roaming").join("Claude");
            (e.file_name().to_string_lossy().starts_with("Claude_") && dir.is_dir()).then_some(dir)
        });
        return store.or(Some(roaming));
    }
    // macOS: ~/Library/Application Support/Claude; Linux: ~/.config/Claude
    Some(dirs::config_dir()?.join("Claude"))
}

fn desktop_config() -> Option<PathBuf> {
    desktop_dir().map(|d| d.join("claude_desktop_config.json"))
}

fn register_desktop(port: u16) -> Result<(), String> {
    let dir = desktop_dir().filter(|d| d.is_dir()).ok_or("Claude Desktop was not found on this PC")?;
    let path = dir.join("claude_desktop_config.json");
    let mut doc = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let doc = if text.trim().is_empty() {
            Some(Map::new())
        } else {
            serde_json::from_str::<Value>(&text).ok().and_then(|v| v.as_object().cloned())
        };
        let doc = doc.ok_or_else(|| format!("{} is not valid JSON: fix it or remove it first", path.display()))?;
        std::fs::copy(&path, dir.join("claude_desktop_config.json.bak")).map_err(|e| e.to_string())?;
        doc
    } else {
        Map::new()
    };
    let (exe, args, url) = launch(port);
    let mut entry = json!({ "command": exe, "args": args });
    if let Some(u) = url {
        entry["env"] = json!({ "JANN_URL": u });
    }
    let servers = doc.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else { return Err("mcpServers in the config is not an object".into()) };
    servers.insert(SERVER_NAME.into(), entry);
    let text = serde_json::to_string_pretty(&Value::Object(doc)).map_err(|e| e.to_string())?;
    let tmp = dir.join("claude_desktop_config.json.tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| e.to_string())?;
    util::log(format!("MCP registered in Claude Desktop: {}", path.display()));
    Ok(())
}

// ── for the page ──

/// Where each client stands, for the panel
pub fn status(port: u16) -> Value {
    let (exe, args, url) = launch(port);
    let code = code_entry();
    let desk_path = desktop_config();
    let desk = desk_path.as_deref().and_then(read_json).and_then(|d| d.get("mcpServers")?.get(SERVER_NAME).cloned());
    let ip = crate::server::local_ip().map(|i| i.to_string()).unwrap_or("127.0.0.1".into());
    json!({
        "exe": exe,
        "url": url,
        "code": {
            "cli": find_claude().map(|p| p.to_string_lossy().into_owned()),
            "registered": code.is_some(),
            "command": code.as_ref().and_then(command_text),
            "up_to_date": code.as_ref().is_some_and(|e| same_command(e, &exe, &args)),
        },
        "desktop": {
            "installed": desktop_dir().is_some_and(|d| d.is_dir()),
            "config": desk_path.map(|p| p.to_string_lossy().into_owned()),
            "registered": desk.is_some(),
            "command": desk.as_ref().and_then(command_text),
            "up_to_date": desk.as_ref().is_some_and(|e| same_command(e, &exe, &args)),
        },
        "http": format!("http://{ip}:{port}/mcp"),
    })
}

/// Register in "code" or "desktop"; the new status
pub fn register(target: &str, port: u16) -> Result<Value, String> {
    match target {
        "code" => register_code(port)?,
        "desktop" => register_desktop(port)?,
        other => return Err(format!("unknown client: {other}")),
    }
    Ok(status(port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_compare_like_paths() {
        let entry = json!({ "command": "C:/Tools/JANN-Terminal.exe", "args": ["--mcp"] });
        let args = vec!["--mcp".to_string()];
        assert_eq!(same_command(&entry, r"c:\tools\jann-terminal.exe", &args), cfg!(windows));
        assert!(!same_command(&entry, "C:/Tools/JANN-Terminal.exe", &[]));
        assert_eq!(command_text(&entry).as_deref(), Some("C:/Tools/JANN-Terminal.exe --mcp"));
    }

    #[test]
    fn the_default_port_needs_no_url() {
        assert!(launch(8081).2.is_none());
        assert_eq!(launch(8082).2.as_deref(), Some("http://127.0.0.1:8082"));
        assert_eq!(launch(8081).1, ["--mcp"]);
    }
}
