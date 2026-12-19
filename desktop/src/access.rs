//! Who can open the app from the network, and who has it open.
//!
//! - Protection: off (anyone on the network, as before) or a PIN. This machine (loopback: the desktop window, a
//!   browser on the server itself) never needs it. With a PIN, every other request to the API or a WebSocket
//!   needs a session: a cookie set by `POST /api/auth/login` (pages), or `Authorization: Bearer <token>` (the
//!   CLI / MCP). Only hashes of the PIN and of the session tokens are kept (`access.json`). Wrong PINs lock that
//!   address for a while.
//! - Devices: the pages connected now (their `/ws/state`), and recent API clients (MCP, CLI, scripts).

use crate::state::{App, Slot};
use crate::util::{self, epoch_ms, write_atomic};
use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

pub const COOKIE: &str = "jann_session";
pub const PIN_MIN: usize = 4;
pub const PIN_MAX: usize = 32;
/// Wrong PINs allowed from one address before it waits
const FREE_TRIES: u32 = 5;
const LOCK_FIRST: Duration = Duration::from_secs(30);
const LOCK_MAX: Duration = Duration::from_secs(15 * 60);
/// An API client not heard from for this long leaves the device list
const API_IDLE: Duration = Duration::from_secs(120);
/// A session cookie lasts a year (signing out, a new PIN or "sign out" from another device end it before)
const COOKIE_AGE: u64 = 365 * 24 * 3600;

/// What the guard learned about a request, for the handlers
#[derive(Clone, Copy, Debug)]
pub struct Auth {
    /// From this machine: never asked for the PIN
    pub local: bool,
    /// The session it came with, if valid
    pub session: Option<u64>,
    pub ip: IpAddr,
}

struct Session {
    id: u64,
    /// sha256 of the token, hex
    hash: String,
    created: u64,
    ip: String,
    ua: String,
}

struct Fails {
    n: u32,
    until: Option<Instant>,
}

/// A page or an API client
pub struct Device {
    /// "page" (a browser tab or the desktop window) or "api" (MCP, CLI, scripts)
    pub kind: &'static str,
    pub ip: IpAddr,
    pub ua: String,
    pub local: bool,
    pub session: Option<u64>,
    /// Epoch ms
    pub since: u64,
    pub last: u64,
    last_seen: Instant,
    /// The console a page is looking at
    pub watching: Option<Slot>,
}

#[derive(Default)]
pub struct Access {
    salt: String,
    /// sha256(salt + PIN), hex; none = no protection
    pin: Option<String>,
    sessions: Vec<Session>,
    next_session: u64,
    fails: HashMap<IpAddr, Fails>,
    /// By id: pages use their state channel's client id, API clients get one from the app
    pub devices: BTreeMap<u64, Device>,
    api: HashMap<String, u64>,
}

