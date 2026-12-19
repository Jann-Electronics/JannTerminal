//! Flashing with espflash (the Rust counterpart of esptool), in-process: writing, and the flash tools (erase the
//! whole flash or one region, read a region back, read the partition table). The output goes line by line to every
//! viewer of the port in esptool's words, which the UI colors (Writing, Hash of data verified…).

use crate::chips::Chip;
use crate::coredump;
use crate::partitions::{self, Partition};
use crate::ports::{CrashJob, start_conn};
use crate::state::{App, FlashRead, FlashStatus, PortState};
use crate::util;
use espflash::command::{Command, CommandType};
use espflash::connection::{Connection, ResetAfterOperation, ResetBeforeOperation};
use espflash::flasher::Flasher;
use espflash::image_format::Segment;
use espflash::target::ProgressCallbacks;
use md5::{Digest, Md5};
use serde_json::json;
use serialport::{SerialPortType, UsbPortInfo};
use std::cell::RefCell;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

/// A job on the board's flash; files travel in memory (nothing is written to disk)
pub struct FlashJob {
    pub port_id: String,
    pub port_path: String,
    pub chip: &'static Chip,
    pub baud: u32,
    pub op: FlashOp,
}

pub enum FlashOp {
    /// (address, file name, contents); no address = where the detected chip keeps its bootloader
    Write(Vec<(Option<u32>, String, Vec<u8>)>),
    /// The whole flash
    EraseAll,
    /// One region (sector aligned); `what` names it in the output ("partition nvs")
    Erase { offset: u32, size: u32, what: String },
    /// Read a region into memory, to be saved by a viewer; no size = up to the end of the flash
    Read { offset: u32, size: Option<u32>, name: String },
    /// Read and parse the partition table at `offset`
    Partitions { offset: u32 },
    /// Find the `coredump` partition through the table at `table` and read it; `name` names the saved .bin
    CoreDump { table: u32, name: String },
}

impl FlashOp {
    /// The job's kind, as the UI names it (flash_start, flash_done, the status)
    pub fn kind(&self) -> &'static str {
        match self {
            FlashOp::Write(_) => "write",
            FlashOp::EraseAll | FlashOp::Erase { .. } => "erase",
            FlashOp::Read { .. } => "read",
            FlashOp::Partitions { .. } => "partitions",
            FlashOp::CoreDump { .. } => "coredump",
        }
    }
}

/// What a job brings back besides its output
pub enum Outcome {
    Done,
    Read(Vec<u8>),
    Partitions(Vec<Partition>),
    /// The partition table and the contents of the `coredump` partition (at `offset`)
    CoreDump { parts: Vec<Partition>, offset: u32, data: Vec<u8> },
}

/// `0x10000`, `10000` → 0x10000; `fallback` when empty; None if it is not hex
pub fn norm_addr(addr: Option<&str>, fallback: Option<&str>) -> Option<u32> {
    let s = addr.map(str::trim).filter(|s| !s.is_empty()).or(fallback)?;
    let s = s.to_lowercase();
    u32::from_str_radix(s.strip_prefix("0x").unwrap_or(&s), 16).ok()
}

thread_local! {
    /// The flash running on this thread: espflash's own log messages go to its output
    static SINK: RefCell<Option<Out>> = const { RefCell::new(None) };
}

/// Forwards espflash's `log` messages to the output of the flash running on the same thread
struct FlashLogger;

impl log::Log for FlashLogger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info && m.target().starts_with("espflash")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            SINK.with(|s| {
                if let Some(out) = s.borrow().as_ref() {
                    out.line(&r.args().to_string());
                }
            });
        }
    }
    fn flush(&self) {}
}

