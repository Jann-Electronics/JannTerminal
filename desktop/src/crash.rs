//! ESP32 crash backtrace decoding (addr2line without a toolchain).
//!
//! `parse_crash` pulls the reason, PCs and backtrace out of an ESP-IDF / Arduino-ESP32 panic block.
//! `ElfDecoder` reads the firmware .elf (any ESP32 flavor: Xtensa or RISC-V) and turns code addresses into
//! `function at file:line`.

use crate::util::strip_ansi;
use addr2line::gimli;
use addr2line::gimli::Reader as _;
use object::{Object, ObjectSection, ObjectSymbol, SymbolKind};
use parking_lot::Mutex;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;

/// Lines that open a crash block
pub static CRASH_START_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"Guru Meditation Error|panic'ed|abort\(\) was called|\*\*\*ERROR\*\*\* A stack overflow|Stack smashing protect failure|assert failed:|Interrupt wdt timeout|Task watchdog got triggered",
    )
    .unwrap()
});
/// Line that closes it (the chip resets right after)
pub static CRASH_END_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Rebooting\.\.\.|^CPU halted\.").unwrap());
// Xtensa:  "Backtrace: 0x4008a3c6:0x3ffb5c70 0x400d1234:0x3ffb5c90 |<-CORRUPTED"
static BACKTRACE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Backtrace:\s*((?:0x[0-9a-fA-F]{8}:0x[0-9a-fA-F]{8}\s*)+)").unwrap());
static BT_PAIR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"0x([0-9a-fA-F]{8}):0x[0-9a-fA-F]{8}").unwrap());
// Register dump, only at the start of the dump lines (not "Saved PC:" from the ROM boot banner):
// Xtensa "PC      : 0x...", RISC-V "MEPC    : 0x...  RA : 0x..."
static REG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(PC|MEPC)\s*:\s*0x([0-9a-fA-F]{8})(?:.*?\bRA\s*:\s*0x([0-9a-fA-F]{8}))?").unwrap());
static EXC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(EXCVADDR|MTVAL)\s*:\s*0x([0-9a-fA-F]{8})").unwrap());
// Boot banner: "ELF file SHA256:  1a2b3c4d5e6f7a8b..." (a prefix of the hash)
static ELF_SHA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"ELF file SHA256:\s*([0-9a-fA-F]{8,64})").unwrap());

