//! MCP server for Claude (Claude Code, Claude Desktop, any MCP client). The tools work on this app's consoles:
//! what they do shows live in every viewer, like the buttons.
//!
//! Two ways in, the same tools:
//! - `POST /mcp` on the app's server: MCP over HTTP (JSON answers, no sessions), `endpoint`. Behind the same
//!   guard as the API: the PIN from other machines, no requests from other sites.
//! - `JANN-Terminal --mcp`: a bridge over stdio for clients that launch a process, `run_bridge`. It answers
//!   `initialize` and `tools/list` itself, so it starts before the app does, and forwards every `tools/call` to
//!   `/mcp` at JANN_URL (default http://127.0.0.1:8081), signing in with JANN_PIN when that app asks for it.
//!
//! The tools call the app's own API in process (the same handlers and checks, with the caller's address and
//! session), so they never drift from what the page does. To add a tool: a row in TOOLS and its case in `call`.

use crate::state::App;
use crate::util;
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fancy_regex::Regex;
use serde_json::{Map, Value, json};
use std::io::{BufRead, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

/// Our newest protocol version, for a client that asks for none
const PROTOCOL: &str = "2025-06-18";
pub const DEFAULT_URL: &str = "http://127.0.0.1:8081";

const INSTRUCTIONS: &str = "Tools to work with serial boards (mostly ESP32) through JANN Terminal, which must be \
running. Start with list_consoles. A console is referenced by its name, tab number, #id or port. Everything you do \
is visible live in the app. Flashing, resets, disconnects and commands affect real hardware: confirm with the user \
first when it was not asked for explicitly.";

/// What a tool does, for the client's permission prompts (MCP tool annotations)
#[derive(Clone, Copy)]
enum Effect {
    /// only reads
    Read,
    /// changes the app (a console, a log), not the boards
    Change,
    /// acts on a board or loses data: commands, resets, flashing, disconnects
    Destructive,
}

/// Name, JSON type, description, required
type Param = (&'static str, &'static str, &'static str, bool);

struct Tool {
    name: &'static str,
    description: &'static str,
    params: &'static [Param],
    effect: Effect,
}

const CONSOLE: Param = ("console", "string", "The console: its name, tab number (1, 2…), #id or port (COM5)", true);

const TOOLS: &[Tool] = &[
    Tool {
        name: "list_consoles",
        description: "List the consoles: number, name, id, chip, connection, port and baud, log and .elf.",
        params: &[],
        effect: Effect::Read,
    },
    Tool {
        name: "list_ports",
        description: "List the serial ports available on the machine running the app, and whether they are in use.",
        params: &[],
        effect: Effect::Read,
    },
    Tool {
        name: "read_output",
        description: "Read a console's recent output (ANSI colors removed).",
        params: &[
            CONSOLE,
            ("lines", "integer", "How many lines, from the end (default 50, at most 2000)", false),
            ("pattern", "string", "Optional regex (case-insensitive): keep only matching lines", false),
            ("since_seq", "integer", "Only lines after this sequence number (from a previous call)", false),
        ],
        effect: Effect::Read,
    },
    Tool {
        name: "send_command",
        description: "Send a command to a board and return what it printed afterwards.",
        params: &[
            CONSOLE,
            ("command", "string", "The command (the console's line ending is added)", true),
            (
                "wait_seconds",
                "number",
                "How long to collect the reply; with until_pattern, the maximum wait (default 1.5)",
                false,
            ),
            ("until_pattern", "string", "Optional regex: stop as soon as a line matches", false),
            ("line_ending", "string", "crlf | lf | cr | none (default: the console's setting)", false),
        ],
        effect: Effect::Destructive,
    },
    Tool {
        name: "wait_for",
        description: "Wait until a line matching the regex appears in a console's new output; returns the lines seen.",
        params: &[
            CONSOLE,
            ("pattern", "string", "Regex (case-insensitive)", true),
            ("timeout_seconds", "number", "Maximum wait (default 10)", false),
        ],
        effect: Effect::Read,
    },
    Tool {
        name: "broadcast",
        description: "Send the same command to several consoles. Returns each board's reply after 1.5 s.",
        params: &[
            ("command", "string", "The command", true),
            ("consoles", "string", "Comma-separated names or numbers (empty: every connected console)", false),
        ],
        effect: Effect::Destructive,
    },
    Tool {
        name: "connect",
        description: "Connect a serial port to a console (uses the console's serial settings; baud overrides).",
        params: &[
            CONSOLE,
            ("port", "string", "The port, e.g. COM5", true),
            ("baud", "integer", "Optional baud", false),
        ],
        effect: Effect::Change,
    },
    Tool {
        name: "disconnect",
        description: "Disconnect a console's board (it will not auto-reconnect).",
        params: &[CONSOLE],
        effect: Effect::Destructive,
    },
    Tool {
        name: "find_speed",
        description: "Find the baud a connected board talks at, when its output is garbage. The open port listens at \
            the usual speeds (about 7 s at most; the port is not closed, so the board is not reset) and keeps the one \
            that reads as text. The board must be printing meanwhile.",
        params: &[CONSOLE],
        effect: Effect::Change,
    },
    Tool {
        name: "reset_board",
        description: "Reboot a board the way its connection profile does it (list_consoles shows it): DTR / RTS \
            on a USB-serial chip or the ESP32 USB-Serial/JTAG. On a USB CDC in the firmware (TinyUSB, RP2040) only \
            mode=boot works, by the 1200 baud touch (the port goes away and comes back as the bootloader); to restart \
            it, send the firmware's own command. Returns the output collected for wait_seconds.",
        params: &[
            CONSOLE,
            ("mode", "string", "run (normal reboot, default) or boot (bootloader / download mode)", false),
            ("wait_seconds", "number", "How long to collect the boot output (default 2)", false),
        ],
        effect: Effect::Destructive,
    },
    Tool {
        name: "get_crashes",
        description: "Decoded crash reports of a console (function, file and line when an .elf is loaded).",
        params: &[CONSOLE, ("last", "integer", "How many, the newest (default 1)", false)],
        effect: Effect::Read,
    },
    Tool {
        name: "bench_summary",
        description: "Every console's board since it was connected (or the counters were reset): uptime since the \
            last boot, boots by reset reason, crashes, brownouts, reconnects, lines and the last line.",
        params: &[],
        effect: Effect::Read,
    },
    Tool {
        name: "flash_firmware",
        description: "Flash firmware to a console's board (the console's chip profile is used). Single binary: \
            bin_path (+ optional address, default 0x10000 = app). Full flash: bootloader, partitions, app (required) \
            and otadata, filesystem (optional). Paths are on the machine running the app. The serial port \
            reconnects afterwards.",
        params: &[
            CONSOLE,
            ("bin_path", "string", "One .bin (single mode)", false),
            ("address", "string", "Its address (default 0x10000)", false),
            ("bootloader", "string", "Full flash: bootloader.bin", false),
            ("partitions", "string", "Full flash: partitions.bin", false),
            ("otadata", "string", "Full flash: ota_data_initial.bin (optional)", false),
            ("app", "string", "Full flash: the firmware .bin", false),
            ("filesystem", "string", "Full flash: littlefs / spiffs .bin (optional)", false),
            ("baud", "integer", "Flashing baud (default 921600)", false),
        ],
        effect: Effect::Destructive,
    },
    Tool {
        name: "session_log",
        description: "Start or stop saving a console's whole session to a file.",
        params: &[
            CONSOLE,
            ("action", "string", "start (default) | stop", false),
            ("path", "string", "Optional absolute .log/.txt path (default: the app's logs folder)", false),
        ],
        effect: Effect::Change,
    },
    Tool {
        name: "sequence",
        description: "Command sequences saved in a console (steps: send, wait, wait for a line; repeated). The app \
            runs them, so a run goes on by itself; it only sends text commands.",
        params: &[
            CONSOLE,
            ("action", "string", "list (default: the sequences and the current or last run) | run | stop", false),
            ("name", "string", "The sequence to run", false),
        ],
        effect: Effect::Destructive,
    },
    Tool {
        name: "clear_console",
        description: "Clear a console's buffer (for every viewer).",
        params: &[CONSOLE],
        effect: Effect::Destructive,
    },
    Tool {
        name: "add_console",
        description: "Add a console (optionally named, optionally from a saved preset).",
        params: &[("name", "string", "Its name", false), ("preset", "string", "A saved preset", false)],
        effect: Effect::Change,
    },
    Tool {
        name: "rename_console",
        description: "Rename a console.",
        params: &[CONSOLE, ("name", "string", "The new name", true)],
        effect: Effect::Change,
    },
];

const FLASH_SLOTS: [&str; 5] = ["bootloader", "partitions", "otadata", "app", "filesystem"];

pub fn tools_list() -> Value {
    let tools: Vec<Value> = TOOLS
        .iter()
        .map(|t| {
            let properties: Map<String, Value> =
                t.params.iter().map(|(n, ty, d, _)| (n.to_string(), json!({ "type": ty, "description": d }))).collect();
            let required: Vec<&str> = t.params.iter().filter(|p| p.3).map(|p| p.0).collect();
            let annotations = match t.effect {
                Effect::Read => json!({ "readOnlyHint": true }),
                Effect::Change => json!({ "readOnlyHint": false, "destructiveHint": false }),
                Effect::Destructive => json!({ "readOnlyHint": false, "destructiveHint": true }),
            };
            json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": { "type": "object", "properties": properties, "required": required },
                "annotations": annotations,
            })
        })
        .collect();
    json!({ "tools": tools })
}

