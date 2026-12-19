//! Demo mode (`--demo`): the real app with simulated boards, no hardware needed. Used for manual testing and
//! for the documentation screenshots.
//!
//! Four simulated ports (COM5, COM7, COM9, COM11). COM5 and COM7 print realistic ESP-IDF output and start connected
//! in two consoles; the boards loop back what is sent to them, like `loop://`. The data folder is a fresh
//! temporary one (the user's real setup is never touched), the host identity is fake and console 1 has a fake
//! .elf decoder, so the crash modal shows decoded frames.
//!
//!   POST /__demo/crash?port=COM5        → inject a panic + reboot on that board
//!   POST /__demo/boot?port=COM5         → inject a ROM boot banner
//!   POST /__demo/pause?port=COM7&on=1   → stop / resume a board's output

use crate::crash::{ElfDecoder, Lookup};
use crate::flash::{FlashJob, FlashOp, Outcome};
use crate::coredump::Fixture;
use crate::partitions;

/// Where the demo boards' table puts the coredump partition
const DEMO_COREDUMP_AT: u32 = 0xff0000;
use crate::serial::{LinkCtl, LinkReader, Opened, PortEntry, PortIo, SerialCfg};
use crate::state::{App, port_path};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const DEMO_PORT: u16 = 8799;
/// Bytes kept for a board nobody is reading
const PIPE_CAP: usize = 64 * 1024;

/// The speed the demo boards talk at: at any other one, what they print reads as garbage
const DEMO_BAUD: u32 = 115200;

/// What a simulated board printed and nobody read yet, and the speed the port is open at
#[derive(Default)]
struct Pipe(Mutex<VecDeque<u8>>, std::sync::atomic::AtomicU32);

impl Pipe {
    fn push(&self, data: &[u8]) {
        let mut b = self.0.lock();
        b.extend(data);
        let excess = b.len().saturating_sub(PIPE_CAP);
        b.drain(..excess);
    }
}

struct PipeReader(Arc<Pipe>);

impl LinkReader for PipeReader {
    fn poll(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut data: Vec<u8> = self.0.0.lock().drain(..).collect();
        if data.is_empty() {
            thread::sleep(Duration::from_millis(2));
            return Ok(None);
        }
        // the wrong speed: bytes come out mangled (the line breaks stay, so the console shows garbage lines)
        if self.0.1.load(std::sync::atomic::Ordering::Relaxed) != DEMO_BAUD {
            for b in data.iter_mut().filter(|b| **b != b'\n') {
                *b = (b.wrapping_mul(37) ^ 0xc3) | 0x80;
            }
        }
        Ok(Some(data))
    }
}

struct PipeCtl(Arc<Pipe>);