fn sha_hex(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    // the OS's random source; without it, refuse to make a weak token
    getrandom::fill(&mut buf).expect("no random source");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_ms() -> u64 {
    epoch_ms(SystemTime::now())
}

/// "phone" / "browser" / "cli" / "api", and a short name: "Chrome on Android", "Python (MCP / CLI)"
pub fn describe(ua: &str) -> (&'static str, String) {
    if ua.starts_with("jann-mcp") || ua.starts_with("Python-urllib") {
        return ("cli", "MCP / CLI".into());
    }
    if !ua.contains("Mozilla/") {
        let name = ua.split(['/', ' ']).next().filter(|s| !s.is_empty()).unwrap_or("unknown");
        return ("api", format!("API ({name})"));
    }
    let browser = if ua.contains("Edg/") || ua.contains("EdgA/") {
        "Edge"
    } else if ua.contains("OPR/") {
        "Opera"
    } else if ua.contains("Firefox/") || ua.contains("FxiOS/") {
        "Firefox"
    } else if ua.contains("Chrome/") || ua.contains("CriOS/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else {
        "Browser"
    };
    let os = if ua.contains("Android") {
        "Android"
    } else if ua.contains("iPhone") {
        "iPhone"
    } else if ua.contains("iPad") {
        "iPad"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Mac OS X") {
        "macOS"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        ""
    };
    let mobile = ["Mobile", "Android", "iPhone", "iPad"].iter().any(|m| ua.contains(m));
    let label = if os.is_empty() { browser.to_string() } else { format!("{browser} on {os}") };
    (if mobile { "phone" } else { "browser" }, label)
}

impl Access {
    pub fn required(&self) -> bool {
        self.pin.is_some()
    }

    fn session_of(&self, token: &str) -> Option<u64> {
        let h = sha_hex(&[token]);
        self.sessions.iter().find(|s| s.hash == h).map(|s| s.id)
    }

    /// No protection, this machine, or a valid session
    pub fn allows(&self, local: bool, session: Option<u64>) -> bool {
        self.pin.is_none() || local || session.is_some_and(|id| self.sessions.iter().any(|s| s.id == id))
    }

    fn new_session(&mut self, ip: IpAddr, ua: &str) -> (u64, String) {
        let token = random_hex(32);
        self.next_session += 1;
        let id = self.next_session;
        self.sessions.push(Session {
            id,
            hash: sha_hex(&[&token]),
            created: now_ms(),
            ip: ip.to_string(),
            ua: ua.into(),
        });
        (id, token)
    }

    /// Wrong PINs: how long this address must still wait
    fn locked_for(&self, ip: IpAddr) -> Option<Duration> {
        let until = self.fails.get(&ip)?.until?;
        until.checked_duration_since(Instant::now())
    }

    fn failed(&mut self, ip: IpAddr) {
        let f = self.fails.entry(ip).or_insert(Fails { n: 0, until: None });
        f.n += 1;
        if f.n >= FREE_TRIES {
            let wait = LOCK_FIRST.saturating_mul(1 << (f.n - FREE_TRIES).min(10)).min(LOCK_MAX);
            f.until = Some(Instant::now() + wait);
        }
    }

    /// Check a PIN from `ip`: Ok, or why not
    pub fn check_pin(&mut self, ip: IpAddr, pin: &str) -> Result<(), String> {
        let Some(hash) = self.pin.clone() else { return Ok(()) };
        if let Some(wait) = self.locked_for(ip) {
            return Err(format!("too many wrong PINs: try again in {} s", wait.as_secs() + 1));
        }
        if sha_hex(&[&self.salt, pin]) == hash {
            self.fails.remove(&ip);
            Ok(())
        } else {
            self.failed(ip);
            Err("wrong PIN".into())
        }
    }

    /// A new PIN (None: no protection). Every session ends.
    pub fn set_pin(&mut self, pin: Option<&str>) {
        self.salt = random_hex(16);
        self.pin = pin.map(|p| sha_hex(&[&self.salt, p]));
        self.sessions.clear();
        self.fails.clear();
    }

    /// End sessions (all but `keep`, or only `only`)
    fn end_sessions(&mut self, only: Option<u64>, keep: Option<u64>) {
        self.sessions.retain(|s| Some(s.id) == keep || only.is_some_and(|o| o != s.id));
    }

    pub fn note_api(&mut self, app_id: impl FnOnce() -> u64, ip: IpAddr, ua: &str, local: bool, session: Option<u64>) {
        let key = format!("{ip}|{ua}");
        let now = now_ms();
        let id = *self.api.entry(key).or_insert_with(app_id);
        let d = self.devices.entry(id).or_insert_with(|| Device {
            kind: "api",
            ip,
            ua: ua.into(),
            local,
            session,
            since: now,
            last: now,
            last_seen: Instant::now(),
            watching: None,
        });
        d.last = now;
        d.last_seen = Instant::now();
        d.session = session;
    }

    pub fn add_page(&mut self, id: u64, auth: Auth, ua: &str) {
        let now = now_ms();
        self.devices.insert(
            id,
            Device {
                kind: "page",
                ip: auth.ip,
                ua: ua.into(),
                local: auth.local,
                session: auth.session,
                since: now,
                last: now,
                last_seen: Instant::now(),
                watching: None,
            },
        );
    }

    fn prune(&mut self) {
        let gone: Vec<u64> = self
            .devices
            .iter()
            .filter(|(_, d)| d.kind == "api" && d.last_seen.elapsed() > API_IDLE)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.devices.remove(&id);
            self.api.retain(|_, v| *v != id);
        }
    }

    pub fn sessions_json(&self) -> Vec<Value> {
        self.sessions
            .iter()
            .map(|s| json!({ "id": s.id, "created": s.created, "ip": s.ip, "device": describe(&s.ua).1 }))
            .collect()
    }

    // ── persistence (access.json: hashes only) ──

    fn to_json(&self) -> Value {
        json!({
            "salt": self.salt, "pin": self.pin, "next_session": self.next_session,
            "sessions": self.sessions.iter().map(|s| json!({
                "id": s.id, "hash": s.hash, "created": s.created, "ip": s.ip, "ua": s.ua,
            })).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let sessions = v["sessions"]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|s| {
                        Some(Session {
                            id: s["id"].as_u64()?,
                            hash: s["hash"].as_str()?.to_string(),
                            created: s["created"].as_u64().unwrap_or(0),
                            ip: s["ip"].as_str().unwrap_or("").into(),
                            ua: s["ua"].as_str().unwrap_or("").into(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            salt: v["salt"].as_str().unwrap_or("").into(),
            pin: v["pin"].as_str().filter(|p| !p.is_empty()).map(str::to_string),
            next_session: v["next_session"].as_u64().unwrap_or(0),
            sessions,
            ..Default::default()
        }
    }
}

impl App {
    pub fn access_load(&self) {
        let mut a = std::fs::read_to_string(self.paths.access_file())
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| Access::from_json(&v))
            .unwrap_or_default();
        // a headless server can be given its PIN at start
        if let Ok(pin) = std::env::var("JANN_PIN") {
            let pin = pin.trim().to_string();
            let same = a.pin.as_ref().is_some_and(|h| *h == sha_hex(&[&a.salt, &pin]));
            if pin.is_empty() {
                // JANN_PIN set but empty: leave the file's setting
            } else if !same {
                a.set_pin(Some(&pin));
                util::log("PIN set from JANN_PIN");
            }
        }
        *self.access.lock() = a;
        self.access_save();
    }

    pub fn access_save(&self) {
        let doc = self.access.lock().to_json();
        if let Err(e) = write_atomic(&self.paths.access_file(), doc.to_string()) {
            util::log(format!("access save error: {e}"));
        }
    }

    /// Close the sockets of the viewers that are no longer allowed (a new PIN, a session ended). They get
    /// `signed_out` first, so the page asks for the PIN.
    pub fn kick_unallowed(&self) {
        let access = self.access.lock();
        let ok = |c: &crate::state::Client| access.allows(c.auth.local, c.auth.session);
        let bye = json!({ "type": "signed_out" }).to_string();
        let mut s = self.s.lock();
        s.state_clients.retain(|c| {
            ok(c) || {
                let _ = c.tx.send(bye.clone());
                false
            }
        });
        for st in s.ports.values_mut() {
            st.clients.retain(|c| ok(c));
        }
    }
}

fn token_of(headers: &HeaderMap) -> Option<String> {
    if let Some(b) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(t) = b.strip_prefix("Bearer ")
    {
        return Some(t.trim().to_string());
    }
    let cookies = headers.get_all(header::COOKIE);
    for c in cookies.iter().filter_map(|v| v.to_str().ok()) {
        for part in c.split(';') {
            if let Some(t) = part.trim().strip_prefix(&format!("{COOKIE}=")) {
                return Some(t.to_string());
            }
        }
    }
    None
}

/// A request sent by a page of another site (its `Origin` is not this app). A browser always sends `Origin` on
/// those, so another website open in a browser on the network (or on this very machine, which needs no PIN)
/// can't drive the boards. No `Origin` (the CLI, curl) or a page on this machine (the dev server) is fine.
pub fn cross_site(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return false };
    let Some(o_host) = origin.split_once("://").map(|(_, h)| h.trim_end_matches('/')) else { return true };
    if headers.get(header::HOST).and_then(|v| v.to_str().ok()) == Some(o_host) {
        return false;
    }
    let name = match o_host.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => o_host,
    };
    !matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}

pub fn user_agent(headers: &HeaderMap) -> String {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("").chars().take(300).collect()
}

/// Every request: who it is, and with a PIN set, whether it may go on. The page itself (static files) and
/// `/api/auth` stay open, so a device without a session can show the PIN screen.
pub async fn guard(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let gated = path.starts_with("/api/") || path.starts_with("/ws/") || path.starts_with("/__demo") || path == "/mcp";
    let open = path == "/api/auth" || path.starts_with("/api/auth/");
    let local = peer.ip().is_loopback();
    let ua = user_agent(req.headers());
    let token = token_of(req.headers());
    let (allowed, session) = {
        let mut a = app.access.lock();
        let session = token.as_deref().and_then(|t| a.session_of(t));
        let allowed = a.allows(local, session);
        if allowed && path.starts_with("/api/") && !ua.contains("Mozilla/") {
            a.note_api(|| app.next_id(), peer.ip(), &ua, local, session);
        }
        (allowed, session)
    };
    if gated && cross_site(req.headers()) {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "msg": "request from another site refused" })))
            .into_response();
    }
    if gated && !open && !allowed {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "msg": "PIN required", "auth": true })))
            .into_response();
    }
    req.extensions_mut().insert(Auth { local, session, ip: peer.ip() });
    next.run(req).await
}

