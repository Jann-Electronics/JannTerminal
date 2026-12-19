//! Consoles (add / close), workspaces (every console in one document) and presets (a library of console
//! setups: filters, colors, quick commands…).

use crate::ports::{connect_port, disconnect_port};
use crate::serial::SerialCfg;
use crate::serial::find_by_usb_id;
use crate::state::{App, MAX_CONSOLES, Shared, Slot, port_id_from_path, port_path};
use crate::util::{self, now_fmt, safe_name, take_chars, write_atomic};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const WORKSPACE_VERSION: i64 = 1;
const PRESET_VERSION: i64 = 1;

fn fail(msg: &str) -> Value {
    json!({ "ok": false, "msg": msg })
}

/// `<dir>/<name>.json`, the name made safe for a file
fn doc_file(dir: &Path, name: &str, fallback: &str) -> PathBuf {
    let safe = take_chars(safe_name(name, " .-").trim_matches([' ', '.', '_']), 80);
    dir.join(format!("{}.json", if safe.is_empty() { fallback } else { &safe }))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
                .collect()
        })
        .unwrap_or_default()
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

// ── consoles ──

/// Add a console (smallest free id), optionally set up from a preset. Every viewer gets it via the state.
pub fn add_console(app: &App, preset: &str) -> Value {
    let doc = if preset.is_empty() { None } else { preset_read(app, preset) };
    let mut s = app.s.lock();
    if s.consoles.len() >= MAX_CONSOLES {
        return fail(&format!("maximum {MAX_CONSOLES} consoles"));
    }
    if !preset.is_empty() && doc.is_none() {
        return fail("preset not found");
    }
    let new_id = (0..(MAX_CONSOLES as Slot * 4)).find(|i| !s.consoles.contains(i)).unwrap_or(0);
    s.consoles.push(new_id);
    if let Some(doc) = doc {
        // the setup goes in before the state: viewers load it with the new console
        s.slot_setup.insert(new_id, preset_sections(&doc));
        app.setup_save(&s);
    }
    app.consoles_save(&s);
    s.broadcast_state(None);
    json!({ "ok": true, "id": new_id })
}

/// Close a console: disconnect its board and drop everything that belonged to it
pub fn close_console(app: &Arc<App>, slot: Slot) -> Value {
    {
        let s = app.s.lock();
        if !s.valid_slot(slot) {
            return fail("unknown console");
        }
        if s.consoles.len() <= 1 {
            return fail("the last console can't be closed");
        }
        // its port can't be released now: it would stay open with no console
        if s.port_of_slot(slot).is_some_and(|st| st.flashing) {
            return fail("flashing in progress");
        }
    }
    wipe_console(app, slot);
    let mut s = app.s.lock();
    s.consoles.retain(|c| *c != slot);
    app.consoles_save(&s);
    s.broadcast_state(None);
    json!({ "ok": true })
}

