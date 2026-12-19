//! Connection profiles: what DTR / RTS mean depends on how the board is plugged in (a USB-serial chip with the
//! ESP auto-reset circuit, the ESP32's USB-Serial/JTAG, a USB CDC in the firmware...). A profile sets the line
//! levels at rest (on opening and on every reconnection), the RESET / BOOT actions and whether the speed can
//! be searched. Each console picks one, or `auto`: proposed from the port's USB identity.
//!
//! Convention: true = line active (pyserial's `ser.dtr = True`; on a USB-UART chip the pin goes to 0 V).

use crate::serial::{PortEntry, PortIo};
use serde_json::{Value, json};
use std::io;
use std::thread::sleep;
use std::time::Duration;

/// The console lets the port's USB identity decide
pub const AUTO: &str = "auto";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// USB-serial chip with the ESP auto-reset circuit (CP210x, CH340, CH9102, FTDI on a DevKit)
    EspBridge,
    /// USB-serial adapter wired only to TX / RX / GND
    Bridge,
    /// The USB-Serial/JTAG peripheral of the ESP32-C3 / C6 / H2 / S3
    UsbJtag,
    /// ESP32-S2 / S3 USB-OTG with a TinyUSB CDC in the firmware
    TinyUsb,
    /// USB CDC of other MCUs (RP2040, SAMD, ATmega32U4, nRF52)
    NativeCdc,
    /// Arduino AVR: a DTR edge pulses RESET
    AvrDtr,
}

/// What RESET or BOOT does on a profile
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Line levels (DTR, RTS) in turn, each held for its milliseconds; it ends at rest
    Lines(&'static [(bool, bool, u64)]),
    /// Line coding at 1200 baud, then the lines off: the firmware restarts into its bootloader
    Touch1200,
}

const F: bool = false;
const T: bool = true;

// The auto-reset transistors act on the pair: DTR=0 + RTS=1 holds the chip in reset (EN low), DTR=1 + RTS=0
// pulls IO0 low, (0,0) and (1,1) leave both alone. The USB-Serial/JTAG peripheral (ESP32-S3 TRM, table
// 33.3-2): DTR=0 + RTS=1 resets, DTR=1 + RTS=0 sets the download mode flag, (0,0) clears it, (1,1) does
// nothing. The sequences are esptool's; `PortIo::set_lines` orders each change.

/// EN pulse with IO0 high (esptool `D0|R1|W0.1|R0`)
const BRIDGE_RESET: &[(bool, bool, u64)] = &[(F, T, 100), (F, F, 0)];
/// Out of reset with IO0 low (esptool `D0|R1|W0.1|D1|R0|W0.05|D0`)
const BRIDGE_BOOT: &[(bool, bool, u64)] = &[(F, T, 100), (T, F, 50), (F, F, 0)];
/// The download flag cleared first, as espflash does, or the chip restarts into the bootloader
const JTAG_RESET: &[(bool, bool, u64)] = &[(F, F, 100), (F, T, 200), (F, F, 0)];
/// esptool's USB-JTAG sequence: the flag set, then a reset through (1,1), not (0,0)
const JTAG_BOOT: &[(bool, bool, u64)] = &[(F, F, 100), (T, F, 100), (T, T, 0), (F, T, 100), (F, F, 0)];
/// DTR pulse (`D1|W0.05|D0`): the capacitor to RESET turns the edge into a reset
const AVR_RESET: &[(bool, bool, u64)] = &[(T, F, 50), (F, F, 0)];

impl Link {
    pub const ALL: [Link; 6] =
        [Link::EspBridge, Link::Bridge, Link::UsbJtag, Link::TinyUsb, Link::NativeCdc, Link::AvrDtr];