fn cookie(token: &str, age: u64) -> (header::HeaderName, String) {
    (header::SET_COOKIE, format!("{COOKIE}={token}; Path=/; Max-Age={age}; HttpOnly; SameSite=Lax"))
}

// ── handlers (/api/auth…, /api/devices) ──

/// Does this device need the PIN, and does it have a session
pub async fn status(State(app): State<Arc<App>>, axum::Extension(auth): axum::Extension<Auth>) -> Json<Value> {
    let a = app.access.lock();
    Json(json!({
        "required": a.required(), "ok": a.allows(auth.local, auth.session), "local": auth.local,
        "session": auth.session.is_some(),
    }))
}

/// `{"pin": "…"}` → a session: the cookie for a page, and the token in the answer for the CLI
pub async fn login(
    State(app): State<Arc<App>>,
    axum::Extension(auth): axum::Extension<Auth>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    let pin = body.as_ref().and_then(|b| b["pin"].as_str()).unwrap_or("").to_string();
    let ua = user_agent(&headers);
    let res = {
        let mut a = app.access.lock();
        if !a.required() {
            return Json(json!({ "ok": true, "msg": "no PIN is set" })).into_response();
        }
        a.check_pin(auth.ip, &pin).map(|()| a.new_session(auth.ip, &ua))
    };
    match res {
        Ok((_, token)) => {
            app.access_save();
            util::log(format!("signed in from {} ({})", auth.ip, describe(&ua).1));
            ([cookie(&token, COOKIE_AGE)], Json(json!({ "ok": true, "token": token }))).into_response()
        }
        Err(msg) => {
            util::log(format!("wrong PIN from {}", auth.ip));
            (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "msg": msg }))).into_response()
        }
    }
}