pub fn init_logger() {
    static LOGGER: FlashLogger = FlashLogger;
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// Where a flash writes its output: the status kept for late viewers + a message to the port's viewers
#[derive(Clone)]
struct Out {
    app: Arc<App>,
    port_id: String,
    port_path: String,
}

impl Out {
    fn line(&self, text: &str) {
        let line = format!("{text}\n");
        let mut s = self.app.s.lock();
        if let Some(st) = s.flash_status.get_mut(&self.port_id) {
            st.output.push(line.clone());
        }
        if let Some(st) = s.ports.get_mut(&self.port_path) {
            st.broadcast(&json!({ "type": "flash_output", "line": line }));
        }
    }
}

/// esptool-like progress lines, at most one every 10 %. espflash counts blocks: the bytes come from the
/// segment sizes.
struct Progress {
    out: Out,
    /// (address, size) of every segment
    sizes: Vec<(u32, usize)>,
    addr: u32,
    len: usize,
    blocks: usize,
    last: i64,
}

impl ProgressCallbacks for Progress {
    fn init(&mut self, addr: u32, blocks: usize) {
        self.addr = addr;
        self.len = self.sizes.iter().find(|(a, _)| *a == addr).map(|(_, l)| *l).unwrap_or(0);
        self.blocks = blocks.max(1);
        self.last = -1;
    }
    fn update(&mut self, current: usize) {
        let current = current.min(self.blocks);
        let pct = (current * 100 / self.blocks) as i64;
        if self.last < 0 || pct / 10 > self.last / 10 {
            self.last = pct;
            let at = self.addr as usize + self.len * current / self.blocks;
            self.out.line(&format!("Writing at 0x{at:08x}... ({pct} %)"));
        }
    }
    fn verifying(&mut self) {
        self.out.line("Verifying written data...");
    }
    fn finish(&mut self, skipped: bool) {
        if skipped {
            self.out.line(&format!("Skipped 0x{:08x}: same content already on the flash", self.addr));
        } else {
            self.out.line(&format!("Wrote {} bytes at 0x{:08x} (100%)", self.len, self.addr));
            self.out.line("Hash of data verified.");
        }
    }
}

/// Mark the port as flashing, close it, flash in a thread, reopen it after. Returns at once.
pub fn start(app: &Arc<App>, job: FlashJob) {
    let (was_connected, conn) = {
        let mut s = app.s.lock();
        let st = s.ports.entry(job.port_path.clone()).or_insert_with(|| PortState::new(&job.port_path));
        st.flashing = true;
        let conn = st.conn.take();
        let slot = st.slot;
        let op = job.op.kind();
        s.flash_status.insert(job.port_id.clone(), FlashStatus { running: true, output: vec![], success: None, op });
        // a new read replaces the previous one: it is kept until then
        if op == "read" || op == "coredump" {
            s.flash_reads.remove(&job.port_id);
        }
        // every viewer locks the console while it flashes
        s.broadcast_state(Some(json!({ "kind": "flash_start", "slot": slot, "op": op })));
        (conn.is_some(), conn)
    };
    let app = app.clone();
    thread::Builder::new()
        .name(format!("flash-{}", job.port_id))
        .spawn(move || {
            if let Some(c) = conn {
                thread::sleep(Duration::from_millis(300));
                c.shutdown();
            }
            run(&app, job, was_connected);
        })
        .expect("flash thread");
}

fn run(app: &Arc<App>, job: FlashJob, was_connected: bool) {
    let out = Out { app: app.clone(), port_id: job.port_id.clone(), port_path: job.port_path.clone() };
    SINK.with(|s| *s.borrow_mut() = Some(out.clone()));
    out.line(&command_line(&job));

    let result = if let Some(demo) = &app.demo { demo.flash(&job, &mut |l| out.line(l)) } else { flash(&job, &out) };
    let success = result.is_ok();
    if let Err(e) = &result {
        out.line(&format!("A fatal error occurred: {e}"));
        util::log(format!("flash {} {} failed: {e}", job.op.kind(), job.port_path));
    }
    SINK.with(|s| *s.borrow_mut() = None);
    let code = if success { 0 } else { 2 };
    // decoded before taking the state lock: it writes to the output, which takes it too
    let found = match &result {
        Ok(Outcome::CoreDump { data, .. }) => Some(coredump_report(app, &job, &out, data)),
        _ => None,
    };
    {
        let mut s = app.s.lock();
        let mut done = json!({ "type": "flash_done", "success": success, "code": code, "op": job.op.kind() });
        match (result, &job.op) {
            (Ok(Outcome::Read(data)), FlashOp::Read { offset, name, .. }) => {
                done["read"] = json!({ "name": name, "offset": offset, "size": data.len() });
                s.flash_reads.insert(job.port_id.clone(), FlashRead { name: name.clone(), offset: *offset, data: data.into() });
            }
            (Ok(Outcome::Partitions(parts)), _) => {
                done["partitions"] = json!(parts);
                s.flash_parts.insert(job.port_id.clone(), parts);
            }
            (Ok(Outcome::CoreDump { parts, offset, data }), FlashOp::CoreDump { name, .. }) => {
                done["partitions"] = json!(parts);
                s.flash_parts.insert(job.port_id.clone(), parts);
                // the partition as read, to save for idf.py coredump-info
                done["read"] = json!({ "name": name, "offset": offset, "size": data.len() });
                done["coredump"] = json!(found);
                s.flash_reads.insert(job.port_id.clone(), FlashRead { name: name.clone(), offset, data: data.into() });
            }
            _ => {}
        }
        if let Some(st) = s.flash_status.get_mut(&job.port_id) {
            st.running = false;
            st.success = Some(success);
        }
        if let Some(st) = s.ports.get_mut(&job.port_path) {
            st.broadcast(&done);
        }
    }

    // reconnect the serial if it was connected before (the board reboots after flashing)
    if was_connected {
        thread::sleep(job.chip.flash_settle);
        let (baud, cfg, slot) = {
            let s = app.s.lock();
            let st = s.ports.get(&job.port_path);
            (st.map_or(115200, |st| st.baud), st.map(|st| st.cfg).unwrap_or_default(), st.and_then(|st| st.slot))
        };
        // a native USB board may still be enumerating: if this fails, the watcher reconnects it
        if let Ok(opened) = app.open_link(&app.list_ports(), &job.port_path, baud, &cfg, slot, None) {
            let mut s = app.s.lock();
            if let Some(st) = s.ports.get_mut(&job.port_path)
                && !st.is_connected()
            {
                start_conn(app, st, opened);
                st.broadcast(&json!({ "type": "reconnected" }));
            }
        }
    }
    // always clear the flashing flag and tell everyone (unlock)
    let mut s = app.s.lock();
    let slot = s.ports.get_mut(&job.port_path).map(|st| {
        st.flashing = false;
        st.slot
    });
    s.broadcast_state(Some(json!({ "kind": "flash_end", "slot": slot.flatten() })));
}

/// The esptool-like command shown first in the output
fn command_line(job: &FlashJob) -> String {
    let base = format!("--port {} --baud {}", job.port_path, job.baud);
    match &job.op {
        FlashOp::Write(pairs) => {
            let args: Vec<String> = pairs
                .iter()
                .map(|(a, n, _)| format!("{} {n}", a.map(|a| format!("0x{a:x}")).unwrap_or_else(|| "auto".into())))
                .collect();
            format!("$ espflash write-bin --chip auto {base} {}", args.join(" "))
        }
        FlashOp::EraseAll => format!("$ espflash erase-flash {base}"),
        FlashOp::Erase { offset, size, .. } => format!("$ espflash erase-region {base} 0x{offset:x} 0x{size:x}"),
        FlashOp::Read { offset, size, name } => {
            let size = size.map(|s| format!("0x{s:x}")).unwrap_or_else(|| "all".into());
            format!("$ espflash read-flash {base} 0x{offset:x} {size} {name}")
        }
        FlashOp::Partitions { offset } => {
            format!("$ espflash read-flash {base} 0x{offset:x} 0x{:x} (partition table)", partitions::TABLE_SIZE)
        }
        FlashOp::CoreDump { table, .. } => {
            format!("$ espflash read-flash {base} (coredump partition, table at 0x{table:x})")
        }
    }
}

fn flash(job: &FlashJob, out: &Out) -> Result<Outcome, String> {
    let info = serialport::available_ports()
        .ok()
        .and_then(|ports| ports.into_iter().find(|p| p.port_name == job.port_path))
        .and_then(|p| match p.port_type {
            SerialPortType::UsbPort(u) => Some(u),
            _ => None,
        })
        .unwrap_or(UsbPortInfo {
            vid: 0,
            pid: 0,
            serial_number: None,
            manufacturer: None,
            product: None,
            interface: None,
        });

    out.line(&format!("Serial port {}", job.port_path));
    out.line("Connecting...");
    let port = serialport::new(&job.port_path, 115_200)
        .timeout(Duration::from_secs(3))
        .open_native()
        .map_err(|e| format!("could not open port '{}': {e}", job.port_path))?;
    let connection =
        Connection::new(port, info, ResetAfterOperation::HardReset, ResetBeforeOperation::DefaultReset, 115_200);
    // no chip given: espflash detects it. The stub (true) is also what reads the flash back.
    let mut flasher =
        Flasher::connect(connection, true, true, false, None, Some(job.baud)).map_err(|e| e.to_string())?;
    let chip = flasher.chip();

    let mut flash_size = None;
    if let Ok(dev) = flasher.device_info() {
        let rev = dev.revision.map(|(a, b)| format!(" (revision v{a}.{b})")).unwrap_or_default();
        out.line(&format!("Chip is {}{rev}", dev.chip));
        if !dev.features.is_empty() {
            out.line(&format!("Features: {}", dev.features.join(", ")));
        }
        out.line(&format!("Crystal is {}", dev.crystal_frequency));
        if let Some(mac) = dev.mac_address {
            out.line(&format!("MAC: {mac}"));
        }
        out.line(&format!("Flash params: {} detected", dev.flash_size));
        flash_size = Some(dev.flash_size.size());
    }
    if job.baud != 115_200 {
        out.line(&format!("Changed baud rate to {}", job.baud));
    }

    let outcome = match &job.op {
        FlashOp::Write(pairs) => {
            let boot_addr = chip.boot_address();
            let segments_data: Vec<(u32, &[u8])> =
                pairs.iter().map(|(a, _, d)| (a.unwrap_or(boot_addr), d.as_slice())).collect();
            let segments: Vec<Segment<'_>> = segments_data.iter().map(|(a, d)| Segment::new(*a, d)).collect();
            let sizes = segments_data.iter().map(|(a, d)| (*a, d.len())).collect();
            let mut progress = Progress { out: out.clone(), sizes, addr: 0, len: 0, blocks: 1, last: -1 };
            flasher.write_bins_to_flash(&segments, &mut progress).map_err(|e| e.to_string())?;
            Outcome::Done
        }
        FlashOp::EraseAll => {
            out.line("Erasing flash (this may take a while)...");
            flasher.erase_flash().map_err(|e| e.to_string())?;
            out.line("Chip erase completed successfully");
            Outcome::Done
        }
        FlashOp::Erase { offset, size, what } => {
            fits(*offset, *size, flash_size)?;
            out.line(&format!("Erasing {what}: {size} bytes at 0x{offset:08x}..."));
            flasher.erase_region(*offset, *size).map_err(|e| e.to_string())?;
            out.line("Erase completed successfully");
            Outcome::Done
        }
        FlashOp::Read { offset, size, .. } => {
            let size = match (size, flash_size) {
                (Some(s), _) => *s,
                (None, Some(total)) if total > *offset => total - offset,
                (None, _) => return Err("the flash size could not be detected".into()),
            };
            fits(*offset, size, flash_size)?;
            let data = read_region(flasher.connection(), *offset, size, out, true)?;
            out.line(&format!("Read {size} bytes at 0x{offset:08x}. Digest verified."));
            Outcome::Read(data)
        }
        FlashOp::Partitions { offset } => {
            let data = read_region(flasher.connection(), *offset, partitions::TABLE_SIZE, out, false)?;
            let parts = partitions::parse(&data).map_err(|e| format!("{e} at 0x{offset:x}"))?;
            out.line(&format!("Partition table at 0x{offset:x}: {} partitions", parts.len()));
            for p in &parts {
                out.line(&partitions::describe(p));
            }
            Outcome::Partitions(parts)
        }
        FlashOp::CoreDump { table, .. } => {
            let data = read_region(flasher.connection(), *table, partitions::TABLE_SIZE, out, false)?;
            let parts = partitions::parse(&data).map_err(|e| format!("{e} at 0x{table:x}"))?;
            let part = coredump_partition(&parts)?;
            out.line(&format!("Reading partition {}: {} bytes at 0x{:08x}", part.label, part.size, part.offset));
            fits(part.offset, part.size, flash_size)?;
            let data = read_region(flasher.connection(), part.offset, part.size, out, true)?;
            let offset = part.offset;
            Outcome::CoreDump { parts, offset, data }
        }
    };

    out.line("Hard resetting via RTS pin...");
    flasher.connection().reset_after(true, chip).map_err(|e| e.to_string())?;
    Ok(outcome)
}

/// The `coredump` partition of a table
pub fn coredump_partition(parts: &[Partition]) -> Result<Partition, String> {
    parts.iter().find(|p| p.kind == "data" && p.subtype == "coredump").cloned().ok_or_else(|| {
        "no coredump partition: add one to the partition table and enable CONFIG_ESP_COREDUMP_ENABLE_TO_FLASH".into()
    })
}

/// Decode a core dump partition into a crash report for the console (the crash worker decodes its addresses
/// with the .elf, like a serial crash). Explains in the output what was found: "found", "none" or "error".
fn coredump_report(app: &App, job: &FlashJob, out: &Out, data: &[u8]) -> &'static str {
    match coredump::parse(data) {
        Ok(Some(cd)) => {
            out.line(&format!("Core dump found: {}", cd.info.reason));
            let slot = app.s.lock().ports.get(&job.port_path).and_then(|st| st.slot);
            let crash = CrashJob {
                port: job.port_path.clone(),
                slot,
                lines: cd.summary,
                t: SystemTime::now(),
                info: Some(cd.info),
                source: "coredump",
            };
            let _ = app.bt.send(crash);
            "found"
        }
        Ok(None) => {
            out.line("No core dump stored: the partition is empty (no crash saved since it was erased).");
            "none"
        }
        Err(e) => {
            out.line(&format!("Core dump not decoded: {e}."));
            out.line("Save the .bin and run: idf.py coredump-info -c <file.bin> --core-format raw");
            "error"
        }
    }
}

