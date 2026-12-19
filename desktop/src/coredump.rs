//! ESP-IDF core dumps saved to the flash (`CONFIG_ESP_COREDUMP_ENABLE_TO_FLASH`, ELF format), decoded without gdb.
//!
//! The `coredump` partition holds a header (length, version, chip), an ELF core file and a checksum. The ELF has
//! notes (each task's registers, the app's SHA256, the exception registers, the panic message) and the memory of
//! the tasks (TCBs and stacks). From it this module takes what a serial panic shows: the reason, the crashed
//! task, its PC and, on Xtensa, the backtrace, walked through the saved stack like the panic handler does. The
//! result is a `CrashInfo`, decoded with the console's .elf by the crash worker like any other crash.
//!
//! Formats and layouts follow esp-coredump (`corefile/loader.py`, `xtensa.py`, `riscv.py`) and ESP-IDF
//! (`components/espcoredump`).

use crate::crash::CrashInfo;
use sha2::{Digest, Sha256};

/// What was found on the partition
#[derive(Debug)]
pub struct CoreDump {
    pub info: CrashInfo,
    /// The report's text: what `idf.py coredump-info` would print first
    pub summary: Vec<String>,
}

const PT_LOAD: u32 = 1;
const PT_NOTE: u32 = 4;
const EM_XTENSA: u16 = 0x5E;
const EM_RISCV: u16 = 0xF3;
const NT_PRSTATUS: u32 = 1;
const NT_ESP_INFO: u32 = 8266;
const NT_ESP_EXTRA_INFO: u32 = 677;
const NT_ESP_PANIC_DETAILS: u32 = 679;
/// Where the registers start in a PRSTATUS note, and the task's TCB address (`pr_pid`)
const PR_REG: usize = 72;
const PR_PID: usize = 24;
/// Xtensa: AR0 is register 64 of the dump (pc, ps, lbeg, lend, lcount, sar, windowstart, windowbase, 56 reserved)
const XT_AR0: usize = 64;
/// The crashed task marker of the extra info when the task is not known
const CURR_TASK_MARKER: u32 = 0xDEADBEEF;
/// FreeRTOS `StaticTask_t`: the name follows the stack pointer, two list items, the priority and the stack base
const TCB_NAME_OFFSET: u32 = 0x34;
const TASK_NAME_LEN: usize = 16;
/// The fake frame ESP-IDF gives a task whose stack could not be saved (RISC-V)
const RISCV_FAKE_PC: u32 = 0x7000_0000;
const MAX_FRAMES: usize = 64;

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// The chip ids of `esp_chip_info.h` (the high half of the version)
fn chip_name(id: u32) -> String {
    let name = match id {
        0 => "ESP32",
        2 => "ESP32-S2",
        9 => "ESP32-S3",
        5 => "ESP32-C3",
        12 => "ESP32-C2",
        13 => "ESP32-C6",
        16 => "ESP32-H2",
        18 => "ESP32-P4",
        20 => "ESP32-C61",
        23 => "ESP32-C5",
        25 => "ESP32-H21",
        28 => "ESP32-H4",
        32 => "ESP32-S31",
        _ => return format!("chip {id}"),
    };
    name.into()
}

enum Check {
    Crc32,
    Sha256,
}

/// Header size and checksum of each ELF dump version (the low half of the version: major.minor)
fn layout(dump_ver: u32) -> Result<(usize, Check), String> {
    match dump_ver {
        0x0100 => Ok((20, Check::Crc32)),
        0x0101 => Ok((20, Check::Sha256)),
        0x0102 => Ok((24, Check::Crc32)),
        0x0103 => Ok((24, Check::Sha256)),
        0x0104 => Ok((12, Check::Sha256)),
        0x0001..=0x0003 => Err("the binary core dump format is not decoded here (set CONFIG_ESP_COREDUMP_DATA_FORMAT_ELF, \
             or save the .bin and run idf.py coredump-info)"
            .into()),
        v => Err(format!("no valid core dump on the partition (version 0x{v:04x})")),
    }
}