/// End this device's session
pub async fn logout(State(app): State<Arc<App>>, axum::Extension(auth): axum::Extension<Auth>) -> Response {
    if let Some(id) = auth.session {
        app.access.lock().end_sessions(Some(id), None);
        app.access_save();
        app.kick_unallowed();
    }
    ([cookie("", 0)], Json(json!({ "ok": true }))).into_response()
}

/// `{"pin": "…"}` sets or changes the PIN, `{"pin": ""}` removes it. Every session ends; a device that sets it
/// from the network gets a new one, so it stays in.
pub async fn set_pin(
    State(app): State<Arc<App>>,
    axum::Extension(auth): axum::Extension<Auth>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    let pin = body.as_ref().and_then(|b| b["pin"].as_str()).unwrap_or("").trim().to_string();
    let n = pin.chars().count();
    if n != 0 && !(PIN_MIN..=PIN_MAX).contains(&n) {
        return Json(json!({ "ok": false, "msg": format!("the PIN has {PIN_MIN} to {PIN_MAX} characters") }))
            .into_response();
    }
    let token = {
        let mut a = app.access.lock();
        if !a.allows(auth.local, auth.session) {
            return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "msg": "PIN required" }))).into_response();
        }
        a.set_pin((n > 0).then_some(pin.as_str()));
        (n > 0 && !auth.local).then(|| a.new_session(auth.ip, &user_agent(&headers)).1)
    };
    app.access_save();
    app.kick_unallowed();
    util::log(format!("PIN {} from {}", if n > 0 { "set" } else { "removed" }, auth.ip));
    let body = Json(json!({ "ok": true, "required": n > 0 }));
    match token {
        Some(t) => ([cookie(&t, COOKIE_AGE)], body).into_response(),
        None => body.into_response(),
    }
}

/// `{"session": id}` signs that device out; `{"all": true}` every device but this one
pub async fn forget(
    State(app): State<Arc<App>>,
    axum::Extension(auth): axum::Extension<Auth>,
    body: Option<Json<Value>>,
) -> Json<Value> {
    let b = body.map(|Json(b)| b).unwrap_or_default();
    {
        let mut a = app.access.lock();
        if b["all"].as_bool() == Some(true) {
            a.end_sessions(None, auth.session);
        } else if let Some(id) = b["session"].as_u64() {
            a.end_sessions(Some(id), None);
        } else {
            return Json(json!({ "ok": false, "msg": "which session?" }));
        }
    }
    app.access_save();
    app.kick_unallowed();
    Json(json!({ "ok": true }))
}