/// The region is inside the detected flash (unknown size: the board will answer)
fn fits(offset: u32, size: u32, flash_size: Option<u32>) -> Result<(), String> {
    match flash_size {
        Some(total) if offset as u64 + size as u64 > total as u64 => {
            Err(format!("0x{size:x} bytes at 0x{offset:x} go past the end of the flash (0x{total:x} bytes)"))
        }
        _ => Ok(()),
    }
}

/// Bytes per READ_FLASH command: each one is checked with its own MD5, and the progress moves between them
const READ_CHUNK: u32 = 0x40000;
const READ_BLOCK: u32 = partitions::SECTOR;

/// Read a region with the stub, in chunks, with esptool-like progress (at most one line every 10 %)
fn read_region(c: &mut Connection, offset: u32, size: u32, out: &Out, progress: bool) -> Result<Vec<u8>, String> {
    let mut data = Vec::with_capacity(size as usize);
    let mut last = -1i64;
    while (data.len() as u32) < size {
        let at = offset + data.len() as u32;
        let len = READ_CHUNK.min(size - data.len() as u32);
        if progress {
            let pct = data.len() as i64 * 100 / size as i64;
            if last < 0 || pct / 10 > last / 10 {
                last = pct;
                out.line(&format!("Reading at 0x{at:08x}... ({pct} %)"));
            }
        }
        data.extend(read_chunk(c, at, len).map_err(|e| format!("reading 0x{len:x} bytes at 0x{at:x}: {e}"))?);
    }
    Ok(data)
}

