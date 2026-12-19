//! Serial ports: listing them with their USB identity, opening them with a frame / flow setup, and the two
//! halves of an open port (the reader thread's half and the shared control half).

use parking_lot::Mutex;
use serde_json::{Value, json};
use serialport::{DataBits, FlowControl, Parity, SerialPort, SerialPortType, StopBits};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// Write timeout. It belongs to the port, not to the handle: it also applies to reads, which is why the reader
/// never waits for data (see `SerialReader`).
const PORT_TIMEOUT: Duration = Duration::from_millis(500);
/// How often the reader looks for new bytes
const POLL_PERIOD: Duration = Duration::from_millis(2);

/// The reader thread's half of a port
pub trait LinkReader: Send {
    /// The bytes that arrived, `None` if nothing did (after a short wait), an error if the port is gone
    fn poll(&mut self) -> io::Result<Option<Vec<u8>>>;
}

/// The control half: writes and modem lines, shared by the request handlers
pub trait LinkCtl: Send {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    fn set_dtr(&mut self, level: bool) -> io::Result<()>;
    fn set_rts(&mut self, level: bool) -> io::Result<()>;
    /// A new speed on the open port (DTR / RTS stay as they are: the board is not reset)
    fn set_baud(&mut self, baud: u32) -> io::Result<()>;
}

/// Reads only what already arrived. On Windows `serialport` opens the COM without overlapped I/O and the
/// system queues every write behind the read in progress: a read waiting for data would stall all writes
/// (commands, RESET) until its timeout.
struct SerialReader(Box<dyn SerialPort>);

impl LinkReader for SerialReader {
    fn poll(&mut self) -> io::Result<Option<Vec<u8>>> {
        let available = self.0.bytes_to_read().map_err(io::Error::other)? as usize;
        if available == 0 {
            thread::sleep(POLL_PERIOD);
            return Ok(None);
        }
        let mut buf = vec![0; available];
        match self.0.read(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                Ok(Some(buf))
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(None),
            Err(e) => Err(e),
        }
    }
}

struct SerialCtl(Box<dyn SerialPort>);

impl LinkCtl for SerialCtl {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.write_all(data)?;
        self.0.flush()
    }
    fn set_dtr(&mut self, level: bool) -> io::Result<()> {
        self.0.write_data_terminal_ready(level).map_err(io::Error::other)
    }
    fn set_rts(&mut self, level: bool) -> io::Result<()> {
        self.0.write_request_to_send(level).map_err(io::Error::other)
    }
    fn set_baud(&mut self, baud: u32) -> io::Result<()> {
        self.0.set_baud_rate(baud).map_err(io::Error::other)
    }
}

/// The control half of an open port, with the last DTR / RTS levels set (the OS can't report them back)
pub struct PortIo {
    ctl: Mutex<Box<dyn LinkCtl>>,
    dtr: AtomicBool,
    rts: AtomicBool,
}

impl PortIo {
    pub fn new(ctl: Box<dyn LinkCtl>, dtr: bool, rts: bool) -> Self {
        Self { ctl: Mutex::new(ctl), dtr: AtomicBool::new(dtr), rts: AtomicBool::new(rts) }
    }
    pub fn write(&self, data: &[u8]) -> io::Result<()> {
        self.ctl.lock().write_all(data)
    }
    /// Drive both lines. On the way it never passes through DTR=0 + RTS=1 (on ESP32 boards that holds the
    /// chip in reset): RTS goes first when it falls, DTR first otherwise. The first line is written again at
    /// the end because some Windows drivers only send one line's change along with a write of the other
    /// (usbser.sys sends RTS on a DTR write); esptool works around both cases the same way.
    pub fn set_lines(&self, dtr: bool, rts: bool) -> io::Result<()> {
        let rts_first = !rts && self.rts();
        let mut ctl = self.ctl.lock();
        let mut write = |rts_line: bool| -> io::Result<()> {
            if rts_line {
                ctl.set_rts(rts)?;
                self.rts.store(rts, Ordering::Relaxed);
            } else {
                ctl.set_dtr(dtr)?;
                self.dtr.store(dtr, Ordering::Relaxed);
            }
            Ok(())
        };
        write(rts_first)?;
        write(!rts_first)?;
        write(rts_first)
    }
    pub fn set_baud(&self, baud: u32) -> io::Result<()> {
        self.ctl.lock().set_baud(baud)
    }
    pub fn dtr(&self) -> bool {
        self.dtr.load(Ordering::Relaxed)
    }
    pub fn rts(&self) -> bool {
        self.rts.load(Ordering::Relaxed)
    }
}