    pub fn id(self) -> &'static str {
        match self {
            Link::EspBridge => "esp-bridge",
            Link::Bridge => "bridge",
            Link::UsbJtag => "usb-jtag",
            Link::TinyUsb => "tinyusb",
            Link::NativeCdc => "native-cdc",
            Link::AvrDtr => "avr",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Link::EspBridge => "USB-serial chip with ESP auto-reset",
            Link::Bridge => "USB-serial adapter, no auto-reset",
            Link::UsbJtag => "ESP32 USB-Serial/JTAG",
            Link::TinyUsb => "ESP32 USB-OTG (TinyUSB)",
            Link::NativeCdc => "Native USB CDC (RP2040, SAMD, 32U4...)",
            Link::AvrDtr => "Arduino AVR (reset by DTR)",
        }
    }

    pub fn from_id(id: &str) -> Option<Link> {
        Link::ALL.into_iter().find(|l| l.id() == id)
    }

    /// Line levels at rest (DTR, RTS). A USB CDC in the firmware needs DTR to send anything (Arduino's
    /// `USBCDC::write` drops what it writes without it) and RTS to count as connected; everything else stays
    /// at (0,0), where the reset circuits do nothing.
    pub fn idle(self) -> (bool, bool) {
        if self.cdc() { (true, true) } else { (false, false) }
    }

    /// A USB CDC in the firmware: the speed means nothing and 1200 baud restarts it into its bootloader
    pub fn cdc(self) -> bool {
        matches!(self, Link::TinyUsb | Link::NativeCdc)
    }

    /// RESET. A USB CDC in the firmware has none: its lines only lead to the bootloader.
    pub fn reset(self) -> Option<Action> {
        match self {
            Link::EspBridge => Some(Action::Lines(BRIDGE_RESET)),
            Link::UsbJtag => Some(Action::Lines(JTAG_RESET)),
            Link::AvrDtr => Some(Action::Lines(AVR_RESET)),
            _ => None,
        }
    }

    /// BOOT: into the bootloader (download mode). `secondary`: another interface of a USB device with several
    /// CDCs (only the first one is the firmware's terminal).
    pub fn boot(self, secondary: bool) -> Option<Action> {
        match self {
            Link::EspBridge => Some(Action::Lines(BRIDGE_BOOT)),
            Link::UsbJtag => Some(Action::Lines(JTAG_BOOT)),
            Link::TinyUsb | Link::NativeCdc if !secondary => Some(Action::Touch1200),
            _ => None,
        }
    }

    /// FIND THE SPEED: not on a CDC terminal, where the speed means nothing. A secondary CDC may be a bridge to
    /// a real UART, whose speed it sets.
    pub fn autobaud(self, secondary: bool) -> bool {
        !self.cdc() || secondary
    }

    /// Propose a profile from the port's USB identity. `esp`: the console's chip is an ESP32.
    pub fn detect(entry: Option<&PortEntry>, esp: bool) -> Link {
        let bridge = if esp { Link::EspBridge } else { Link::Bridge };
        let Some(e) = entry else { return bridge };
        let (Some(vid), Some(pid)) = (e.vid, e.pid) else { return bridge };
        match (vid, pid) {
            // the S3's Arduino core gives its TinyUSB CDC the PID of the USB-Serial/JTAG: the descriptor tells
            // them apart. Unknown: USB-Serial/JTAG, whose (0,0) at rest is the safe guess for the hardware.
            (0x303a, 0x1001) => match &e.usb_desc {
                Some(d) if !d.to_lowercase().contains("jtag") => Link::TinyUsb,
                _ => Link::UsbJtag,
            },
            // any other Espressif PID is a USB-OTG firmware (S2 ROM or TinyUSB, a customer PID)
            (0x303a, _) => Link::TinyUsb,
            (0x2e8a, 0x000a) => Link::NativeCdc,
            (0x2341, 0x0043) => Link::AvrDtr,
            (0x2341, 0x8036) => Link::NativeCdc,
            _ => bridge,
        }
    }

    pub fn catalog() -> Value {
        json!(Link::ALL.iter().map(|l| json!({ "id": l.id(), "name": l.name() })).collect::<Vec<_>>())
    }
}

/// The profile a port got when it opened
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkState {
    pub link: Link,
    /// Proposed from the USB identity (the console's choice is `auto`)
    pub auto: bool,
    /// Not the first interface of a USB device with several CDCs
    pub secondary: bool,
}

impl LinkState {
    /// The console's choice (`auto` or a profile id) on that port
    pub fn resolve(choice: &str, entry: Option<&PortEntry>, esp: bool) -> Self {
        let secondary = entry.and_then(|e| e.interface).is_some_and(|i| i > 0);
        match Link::from_id(choice) {
            Some(link) => Self { link, auto: false, secondary },
            None => Self { link: Link::detect(entry, esp), auto: true, secondary },
        }
    }

    pub fn reset(&self) -> Option<Action> {
        self.link.reset()
    }

    pub fn boot(&self) -> Option<Action> {
        self.link.boot(self.secondary)
    }

    /// 1200 baud on this port restarts the board into its bootloader
    pub fn bars_1200(&self) -> bool {
        self.link.cdc() && !self.secondary
    }

    pub fn to_json(self) -> Value {
        json!({
            "id": self.link.id(), "name": self.link.name(), "auto": self.auto, "secondary": self.secondary,
            "reset": self.reset().is_some(), "boot": self.boot().is_some(),
            "autobaud": self.link.autobaud(self.secondary),
        })
    }
}