/// One READ_FLASH command: the stub streams blocks, each acked with the count so far, then the MD5 of all of them
fn read_chunk(c: &mut Connection, offset: u32, size: u32) -> Result<Vec<u8>, String> {
    let err = |e: espflash::Error| e.to_string();
    c.with_timeout(CommandType::ReadFlash.timeout(), |c| {
        c.command(Command::ReadFlash { offset, size, block_size: READ_BLOCK, max_in_flight: 64 })
    })
    .map_err(err)?;
    let mut data = Vec::with_capacity(size as usize);
    while data.len() < size as usize {
        let chunk: Vec<u8> = match c.read_flash_response().map_err(err)? {
            Some(r) => r.value.try_into().map_err(err)?,
            None => return Err("no answer from the board".into()),
        };
        if chunk.is_empty() || (data.len() + chunk.len() < size as usize && chunk.len() < READ_BLOCK as usize) {
            return Err(format!("short block: {} bytes", chunk.len()));
        }
        data.extend_from_slice(&chunk);
        c.write_raw(data.len() as u32).map_err(err)?;
    }
    if data.len() > size as usize {
        return Err("the board sent more data than asked".into());
    }
    let digest: Vec<u8> = match c.read_flash_response().map_err(err)? {
        Some(r) => r.value.try_into().map_err(err)?,
        None => return Err("no digest from the board".into()),
    };
    if digest[..] != Md5::digest(&data)[..] {
        return Err("the data read does not match its digest".into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(norm_addr(Some("0x10000"), None), Some(0x10000));
        assert_eq!(norm_addr(Some(" 8000 "), None), Some(0x8000));
        assert_eq!(norm_addr(Some(""), Some("0x1000")), Some(0x1000));
        assert_eq!(norm_addr(None, Some("0x0000")), Some(0));
        assert_eq!(norm_addr(Some("0xZZ"), Some("0x1000")), None);
        assert_eq!(norm_addr(None, None), None);
    }

    #[test]
    fn regions_fit_the_flash() {
        assert!(fits(0x9000, 0x5000, Some(0x400000)).is_ok());
        assert!(fits(0x3ff000, 0x1000, Some(0x400000)).is_ok());
        assert!(fits(0x3ff000, 0x2000, Some(0x400000)).is_err());
        assert!(fits(0xffff_f000, 0x2000, Some(0x400000)).is_err());
        assert!(fits(0x3ff000, 0x2000, None).is_ok());
    }
}