/// Disconnect a console's board and drop everything it held (session log, CSV recordings, .elf, shared setup,
/// name). The id stays in the list.
pub fn wipe_console(app: &Arc<App>, slot: Slot) {
    // a running sequence ends first (it sees the stop before the board goes)
    if let Some(r) = app.s.lock().seq_runs.remove(&slot) {
        r.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let port = app.s.lock().slot_to_port.get(&slot).cloned();
    if let Some(p) = &port {
        disconnect_port(app, &port_id_from_path(p));
    }
    let mut s = app.s.lock();
    // a flash backup kept in memory goes with the console
    if let Some(p) = &port {
        let id = port_id_from_path(p);
        s.flash_reads.remove(&id);
        s.flash_parts.remove(&id);
    }
    app.rec_stop(&mut s, slot);
    let csv: Vec<u64> = s.csv_recs.iter().filter(|(_, r)| r.slot == slot).map(|(id, _)| *id).collect();
    for id in csv {
        app.csv_stop(&mut s, id);
    }
    if let Some(dec) = s.slot_elf.remove(&slot) {
        dec.close();
        app.elf_save_conf(&s);
    }
    if s.slot_setup.remove(&slot).is_some() {
        app.setup_save(&s);
    }
    s.slot_labels.remove(&slot);
    s.slot_to_port.remove(&slot);
}

// ── workspaces ──

pub fn workspace_doc(s: &Shared, name: &str) -> Value {
    let items: Vec<Value> = s
        .consoles
        .iter()
        .map(|slot| {
            let pp = s.slot_to_port.get(slot);
            let st = pp.and_then(|p| s.ports.get(p));
            json!({
                "label": s.slot_labels.get(slot).cloned().unwrap_or_default(),
                "setup": s.slot_setup.get(slot).cloned().unwrap_or_default(),
                // the board this console works with: the USB identity survives COM renames
                "expect": pp.map(|p| json!({
                    "port": port_id_from_path(p),
                    "usb_id": st.and_then(|st| st.usb_id.clone()),
                    "baud": st.map(|st| st.baud),
                })),
            })
        })
        .collect();
    json!({
        "app": "JANN Terminal", "type": "workspace", "version": WORKSPACE_VERSION,
        "name": name, "saved": now_fmt("%Y-%m-%d %H:%M"), "consoles": items,
    })
}

/// Replace the current consoles with the workspace's and connect the boards that are plugged in. Returns a
/// per-console report.
pub fn apply_workspace(app: &Arc<App>, doc: &Value) -> Value {
    let items: Vec<Value> = doc["consoles"]
        .as_array()
        .map(|a| a.iter().filter(|c| c.is_object()).take(MAX_CONSOLES).cloned().collect())
        .unwrap_or_default();
    if items.is_empty() {
        return fail("the workspace has no consoles");
    }
    if app.s.lock().ports.values().any(|st| st.flashing) {
        return fail("a board is being flashed: wait until it finishes");
    }
    let current = app.s.lock().consoles.clone();
    for slot in current {
        wipe_console(app, slot);
    }
    {
        let mut s = app.s.lock();
        s.consoles = (0..items.len() as Slot).collect();
        for (slot, c) in items.iter().enumerate() {
            if let Some(label) = c["label"].as_str().filter(|l| !l.is_empty()) {
                s.slot_labels.insert(slot as Slot, label.to_string());
            }
            let setup = Shared::setup_sections(&c["setup"]);
            if !setup.is_empty() {
                s.slot_setup.insert(slot as Slot, setup);
            }
        }
        app.setup_save(&s);
        app.consoles_save(&s);
        s.broadcast_state(None);
        for slot in s.consoles.clone() {
            if let Some(sections) = s.slot_setup.get(&slot).cloned() {
                s.broadcast_json(&json!({ "type": "setup", "slot": slot, "sections": sections, "origin": null }));
            }
        }
    }
    // connect the expected boards that are present
    let ports = app.list_ports();
    let mut report = vec![];
    for (i, c) in items.iter().enumerate() {
        let slot = i as Slot;
        let (name, ser) = {
            let s = app.s.lock();
            let name = s.slot_labels.get(&slot).cloned().unwrap_or_else(|| format!("B{}", slot + 1));
            let ser = s.slot_setup.get(&slot).and_then(|v| v.get("serial")).cloned().unwrap_or(Value::Null);
            (name, ser)
        };
        let exp = &c["expect"];
        if !exp.is_object() || exp.as_object().is_some_and(Map::is_empty) {
            report.push(json!({ "console": name, "status": "no board" }));
            continue;
        }
        let mut device = exp["usb_id"].as_str().filter(|id| !id.is_empty()).and_then(|id| find_by_usb_id(&ports, id));
        if device.is_none()
            && let Some(p) = exp["port"].as_str()
            && ports.iter().any(|e| e.device == port_path(p))
        {
            device = Some(port_path(p));
        }
        let Some(device) = device else {
            report.push(json!({ "console": name, "status": "missing", "port": exp["port"] }));
            continue;
        };
        let num = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
        let baud = num(&exp["baud"]).or(num(&ser["baud"])).filter(|b| *b > 0.0).unwrap_or(115200.0) as i64;
        let cfg = SerialCfg::new(
            num(&ser["bytesize"]).unwrap_or(8.0) as i64,
            ser["parity"].as_str().unwrap_or("N"),
            num(&ser["stopbits"]).unwrap_or(1.0),
            ser["flow"].as_str().unwrap_or("none"),
        );
        let res = connect_port(app, &port_id_from_path(&device), baud, Some(slot), cfg, None);
        report.push(json!({
            "console": name,
            "status": if res["ok"] == true { "connected" } else { "error" },
            "port": port_id_from_path(&device),
            "msg": res["msg"],
        }));
    }
    json!({ "ok": true, "report": report })
}

pub fn list_workspaces(app: &App) -> Value {
    let mut files = json_files(&app.paths.workspaces());
    let mtime = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    files.sort_by_key(|p| std::cmp::Reverse(mtime(p)));
    let out: Vec<Value> = files
        .iter()
        .filter_map(|f| {
            let d = read_json(f)?;
            let consoles: Vec<Value> = d["consoles"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .enumerate()
                        .map(|(i, c)| {
                            json!(
                                c["label"]
                                    .as_str()
                                    .filter(|l| !l.is_empty())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("B{}", i + 1))
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(json!({
                "name": d["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| stem(f)),
                "saved": d["saved"].as_str().unwrap_or(""),
                "consoles": consoles,
            }))
        })
        .collect();
    json!(out)
}

pub fn save_workspace(app: &App, name: &str) -> Value {
    let name = name.trim();
    if name.is_empty() {
        return fail("a name is needed");
    }
    let doc = workspace_doc(&app.s.lock(), name);
    let f = doc_file(&app.paths.workspaces(), name, "workspace");
    match write_atomic(&f, serde_json::to_string_pretty(&doc).unwrap_or_default()) {
        Ok(()) => json!({ "ok": true, "name": name }),
        Err(e) => fail(&e.to_string()),
    }
}

pub fn load_workspace(app: &Arc<App>, name: &str) -> Value {
    match read_json(&doc_file(&app.paths.workspaces(), name, "workspace")) {
        Some(doc) => apply_workspace(app, &doc),
        None => fail("workspace not found"),
    }
}

pub fn delete_workspace(app: &App, name: &str) -> Value {
    let _ = std::fs::remove_file(doc_file(&app.paths.workspaces(), name, "workspace"));
    json!({ "ok": true })
}

// ── presets ──

pub fn preset_read(app: &App, name: &str) -> Option<Value> {
    read_json(&doc_file(&app.paths.presets(), name, "preset"))
}

pub fn preset_sections(doc: &Value) -> Map<String, Value> {
    Shared::setup_sections(&doc["sections"])
}

pub fn list_presets(app: &App) -> Value {
    let mut files = json_files(&app.paths.presets());
    files.sort_by_key(|p| stem(p).to_lowercase());
    let out: Vec<Value> = files
        .iter()
        .filter_map(|f| {
            let d = read_json(f)?;
            Some(json!({
                "name": d["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| stem(f)),
                "saved": d["saved"].as_str().unwrap_or(""),
                "sections": preset_sections(&d).keys().cloned().collect::<Vec<_>>(),
            }))
        })
        .collect();
    json!(out)
}

/// Body: a preset document ({name, sections}); also used to import a file
pub fn save_preset(app: &App, body: &Value) -> Value {
    let name = body["name"].as_str().map(str::trim).unwrap_or("").to_string();
    let sections = preset_sections(body);
    if name.is_empty() {
        return fail("a name is needed");
    }
    if sections.is_empty() {
        return fail("the preset is empty");
    }
    let doc = json!({
        "app": "JANN Terminal", "type": "preset", "version": PRESET_VERSION, "name": name,
        "saved": now_fmt("%Y-%m-%d %H:%M"), "sections": sections,
    });
    let f = doc_file(&app.paths.presets(), &name, "preset");
    match write_atomic(&f, serde_json::to_string_pretty(&doc).unwrap_or_default()) {
        Ok(()) => json!({ "ok": true, "name": name }),
        Err(e) => {
            util::log(format!("preset save error: {e}"));
            fail(&e.to_string())
        }
    }
}

/// Replace the preset's sections in a console; every viewer applies it
pub fn apply_preset(app: &App, name: &str, slot: Slot) -> Value {
    let doc = preset_read(app, name);
    let mut s = app.s.lock();
    if !s.valid_slot(slot) {
        return fail("unknown console");
    }
    let Some(doc) = doc else { return fail("preset not found") };
    let sections = preset_sections(&doc);
    s.slot_setup.entry(slot).or_default().extend(sections.clone());
    app.setup_save(&s);
    s.broadcast_json(&json!({ "type": "setup", "slot": slot, "sections": sections, "origin": null }));
    json!({ "ok": true, "sections": sections.keys().cloned().collect::<Vec<_>>() })
}

pub fn delete_preset(app: &App, name: &str) -> Value {
    let _ = std::fs::remove_file(doc_file(&app.paths.presets(), name, "preset"));
    json!({ "ok": true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_file_names() {
        let d = Path::new("w");
        assert_eq!(doc_file(d, "Bench A", "workspace"), d.join("Bench A.json"));
        assert_eq!(doc_file(d, "../etc/passwd", "workspace"), d.join("etc_passwd.json"));
        assert_eq!(doc_file(d, "...", "preset"), d.join("preset.json"));
    }
}