/// Run a line sequence and end at rest
pub fn run_lines(io: &PortIo, steps: &[(bool, bool, u64)], idle: (bool, bool)) -> io::Result<()> {
    for &(dtr, rts, ms) in steps {
        io.set_lines(dtr, rts)?;
        if ms > 0 {
            sleep(Duration::from_millis(ms));
        }
    }
    if (io.dtr(), io.rts()) != idle {
        io.set_lines(idle.0, idle.1)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serial::testing::{port, states};

    fn entry(vid: u16, pid: u16, desc: Option<&str>, interface: Option<u8>) -> PortEntry {
        PortEntry {
            device: "COM5".into(),
            description: String::new(),
            hwid: String::new(),
            vid: Some(vid),
            pid: Some(pid),
            serial: Some("AB".into()),
            interface,
            usb_desc: desc.map(str::to_string),
        }
    }

    #[test]
    fn detection() {
        let d = |vid, pid, desc, esp| Link::detect(Some(&entry(vid, pid, desc, None)), esp);
        assert_eq!(d(0x10c4, 0xea60, None, true), Link::EspBridge);
        assert_eq!(d(0x10c4, 0xea60, None, false), Link::Bridge);
        assert_eq!(d(0x1a86, 0x7523, None, true), Link::EspBridge);
        assert_eq!(d(0x303a, 0x1001, Some("USB JTAG/serial debug unit"), true), Link::UsbJtag);
        assert_eq!(d(0x303a, 0x1001, Some("TinyUSB CDC"), true), Link::TinyUsb);
        assert_eq!(d(0x303a, 0x1001, None, true), Link::UsbJtag, "unknown descriptor: the safe guess");
        assert_eq!(d(0x303a, 0x0002, None, true), Link::TinyUsb);
        assert_eq!(d(0x2e8a, 0x000a, None, false), Link::NativeCdc);
        assert_eq!(d(0x2341, 0x0043, None, false), Link::AvrDtr);
        assert_eq!(d(0x2341, 0x8036, None, false), Link::NativeCdc);
        assert_eq!(Link::detect(None, true), Link::EspBridge);
    }

    #[test]
    fn choice_and_interfaces() {
        let terminal = entry(0x303a, 0x1001, Some("TinyUSB CDC"), Some(0));
        let bridge = entry(0x303a, 0x1001, Some("TinyUSB CDC"), Some(2));
        let t = LinkState::resolve(AUTO, Some(&terminal), true);
        assert_eq!((t.link, t.auto, t.secondary), (Link::TinyUsb, true, false));
        assert_eq!(t.boot(), Some(Action::Touch1200));
        assert_eq!(t.reset(), None);
        assert!(t.bars_1200() && !t.link.autobaud(t.secondary));
        let b = LinkState::resolve(AUTO, Some(&bridge), true);
        assert!(b.secondary && b.boot().is_none() && b.reset().is_none() && b.link.autobaud(true));
        assert!(!b.bars_1200());
        // a choice wins over the detection; an unknown id is auto
        let c = LinkState::resolve("usb-jtag", Some(&terminal), true);
        assert_eq!((c.link, c.auto), (Link::UsbJtag, false));
        assert!(LinkState::resolve("nope", None, true).auto);
        assert_eq!(Link::Bridge.reset(), None);
        assert_eq!(Link::AvrDtr.boot(false), None);
    }

    #[test]
    fn levels_at_rest() {
        for l in Link::ALL {
            assert_eq!(l.idle(), if l.cdc() { (true, true) } else { (false, false) }, "{l:?}");
        }
    }

    fn run(steps: &[(bool, bool, u64)], idle: (bool, bool)) -> Vec<(bool, bool)> {
        let (io, seen) = port(idle.0, idle.1);
        run_lines(&io, steps, idle).unwrap();
        assert_eq!((io.dtr(), io.rts()), idle, "it ends at rest");
        states(&seen)
    }

    #[test]
    fn sequences() {
        let (t, f) = (true, false);
        // a normal reset never passes through DTR alone: the chip would restart into the bootloader
        assert_eq!(run(BRIDGE_RESET, (f, f)), [(f, f), (f, t), (f, f)]);
        // out of reset with IO0 low, then IO0 high
        assert_eq!(run(BRIDGE_BOOT, (f, f)), [(f, f), (f, t), (f, f), (t, f), (f, f)]);
        assert_eq!(run(JTAG_RESET, (f, f)), [(f, f), (f, t), (f, f)]);
        assert_eq!(run(JTAG_BOOT, (f, f)), [(f, f), (t, f), (t, t), (f, t), (f, f)]);
        assert_eq!(run(AVR_RESET, (f, f)), [(t, f), (f, f)]);
    }
}