impl LinkCtl for PipeCtl {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.push(data); // loop back, like loop://
        Ok(())
    }
    fn set_dtr(&mut self, _: bool) -> io::Result<()> {
        Ok(())
    }
    fn set_rts(&mut self, _: bool) -> io::Result<()> {
        Ok(())
    }
    fn set_baud(&mut self, baud: u32) -> io::Result<()> {
        self.0.1.store(baud, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

struct Board {
    entry: PortEntry,
    pipe: Arc<Pipe>,
}

pub struct Demo {
    boards: Vec<Board>,
    paused: Mutex<HashMap<String, bool>>,
    /// Boards with a core dump on their pretend flash: COM5 at start, any board after an injected crash, none
    /// after erasing the coredump partition or the whole flash
    cores: Mutex<HashMap<String, bool>>,
    t0: Instant,
}

/// Frames of the fake .elf (crash modal)
const FRAMES: [(u64, &str, &str, u32); 4] = [
    (0x400D5A1C, "motor_apply_duty", "main/motor/motor_ctrl.c", 214),
    (0x400D5B88, "pid_step", "main/motor/pid.c", 88),
    (0x400D4F10, "control_task", "main/app_tasks.c", 131),
    (0x4008A2E5, "vPortTaskWrapper", "FreeRTOS-Kernel/portable/xtensa/port.c", 162),
];

impl Demo {
    pub fn new() -> Arc<Self> {
        let board = |id: &str, description: &str, vid: u16, pid: u16| Board {
            entry: PortEntry {
                device: port_path(id),
                description: format!("{description} ({id})"),
                hwid: format!("USB VID:PID={vid:04X}:{pid:04X}"),
                vid: Some(vid),
                pid: Some(pid),
                serial: Some(format!("DEMO-{id}")),
                interface: None,
                usb_desc: Some(description.to_string()),
            },
            pipe: Arc::new(Pipe::default()),
        };
        Arc::new(Self {
            boards: vec![
                board("COM5", "USB JTAG/serial debug unit", 0x303a, 0x1001),
                board("COM7", "USB-Enhanced-SERIAL CH343", 0x1a86, 0x55d3),
                board("COM9", "Silicon Labs CP210x USB to UART Bridge", 0x10c4, 0xea60),
                // an ESP32-S3 on its USB-OTG port: same PID as the USB-Serial/JTAG, told apart by its descriptor
                board("COM11", "TinyUSB CDC", 0x303a, 0x1001),
            ],
            paused: Mutex::new(HashMap::new()),
            cores: Mutex::new(HashMap::from([("COM5".to_string(), true)])),
            t0: Instant::now(),
        })
    }

    pub fn ports(&self) -> Vec<PortEntry> {
        self.boards.iter().map(|b| b.entry.clone()).collect()
    }

    fn board(&self, port_id: &str) -> Option<&Board> {
        let path = port_path(port_id);
        self.boards.iter().find(|b| b.entry.device == path)
    }

    /// A simulated board's link, the lines at those levels (None: not a demo port)
    pub fn open(&self, device: &str, baud: u32, (dtr, rts): (bool, bool)) -> Option<Opened> {
        let b = self.boards.iter().find(|b| b.entry.device == device)?;
        b.pipe.0.lock().clear();
        b.pipe.1.store(baud, std::sync::atomic::Ordering::Relaxed);
        Some(Opened {
            reader: Box::new(PipeReader(b.pipe.clone())),
            io: PortIo::new(Box::new(PipeCtl(b.pipe.clone())), dtr, rts),
        })
    }

    pub fn fake_elf() -> Arc<ElfDecoder> {
        ElfDecoder::fake("motor-fw.elf", "a3f19c0be2d4", |addr| {
            FRAMES.iter().find(|f| f.0.abs_diff(addr) <= 3).map(|(_, func, file, line)| Lookup {
                func: Some(func.to_string()),
                file: Some(format!("/home/dev/motor-fw/{file}")),
                line: *line,
            })
        })
    }

    fn write(&self, port_id: &str, text: &str) {
        if let Some(b) = self.board(port_id) {
            b.pipe.push(text.as_bytes());
        }
    }

    /// An ESP-IDF log line: `I (5123) tag: msg`, colored by level
    fn log(&self, port_id: &str, lvl: char, tag: &str, msg: &str) {
        let ms = self.t0.elapsed().as_millis() + 5000;
        let color = match lvl {
            'I' => "\x1b[0;32m",
            'W' => "\x1b[0;33m",
            'E' => "\x1b[0;31m",
            _ => "",
        };
        let end = if color.is_empty() { "" } else { "\x1b[0m" };
        self.write(port_id, &format!("{color}{lvl} ({ms}) {tag}: {msg}{end}\r\n"));
    }

    fn paused(&self, port_id: &str) -> bool {
        self.paused.lock().get(port_id).copied().unwrap_or(false)
    }

    pub fn set_paused(&self, port_id: &str, on: bool) {
        self.paused.lock().insert(port_id.to_string(), on);
    }

    pub fn inject_boot(&self, port_id: &str) {
        for l in [
            "ESP-ROM:esp32s3-20210327",
            "Build:Mar 27 2021",
            "rst:0xc (RTC_SW_CPU_RST),boot:0x8 (SPI_FAST_FLASH_BOOT)",
            "Saved PC:0x420109ae",
            "SPIWP:0xee",
            "mode:DIO, clock div:1",
            "load:0x3fce3818,len:0x1918",
            "entry 0x403c9908",
        ] {
            self.write(port_id, &format!("{l}\r\n"));
            thread::sleep(Duration::from_millis(10));
        }
        self.log(port_id, 'I', "app_init", "motor controller v2.4.1");
        self.log(port_id, 'I', "wifi", "connected, ip 192.168.1.73");
    }

    pub fn inject_crash(&self, port_id: &str) {
        self.cores.lock().insert(port_id.to_string(), true);
        self.set_paused(port_id, true);
        thread::sleep(Duration::from_millis(150));
        for l in [
            "Guru Meditation Error: Core  1 panic'ed (LoadProhibited). Exception was unhandled.",
            "",
            "Core  1 register dump:",
            "PC      : 0x400d5a1c  PS      : 0x00060630  A0      : 0x800d5b8b  A1      : 0x3ffb8f60",
            "A2      : 0x00000000  A3      : 0x3ffb8fa0  A4      : 0x00000064  A5      : 0x00000001",
            "EXCVADDR: 0x00000010  LBEG    : 0x400014fd  LEND    : 0x4000150d  LCOUNT  : 0xffffffff",
            "",
            "Backtrace: 0x400d5a1c:0x3ffb8f60 0x400d5b88:0x3ffb8f90 0x400d4f10:0x3ffb8fc0 0x4008a2e5:0x3ffb8ff0",
            "",
            "ELF file SHA256: a3f19c0be2d4",
            "",
            "Rebooting...",
        ] {
            self.write(port_id, &format!("{l}\r\n"));
            thread::sleep(Duration::from_millis(10));
        }
        thread::sleep(Duration::from_millis(200));
        self.inject_boot(port_id);
        self.set_paused(port_id, false);
    }

    /// A pretend flash job with esptool-like output: writes, erases, reads (from a 16 MB pretend flash with a real
    /// partition table at 0x8000) and the partition table
    pub fn flash(&self, job: &FlashJob, out: &mut dyn FnMut(&str)) -> Result<Outcome, String> {
        const FLASH_SIZE: u32 = 0x100_0000;
        out(&format!("Serial port {}", job.port_path));
        out("Connecting...");
        thread::sleep(Duration::from_millis(400));
        out("Chip is esp32s3 (revision v0.2)");
        out("Flash params: 16MB detected");
        out(&format!("Changed baud rate to {}", job.baud));
        let outcome = match &job.op {
            FlashOp::Write(pairs) => {
                for (addr, data) in pairs.iter().map(|(a, _, d)| (a.unwrap_or(0), d)) {
                    let len = data.len() as u64;
                    for pct in (0..=100).step_by(20) {
                        out(&format!("Writing at 0x{:08x}... ({pct} %)", addr as u64 + len * pct / 100));
                        thread::sleep(Duration::from_millis(120));
                    }
                    out(&format!("Wrote {len} bytes at 0x{addr:08x} (100%)"));
                    out("Hash of data verified.");
                }
                Outcome::Done
            }
            FlashOp::EraseAll => {
                self.cores.lock().insert(job.port_id.clone(), false);
                out("Erasing flash (this may take a while)...");
                thread::sleep(Duration::from_millis(1500));
                out("Chip erase completed successfully");
                Outcome::Done
            }
            FlashOp::Erase { offset, size, what } => {
                if *offset as u64 + *size as u64 > FLASH_SIZE as u64 {
                    return Err(format!("0x{size:x} bytes at 0x{offset:x} go past the end of the flash"));
                }
                if (*offset..offset + size).contains(&DEMO_COREDUMP_AT) {
                    self.cores.lock().insert(job.port_id.clone(), false);
                }
                out(&format!("Erasing {what}: {size} bytes at 0x{offset:08x}..."));
                thread::sleep(Duration::from_millis(500));
                out("Erase completed successfully");
                Outcome::Done
            }
            FlashOp::Read { offset, size, .. } => {
                let size = size.unwrap_or(FLASH_SIZE.saturating_sub(*offset));
                if size == 0 || *offset as u64 + size as u64 > FLASH_SIZE as u64 {
                    return Err(format!("0x{size:x} bytes at 0x{offset:x} go past the end of the flash"));
                }
                for pct in (0..100).step_by(10) {
                    out(&format!("Reading at 0x{:08x}... ({pct} %)", *offset as u64 + size as u64 * pct / 100));
                    thread::sleep(Duration::from_millis(150));
                }
                out(&format!("Read {size} bytes at 0x{offset:08x}. Digest verified."));
                Outcome::Read(Self::fake_flash(*offset, size))
            }
            FlashOp::Partitions { offset } => {
                let data = Self::fake_flash(*offset, partitions::TABLE_SIZE);
                let parts = partitions::parse(&data).map_err(|e| format!("{e} at 0x{offset:x}"))?;
                out(&format!("Partition table at 0x{offset:x}: {} partitions", parts.len()));
                for p in &parts {
                    out(&partitions::describe(p));
                }
                Outcome::Partitions(parts)
            }
            FlashOp::CoreDump { table, .. } => {
                let parts = partitions::parse(&Self::fake_flash(*table, partitions::TABLE_SIZE))
                    .map_err(|e| format!("{e} at 0x{table:x}"))?;
                let part = crate::flash::coredump_partition(&parts)?;
                out(&format!("Reading partition {}: {} bytes at 0x{:08x}", part.label, part.size, part.offset));
                for pct in (0..100).step_by(20) {
                    out(&format!("Reading at 0x{:08x}... ({pct} %)", part.offset + part.size / 100 * pct));
                    thread::sleep(Duration::from_millis(100));
                }
                let mut data = vec![0xFF; part.size as usize];
                if self.cores.lock().get(&job.port_id).copied().unwrap_or(false) {
                    let dump = Self::fake_coredump();
                    data[..dump.len()].copy_from_slice(&dump);
                }
                Outcome::CoreDump { parts, offset: part.offset, data }
            }
        };
        out("Hard resetting via RTS pin...");
        Ok(outcome)
    }

    /// The core dump of the motor controller's crash: the same task and frames as the serial panic of
    /// `inject_crash`, with each frame's caller in the base save area under its SP
    fn fake_coredump() -> Vec<u8> {
        let base = 0x3ffb_8f00;
        let mut stack = vec![0u32; 0x100 / 4];
        let mut put = |addr: u32, v: u32| stack[((addr - base) / 4) as usize] = v;
        put(0x3ffb_8f60 - 16, 0x800d_4f13); // control_task
        put(0x3ffb_8f60 - 12, 0x3ffb_8f90);
        put(0x3ffb_8f90 - 16, 0x8008_a2e8); // vPortTaskWrapper
        put(0x3ffb_8f90 - 12, 0x3ffb_8fc0);
        put(0x3ffb_8fc0 - 16, 0);
        put(0x3ffb_8fc0 - 12, 0x3ffb_8ff0);
        Fixture {
            chip: 9,
            tcb: 0x3ffb_9100,
            name: "control",
            pc: 0x400d_5a1c,
            a0: 0x800d_5b8b, // pid_step
            a1: 0x3ffb_8f60,
            stack: (base, stack),
            exccause: 28,
            excvaddr: 0x10,
            panic: None,
            app_sha: "a3f19c0be2d4",
        }
        .build()
    }

    /// The pretend flash's contents: erased (0xFF) except for the partition table at 0x8000
    fn fake_flash(offset: u32, size: u32) -> Vec<u8> {
        let mut data = vec![0xFF; size as usize];
        let table = partitions::demo_table();
        let (t0, t1) = (partitions::TABLE_OFFSET as u64, partitions::TABLE_OFFSET as u64 + table.len() as u64);
        let (r0, r1) = (offset as u64, offset as u64 + size as u64);
        let (a, b) = (t0.max(r0), t1.min(r1));
        if a < b {
            data[(a - r0) as usize..(b - r0) as usize].copy_from_slice(&table[(a - t0) as usize..(b - t0) as usize]);
        }
        data
    }

    /// Consoles, names, chips and the two connected boards with their output
    pub fn start(self: &Arc<Self>, app: &Arc<App>) {
        {
            let mut s = app.s.lock();
            s.consoles = vec![0, 1];
            s.slot_labels.insert(0, "Motor ctrl".into());
            s.slot_labels.insert(1, "Env sensor".into());
            let chip = |id: &str| serde_json::from_value(json!({ "chip": { "id": id } })).unwrap();
            s.slot_setup.insert(0, chip("esp32"));
            s.slot_setup.insert(1, chip("esp32"));
            s.slot_elf.insert(0, Self::fake_elf());
        }
        crate::ports::connect_port(app, "COM5", 115200, Some(0), SerialCfg::default(), None);
        crate::ports::connect_port(app, "COM7", 115200, Some(1), SerialCfg::default(), None);
        let d = self.clone();
        thread::spawn(move || {
            d.inject_boot("COM5");
            d.motor_feed();
        });
        let d = self.clone();
        thread::spawn(move || d.env_feed());
    }

    fn motor_feed(&self) {
        let mut rng = Rng(0x9e3779b97f4a7c15);
        let mut n = 0u64;
        loop {
            if !self.paused("COM5") {
                let f = n as f64;
                let cur = 0.06 + 0.012 * (f / 14.0).sin() + (rng.next() - 0.5) * 0.006;
                let filt = 0.06 + 0.012 * ((f - 3.0) / 14.0).sin();
                self.write(
                    "COM5",
                    &format!(
                        "D ({}) IMotor: Channel 0 -> Current: {cur:.4} A - Filtered: {filt:.4} A - Raw: {}\r\n",
                        99000 + n * 20,
                        (cur * 8000.0) as i64
                    ),
                );
                if n.is_multiple_of(12) {
                    let rpm = 1500 + (20.0 * (f / 9.0).sin()) as i64;
                    let duty = 42 + (3.0 * (f / 7.0).sin()) as i64;
                    self.log("COM5", 'I', "pid", &format!("setpoint=1500 rpm={rpm} duty={duty}"));
                }
                if n % 31 == 15 {
                    self.log("COM5", 'W', "mqtt", &format!("publish retry (qos=1, msg_id={})", n / 97));
                }
            }
            n += 1;
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn env_feed(&self) {
        let mut rng = Rng(0x2545f4914f6cdd1d);
        let mut n = 0u64;
        loop {
            if !self.paused("COM7") {
                let f = n as f64;
                let t = 23.4 + 0.8 * (f / 40.0).sin() + (rng.next() - 0.5) * 0.08;
                let h = 48.0 - 2.5 * (f / 55.0).sin() + (rng.next() - 0.5) * 0.3;
                let p = 1012.6 + 0.3 * (f / 80.0).sin();
                self.log("COM7", 'I', "env", &format!("temp={t:.2} hum={h:.1} press={p:.1}"));
                if n.is_multiple_of(6) {
                    let (ax, ay, az) = (0.02 * f.sin(), 0.01 * (f / 2.0).cos(), 0.981 + 0.004 * (f / 3.0).sin());
                    self.log("COM7", 'I', "imu", &format!("ax={ax:.3} ay={ay:.3} az={az:.3}"));
                }
                if n % 23 == 11 {
                    self.log("COM7", 'W', "env", "humidity sensor slow response (182 ms)");
                }
                if n % 61 == 30 {
                    self.log("COM7", 'E', "ble", "adv start failed: 0x103");
                }
            }
            n += 1;
            thread::sleep(Duration::from_millis(250));
        }
    }
}

/// xorshift: noise for the simulated readings
struct Rng(u64);

impl Rng {
    /// In [0, 1)
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}