/// What the server answers without the app's state: `initialize`, `ping`, `tools/list`
fn local_result(method: &str, params: &Value) -> Option<Value> {
    Some(match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "jann-terminal", "version": env!("JANN_VERSION") },
            "instructions": INSTRUCTIONS,
        }),
        "ping" => json!({}),
        "tools/list" => tools_list(),
        _ => return None,
    })
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: Value, code: i64, msg: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } })
}

/// A tool's answer: text, flagged when it is an error so the model sees it as one
fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

// ── POST /mcp ──

pub async fn endpoint(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        return Json(rpc_error(Value::Null, -32700, "parse error")).into_response();
    };
    if !msg.is_object() {
        return Json(rpc_error(Value::Null, -32600, "batches are not supported")).into_response();
    }
    // notifications and the client's answers get no reply
    let (Some(id), Some(method)) = (msg.get("id").cloned(), msg.get("method").and_then(Value::as_str)) else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    if let Some(r) = local_result(method, &params) {
        return Json(rpc_result(id, r)).into_response();
    }
    if method != "tools/call" {
        return Json(rpc_error(id, -32601, &format!("unknown method: {method}"))).into_response();
    }
    let api = Api { app, peer, auth: headers.get(header::AUTHORIZATION).cloned() };
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default();
    let result = match call(&api, name, &args).await {
        Ok(text) => tool_result(text, false),
        Err(e) => tool_result(format!("Error: {e}"), true),
    };
    Json(rpc_result(id, result)).into_response()
}

// ── the app's API, in process ──

struct Api {
    app: Arc<App>,
    peer: SocketAddr,
    auth: Option<HeaderValue>,
}

/// Percent-encoding for a query value or a path segment
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

type R<T> = Result<T, String>;