/// CRC-32 (IEEE), as Python's `binascii.crc32`
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// The memory saved in the dump (task TCBs and stacks), by address
struct Mem<'a> {
    segs: Vec<(u32, &'a [u8])>,
}

impl Mem<'_> {
    fn bytes(&self, addr: u32, len: usize) -> Option<&[u8]> {
        self.segs.iter().find_map(|(start, data)| {
            let off = addr.checked_sub(*start)? as usize;
            data.get(off..off.checked_add(len)?)
        })
    }
    fn u32(&self, addr: u32) -> Option<u32> {
        u32_at(self.bytes(addr, 4)?, 0)
    }
    fn task_name(&self, tcb: u32) -> Option<String> {
        let raw = self.bytes(tcb.checked_add(TCB_NAME_OFFSET)?, TASK_NAME_LEN)?;
        let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        let name = &raw[..end];
        (!name.is_empty() && name.iter().all(|b| b.is_ascii_graphic() || *b == b' '))
            .then(|| String::from_utf8_lossy(name).into_owned())
    }
}

struct Note<'a> {
    name: &'a [u8],
    kind: u32,
    desc: &'a [u8],
}

/// The ELF core inside the dump: its machine, notes and memory
struct Core<'a> {
    machine: u16,
    notes: Vec<Note<'a>>,
    mem: Mem<'a>,
}

fn align4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

fn parse_elf(elf: &[u8]) -> Result<Core<'_>, String> {
    if elf.get(..4) != Some(b"\x7fELF") || elf.get(4) != Some(&1) || elf.get(5) != Some(&1) {
        return Err("the core dump does not hold a 32-bit little-endian ELF".into());
    }
    let bad = || "the core dump's ELF is truncated".to_string();
    let machine = u16_at(elf, 18).ok_or_else(bad)?;
    let phoff = u32_at(elf, 28).ok_or_else(bad)? as usize;
    let phentsize = u16_at(elf, 42).ok_or_else(bad)? as usize;
    let phnum = u16_at(elf, 44).ok_or_else(bad)? as usize;
    if phentsize < 32 {
        return Err(bad());
    }
    let mut notes = vec![];
    let mut segs = vec![];
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        let (Some(kind), Some(off), Some(vaddr), Some(size)) =
            (u32_at(elf, ph), u32_at(elf, ph + 4), u32_at(elf, ph + 8), u32_at(elf, ph + 16))
        else {
            return Err(bad());
        };
        let data = elf.get(off as usize..off as usize + size as usize).ok_or_else(bad)?;
        match kind {
            PT_LOAD => segs.push((vaddr, data)),
            PT_NOTE => {
                let mut at = 0;
                while at + 12 <= data.len() {
                    let (namesz, descsz, kind) = (
                        u32_at(data, at).unwrap_or(0) as usize,
                        u32_at(data, at + 4).unwrap_or(0) as usize,
                        u32_at(data, at + 8).unwrap_or(0),
                    );
                    let name_at = at + 12;
                    let desc_at = name_at + align4(namesz);
                    let (Some(name), Some(desc)) =
                        (data.get(name_at..name_at + namesz), data.get(desc_at..desc_at + descsz))
                    else {
                        break;
                    };
                    let name = name.strip_suffix(&[0]).unwrap_or(name);
                    notes.push(Note { name, kind, desc });
                    at = desc_at + align4(descsz);
                }
            }
            _ => {}
        }
    }
    Ok(Core { machine, notes, mem: Mem { segs } })
}

