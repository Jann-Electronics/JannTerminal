//! Chip profiles: everything that depends on the board family.
//!
//! The rest of the app only talks to `Chip`. A console has one profile; what the profile does not support is
//! hidden in the UI (`caps`). To add a family: a `Family` variant, its profiles in `PROFILES` and its behavior
//! in the `match`es below (crash detection, flashing). RESET / BOOT depend on how the board is plugged in, not
//! on the chip: `link.rs`.

use crate::crash;
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::Duration;

/// Any Espressif board: the exact chip is detected when flashing
pub const DEFAULT: &str = "esp32";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Esp32,
    Generic,
}

/// What a chip supports. The UI hides what is false.
#[derive(Clone, Copy, Debug, Default)]
pub struct Caps {
    /// flash firmware from the app
    pub flash: bool,
    /// detect crash blocks in the serial output
    pub crash: bool,
    /// decode crashes with a firmware .elf
    pub elf: bool,
    /// count board (re)boots from the serial output (UI side)
    pub boots: bool,
}

#[derive(Clone, Debug)]
pub struct FlashSlot {
    pub key: &'static str,
    pub addr: Option<&'static str>,
    pub label: &'static str,
    pub required: bool,
}

#[derive(Clone, Debug)]
pub struct Chip {
    pub id: &'static str,
    pub name: &'static str,
    pub family: Family,
    pub caps: Caps,
    /// Boot detection (UI side): a JS regex source, group 1 = reset reason
    pub boot_re: Option<&'static str>,
    /// quick pre-check substring for boot_re
    pub boot_hint: &'static str,
    /// Full-flash slots
    pub flash_slots: Vec<FlashSlot>,
    /// Single-mode targets (addr None = custom)
    pub single_targets: Vec<FlashSlot>,
    pub flash_bauds: Vec<u32>,
    pub flash_baud: u32,
    /// Wait after flashing before reopening the port
    pub flash_settle: Duration,
}

/// The whole ESP32 family. The variants only differ in where the bootloader goes, and the flasher detects the
/// chip on its own: that address is resolved then (`addr: None` = auto), unless the request gives one.
fn esp32() -> Chip {
    let slot = |key, addr, label, required| FlashSlot { key, addr, label, required };
    let target = |key, label, addr| FlashSlot { key, addr, label, required: false };
    Chip {
        id: "esp32",
        name: "ESP32 (auto)",
        family: Family::Esp32,
        caps: Caps { flash: true, crash: true, elf: true, boots: true },
        boot_re: Some(ESP32_BOOT_RE),
        boot_hint: "rst:",
        flash_slots: vec![
            slot("bootloader", None, "bootloader.bin", true),
            slot("partitions", Some("0x8000"), "partitions.bin", true),
            slot("otadata", Some("0xe000"), "ota_data_initial.bin (optional)", false),
            slot("app", Some("0x10000"), "firmware.bin", true),
            slot("filesystem", Some("0xc90000"), "littlefs.bin / spiffs.bin (optional)", false),
        ],
        single_targets: vec![
            target("app", "FIRMWARE", Some("0x10000")),
            target("filesystem", "FILESYSTEM", Some("0xc90000")),
            target("custom", "CUSTOM", None),
        ],
        flash_bauds: vec![115200, 230400, 460800, 921600],
        flash_baud: 921600,
        flash_settle: Duration::from_millis(1500),
    }
}

/// Any serial device: just the monitor (no flashing, crash or boot handling)
fn generic() -> Chip {
    Chip {
        id: "generic",
        name: "Generic serial",
        family: Family::Generic,
        caps: Caps::default(),
        boot_re: None,
        boot_hint: "",
        flash_slots: vec![],
        single_targets: vec![],
        flash_bauds: vec![],
        flash_baud: 115200,
        flash_settle: Duration::from_millis(1500),
    }
}

/// The ESP32 ROM's boot line, "rst:0x1 (POWERON),boot:0x13 (SPI_FAST_FLASH_BOOT)": the reset reason
const ESP32_BOOT_RE: &str = r"^rst:0x[0-9a-f]+ \(([^)]+)\)";
static ESP32_BOOT: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(&format!("(?i){ESP32_BOOT_RE}")).unwrap());

pub static PROFILES: LazyLock<Vec<Chip>> = LazyLock::new(|| vec![esp32(), generic()]);

/// The profile with that id; the default one if the id is missing or unknown. Setups, presets and workspaces
/// saved when every ESP32 variant had its own profile (`esp32s3`, `esp32c3`…) get the family's.
pub fn get(id: Option<&str>) -> &'static Chip {
    let id = id.filter(|s| !s.is_empty()).unwrap_or(DEFAULT);
    let id = if id.starts_with("esp32") { "esp32" } else { id };
    PROFILES.iter().find(|c| c.id == id).unwrap_or_else(|| PROFILES.iter().find(|c| c.id == DEFAULT).unwrap())
}