/// An opened port: the reader's half and the control half
pub struct Opened {
    pub reader: Box<dyn LinkReader>,
    pub io: PortIo,
}

/// Frame / flow settings (8N1, no flow control by default)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SerialCfg {
    pub bytesize: u8,
    pub parity: char,
    pub stopbits: f32,
    pub flow: &'static str,
}

impl Default for SerialCfg {
    fn default() -> Self {
        Self { bytesize: 8, parity: 'N', stopbits: 1.0, flow: "none" }
    }
}

const FLOWS: [&str; 4] = ["none", "rtscts", "xonxoff", "dsrdtr"];

impl SerialCfg {
    /// Validated settings: anything unknown falls back to 8N1, no flow control
    pub fn new(bytesize: i64, parity: &str, stopbits: f64, flow: &str) -> Self {
        let parity = parity.trim().to_uppercase().chars().next().filter(|c| "NEOMS".contains(*c)).unwrap_or('N');
        let stopbits = [1.0, 1.5, 2.0].into_iter().find(|s| (s - stopbits as f32).abs() < 1e-6).unwrap_or(1.0);
        Self {
            bytesize: if (5..=8).contains(&bytesize) { bytesize as u8 } else { 8 },
            parity,
            stopbits,
            flow: FLOWS.into_iter().find(|f| *f == flow).unwrap_or("none"),
        }
    }

    pub fn to_json(self) -> Value {
        let stopbits = if self.stopbits.fract() == 0.0 { json!(self.stopbits as i64) } else { json!(self.stopbits) };
        json!({ "bytesize": self.bytesize, "parity": self.parity.to_string(), "stopbits": stopbits, "flow": self.flow })
    }

    /// Short form like 8N1 (+ flow control)
    pub fn label(&self) -> String {
        let sb = if self.stopbits.fract() == 0.0 {
            format!("{}", self.stopbits as i64)
        } else {
            format!("{}", self.stopbits)
        };
        let mut label = format!("{}{}{}", self.bytesize, self.parity, sb);
        if self.flow != "none" {
            label.push(' ');
            label.push_str(self.flow);
        }
        label
    }
}

/// Open a real serial port with the given baud + frame / flow settings and the lines at their levels at rest
/// (DTR, RTS: the connection profile's). On Windows the port opens with both lines off (`serialport` sets
/// them in the same `SetCommState` as the frame), so nothing moves before they are set here.
pub fn open_serial(device: &str, baud: u32, cfg: &SerialCfg, idle: (bool, bool)) -> Result<Opened, String> {
    let data_bits = match cfg.bytesize {
        5 => DataBits::Five,
        6 => DataBits::Six,
        7 => DataBits::Seven,
        _ => DataBits::Eight,
    };
    let parity = match cfg.parity {
        'E' => Parity::Even,
        'O' => Parity::Odd,
        'N' => Parity::None,
        other => return Err(format!("parity {other} (mark/space) is not supported")),
    };
    let stop_bits = match cfg.stopbits {
        2.0 => StopBits::Two,
        1.0 => StopBits::One,
        _ => return Err("1.5 stop bits are not supported".into()),
    };
    let flow = match cfg.flow {
        "rtscts" => FlowControl::Hardware,
        "xonxoff" => FlowControl::Software,
        // dsrdtr: serialport has no DSR/DTR handshake; DTR stays asserted
        _ => FlowControl::None,
    };
    let port = serialport::new(device, baud)
        .data_bits(data_bits)
        .parity(parity)
        .stop_bits(stop_bits)
        .flow_control(flow)
        .timeout(PORT_TIMEOUT)
        .open()
        .map_err(|e| format!("could not open port '{device}': {e}"))?;
    let mut ctl = port.try_clone().map_err(|e| format!("could not open port '{device}': {e}"))?;
    let (dtr, rts) = idle;
    let io = if cfg.flow == "rtscts" {
        // RTS belongs to the flow control
        let dtr = ctl.write_data_terminal_ready(dtr).is_ok() && dtr;
        PortIo::new(Box::new(SerialCtl(ctl)), dtr, false)
    } else {
        // The levels after opening depend on the OS. Starting from the opposite ones, `set_lines` writes both
        // lines in an order that is safe from either. A port without the lines keeps what could be set.
        let io = PortIo::new(Box::new(SerialCtl(ctl)), !dtr, !rts);
        let _ = io.set_lines(dtr, rts);
        io
    };
    Ok(Opened { reader: Box::new(SerialReader(port)), io })
}