/// Xtensa EXCCAUSE values as ESP-IDF names them in a panic, with what they mean
fn xtensa_cause(cause: u32) -> Option<(&'static str, &'static str)> {
    Some(match cause {
        0 => ("IllegalInstruction", "illegal instruction"),
        2 => ("InstructionFetchError", "physical address or data error during instruction fetch"),
        3 => ("LoadStoreError", "physical address or data error during load or store"),
        4 => ("Level1Interrupt", "level-1 interrupt"),
        5 => ("Alloca", "MOVSP instruction with the caller's registers not in the register file"),
        6 => ("IntegerDivideByZero", "integer division by zero"),
        8 => ("Privileged", "privileged operation"),
        9 => ("LoadStoreAlignment", "load or store to an unaligned address"),
        12 => ("InstrPIFDataError", "PIF data error during instruction fetch"),
        13 => ("LoadStorePIFDataError", "PIF data error during load or store"),
        14 => ("InstrPIFAddrError", "PIF address error during instruction fetch"),
        15 => ("LoadStorePIFAddrError", "PIF address error during load or store"),
        20 => ("InstrFetchProhibited", "instruction fetch from a region that does not allow it"),
        28 => ("LoadProhibited", "load from a region that does not allow it (often a NULL or freed pointer)"),
        29 => ("StoreProhibited", "store to a region that does not allow it (often a NULL or freed pointer)"),
        32..=39 => ("CoprocessorDisabled", "coprocessor instruction with the coprocessor disabled"),
        64 => ("UnknownException", "unknown exception"),
        65 => ("DebugException", "unhandled debug exception"),
        66 => ("DoubleException", "double exception"),
        67 => ("KernelException", "unhandled kernel exception"),
        68 => ("CoprocessorException", "coprocessor exception"),
        69 => ("InterruptWDTTimeout", "interrupt watchdog timeout on CPU0"),
        70 => ("InterruptWDTTimeout", "interrupt watchdog timeout on CPU1"),
        71 => ("CacheError", "cached memory accessed with the cache disabled"),
        _ => return None,
    })
}

fn riscv_cause(mcause: u32) -> String {
    if mcause & 0x8000_0000 != 0 {
        return format!("Interrupt {}", mcause & 0x7FFF_FFFF);
    }
    match mcause {
        0 => "Instruction address misaligned",
        1 => "Instruction access fault",
        2 => "Illegal instruction",
        3 => "Breakpoint",
        4 => "Load address misaligned",
        5 => "Load access fault",
        6 => "Store address misaligned",
        7 => "Store access fault",
        8 | 9 | 11 => "Environment call",
        12 => "Instruction page fault",
        13 => "Load page fault",
        15 => "Store page fault",
        _ => return format!("Exception (MCAUSE {mcause})"),
    }
    .into()
}

/// A return address in a0 → the address of the call (the top two bits are the window size; −3: the CALL before
/// the return address), as `esp_cpu_process_stack_pc`
fn xtensa_stack_pc(pc: u32) -> u32 {
    let pc = if pc & 0x8000_0000 != 0 { (pc & 0x3FFF_FFFF) | 0x4000_0000 } else { pc };
    pc.wrapping_sub(3)
}

fn xtensa_sp_sane(sp: u32) -> bool {
    sp.is_multiple_of(16) && (0x3F00_0000..0x6000_0000).contains(&sp)
}

fn xtensa_executable(pc: u32) -> bool {
    (0x4000_0000..0x5000_0000).contains(&pc)
}

/// Walk the windowed-ABI stack like `esp_backtrace_get_next_frame`: each frame's base save area, 16 bytes under
/// its SP, holds the caller's return address and SP. The frames, and whether the walk hit an insane frame.
fn xtensa_backtrace(mem: &Mem, pc: u32, a0: u32, a1: u32) -> (Vec<u64>, bool) {
    let mut bt = vec![xtensa_stack_pc(pc) as u64];
    let (mut next_pc, mut sp) = (a0, a1);
    if !xtensa_sp_sane(sp) {
        return (bt, true);
    }
    while next_pc != 0 && bt.len() < MAX_FRAMES {
        let pc = next_pc;
        // the end of the saved stack: stop, the frames found are right
        let (Some(npc), Some(nsp)) = (mem.u32(sp.wrapping_sub(16)), mem.u32(sp.wrapping_sub(12))) else { break };
        (next_pc, sp) = (npc, nsp);
        if !(xtensa_sp_sane(sp) && xtensa_executable(xtensa_stack_pc(pc))) {
            return (bt, true);
        }
        bt.push(xtensa_stack_pc(pc) as u64);
    }
    (bt, false)
}