#[derive(Debug, Default, PartialEq)]
pub struct CrashInfo {
    pub reason: String,
    /// The faulting PC (+ RA on RISC-V)
    pub pc: Vec<(&'static str, u64)>,
    pub backtrace: Vec<u64>,
    pub corrupted: bool,
    pub fault_addr: Option<String>,
    /// The ELF hash prefix printed by the firmware
    pub elf_sha: Option<String>,
}

fn hex(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap_or(0)
}

/// What matters in a crash block (plain text lines)
pub fn parse_crash(lines: &[String]) -> CrashInfo {
    let mut out = CrashInfo::default();
    for raw in lines {
        let plain = strip_ansi(raw);
        let line = plain.trim();
        if out.reason.is_empty() && CRASH_START_RE.is_match(line) {
            out.reason = line.to_string();
        }
        if out.pc.is_empty()
            && let Some(m) = REG_RE.captures(line)
        {
            out.pc.push((if &m[1] == "PC" { "PC" } else { "MEPC" }, hex(&m[2])));
            if let Some(ra) = m.get(3) {
                out.pc.push(("RA", hex(ra.as_str())));
            }
        }
        if out.fault_addr.is_none()
            && let Some(m) = EXC_RE.captures(line)
        {
            out.fault_addr = Some(format!("{} 0x{}", &m[1], &m[2]));
        }
        if out.backtrace.is_empty()
            && let Some(m) = BACKTRACE_RE.captures(line)
        {
            out.backtrace = BT_PAIR_RE.captures_iter(&m[1]).map(|p| hex(&p[1])).collect();
            out.corrupted = line.contains("CORRUPTED");
        }
        if let Some(m) = ELF_SHA_RE.captures(line) {
            out.elf_sha = Some(m[1].to_lowercase());
        }
    }
    out
}

/// One decoded address
#[derive(Debug, Clone, PartialEq)]
pub struct Lookup {
    pub func: Option<String>,
    pub file: Option<String>,
    pub line: u32,
}

type Reader = gimli::EndianArcSlice<gimli::RunTimeEndian>;

struct Loaded {
    ctx: addr2line::Context<Reader>,
    /// sorted [(addr, size, name)] of the symbol table: fallback when there is no DWARF for an address
    funcs: Vec<(u64, u64, String)>,
    /// Functions of each compile unit, built on its first lookup
    units: HashMap<gimli::UnitSectionOffset, UnitFuncs>,
}

/// What a compile unit's DIE tree says about its functions
#[derive(Default)]
struct UnitFuncs {
    /// [(lo, hi, die)] of every subprogram with an address range
    subs: Vec<(u64, u64, gimli::UnitOffset)>,
    dies: HashMap<gimli::UnitOffset, DieInfo>,
}

struct DieInfo {
    tag: gimli::DwTag,
    name: Option<String>,
    parent: Option<gimli::UnitOffset>,
    /// DW_AT_specification / DW_AT_abstract_origin (same unit)
    origin: Option<gimli::UnitOffset>,
}

impl UnitFuncs {
    fn build(unit: gimli::UnitRef<'_, Reader>) -> Result<Self, gimli::Error> {
        let mut out = UnitFuncs::default();
        let mut tree = unit.entries_tree(None)?;
        out.walk(unit, tree.root()?, None)?;
        Ok(out)
    }

    fn walk(
        &mut self,
        unit: gimli::UnitRef<'_, Reader>,
        node: gimli::EntriesTreeNode<'_, '_, Reader>,
        parent: Option<gimli::UnitOffset>,
    ) -> Result<(), gimli::Error> {
        let e = node.entry();
        let off = e.offset();
        let name = match e.attr_value(gimli::DW_AT_name) {
            Some(v) => {
                unit.attr_string(v).ok().map(|s| s.to_string_lossy().map(|c| c.into_owned()).unwrap_or_default())
            }
            None => None,
        };
        let origin = [gimli::DW_AT_specification, gimli::DW_AT_abstract_origin].into_iter().find_map(|at| {
            match e.attr_value(at) {
                Some(gimli::AttributeValue::UnitRef(r)) => Some(r),
                _ => None,
            }
        });
        if e.tag() == gimli::DW_TAG_subprogram {
            let lo = e.attr_value(gimli::DW_AT_low_pc).and_then(|v| unit.attr_address(v).ok().flatten());
            let hi = e.attr_value(gimli::DW_AT_high_pc);
            if let (Some(lo), Some(hi)) = (lo, hi) {
                // DWARF 4+: high_pc may be an offset from low_pc instead of an address
                let hi = match hi {
                    gimli::AttributeValue::Udata(n) => Some(lo + n),
                    v => unit.attr_address(v).ok().flatten(),
                };
                if let Some(hi) = hi {
                    self.subs.push((lo, hi, off));
                }
            }
        }
        self.dies.insert(off, DieInfo { tag: e.tag(), name, parent, origin });
        let mut children = node.children();
        while let Some(child) = children.next()? {
            self.walk(unit, child, Some(off))?;
        }
        Ok(())
    }

    /// The function that contains `addr`: the smallest range (an inlined copy sits inside its caller)
    fn func_at(&self, addr: u64) -> Option<String> {
        let (_, _, die) =
            self.subs.iter().filter(|(lo, hi, _)| *lo <= addr && addr < *hi).min_by_key(|(lo, hi, _)| hi - lo)?;
        self.qualified_name(*die, 0)
    }