/// A port as listed by the system
#[derive(Clone, Debug)]
pub struct PortEntry {
    pub device: String,
    pub description: String,
    pub hwid: String,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub serial: Option<String>,
    /// USB interface number: a device with several CDCs has one port per interface
    pub interface: Option<u8>,
    /// The USB descriptor's name (the interface's string, else the product's): "USB JTAG/serial debug unit",
    /// "TinyUSB CDC"... On Windows the system's port name hides it, so it is read apart (`win::bus_names`).
    pub usb_desc: Option<String>,
}

impl PortEntry {
    /// Stable USB identity (vid:pid:serial, then #interface when known), `?` for what is unknown
    pub fn usb_id(&self) -> String {
        let hex = |v: Option<u16>| v.map(|v| format!("{v:04x}")).unwrap_or_else(|| "?".into());
        let mut id = format!("{}:{}:{}", hex(self.vid), hex(self.pid), self.serial.as_deref().unwrap_or("?"));
        if let Some(i) = self.interface {
            id.push_str(&format!("#{i}"));
        }
        id
    }
}

pub fn list_system_ports() -> Vec<PortEntry> {
    let Ok(ports) = serialport::available_ports() else { return vec![] };
    #[cfg(windows)]
    let bus_names = win::bus_names();
    ports
        .into_iter()
        .map(|p| match p.port_type {
            SerialPortType::UsbPort(usb) => {
                let mut description = usb.product.clone().unwrap_or_else(|| "USB serial device".into());
                if !description.contains(&p.port_name) {
                    description = format!("{description} ({})", p.port_name);
                }
                let mut hwid = format!("USB VID:PID={:04X}:{:04X}", usb.vid, usb.pid);
                if let Some(sn) = &usb.serial_number {
                    hwid.push_str(&format!(" SER={sn}"));
                }
                #[cfg(windows)]
                let usb_desc = bus_names.get(&p.port_name).cloned();
                #[cfg(not(windows))]
                let usb_desc = usb.product.clone();
                PortEntry {
                    device: p.port_name,
                    description,
                    hwid,
                    vid: Some(usb.vid),
                    pid: Some(usb.pid),
                    serial: usb.serial_number,
                    interface: usb.interface,
                    usb_desc,
                }
            }
            _ => PortEntry {
                description: p.port_name.clone(),
                device: p.port_name,
                hwid: "n/a".into(),
                vid: None,
                pid: None,
                serial: None,
                interface: None,
                usb_desc: None,
            },
        })
        .collect()
}