pub fn catalog() -> Value {
    json!({
        "default": DEFAULT,
        "chips": PROFILES.iter().map(Chip::info).collect::<Vec<_>>(),
        "links": crate::link::Link::catalog(),
    })
}

fn slot_json(s: &FlashSlot, with_required: bool) -> Value {
    if with_required {
        json!({ "key": s.key, "addr": s.addr, "label": s.label, "required": s.required })
    } else {
        json!({ "key": s.key, "label": s.label, "addr": s.addr })
    }
}

impl Chip {
    /// What the UI needs to know
    pub fn info(&self) -> Value {
        let c = &self.caps;
        json!({
            "id": self.id, "name": self.name,
            "family": match self.family { Family::Esp32 => "esp32", Family::Generic => "generic" },
            "caps": {
                "flash": c.flash, "crash": c.crash, "elf": c.elf, "boots": c.boots,
            },
            "boot_re": self.boot_re, "boot_hint": self.boot_hint,
            "flash": if c.flash {
                json!({
                    "slots": self.flash_slots.iter().map(|s| slot_json(s, true)).collect::<Vec<_>>(),
                    "single": self.single_targets.iter().map(|s| slot_json(s, false)).collect::<Vec<_>>(),
                    "bauds": self.flash_bauds, "baud": self.flash_baud,
                })
            } else {
                Value::Null
            },
        })
    }

    /// Default address of a flash slot or single target (`0x10000`…)
    pub fn default_addr(&self, key: &str) -> Option<&'static str> {
        self.flash_slots.iter().chain(&self.single_targets).find(|s| s.key == key).and_then(|s| s.addr)
    }

    // ── crash detection (reader thread: must be cheap) ──

    pub fn crash_start(&self, text: &str) -> bool {
        match self.family {
            Family::Esp32 => crash::CRASH_START_RE.is_match(text),
            Family::Generic => false,
        }
    }

    pub fn crash_end(&self, text: &str) -> bool {
        match self.family {
            Family::Esp32 => crash::CRASH_END_RE.is_match(crate::util::strip_ansi(text).trim()),
            Family::Generic => false,
        }
    }

    // ── serial lines ──

    /// The reset reason when the line is the chip's boot line (reader thread: cheap pre-check first)
    pub fn boot_reason(&self, text: &str) -> Option<String> {
        if !self.caps.boots || self.boot_hint.is_empty() || !text.contains(self.boot_hint) {
            return None;
        }
        match self.family {
            Family::Esp32 => {
                let plain = crate::util::strip_ansi(text);
                ESP32_BOOT.captures(plain.trim()).map(|c| c[1].to_string())
            }
            Family::Generic => None,
        }
    }

    /// The brownout detector fired (the board lost power for a moment)
    pub fn brownout(&self, text: &str) -> bool {
        self.family == Family::Esp32 && text.contains("Brownout detector")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_lines_and_brownouts() {
        let esp = get(Some("esp32"));
        let r = |l: &str| esp.boot_reason(l);
        assert_eq!(r("rst:0x1 (POWERON),boot:0x13 (SPI_FAST_FLASH_BOOT)\r\n").as_deref(), Some("POWERON"));
        assert_eq!(r("rst:0xc (SW_CPU_RESET),boot:0x13 (SPI_FAST_FLASH_BOOT)").as_deref(), Some("SW_CPU_RESET"));
        assert_eq!(r("\x1b[0;32mrst:0x10 (RTCWDT_RTC_RESET),boot:0x13\x1b[0m").as_deref(), Some("RTCWDT_RTC_RESET"));
        assert_eq!(r("I (12) app: rst:0x1 (POWERON) in the middle"), None);
        assert_eq!(r("I (12) app: ready"), None);
        assert!(esp.brownout("Brownout detector was triggered"));
        let any = get(Some("generic"));
        assert_eq!(any.boot_reason("rst:0x1 (POWERON),boot:0x13"), None);
        assert!(!any.brownout("Brownout detector was triggered"));
    }

    #[test]
    fn unknown_ids_fall_back_to_the_default() {
        assert_eq!(get(None).id, "esp32");
        assert_eq!(get(Some("")).id, "esp32");
        assert_eq!(get(Some("nope")).id, "esp32");
        // ids of the former per-variant profiles
        assert_eq!(get(Some("esp32c3")).id, "esp32");
        assert_eq!(get(Some("esp32s3")).id, "esp32");
        assert_eq!(get(Some("generic")).family, Family::Generic);
    }

    #[test]
    fn default_addresses() {
        // resolved from the detected chip when flashing
        assert_eq!(get(None).default_addr("bootloader"), None);
        assert!(get(None).info()["flash"]["slots"][0]["addr"].is_null());
        assert_eq!(get(None).default_addr("app"), Some("0x10000"));
        assert_eq!(get(None).default_addr("custom"), None);
    }

    #[test]
    fn generic_has_no_flash_layout() {
        let info = get(Some("generic")).info();
        assert!(info["flash"].is_null());
        assert_eq!(info["caps"]["boots"], false);
        assert_eq!(get(None).info()["flash"]["baud"], 921600);
    }
}