/// The pages connected now and the API clients heard from lately
pub async fn devices(State(app): State<Arc<App>>) -> Json<Value> {
    let labels: HashMap<Slot, String> = {
        let s = app.s.lock();
        s.consoles
            .iter()
            .map(|&sl| {
                (sl, s.slot_labels.get(&sl).filter(|l| !l.is_empty()).cloned().unwrap_or(format!("B{}", sl + 1)))
            })
            .collect()
    };
    let mut a = app.access.lock();
    a.prune();
    let list: Vec<Value> = a
        .devices
        .iter()
        .map(|(id, d)| {
            let (kind, label) = describe(&d.ua);
            json!({
                "id": id, "page": d.kind == "page", "kind": kind, "label": label, "ip": d.ip.to_string(),
                "local": d.local, "session": d.session, "since": d.since, "last": d.last,
                "watching": d.watching.and_then(|sl| labels.get(&sl).cloned()),
            })
        })
        .collect();
    Json(json!({ "now": now_ms(), "required": a.required(), "devices": list, "sessions": a.sessions_json() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    #[test]
    fn pin_sessions_and_lockout() {
        let mut a = Access::default();
        assert!(a.allows(false, None), "no PIN: everyone");
        a.set_pin(Some("4321"));
        assert!(!a.allows(false, None) && a.allows(true, None), "a PIN: only this machine without a session");
        assert!(a.check_pin(ip(2), "4321").is_ok());
        let (id, token) = a.new_session(ip(2), "Mozilla/5.0 (Linux; Android 14) Chrome/126 Mobile");
        assert_eq!(a.session_of(&token), Some(id));
        assert!(a.allows(false, Some(id)));
        assert_eq!(a.session_of("not-a-token"), None);
        // the file keeps hashes only, and reads back
        let saved = a.to_json().to_string();
        assert!(!saved.contains(&token) && !saved.contains("4321"));
        let b = Access::from_json(&serde_json::from_str(&saved).unwrap());
        assert_eq!(b.session_of(&token), Some(id));
        // wrong PINs: free tries, then the address waits (even with the right one); other addresses don't
        for _ in 0..FREE_TRIES {
            assert_eq!(a.check_pin(ip(3), "0000").unwrap_err(), "wrong PIN");
        }
        assert!(a.check_pin(ip(3), "4321").unwrap_err().contains("try again"));
        assert!(a.check_pin(ip(4), "4321").is_ok());
        // a new PIN ends every session
        a.set_pin(Some("9999"));
        assert_eq!(a.session_of(&token), None);
        a.set_pin(None);
        assert!(a.allows(false, None));
    }

    #[test]
    fn ending_sessions() {
        let mut a = Access::default();
        a.set_pin(Some("1234"));
        let (s1, _) = a.new_session(ip(2), "");
        let (s2, _) = a.new_session(ip(3), "");
        let (s3, _) = a.new_session(ip(4), "");
        a.end_sessions(Some(s2), None);
        assert!(a.allows(false, Some(s1)) && !a.allows(false, Some(s2)) && a.allows(false, Some(s3)));
        a.end_sessions(None, Some(s3));
        assert!(!a.allows(false, Some(s1)) && a.allows(false, Some(s3)), "all but this one");
    }

    #[test]
    fn other_sites_are_refused() {
        let h = |origin: Option<&str>, host: &str| {
            let mut m = HeaderMap::new();
            m.insert(header::HOST, host.parse().unwrap());
            if let Some(o) = origin {
                m.insert(header::ORIGIN, o.parse().unwrap());
            }
            cross_site(&m)
        };
        assert!(!h(None, "192.168.1.5:8081"), "the CLI sends no Origin");
        assert!(!h(Some("http://192.168.1.5:8081"), "192.168.1.5:8081"), "the app's own page");
        assert!(!h(Some("http://jann-bench.local:8081"), "jann-bench.local:8081"));
        assert!(!h(Some("http://localhost:4200"), "localhost:4200"), "the dev server (proxy)");
        assert!(!h(Some("http://localhost:4200"), "127.0.0.1:8081"), "a page on this machine");
        assert!(h(Some("https://evil.example"), "127.0.0.1:8081"), "another site, even on this machine");
        assert!(h(Some("http://192.168.1.9:8081"), "192.168.1.5:8081"), "another app on the network");
        assert!(h(Some("null"), "127.0.0.1:8081"), "a sandboxed page or a file");
    }

    #[test]
    fn device_names() {
        let d = |ua| describe(ua);
        assert_eq!(
            d("Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/126 Mobile Safari/537.36"),
            ("phone", "Chrome on Android".into())
        );
        assert_eq!(
            d("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/126 Safari/537.36 Edg/126"),
            ("browser", "Edge on Windows".into())
        );
        assert_eq!(
            d("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605 Version/17 Mobile Safari/604"),
            ("phone", "Safari on iPhone".into())
        );
        assert_eq!(d("Python-urllib/3.12"), ("cli", "MCP / CLI".into()));
        assert_eq!(d("curl/8.4"), ("api", "API (curl)".into()));
    }
}