/// The core dump on a `coredump` partition (its whole contents). `Ok(None)` when it holds none (erased).
pub fn parse(part: &[u8]) -> Result<Option<CoreDump>, String> {
    if part.len() < 12 || part[..12].iter().all(|b| *b == 0xFF) {
        return Ok(None);
    }
    let tot_len = u32_at(part, 0).unwrap_or(0) as usize;
    let version = u32_at(part, 4).unwrap_or(0);
    let (chip, dump_ver) = (version >> 16, version & 0xFFFF);
    let (hdr, check) = layout(dump_ver)?;
    let sum_len = match check {
        Check::Crc32 => 4,
        Check::Sha256 => 32,
    };
    if tot_len < hdr + sum_len || tot_len > part.len() {
        return Err(format!("the core dump's length ({tot_len} bytes) does not fit the partition"));
    }
    let (body, sum) = part[..tot_len].split_at(tot_len - sum_len);
    let ok = match check {
        Check::Crc32 => u32_at(sum, 0) == Some(crc32(body)),
        Check::Sha256 => Sha256::digest(body)[..] == *sum,
    };
    if !ok {
        return Err("the core dump is damaged (its checksum does not match)".into());
    }
    let core = parse_elf(&body[hdr..])?;

    let note = |name: &[u8], kind: u32| core.notes.iter().find(|n| n.name == name && n.kind == kind);
    let tasks: Vec<&Note> = core.notes.iter().filter(|n| n.name == b"CORE" && n.kind == NT_PRSTATUS).collect();
    let extra = note(b"ESP_EXTRA_INFO", NT_ESP_EXTRA_INFO).map(|n| n.desc).unwrap_or(&[]);
    let app_sha = note(b"ESP_CORE_DUMP_INFO", NT_ESP_INFO).and_then(|n| n.desc.get(4..)).map(|s| {
        let end = s.iter().position(|b| *b == 0).unwrap_or(s.len());
        String::from_utf8_lossy(&s[..end]).to_lowercase()
    });
    let panic = note(b"ESP_PANIC_DETAILS", NT_ESP_PANIC_DETAILS)
        .map(|n| String::from_utf8_lossy(n.desc).trim_end_matches('\0').trim().to_string())
        .filter(|s| !s.is_empty());

    // the crashed task: the one the extra info names, else the first (ESP-IDF writes it first)
    let tcb = u32_at(extra, 0).filter(|t| *t != CURR_TASK_MARKER && *t != 0);
    let crashed = tcb
        .and_then(|t| tasks.iter().find(|n| u32_at(n.desc, PR_PID) == Some(t)))
        .or(tasks.first())
        .ok_or("the core dump has no task registers")?;
    let tcb = u32_at(crashed.desc, PR_PID).unwrap_or(0);
    let reg = |i: usize| u32_at(crashed.desc, PR_REG + i * 4).unwrap_or(0);
    let task = core.mem.task_name(tcb);

    let mut info = CrashInfo { elf_sha: app_sha.clone().filter(|s| !s.is_empty()), ..Default::default() };
    let mut cause = None;
    let arch;
    match core.machine {
        EM_XTENSA => {
            arch = "Xtensa";
            let (pc, a0, a1) = (reg(0), reg(XT_AR0), reg(XT_AR0 + 1));
            info.pc.push(("PC", pc as u64));
            (info.backtrace, info.corrupted) = xtensa_backtrace(&core.mem, pc, a0, a1);
            // the extra info: crashed TCB, then (index, value) pairs: EXCCAUSE first, EXCVADDR second
            if let (Some(c), Some(vaddr)) = (u32_at(extra, 8), u32_at(extra, 16)) {
                cause = Some(match xtensa_cause(c) {
                    Some((name, what)) => format!("{name}: {what}"),
                    None if c == 0xFFFF => "unknown cause (the crashed task's frame was not saved)".into(),
                    None => format!("EXCCAUSE 0x{c:x}"),
                });
                if vaddr != 0 {
                    info.fault_addr = Some(format!("EXCVADDR 0x{vaddr:08x}"));
                }
            }
        }
        EM_RISCV => {
            arch = "RISC-V";
            let regs: Vec<u32> = (0..32).map(reg).collect();
            if regs[0] != RISCV_FAKE_PC {
                info.pc.push(("MEPC", regs[0] as u64));
                info.pc.push(("RA", regs[1] as u64));
            }
            // the exception frame: the 32 saved registers followed by mstatus, mtvec, mcause, mtval, mhartid
            if let Some((mcause, mtval)) = riscv_csrs(&core.mem, &regs) {
                cause = Some(riscv_cause(mcause));
                if mtval != 0 {
                    info.fault_addr = Some(format!("MTVAL 0x{mtval:08x}"));
                }
            }
        }
        m => return Err(format!("unknown processor in the core dump (ELF machine 0x{m:x})")),
    }
    let task_label = match &task {
        Some(name) => format!("'{name}' (TCB 0x{tcb:08x})"),
        None => format!("TCB 0x{tcb:08x}"),
    };
    info.reason = match (&panic, &cause) {
        (Some(p), _) => p.clone(),
        (None, Some(c)) => c.clone(),
        (None, None) => format!("Crash in task {task_label}"),
    };

    let mut summary = vec![
        format!("Core dump from the flash: {} ({arch}), format {}.{}", chip_name(chip), dump_ver >> 8, dump_ver & 0xFF),
        format!("Crashed task: {task_label}"),
    ];
    if let Some(c) = &cause {
        summary.push(format!("Exception: {c}"));
    }
    if let Some(p) = &panic {
        summary.push(format!("Panic details: {p}"));
    }
    if let Some(f) = &info.fault_addr {
        summary.push(format!("Fault address: {f}"));
    }
    if let Some((k, pc)) = info.pc.first() {
        summary.push(format!("{k}: 0x{pc:08x}"));
    }
    if !info.backtrace.is_empty() {
        let bt: Vec<String> = info.backtrace.iter().map(|a| format!("0x{a:08x}")).collect();
        summary.push(format!("Backtrace: {}{}", bt.join(" "), if info.corrupted { " |<-CORRUPTED" } else { "" }));
    }
    let names: Vec<String> = tasks
        .iter()
        .filter_map(|n| u32_at(n.desc, PR_PID))
        .map(|t| core.mem.task_name(t).unwrap_or_else(|| format!("0x{t:08x}")))
        .collect();
    summary.push(format!("Tasks ({}): {}", names.len(), names.join(", ")));
    if let Some(sha) = &app_sha {
        summary.push(format!("ELF file SHA256: {sha}"));
    }
    Ok(Some(CoreDump { info, summary }))
}