impl Api {
    async fn req(
        &self,
        method: Method,
        path: &str,
        params: &[(&str, String)],
        body: Option<(String, Vec<u8>)>,
    ) -> R<Value> {
        let mut uri = path.to_string();
        if !params.is_empty() {
            uri.push('?');
            uri.push_str(&params.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&"));
        }
        let mut b = Request::builder().method(method).uri(uri).header(header::USER_AGENT, "jann-mcp");
        if let Some(a) = &self.auth {
            b = b.header(header::AUTHORIZATION, a.clone());
        }
        let body = match body {
            Some((ctype, data)) => {
                b = b.header(header::CONTENT_TYPE, ctype);
                Body::from(data)
            }
            None => Body::empty(),
        };
        let mut req = b.body(body).map_err(|e| e.to_string())?;
        req.extensions_mut().insert(ConnectInfo(self.peer));
        let res = crate::server::router(self.app.clone()).oneshot(req).await.unwrap_or_else(|e| match e {});
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.map_err(|e| e.to_string())?;
        let v: Value =
            if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
        if !status.is_success() {
            return Err(v.get("msg").and_then(Value::as_str).map(str::to_string).unwrap_or(format!("HTTP {status}")));
        }
        Ok(v)
    }

    async fn get(&self, path: &str, params: &[(&str, String)]) -> R<Value> {
        self.req(Method::GET, path, params, None).await
    }

    /// A POST whose `{"ok": false, "msg"}` becomes the error
    async fn post(&self, path: &str, params: &[(&str, String)]) -> R<Value> {
        ok_or_msg(self.req(Method::POST, path, params, None).await?)
    }
}

fn ok_or_msg(v: Value) -> R<Value> {
    if v.get("ok") == Some(&Value::Bool(false)) {
        return Err(v.get("msg").and_then(Value::as_str).unwrap_or("request failed").to_string());
    }
    Ok(v)
}

// ── consoles ──

#[derive(Clone, Debug)]
struct Console {
    number: usize,
    id: i64,
    name: String,
    port: Option<String>,
    connected: bool,
    reconnecting: bool,
    flashing: bool,
    baud: Option<i64>,
    chip: String,
    /// The open port's connection profile (DTR / RTS, RESET / BOOT)
    link: Option<String>,
    log: Option<String>,
    elf: Option<String>,
    sequences: Vec<Value>,
    seq_run: Value,
}

fn text_of(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

impl Api {
    async fn consoles(&self) -> R<Vec<Console>> {
        let state = self.get("/api/state", &[]).await?;
        let setup = self.get("/api/setup", &[]).await?;
        let slots = state["slots"].as_array().cloned().unwrap_or_default();
        Ok(slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let id = s["slot"].as_i64().unwrap_or(0);
                let su = &setup[id.to_string()];
                Console {
                    number: i + 1,
                    id,
                    name: text_of(&s["label"]).unwrap_or(format!("B{}", id + 1)),
                    port: text_of(&s["port"]),
                    connected: s["connected"].as_bool().unwrap_or(false),
                    reconnecting: s["reconnecting"].as_bool().unwrap_or(false),
                    flashing: s["flashing"].as_bool().unwrap_or(false),
                    baud: s["baud"].as_i64().or(su["serial"]["baud"].as_i64()),
                    chip: text_of(&su["chip"]["id"]).unwrap_or("esp32".into()),
                    link: text_of(&s["link"]["name"]),
                    log: text_of(&s["recording"]),
                    elf: text_of(&s["elf"]["name"]),
                    sequences: su["seq"]["list"].as_array().cloned().unwrap_or_default(),
                    seq_run: s["seq"].clone(),
                }
            })
            .collect())
    }