    /// Name of a subprogram, following specification / abstract_origin and prefixed with its namespaces and
    /// classes (Ns::Class::method)
    fn qualified_name(&self, die: gimli::UnitOffset, depth: u32) -> Option<String> {
        if depth > 8 {
            return None;
        }
        let info = self.dies.get(&die)?;
        let Some(name) = &info.name else { return self.qualified_name(info.origin?, depth + 1) };
        let mut parts = vec![name.clone()];
        let mut p = info.parent;
        while let Some(off) = p {
            let Some(pi) = self.dies.get(&off) else { break };
            if pi.tag == gimli::DW_TAG_compile_unit {
                break;
            }
            if matches!(pi.tag, gimli::DW_TAG_namespace | gimli::DW_TAG_class_type | gimli::DW_TAG_structure_type)
                && let Some(n) = &pi.name
            {
                parts.insert(0, n.clone());
            }
            p = pi.parent;
        }
        Some(parts.join("::"))
    }
}

#[derive(Clone, Debug)]
pub struct ElfMeta {
    /// loading | ready | error
    pub status: &'static str,
    pub error: String,
    pub sha256: String,
    mtime: Option<SystemTime>,
}

/// A firmware .elf attached to a console. Cheap to create; `load` (slow) runs off-thread. The status is kept
/// apart from the debug info so the console state can be read while a big .elf loads.
pub struct ElfDecoder {
    pub path: String,
    pub name: String,
    meta: Mutex<ElfMeta>,
    loaded: Mutex<Option<Loaded>>,
    /// The demo serves fixed frames instead of a real .elf
    fake: Option<Box<dyn Fn(u64) -> Option<Lookup> + Send + Sync>>,
}

impl ElfDecoder {
    pub fn new(path: &str) -> Arc<Self> {
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Arc::new(Self {
            path: path.to_string(),
            name,
            meta: Mutex::new(ElfMeta { status: "loading", error: String::new(), sha256: String::new(), mtime: None }),
            loaded: Mutex::new(None),
            fake: None,
        })
    }

    /// A decoder that answers from a table (demo mode)
    pub fn fake(name: &str, sha256: &str, lookup: impl Fn(u64) -> Option<Lookup> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            path: name.to_string(),
            name: name.to_string(),
            meta: Mutex::new(ElfMeta { status: "ready", error: String::new(), sha256: sha256.into(), mtime: None }),
            loaded: Mutex::new(None),
            fake: Some(Box::new(lookup)),
        })
    }

    pub fn meta(&self) -> ElfMeta {
        self.meta.lock().clone()
    }

    /// Parse the ELF and build the address index (call off-thread)
    pub fn load(&self) {
        if self.fake.is_some() {
            return;
        }
        let res = load_elf(&self.path);
        let mut meta = self.meta.lock();
        match res {
            Ok((loaded, sha256, mtime)) => {
                *self.loaded.lock() = Some(loaded);
                *meta = ElfMeta { status: "ready", error: String::new(), sha256, mtime };
            }
            Err(e) => {
                *self.loaded.lock() = None;
                meta.status = "error";
                meta.error = e;
            }
        }
    }

    pub fn close(&self) {
        *self.loaded.lock() = None;
    }

    /// True if the file on disk changed since it was loaded (firmware rebuilt)
    pub fn stale(&self) -> bool {
        let loaded_mtime = self.meta.lock().mtime;
        match (loaded_mtime, std::fs::metadata(&self.path).and_then(|m| m.modified())) {
            (Some(was), Ok(now)) => was != now,
            _ => false,
        }
    }

    /// Function, file and line of a code address, or None
    pub fn lookup(&self, addr: u64) -> Option<Lookup> {
        if let Some(f) = &self.fake {
            return f(addr);
        }
        if self.meta.lock().status != "ready" {
            return None;
        }
        let mut guard = self.loaded.lock();
        let loaded = guard.as_mut()?;
        lookup(loaded, addr)
    }
}