/// RISC-V: mcause and mtval of the crashed task, from its exception frame found by its saved registers (only when
/// found at exactly one address, as esp-coredump does)
fn riscv_csrs(mem: &Mem, regs: &[u32]) -> Option<(u32, u32)> {
    if regs.len() != 32 || regs[0] == RISCV_FAKE_PC {
        return None;
    }
    let head: Vec<u8> = regs.iter().flat_map(|r| r.to_le_bytes()).collect();
    let mut found = None;
    for (_, data) in &mem.segs {
        let mut at = 0;
        while at + head.len() + 20 <= data.len() {
            if data[at..at + head.len()] == head[..] {
                let csr = &data[at + head.len()..];
                if found.is_some() {
                    return None;
                }
                found = Some((u32_at(csr, 8)?, u32_at(csr, 12)?));
            }
            at += 4;
        }
    }
    found
}

/// Build a core dump image (format 1.4, SHA256): the tests' and the demo boards'. Xtensa, one crashed task with
/// its name, its registers (pc, a0, a1), its stack and the extra info.
pub struct Fixture<'a> {
    pub chip: u32,
    pub tcb: u32,
    pub name: &'a str,
    pub pc: u32,
    pub a0: u32,
    pub a1: u32,
    /// (address, words) of the saved stack
    pub stack: (u32, Vec<u32>),
    pub exccause: u32,
    pub excvaddr: u32,
    pub panic: Option<&'a str>,
    pub app_sha: &'a str,
}