#[cfg(windows)]
mod win {
    use std::collections::HashMap;
    use std::ptr;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DICS_FLAG_GLOBAL, DIGCF_PRESENT, DIREG_DEV, GUID_DEVCLASS_PORTS, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDevicePropertyW, SetupDiOpenDevRegKey,
    };
    use windows_sys::Win32::Devices::Properties::{DEVPKEY_Device_BusReportedDeviceDesc, DEVPROP_TYPE_STRING};
    use windows_sys::Win32::Foundation::{DEVPROPKEY, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Registry::{HKEY, KEY_READ, REG_SZ, RegCloseKey, RegQueryValueExW};

    fn utf16(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    }

    /// The name the USB descriptor gives each present COM port (the bus-reported description), by port name
    pub fn bus_names() -> HashMap<String, String> {
        let mut out = HashMap::new();
        // SAFETY: plain SetupAPI / registry calls on buffers owned here; the set is destroyed at the end
        unsafe {
            let set = SetupDiGetClassDevsW(&GUID_DEVCLASS_PORTS, ptr::null(), ptr::null_mut(), DIGCF_PRESENT);
            if set == INVALID_HANDLE_VALUE as isize {
                return out;
            }
            let mut i = 0;
            loop {
                let mut dev: SP_DEVINFO_DATA = std::mem::zeroed();
                dev.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
                if SetupDiEnumDeviceInfo(set, i, &mut dev) == 0 {
                    break;
                }
                i += 1;
                let Some(port) = port_name(set, &dev) else { continue };
                if let Some(name) = string_prop(set, &dev, &DEVPKEY_Device_BusReportedDeviceDesc) {
                    out.insert(port, name);
                }
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        out
    }

    unsafe fn port_name(set: isize, dev: &SP_DEVINFO_DATA) -> Option<String> {
        let key: HKEY = unsafe { SetupDiOpenDevRegKey(set, dev, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ) };
        if std::ptr::eq(key, INVALID_HANDLE_VALUE) {
            return None;
        }
        let mut buf = [0u16; 64];
        let mut len = size_of_val(&buf) as u32;
        let mut kind = 0;
        let name: Vec<u16> = "PortName\0".encode_utf16().collect();
        let err =
            unsafe { RegQueryValueExW(key, name.as_ptr(), ptr::null(), &mut kind, buf.as_mut_ptr().cast(), &mut len) };
        unsafe { RegCloseKey(key) };
        (err == 0 && kind == REG_SZ).then(|| utf16(&buf)).filter(|s| !s.is_empty())
    }

    unsafe fn string_prop(set: isize, dev: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut kind = 0;
        let ok = unsafe {
            SetupDiGetDevicePropertyW(
                set,
                dev,
                key,
                &mut kind,
                buf.as_mut_ptr().cast(),
                size_of_val(&buf) as u32,
                ptr::null_mut(),
                0,
            )
        };
        (ok != 0 && kind == DEVPROP_TYPE_STRING).then(|| utf16(&buf)).filter(|s| !s.is_empty())
    }
}

/// USB identity of a device name, None if it is not present
pub fn usb_id_in(ports: &[PortEntry], device: &str) -> Option<String> {
    ports.iter().find(|p| p.device == device).map(PortEntry::usb_id)
}

/// Current device name (e.g. COM5) of a known USB identity, None if that board is not plugged in or the
/// identity can't tell boards apart (no USB info, no serial number). An identity saved without the interface
/// (older workspaces) matches the device's first port.
pub fn find_by_usb_id(ports: &[PortEntry], usb_id: &str) -> Option<String> {
    if usb_id.is_empty() || usb_id.contains('?') {
        return None;
    }
    let exact = ports.iter().find(|p| p.usb_id() == usb_id);
    let legacy = || {
        (!usb_id.contains('#')).then(|| ports.iter().find(|p| p.usb_id().split('#').next() == Some(usb_id))).flatten()
    };
    exact.or_else(legacy).map(|p| p.device.clone())
}

/// The system's entry of a device name
pub fn entry_of<'a>(ports: &'a [PortEntry], device: &str) -> Option<&'a PortEntry> {
    ports.iter().find(|p| p.device == device)
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::sync::Arc;

    pub type Seen = Arc<Mutex<Vec<(bool, bool)>>>;

    /// A control half that records the (DTR, RTS) levels after every line write
    struct LineLog {
        seen: Seen,
        dtr: bool,
        rts: bool,
    }

    impl LinkCtl for LineLog {
        fn write_all(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }
        fn set_dtr(&mut self, level: bool) -> io::Result<()> {
            self.dtr = level;
            self.seen.lock().push((self.dtr, self.rts));
            Ok(())
        }
        fn set_rts(&mut self, level: bool) -> io::Result<()> {
            self.rts = level;
            self.seen.lock().push((self.dtr, self.rts));
            Ok(())
        }
        fn set_baud(&mut self, _: u32) -> io::Result<()> {
            Ok(())
        }
    }

    /// A port with the lines at those levels, and what its line writes go through
    pub fn port(dtr: bool, rts: bool) -> (PortIo, Seen) {
        let seen = Seen::default();
        (PortIo::new(Box::new(LineLog { seen: seen.clone(), dtr, rts }), dtr, rts), seen)
    }

    /// The levels the lines went through, repeats dropped
    pub fn states(seen: &Seen) -> Vec<(bool, bool)> {
        let mut v = seen.lock().clone();
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(device: &str, vid: Option<u16>, serial: Option<&str>) -> PortEntry {
        PortEntry {
            device: device.into(),
            description: String::new(),
            hwid: String::new(),
            vid,
            pid: vid.map(|_| 0x1001),
            serial: serial.map(str::to_string),
            interface: None,
            usb_desc: None,
        }
    }

    #[test]
    fn cfg_is_validated() {
        assert_eq!(SerialCfg::new(9, "x", 3.0, "bogus"), SerialCfg::default());
        let c = SerialCfg::new(7, "e", 2.0, "rtscts");
        assert_eq!(c.label(), "7E2 rtscts");
        assert_eq!(SerialCfg::new(8, "N", 1.5, "none").label(), "8N1.5");
        assert_eq!(SerialCfg::default().to_json()["stopbits"], json!(1));
    }

    #[test]
    fn usb_identity() {
        let ports = vec![
            entry("COM1", None, None),
            entry("COM5", Some(0x303a), Some("AB:CD")),
            entry("COM7", Some(0x1a86), None),
        ];
        assert_eq!(usb_id_in(&ports, "COM5").as_deref(), Some("303a:1001:AB:CD"));
        assert_eq!(usb_id_in(&ports, "COM1").as_deref(), Some("?:?:?"));
        assert_eq!(usb_id_in(&ports, "COM9"), None);
        assert_eq!(find_by_usb_id(&ports, "303a:1001:AB:CD").as_deref(), Some("COM5"));
        // without a serial number two equal adapters can't be told apart
        assert_eq!(find_by_usb_id(&ports, "1a86:1001:?"), None);
        // a device with two CDCs: one identity per interface
        let cdc = |device, i| PortEntry { interface: Some(i), ..entry(device, Some(0x303a), Some("EF")) };
        let ports = vec![cdc("COM8", 0), cdc("COM9", 2)];
        assert_eq!(usb_id_in(&ports, "COM9").as_deref(), Some("303a:1001:EF#2"));
        assert_eq!(find_by_usb_id(&ports, "303a:1001:EF#2").as_deref(), Some("COM9"));
        assert_eq!(find_by_usb_id(&ports, "303a:1001:EF").as_deref(), Some("COM8"), "saved without the interface");
    }

    #[test]
    fn lines_never_pass_through_reset() {
        use testing::{port, states};
        // both down from idle: RTS first, so not through DTR=0 + RTS=1
        let (io, seen) = port(true, true);
        io.set_lines(false, false).unwrap();
        assert_eq!(states(&seen), [(true, false), (false, false)]);
        assert!(!io.dtr() && !io.rts());
        // both up: DTR first
        let (io, seen) = port(false, false);
        io.set_lines(true, true).unwrap();
        assert_eq!(states(&seen), [(true, false), (true, true)]);
        // one line: both are written, the first one twice (Windows drivers)
        let (io, seen) = port(true, true);
        io.set_lines(true, false).unwrap();
        assert_eq!(seen.lock().len(), 3);
        assert_eq!(states(&seen), [(true, false)]);
    }
}