fn load_elf(path: &str) -> Result<(Loaded, String, Option<SystemTime>), String> {
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let sha256 = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let obj = object::File::parse(&*data).map_err(|e| e.to_string())?;
    let endian = if obj.is_little_endian() { gimli::RunTimeEndian::Little } else { gimli::RunTimeEndian::Big };

    let section = |id: gimli::SectionId| -> Result<Reader, gimli::Error> {
        let bytes: Arc<[u8]> = obj
            .section_by_name(id.name())
            .and_then(|s| s.uncompressed_data().ok())
            .map(|d| Arc::from(&*d))
            .unwrap_or_else(|| Arc::from(&[][..]));
        Ok(gimli::EndianArcSlice::new(bytes, endian))
    };
    let dwarf = gimli::Dwarf::load(section).map_err(|e| e.to_string())?;
    let ctx = addr2line::Context::from_dwarf(dwarf).map_err(|e| e.to_string())?;

    let mut funcs: Vec<(u64, u64, String)> = obj
        .symbols()
        .filter(|s| s.kind() == SymbolKind::Text && s.address() != 0)
        .filter_map(|s| Some((s.address(), s.size(), s.name().ok()?.to_string())))
        .collect();
    funcs.sort();
    Ok((Loaded { ctx, funcs, units: HashMap::new() }, sha256, mtime))
}

fn lookup(l: &mut Loaded, addr: u64) -> Option<Lookup> {
    let mut file = None;
    let mut line = 0;
    if let Ok(Some(loc)) = l.ctx.find_location(addr)
        && let Some(f) = loc.file
    {
        let mut name = f.replace('\\', "/");
        // relative to the project folder (the compile unit's directory)
        let unit = l.ctx.find_dwarf_and_unit(addr).skip_all_loads();
        if let Some(unit) = unit
            && let Some(dir) = unit.comp_dir.as_ref()
        {
            let dir = dir.to_string_lossy().unwrap_or_default().replace('\\', "/");
            let prefix = format!("{}/", dir.trim_end_matches('/'));
            if !dir.is_empty()
                && let Some(rest) = name.strip_prefix(&prefix)
            {
                name = rest.to_string();
            }
        }
        file = Some(name);
        line = loc.line.unwrap_or(0);
    }
    // The function's readable name from the compile unit's DWARF tree (built once per unit)
    let mut func = None;
    if let Some(unit) = l.ctx.find_dwarf_and_unit(addr).skip_all_loads() {
        let key = unit.unit.header.offset();
        let funcs = l.units.entry(key).or_insert_with(|| UnitFuncs::build(unit).unwrap_or_default());
        func = funcs.func_at(addr);
    }
    if func.is_none() {
        let i = l.funcs.partition_point(|f| f.0 <= addr);
        if i > 0 {
            let (a, size, name) = &l.funcs[i - 1];
            if addr < a + (*size).max(1) {
                func = Some(strip_params(&addr2line::demangle_auto(name.into(), None)));
            }
        }
    }
    if func.is_none() && file.is_none() {
        return None;
    }
    Some(Lookup { func, file, line })
}

/// `Ns::Class::method` without its parameter list (C++ demangled names carry it)
fn strip_params(name: &str) -> String {
    let trimmed = name.trim_end_matches(" const");
    if !trimmed.ends_with(')') {
        return name.to_string();
    }
    let mut depth = 0;
    for (i, c) in trimmed.char_indices().rev() {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return trimmed[..i].to_string();
                }
            }
            _ => {}
        }
    }
    name.to_string()
}