    /// A console by name, tab number, #id or port
    async fn console(&self, r: &str) -> R<Console> {
        let cs = self.consoles().await?;
        let r = r.trim();
        let low = r.to_lowercase();
        let hit: Vec<&Console> = if let Some(id) = r.strip_prefix('#').and_then(|n| n.parse::<i64>().ok()) {
            cs.iter().filter(|c| c.id == id).collect()
        } else if let Ok(n) = r.parse::<usize>() {
            cs.iter().filter(|c| c.number == n).collect()
        } else {
            let by = |f: &dyn Fn(&Console) -> bool| cs.iter().filter(|c| f(c)).collect::<Vec<_>>();
            let port = low.trim_start_matches("/dev/");
            let mut h = by(&|c| c.name.to_lowercase() == low);
            if h.is_empty() {
                h = by(&|c| c.port.as_deref().is_some_and(|p| p.to_lowercase() == port));
            }
            if h.is_empty() {
                h = by(&|c| c.name.to_lowercase().contains(&low));
            }
            h
        };
        match hit.as_slice() {
            [c] => Ok((*c).clone()),
            [] => Err(format!(
                "no console '{r}'. Consoles: {}",
                cs.iter().map(|c| format!("{}:{}", c.number, c.name)).collect::<Vec<_>>().join(", ")
            )),
            many => Err(format!(
                "'{r}' matches several consoles: {}",
                many.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    /// The URL segment of a console's connected port
    fn port_of(c: &Console) -> R<String> {
        match (&c.port, c.connected) {
            (Some(p), true) => Ok(enc(p)),
            _ => Err(format!("console '{}' has no board connected", c.name)),
        }
    }

    /// The buffered lines (seq, time, text without colors) after `since`, the last `limit` of them (0 = all)
    async fn rows(&self, port: &str, since: i64, limit: usize) -> R<Vec<(u64, String, String)>> {
        let v = self
            .get(
                &format!("/api/ports/{}/buffer", enc(port)),
                &[("since", since.to_string()), ("limit", limit.to_string())],
            )
            .await?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .map(|r| {
                        let text = util::strip_ansi(r["line"].as_str().unwrap_or("")).into_owned();
                        (r["seq"].as_u64().unwrap_or(0), r["ts"].as_str().unwrap_or("").to_string(), text)
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn last_seq(&self, c: &Console) -> R<i64> {
        Self::port_of(c)?;
        let rows = self.rows(c.port.as_deref().unwrap_or(""), -1, 1).await?;
        Ok(rows.last().map(|r| r.0 as i64).unwrap_or(0))
    }

    /// The lines after `since` for up to `seconds`; stops early when `until` matches (then true)
    async fn collect(&self, c: &Console, since: i64, seconds: f64, until: Option<&Regex>) -> R<(Vec<String>, bool)> {
        let port = c.port.clone().unwrap_or_default();
        let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        let (mut got, mut last) = (vec![], since);
        loop {
            for (seq, _, text) in self.rows(&port, last, 0).await? {
                last = seq as i64;
                let hit = until.is_some_and(|rx| rx.is_match(&text).unwrap_or(false));
                got.push(text);
                if hit {
                    return Ok((got, true));
                }
            }
            if Instant::now() >= end {
                return Ok((got, false));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

fn regex(pattern: &str) -> R<Regex> {
    Regex::new(&format!("(?i){pattern}")).map_err(|e| format!("invalid regex: {e}"))
}

// ── arguments ──

fn arg<'a>(a: &'a Map<String, Value>, k: &str) -> &'a str {
    a.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

fn arg_f(a: &Map<String, Value>, k: &str, default: f64) -> f64 {
    match a.get(k) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
        _ => default,
    }
}

fn arg_i(a: &Map<String, Value>, k: &str, default: i64) -> i64 {
    arg_f(a, k, default as f64) as i64
}

fn need<'a>(a: &'a Map<String, Value>, k: &str) -> R<&'a str> {
    let v = arg(a, k);
    if v.is_empty() { Err(format!("missing '{k}'")) } else { Ok(v) }
}

// ── the tools ──

async fn call(api: &Api, name: &str, a: &Map<String, Value>) -> R<String> {
    match name {
        "list_consoles" => {
            let cs = api.consoles().await?;
            Ok(if cs.is_empty() {
                "No consoles.".into()
            } else {
                cs.iter().map(fmt_console).collect::<Vec<_>>().join("\n")
            })
        }
        "list_ports" => {
            let ps = api.get("/api/ports/scan", &[]).await?;
            let lines: Vec<String> = ps
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|p| {
                            let used = if p["connected"].as_bool() == Some(true) { " (in use)" } else { "" };
                            format!(
                                "{} - {}{used}",
                                p["device"].as_str().unwrap_or(""),
                                p["description"].as_str().unwrap_or("")
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(if lines.is_empty() { "No serial ports found.".into() } else { lines.join("\n") })
        }
        "read_output" => {
            let c = api.console(need(a, "console")?).await?;
            let n = arg_i(a, "lines", 50).clamp(1, 2000) as usize;
            let since = arg_i(a, "since_seq", -1);
            let pattern = arg(a, "pattern");
            let Some(port) = &c.port else { return Ok(format!("[{}] no lines.", c.name)) };
            let mut rows = api.rows(port, since.max(-1), if pattern.is_empty() { n } else { 0 }).await?;
            if !pattern.is_empty() {
                let rx = regex(pattern)?;
                rows.retain(|r| rx.is_match(&r.2).unwrap_or(false));
                rows = rows.split_off(rows.len().saturating_sub(n));
            }
            let Some(last) = rows.last() else { return Ok(format!("[{}] no lines.", c.name)) };
            let body: Vec<String> = rows.iter().map(|(_, ts, t)| format!("{ts} {t}")).collect();
            Ok(format!("[{}] {} line(s), last seq {}:\n{}", c.name, rows.len(), last.0, body.join("\n")))
        }
        "send_command" => {
            let c = api.console(need(a, "console")?).await?;
            let command = a.get("command").and_then(Value::as_str).ok_or("missing 'command'")?;
            let wait = arg_f(a, "wait_seconds", 1.5);
            let until = arg(a, "until_pattern");
            let rx = if until.is_empty() { None } else { Some(regex(until)?) };
            let since = api.last_seq(&c).await?;
            let mut params = vec![("cmd", command.to_string()), ("origin", "mcp".to_string())];
            if !arg(a, "line_ending").is_empty() {
                params.push(("line_ending", arg(a, "line_ending").to_string()));
            }
            api.post(&format!("/api/ports/{}/send", Api::port_of(&c)?), &params).await?;
            let (got, hit) = if wait <= 0.0 && rx.is_none() {
                (vec![], false)
            } else {
                api.collect(&c, since, if rx.is_some() { wait } else { wait.max(0.1) }, rx.as_ref()).await?
            };
            let mut head = format!("[{}] sent: {command}", c.name);
            if rx.is_some() {
                head += &if hit { " - pattern matched".to_string() } else { format!(" - pattern NOT seen in {wait}s") };
            }
            Ok(format!("{head}\n{}", if got.is_empty() { "(no output)".into() } else { got.join("\n") }))
        }
        "wait_for" => {
            let c = api.console(need(a, "console")?).await?;
            let pattern = need(a, "pattern")?;
            let timeout = arg_f(a, "timeout_seconds", 10.0);
            let rx = regex(pattern)?;
            let since = api.last_seq(&c).await?;
            let (got, hit) = api.collect(&c, since, timeout, Some(&rx)).await?;
            let head = if hit {
                format!("[{}] matched after {} line(s):", c.name, got.len())
            } else {
                format!("[{}] '{pattern}' not seen in {timeout}s; {} line(s):", c.name, got.len())
            };
            Ok(format!("{head}\n{}", got[got.len().saturating_sub(200)..].join("\n")))
        }
        "broadcast" => {
            let command = a.get("command").and_then(Value::as_str).ok_or("missing 'command'")?;
            let list = arg(a, "consoles");
            let targets = if list.is_empty() {
                api.consoles().await?.into_iter().filter(|c| c.connected).collect()
            } else {
                let mut t = vec![];
                for r in list.split(',').filter(|x| !x.trim().is_empty()) {
                    t.push(api.console(r).await?);
                }
                t
            };
            if targets.is_empty() {
                return Ok("No connected consoles.".into());
            }
            let mut starts = std::collections::HashMap::new();
            for c in targets.iter().filter(|c| c.connected) {
                starts.insert(c.id, api.last_seq(c).await?);
            }
            for c in targets.iter().filter(|c| c.connected) {
                let params = [("cmd", command.to_string()), ("origin", "mcp".to_string())];
                api.post(&format!("/api/ports/{}/send", Api::port_of(c)?), &params).await?;
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let mut out = vec![];
            for c in &targets {
                let Some(&since) = starts.get(&c.id) else {
                    out.push(format!("[{}] skipped (not connected)", c.name));
                    continue;
                };
                let (got, _) = api.collect(c, since, 0.0, None).await?;
                out.push(format!(
                    "[{}]\n{}",
                    c.name,
                    if got.is_empty() { "(no output)".into() } else { got.join("\n") }
                ));
            }
            Ok(out.join("\n\n"))
        }
        "connect" => {
            let c = api.console(need(a, "console")?).await?;
            let port = need(a, "port")?.trim_start_matches("/dev/").to_string();
            let setup = api.get("/api/setup", &[]).await?;
            let ser = &setup[c.id.to_string()]["serial"];
            let baud = Some(arg_i(a, "baud", 0)).filter(|b| *b > 0).or(ser["baud"].as_i64()).unwrap_or(115200);
            let params = [
                ("slot", c.id.to_string()),
                ("baud", baud.to_string()),
                ("bytesize", ser["bytesize"].as_i64().unwrap_or(8).to_string()),
                ("parity", ser["parity"].as_str().unwrap_or("N").to_string()),
                ("stopbits", ser["stopbits"].as_f64().unwrap_or(1.0).to_string()),
                ("flow", ser["flow"].as_str().unwrap_or("none").to_string()),
            ];
            api.post(&format!("/api/ports/{}/connect", enc(&port)), &params).await?;
            Ok(fmt_console(&api.console(&format!("#{}", c.id)).await?))
        }
        "disconnect" => {
            let c = api.console(need(a, "console")?).await?;
            let Some(port) = &c.port else { return Err(format!("console '{}' has no board", c.name)) };
            api.post(&format!("/api/ports/{}/disconnect", enc(port)), &[]).await?;
            Ok(format!("[{}] disconnected from {port}.", c.name))
        }
        "find_speed" => {
            let c = api.console(need(a, "console")?).await?;
            let d = api.req(Method::POST, &format!("/api/ports/{}/autobaud", Api::port_of(&c)?), &[], None).await?;
            Ok(if d["ok"].as_bool() == Some(true) {
                format!("[{}] speed found: {} baud (kept).", c.name, d["baud"])
            } else {
                format!(
                    "[{}] speed not found: {}. It stays at {}.",
                    c.name,
                    d["msg"].as_str().unwrap_or("?"),
                    d["baud"]
                )
            })
        }
        "reset_board" => {
            let c = api.console(need(a, "console")?).await?;
            let mode = if arg(a, "mode") == "boot" { "boot" } else { "run" };
            let since = api.last_seq(&c).await?;
            api.post(&format!("/api/ports/{}/reset", Api::port_of(&c)?), &[("mode", mode.to_string())]).await?;
            let (got, _) = api.collect(&c, since, arg_f(a, "wait_seconds", 2.0), None).await?;
            Ok(format!("[{}] reset ({mode}).\n{}", c.name, got[got.len().saturating_sub(100)..].join("\n")))
        }
        "get_crashes" => {
            let c = api.console(need(a, "console")?).await?;
            let rs = match &c.port {
                Some(p) => api
                    .get(&format!("/api/ports/{}/crashes", enc(p)), &[])
                    .await?
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
                None => vec![],
            };
            if rs.is_empty() {
                return Ok(format!("[{}] no crash reports.", c.name));
            }
            let last = (arg_i(a, "last", 1).max(1) as usize).min(rs.len());
            let shown: Vec<String> = rs[rs.len() - last..].iter().map(fmt_crash).collect();
            Ok(format!("[{}] {} crash report(s), showing {last}:\n\n{}", c.name, rs.len(), shown.join("\n\n")))
        }
        "bench_summary" => Ok(fmt_bench(&api.get("/api/bench", &[]).await?)),
        "flash_firmware" => flash(api, a).await,
        "session_log" => {
            let c = api.console(need(a, "console")?).await?;
            if arg(a, "action") == "stop" {
                let d = api.post(&format!("/api/slots/{}/log/stop", c.id), &[]).await?;
                return Ok(format!("[{}] log stopped: {}", c.name, d["path"].as_str().unwrap_or("")));
            }
            let name = format!("{}{}", util::safe_name(&c.name, ".-"), util::now_fmt("_%Y%m%d-%H%M%S"));
            let params = [("path", arg(a, "path").to_string()), ("name", name)];
            let d = api.post(&format!("/api/slots/{}/log/start", c.id), &params).await?;
            Ok(format!("[{}] logging to {}", c.name, d["path"].as_str().unwrap_or("")))
        }
        "sequence" => {
            let c = api.console(need(a, "console")?).await?;
            match arg(a, "action") {
                "run" => {
                    let name = arg(a, "name");
                    if name.is_empty() {
                        return Err("give the sequence's name (action=list shows them).".into());
                    }
                    api.post(&format!("/api/slots/{}/seq/run", c.id), &[("name", name.to_string())]).await?;
                    Ok(format!("[{}] sequence \"{name}\" started. action=list shows its progress.", c.name))
                }
                "stop" => {
                    api.post(&format!("/api/slots/{}/seq/stop", c.id), &[]).await?;
                    Ok(format!("[{}] stop asked.", c.name))
                }
                _ => Ok(fmt_sequences(&c)),
            }
        }
        "clear_console" => {
            let c = api.console(need(a, "console")?).await?;
            api.post(&format!("/api/ports/{}/clear", Api::port_of(&c)?), &[]).await?;
            Ok(format!("[{}] cleared.", c.name))
        }
        "add_console" => {
            let preset = arg(a, "preset");
            let params: Vec<(&str, String)> =
                if preset.is_empty() { vec![] } else { vec![("preset", preset.to_string())] };
            let d = api.post("/api/consoles", &params).await?;
            let id = d["id"].as_i64().ok_or("no console id")?;
            if !arg(a, "name").is_empty() {
                api.post(&format!("/api/slots/{id}/label"), &[("label", arg(a, "name").to_string())]).await?;
            }
            Ok(fmt_console(&api.console(&format!("#{id}")).await?))
        }
        "rename_console" => {
            let c = api.console(need(a, "console")?).await?;
            api.post(&format!("/api/slots/{}/label", c.id), &[("label", need(a, "name")?.to_string())]).await?;
            Ok(fmt_console(&api.console(&format!("#{}", c.id)).await?))
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

/// flash_firmware: the .bin files are read where the app runs, uploaded in process, then the job is followed
async fn flash(api: &Api, a: &Map<String, Value>) -> R<String> {
    let c = api.console(need(a, "console")?).await?;
    let port = Api::port_of(&c)?;
    let bin = arg(a, "bin_path");
    let full: Vec<(&str, &str)> = FLASH_SLOTS.iter().map(|k| (*k, arg(a, k))).filter(|(_, v)| !v.is_empty()).collect();
    let mut params = vec![("chip", c.chip.clone()), ("baud", arg_i(a, "baud", 921600).to_string())];
    let files: Vec<(&str, &str)> = match (bin.is_empty(), full.is_empty()) {
        (false, false) => return Err("give either bin_path (single) or the full-flash files, not both.".into()),
        (true, true) => return Err("nothing to flash.".into()),
        (false, true) => {
            params.push(("mode", "single".into()));
            if !arg(a, "address").is_empty() {
                params.push(("single_addr", arg(a, "address").to_string()));
            }
            vec![("file", bin)]
        }
        (true, false) => {
            params.push(("mode", "full".into()));
            full
        }
    };
    let boundary = format!("jann{:x}", util::epoch_ms(std::time::SystemTime::now()));
    let mut body = Vec::new();
    for (field, path) in files {
        let data = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        let fname = std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("firmware.bin");
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{fname}\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend(data);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{boundary}--\r\n").as_bytes());
    let ctype = format!("multipart/form-data; boundary={boundary}");
    ok_or_msg(api.req(Method::POST, &format!("/api/ports/{port}/flash"), &params, Some((ctype, body))).await?)?;
    let end = Instant::now() + Duration::from_secs(300);
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let st = api.get(&format!("/api/ports/{port}/flash/status"), &[]).await?;
        if st["running"].as_bool() != Some(true) && !st["success"].is_null() {
            let out: String =
                st["output"].as_array().map(|o| o.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let lines: Vec<&str> = out.trim().lines().collect();
            let ok = st["success"].as_bool() == Some(true);
            return Ok(format!(
                "[{}] flash {}.\n{}",
                c.name,
                if ok { "SUCCEEDED" } else { "FAILED" },
                lines[lines.len().saturating_sub(25)..].join("\n")
            ));
        }
    }
    Err("flash did not finish in time".into())
}

// ── text for the model ──

fn fmt_console(c: &Console) -> String {
    let st = if c.flashing {
        "flashing"
    } else if c.connected {
        "connected"
    } else if c.reconnecting {
        "reconnecting"
    } else {
        "no board"
    };
    let port = match &c.port {
        Some(p) => format!(" {p} @ {}", c.baud.map(|b| b.to_string()).unwrap_or("?".into())),
        None => String::new(),
    };
    let mut extra = String::new();
    if let Some(l) = &c.link {
        extra += &format!(", connection: {l}");
    }
    if let Some(l) = &c.log {
        extra += &format!(", log: {l}");
    }
    if let Some(e) = &c.elf {
        extra += &format!(", elf: {e}");
    }
    if c.seq_run["running"].as_bool() == Some(true) {
        extra += &format!(", sequence running: {}", c.seq_run["name"].as_str().unwrap_or(""));
    }
    format!("{}. {} (#{}, {}) - {st}{port}{extra}", c.number, c.name, c.id, c.chip)
}

fn fmt_step(s: &Value) -> String {
    match s["kind"].as_str() {
        Some("send") => format!("send {}", s["cmd"].as_str().filter(|c| !c.is_empty()).unwrap_or("(empty line)")),
        Some("wait") => format!("wait {} ms", s["ms"]),
        _ => format!(
            "wait for \"{}\"{} within {} ms",
            s["pattern"].as_str().unwrap_or(""),
            if s["regex"].as_bool() == Some(true) { " (regex)" } else { "" },
            s["timeout"]
        ),
    }
}

fn fmt_seq_run(r: &Value) -> String {
    if r.is_null() {
        return "no run yet".into();
    }
    let of = if r["repeat"].as_i64().unwrap_or(0) > 0 { format!(" of {}", r["repeat"]) } else { String::new() };
    let fails = if r["fails"].as_i64().unwrap_or(0) > 0 { format!(", {} failed", r["fails"]) } else { String::new() };
    let name = r["name"].as_str().unwrap_or("");
    if r["running"].as_bool() == Some(true) {
        return format!(
            "RUNNING \"{name}\": pass {}{of}, step {}/{}: {}{fails}",
            r["pass"],
            r["step"],
            r["steps"],
            r["label"].as_str().unwrap_or("")
        );
    }
    format!("last run \"{name}\": {} (pass {}{of}{fails})", r["result"].as_str().unwrap_or(""), r["pass"])
}

fn fmt_sequences(c: &Console) -> String {
    let mut out = vec![format!("[{}] {}", c.name, fmt_seq_run(&c.seq_run))];
    for q in &c.sequences {
        let rep =
            if q["repeat"].as_i64().unwrap_or(0) > 0 { format!("x{}", q["repeat"]) } else { "until stopped".into() };
        let stop =
            if q["stopOnFail"].as_bool() != Some(false) { "stops on a failure" } else { "goes on after a failure" };
        let steps: Vec<String> = q["steps"].as_array().map(|s| s.iter().map(fmt_step).collect()).unwrap_or_default();
        out.push(format!("- {} ({rep}, {stop}): {}", q["name"].as_str().unwrap_or(""), steps.join(", then ")));
    }
    if out.len() == 1 {
        out.push("No sequences saved in this console (they are made in the app: settings > SEQ).".into());
    }
    out.join("\n")
}

fn dur(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    let (d, h, m, sec) = (s / 86400, s % 86400 / 3600, s % 3600 / 60, s % 60);
    let days = if d > 0 { format!("{d} d ") } else { String::new() };
    if h > 0 || d > 0 { format!("{days}{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") }
}

fn fmt_bench(data: &Value) -> String {
    let now = data["now"].as_i64().unwrap_or(0);
    let mut out = vec![];
    for (i, b) in data["boards"].as_array().cloned().unwrap_or_default().iter().enumerate() {
        let name = b["name"].as_str().unwrap_or("");
        let st = &b["stats"];
        if st.is_null() {
            out.push(format!("{}. {name} - no board", i + 1));
            continue;
        }
        let connected = b["connected"].as_bool() == Some(true);
        let state = if connected {
            "connected"
        } else if b["reconnecting"].as_bool() == Some(true) {
            "reconnecting"
        } else {
            "disconnected"
        };
        let since = st["since"].as_i64().unwrap_or(now);
        let up = match (connected, st["last_boot"].as_i64()) {
            (false, _) => String::new(),
            (true, Some(boot)) if boot > 0 => format!(", up {} since the last boot", dur(now - boot)),
            (true, _) => format!(", up {} since connected", dur(now - since)),
        };
        out.push(format!("{}. {name} ({}) - {state}{up}", i + 1, b["port"].as_str().unwrap_or("")));
        let mut reasons: Vec<(String, i64)> = st["reasons"]
            .as_object()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(0))).collect())
            .unwrap_or_default();
        reasons.sort_by_key(|r| std::cmp::Reverse(r.1));
        let reasons = reasons.iter().map(|(k, n)| format!("{k} x{n}")).collect::<Vec<_>>().join(", ");
        out.push(format!(
            "   boots {}{}, crashes {}, brownouts {}, reconnects {}, lines {}, counting for {}",
            st["boots"],
            if reasons.is_empty() { String::new() } else { format!(" ({reasons})") },
            st["crashes"],
            st["brownouts"],
            st["reconnects"],
            st["lines"],
            dur(now - since)
        ));
        if let Some(t) = st["last_line"]["t"].as_i64() {
            let ago = now - t;
            let when = if ago >= 2000 { format!("{} ago", dur(ago)) } else { "just now".into() };
            out.push(format!("   last line ({when}): {}", st["last_line"]["text"].as_str().unwrap_or("")));
        }
    }
    if out.is_empty() { "No consoles.".into() } else { out.join("\n") }
}

fn fmt_crash(r: &Value) -> String {
    let fault = r["fault_addr"].as_str().map(|f| format!(", fault {f}")).unwrap_or_default();
    let mut out =
        vec![format!("{} - {}{fault}", r["time"].as_str().unwrap_or(""), r["reason"].as_str().unwrap_or("crash"))];
    if r["elf_match"].as_bool() == Some(false) {
        out.push("WARNING: the loaded .elf does not match the crashed firmware".into());
    }
    if r["elf"].is_null() || r["elf"] == json!(false) || r["elf"] == json!("") {
        out.push("(no .elf loaded: addresses only)".into());
    }
    for f in r["frames"].as_array().cloned().unwrap_or_default() {
        let file = f["file"].as_str().map(|file| format!(" at {file}:{}", f["line"])).unwrap_or_default();
        out.push(format!(
            "  {:>4} {}  {}{file}",
            f["kind"].as_str().unwrap_or(""),
            f["addr"].as_str().unwrap_or(""),
            f["func"].as_str().unwrap_or("??")
        ));
    }
    out.join("\n")
}

// ── the stdio bridge (--mcp) ──

/// `JANN-Terminal --mcp`: JSON-RPC over stdin / stdout, one message per line. Nothing else may be written to
/// stdout. Each tools/call runs on its own thread, so a long flash doesn't hold back the client's pings.
pub fn run_bridge() {
    let url = std::env::var("JANN_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or(DEFAULT_URL.into());
    let url = Arc::new(url.trim().trim_end_matches('/').to_string());
    let pin = std::env::var("JANN_PIN").ok().filter(|p| !p.is_empty());
    let token: Arc<parking_lot::Mutex<Option<String>>> = Arc::default();
    let out = Arc::new(parking_lot::Mutex::new(std::io::stdout()));
    let say = |out: &parking_lot::Mutex<std::io::Stdout>, v: &Value| {
        let mut o = out.lock();
        let _ = writeln!(o, "{v}");
        let _ = o.flush();
    };
    let mut pending = vec![];
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            say(&out, &rpc_error(Value::Null, -32700, "parse error"));
            continue;
        };
        let (Some(id), Some(method)) = (msg.get("id").cloned(), msg.get("method").and_then(Value::as_str)) else {
            continue;
        };
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        if let Some(r) = local_result(method, &params) {
            say(&out, &rpc_result(id, r));
            continue;
        }
        let (url, pin, token, out) = (url.clone(), pin.clone(), token.clone(), out.clone());
        let tool = method == "tools/call";
        pending.retain(|h: &std::thread::JoinHandle<()>| !h.is_finished());
        pending.push(std::thread::spawn(move || {
            let reply = forward(&url, pin.as_deref(), &token, line.as_bytes()).unwrap_or_else(|e| {
                if tool { rpc_result(id, tool_result(format!("Error: {e}"), true)) } else { rpc_error(id, -32603, &e) }
            });
            say(&out, &reply);
        }));
    }
    // the client closed stdin: the calls under way still answer
    for h in pending {
        let _ = h.join();
    }
}

/// One message to the app's /mcp; signs in with the PIN when the app asks for it
fn forward(url: &str, pin: Option<&str>, token: &parking_lot::Mutex<Option<String>>, body: &[u8]) -> R<Value> {
    for attempt in 0..2 {
        let t = token.lock().clone();
        let (status, data) = http_post(url, "/mcp", body, t.as_deref())
            .map_err(|e| format!("JANN Terminal is not reachable at {url} ({e}). Is the app open?"))?;
        if status == 401 && attempt == 0 {
            let Some(pin) = pin else { return Err("JANN Terminal asks for a PIN: set JANN_PIN".into()) };
            let login = json!({ "pin": pin }).to_string();
            let (st, d) = http_post(url, "/api/auth/login", login.as_bytes(), None).map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_slice(&d).unwrap_or(Value::Null);
            if st != 200 || v["token"].as_str().is_none() {
                return Err(format!("PIN not accepted: {}", v["msg"].as_str().unwrap_or("?")));
            }
            *token.lock() = v["token"].as_str().map(str::to_string);
            continue;
        }
        return serde_json::from_slice(&data).map_err(|_| format!("unexpected answer from {url} (HTTP {status})"));
    }
    Err("PIN not accepted".into())
}

/// A minimal HTTP/1.1 POST (the app speaks plain HTTP, on this machine or the network): status and body
fn http_post(url: &str, path: &str, body: &[u8], token: Option<&str>) -> std::io::Result<(u16, Vec<u8>)> {
    let rest = url.strip_prefix("http://").ok_or_else(|| std::io::Error::other("JANN_URL must start with http://"))?;
    let (host, base) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{}", p.trim_end_matches('/'))),
        None => (rest, String::new()),
    };
    let with_port = host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    let target = if with_port { host.to_string() } else { format!("{host}:80") };
    let addr = target.to_socket_addrs()?.next().ok_or_else(|| std::io::Error::other("unknown host"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    // a flash can take minutes
    stream.set_read_timeout(Some(Duration::from_secs(900)))?;
    let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
    let head = format!(
        "POST {base}{path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: jann-mcp\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n{auth}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| std::io::Error::other("bad answer"))?;
    let head = String::from_utf8_lossy(&raw[..split]).to_lowercase();
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body = raw[split + 4..].to_vec();
    let body = if head.contains("transfer-encoding: chunked") { dechunk(&body) } else { body };
    Ok((status, body))
}

fn dechunk(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = data.windows(2).position(|w| w == b"\r\n") {
        let size_txt = String::from_utf8_lossy(&data[..eol]);
        let Ok(size) = usize::from_str_radix(size_txt.split(';').next().unwrap_or("").trim(), 16) else { break };
        let start = eol + 2;
        if size == 0 || start + size > data.len() {
            break;
        }
        out.extend_from_slice(&data[start..start + size]);
        data = &data[(start + size + 2).min(data.len())..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_valid_schema() {
        let list = tools_list();
        let tools = list["tools"].as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), TOOLS.len(), "tool names are unique");
        for t in tools {
            let schema = &t["inputSchema"];
            assert_eq!(schema["type"], "object");
            for r in schema["required"].as_array().unwrap() {
                assert!(schema["properties"].get(r.as_str().unwrap()).is_some());
            }
        }
        let flash = tools.iter().find(|t| t["name"] == "flash_firmware").unwrap();
        assert_eq!(flash["annotations"]["destructiveHint"], true);
        let read = tools.iter().find(|t| t["name"] == "read_output").unwrap();
        assert_eq!(read["annotations"]["readOnlyHint"], true);
    }

    #[test]
    fn local_answers() {
        let init = local_result("initialize", &json!({ "protocolVersion": "2025-03-26" })).unwrap();
        assert_eq!(init["protocolVersion"], "2025-03-26");
        assert_eq!(init["serverInfo"]["name"], "jann-terminal");
        assert!(init["capabilities"]["tools"].is_object());
        assert_eq!(local_result("initialize", &json!({})).unwrap()["protocolVersion"], PROTOCOL);
        assert_eq!(local_result("ping", &json!({})).unwrap(), json!({}));
        assert!(local_result("tools/call", &json!({})).is_none());
    }

    #[test]
    fn text_helpers() {
        assert_eq!(enc("COM5"), "COM5");
        assert_eq!(enc("a b/ñ"), "a%20b%2F%C3%B1");
        assert_eq!(dur(65_000), "1:05");
        assert_eq!(dur(3_725_000), "1:02:05");
        assert_eq!(dur(90_061_000), "1 d 1:01:01");
        assert_eq!(dechunk(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"), b"hello world");
    }
}