impl Fixture<'_> {
    pub fn build(&self) -> Vec<u8> {
        let note = |name: &str, kind: u32, desc: &[u8]| {
            let mut n = vec![];
            let name = format!("{name}\0");
            n.extend((name.len() as u32).to_le_bytes());
            n.extend((desc.len() as u32).to_le_bytes());
            n.extend(kind.to_le_bytes());
            n.extend(name.as_bytes());
            n.resize(align4(n.len()), 0);
            n.extend(desc);
            n.resize(align4(n.len()), 0);
            n
        };
        let mut prstatus = vec![0u8; PR_REG + 129 * 4];
        prstatus[PR_PID..PR_PID + 4].copy_from_slice(&self.tcb.to_le_bytes());
        for (i, v) in [(0, self.pc), (XT_AR0, self.a0), (XT_AR0 + 1, self.a1)] {
            prstatus[PR_REG + i * 4..PR_REG + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut info = 0x0104u32.to_le_bytes().to_vec();
        let mut sha = self.app_sha.as_bytes().to_vec();
        sha.resize(66, 0);
        info.extend(sha);
        let mut extra = vec![];
        for w in [self.tcb, 232, self.exccause, 238, self.excvaddr, 0] {
            extra.extend(w.to_le_bytes());
        }
        let mut notes = note("CORE", NT_PRSTATUS, &prstatus);
        notes.extend(note("ESP_CORE_DUMP_INFO", NT_ESP_INFO, &info));
        notes.extend(note("ESP_EXTRA_INFO", NT_ESP_EXTRA_INFO, &extra));
        if let Some(p) = self.panic {
            notes.extend(note("ESP_PANIC_DETAILS", NT_ESP_PANIC_DETAILS, p.as_bytes()));
        }
        let mut tcb = vec![0u8; 0x60];
        let n = self.name.len().min(TASK_NAME_LEN - 1);
        tcb[TCB_NAME_OFFSET as usize..TCB_NAME_OFFSET as usize + n].copy_from_slice(&self.name.as_bytes()[..n]);
        let stack: Vec<u8> = self.stack.1.iter().flat_map(|w| w.to_le_bytes()).collect();
        let segs: [(u32, u32, &[u8]); 3] =
            [(PT_NOTE, 0, &notes), (PT_LOAD, self.tcb, &tcb), (PT_LOAD, self.stack.0, &stack)];

        let mut elf = vec![0u8; 52];
        elf[..6].copy_from_slice(b"\x7fELF\x01\x01");
        elf[16..18].copy_from_slice(&4u16.to_le_bytes()); // ET_CORE
        elf[18..20].copy_from_slice(&EM_XTENSA.to_le_bytes());
        elf[28..32].copy_from_slice(&52u32.to_le_bytes());
        elf[42..44].copy_from_slice(&32u16.to_le_bytes());
        elf[44..46].copy_from_slice(&(segs.len() as u16).to_le_bytes());
        let mut off = 52 + 32 * segs.len() as u32;
        for (kind, vaddr, data) in &segs {
            for w in [*kind, off, *vaddr, *vaddr, data.len() as u32, data.len() as u32, 6, 4] {
                elf.extend(w.to_le_bytes());
            }
            off += data.len() as u32;
        }
        for (_, _, data) in &segs {
            elf.extend(*data);
        }
        let tot = 12 + elf.len() + 32;
        let mut out = vec![];
        out.extend((tot as u32).to_le_bytes());
        out.extend(((self.chip << 16) | 0x0104).to_le_bytes());
        out.extend(0u32.to_le_bytes()); // chip revision
        out.extend(&elf);
        let sum = Sha256::digest(&out);
        out.extend(sum);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// main() → app_step() → crash_here(), with each frame's base save area under its SP
    fn fixture() -> Fixture<'static> {
        // frames: SP0 0x3ffb8f60 (crash_here), SP1 0x3ffb8f90 (app_step), SP2 0x3ffb8fc0 (main)
        let base = 0x3ffb_8f00;
        let mut stack = vec![0u32; 0x100 / 4];
        let mut put = |addr: u32, v: u32| stack[((addr - base) / 4) as usize] = v;
        put(0x3ffb_8f60 - 16, 0x800d_4f13); // caller of app_step: main, 0x400d4f10
        put(0x3ffb_8f60 - 12, 0x3ffb_8f90);
        put(0x3ffb_8f90 - 16, 0); // the end of the chain
        put(0x3ffb_8f90 - 12, 0x3ffb_8fc0);
        Fixture {
            chip: 9,
            tcb: 0x3ffb_9100,
            name: "control",
            pc: 0x400d_5a1c,
            a0: 0x800d_5b8b, // app_step, 0x400d5b88
            a1: 0x3ffb_8f60,
            stack: (base, stack),
            exccause: 28,
            excvaddr: 0x10,
            panic: None,
            app_sha: "a3f19c0be2d4",
        }
    }

    #[test]
    fn decodes_an_xtensa_dump() {
        let cd = parse(&fixture().build()).unwrap().unwrap();
        assert_eq!(cd.info.pc, vec![("PC", 0x400d_5a1c)]);
        assert_eq!(cd.info.backtrace, vec![0x400d_5a19, 0x400d_5b88, 0x400d_4f10]);
        assert!(!cd.info.corrupted);
        assert!(cd.info.reason.starts_with("LoadProhibited"));
        assert_eq!(cd.info.fault_addr.as_deref(), Some("EXCVADDR 0x00000010"));
        assert_eq!(cd.info.elf_sha.as_deref(), Some("a3f19c0be2d4"));
        let text = cd.summary.join("\n");
        assert!(text.contains("ESP32-S3 (Xtensa), format 1.4"), "{text}");
        assert!(text.contains("Crashed task: 'control'"), "{text}");
    }

    #[test]
    fn the_panic_message_is_the_reason() {
        let mut f = fixture();
        f.panic = Some("assert failed: app_step main.c:42 (speed < MAX)");
        let cd = parse(&f.build()).unwrap().unwrap();
        assert_eq!(cd.info.reason, "assert failed: app_step main.c:42 (speed < MAX)");
    }

    #[test]
    fn empty_damaged_and_unknown() {
        assert!(parse(&[0xFF; 0x10000]).unwrap().is_none());
        let mut img = fixture().build();
        let last = img.len() - 40;
        img[last] ^= 1;
        assert!(parse(&img).unwrap_err().contains("checksum"));
        let mut img = fixture().build();
        img[4] = 0x02; // binary format 0.2
        img[5] = 0x00;
        assert!(parse(&img).unwrap_err().contains("binary"));
        assert!(parse(&[0u8; 64]).is_err());
    }

    #[test]
    fn a_broken_stack_is_marked_corrupted() {
        let mut f = fixture();
        f.stack.1[(0x3ffb_8f60 - 12 - 0x3ffb_8f00) / 4] = 0x1234_5677; // an insane SP
        let cd = parse(&f.build()).unwrap().unwrap();
        assert_eq!(cd.info.backtrace, vec![0x400d_5a19]);
        assert!(cd.info.corrupted);
    }

    #[test]
    fn crc32_matches_binascii() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