/// Build-machine prefixes trimmed (e.g. /home/runner/.../esp-idf/...)
pub fn short_path(p: &str) -> String {
    for marker in ["/esp-idf/", "/framework-arduinoespressif32/", "/.pio/", "/include/c++/"] {
        if let Some(i) = p.find(marker)
            && i > 0
        {
            return p[i + 1..].to_string();
        }
    }
    p.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_an_xtensa_panic() {
        let info = parse_crash(&lines(&[
            "Guru Meditation Error: Core  1 panic'ed (LoadProhibited). Exception was unhandled.",
            "Core  1 register dump:",
            "PC      : 0x400d5a1c  PS      : 0x00060630  A0      : 0x800d5b8b  A1      : 0x3ffb8f60",
            "EXCVADDR: 0x00000010  LBEG    : 0x400014fd  LEND    : 0x4000150d  LCOUNT  : 0xffffffff",
            "Backtrace: 0x400d5a1c:0x3ffb8f60 0x400d5b88:0x3ffb8f90 0x400d4f10:0x3ffb8fc0 |<-CORRUPTED",
            "ELF file SHA256: A3F19C0BE2D4",
            "Rebooting...",
        ]));
        assert!(info.reason.starts_with("Guru Meditation Error"));
        assert_eq!(info.pc, vec![("PC", 0x400d5a1c)]);
        assert_eq!(info.backtrace, vec![0x400d5a1c, 0x400d5b88, 0x400d4f10]);
        assert!(info.corrupted);
        assert_eq!(info.fault_addr.as_deref(), Some("EXCVADDR 0x00000010"));
        assert_eq!(info.elf_sha.as_deref(), Some("a3f19c0be2d4"));
    }

    #[test]
    fn parses_a_riscv_panic() {
        let info = parse_crash(&lines(&[
            "\x1b[0;31mGuru Meditation Error: Core  0 panic'ed (Load access fault). Exception was unhandled.\x1b[0m",
            "MEPC    : 0x42005a3e  RA      : 0x42005a30  SP      : 0x3fc92e60  GP      : 0x3fc8b200",
            "MTVAL   : 0x00000000",
        ]));
        assert_eq!(info.pc, vec![("MEPC", 0x42005a3e), ("RA", 0x42005a30)]);
        assert_eq!(info.fault_addr.as_deref(), Some("MTVAL 0x00000000"));
        assert!(info.backtrace.is_empty());
    }

    #[test]
    fn ignores_the_rom_saved_pc() {
        let info = parse_crash(&lines(&["Saved PC:0x420109ae"]));
        assert!(info.pc.is_empty());
    }

    #[test]
    fn crash_markers() {
        assert!(CRASH_START_RE.is_match("abort() was called at PC 0x42008a7f on core 0"));
        assert!(CRASH_START_RE.is_match("E (123) task_wdt: Task watchdog got triggered."));
        assert!(CRASH_END_RE.is_match("Rebooting..."));
        assert!(!CRASH_END_RE.is_match("  Rebooting..."));
    }

    #[test]
    fn short_paths_and_names() {
        assert_eq!(
            short_path("/home/runner/work/esp-idf/components/freertos/port.c"),
            "esp-idf/components/freertos/port.c"
        );
        assert_eq!(short_path("src/main.cpp"), "src/main.cpp");
        assert_eq!(strip_params("Motor::apply(int, float)"), "Motor::apply");
        assert_eq!(strip_params("ns::f() const"), "ns::f");
        assert_eq!(strip_params("app_main"), "app_main");
    }
}

/// Decode addresses of a real firmware: JANN_TEST_ELF=<path> JANN_TEST_ADDRS=0x4200..,0x4201..
/// `cargo test real_elf -- --ignored --nocapture` (prints address, function, file, line)
#[cfg(test)]
#[test]
#[ignore]
fn real_elf() {
    let (Ok(path), Ok(addrs)) = (std::env::var("JANN_TEST_ELF"), std::env::var("JANN_TEST_ADDRS")) else { return };
    let dec = ElfDecoder::new(&path);
    let t = std::time::Instant::now();
    dec.load();
    println!("load: {} {:?}", dec.meta().status, t.elapsed());
    for a in addrs.split(',') {
        let addr = u64::from_str_radix(a.trim().trim_start_matches("0x"), 16).unwrap();
        let r = dec.lookup(addr);
        let (func, file, line) = r
            .map(|r| (r.func.unwrap_or_default(), short_path(&r.file.unwrap_or_default()), r.line))
            .unwrap_or_default();
        println!("RESULT\t{addr:#x}\t{func}\t{file}\t{line}");
    }
}
