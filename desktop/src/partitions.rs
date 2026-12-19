//! The ESP-IDF partition table: read from the board (at 0x8000 by default) and parsed here, so the flash tools can
//! back up or erase one partition (NVS, the core dump…) by name instead of by address.

use serde::Serialize;

/// Where ESP-IDF and Arduino put the table unless `CONFIG_PARTITION_TABLE_OFFSET` moves it
pub const TABLE_OFFSET: u32 = 0x8000;
/// The table's size on the flash: at most 95 entries plus the MD5 entry
pub const TABLE_SIZE: u32 = 0xC00;
/// Erases and region reads work in whole sectors
pub const SECTOR: u32 = 0x1000;

const ENTRY: usize = 32;
const MAGIC: [u8; 2] = [0xAA, 0x50];
const MD5_MAGIC: [u8; 2] = [0xEB, 0xEB];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Partition {
    pub label: String,
    /// "app", "data" or the number of a custom type
    pub kind: String,
    /// "factory", "ota_0", "nvs", "coredump", "spiffs"… or the number of an unknown subtype
    pub subtype: String,
    pub offset: u32,
    pub size: u32,
    pub encrypted: bool,
}

fn subtype_name(kind: u8, sub: u8) -> String {
    let name = match (kind, sub) {
        (0x00, 0x00) => "factory",
        (0x00, 0x10..=0x1F) => return format!("ota_{}", sub - 0x10),
        (0x00, 0x20) => "test",
        (0x01, 0x00) => "ota",
        (0x01, 0x01) => "phy",
        (0x01, 0x02) => "nvs",
        (0x01, 0x03) => "coredump",
        (0x01, 0x04) => "nvs_keys",
        (0x01, 0x05) => "efuse",
        (0x01, 0x06) => "undefined",
        (0x01, 0x80) => "esphttpd",
        (0x01, 0x81) => "fat",
        (0x01, 0x82) => "spiffs",
        (0x01, 0x83) => "littlefs",
        _ => return format!("0x{sub:02x}"),
    };
    name.into()
}

/// The entries of a partition table image. An error when there is no table there (erased flash, another offset).
pub fn parse(bytes: &[u8]) -> Result<Vec<Partition>, String> {
    let mut out = vec![];
    for e in bytes.as_chunks::<ENTRY>().0 {
        let magic = [e[0], e[1]];
        if magic == MD5_MAGIC || magic == [0xFF, 0xFF] {
            break;
        }
        if magic != MAGIC {
            return Err(format!("unexpected bytes {:02x} {:02x} in entry {}", e[0], e[1], out.len()));
        }
        let u32_at = |i: usize| u32::from_le_bytes([e[i], e[i + 1], e[i + 2], e[i + 3]]);
        let label_bytes = &e[12..28];
        let end = label_bytes.iter().position(|b| *b == 0).unwrap_or(label_bytes.len());
        out.push(Partition {
            label: String::from_utf8_lossy(&label_bytes[..end]).into_owned(),
            kind: match e[2] {
                0x00 => "app".into(),
                0x01 => "data".into(),
                k => format!("0x{k:02x}"),
            },
            subtype: subtype_name(e[2], e[3]),
            offset: u32_at(4),
            size: u32_at(8),
            encrypted: u32_at(28) & 1 != 0,
        });
    }
    if out.is_empty() {
        return Err("no partition table found".into());
    }
    Ok(out)
}

/// One row of the table in the flash output
pub fn describe(p: &Partition) -> String {
    format!("  {:<16} {:<5} {:<10} 0x{:08x} {:>9} bytes", p.label, p.kind, p.subtype, p.offset, p.size)
}

/// Erases and region reads must start and end on a sector boundary
pub fn sector_aligned(offset: u32, size: u32) -> bool {
    size > 0 && offset.is_multiple_of(SECTOR) && size.is_multiple_of(SECTOR)
}

/// A table image, for the tests and the demo boards
pub fn build(parts: &[(&str, u8, u8, u32, u32)]) -> Vec<u8> {
    let mut out = vec![];
    for (label, kind, sub, offset, size) in parts {
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&[*kind, *sub]);
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        let mut l = [0u8; 16];
        l[..label.len().min(16)].copy_from_slice(&label.as_bytes()[..label.len().min(16)]);
        out.extend_from_slice(&l);
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out.extend_from_slice(&MD5_MAGIC);
    out.resize(TABLE_SIZE as usize, 0xFF);
    out
}

/// The Arduino ESP32-S3 16 MB layout (`default_16MB.csv` plus a core dump partition): the demo boards' table
pub fn demo_table() -> Vec<u8> {
    build(&[
        ("nvs", 0x01, 0x02, 0x9000, 0x5000),
        ("otadata", 0x01, 0x00, 0xe000, 0x2000),
        ("app0", 0x00, 0x10, 0x10000, 0x640000),
        ("app1", 0x00, 0x11, 0x650000, 0x640000),
        ("spiffs", 0x01, 0x82, 0xc90000, 0x360000),
        ("coredump", 0x01, 0x03, 0xff0000, 0x10000),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_table() {
        let parts = parse(&demo_table()).unwrap();
        assert_eq!(parts.len(), 6);
        assert_eq!(
            parts[0],
            Partition {
                label: "nvs".into(),
                kind: "data".into(),
                subtype: "nvs".into(),
                offset: 0x9000,
                size: 0x5000,
                encrypted: false
            }
        );
        assert_eq!(parts[2].subtype, "ota_0");
        assert_eq!(parts[3].subtype, "ota_1");
        assert_eq!(parts[4].subtype, "spiffs");
        assert_eq!(parts[5].subtype, "coredump");
    }

    #[test]
    fn unknown_types_and_flags() {
        let mut img = build(&[("custom", 0x40, 0x07, 0x200000, 0x1000)]);
        img[28] = 1; // encrypted flag
        let p = &parse(&img).unwrap()[0];
        assert_eq!((p.kind.as_str(), p.subtype.as_str(), p.encrypted), ("0x40", "0x07", true));
    }

    #[test]
    fn no_table() {
        assert!(parse(&[0xFF; TABLE_SIZE as usize]).is_err());
        assert!(parse(&[0x00; TABLE_SIZE as usize]).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn alignment() {
        assert!(sector_aligned(0x9000, 0x5000));
        assert!(!sector_aligned(0x9000, 0x0));
        assert!(!sector_aligned(0x9100, 0x1000));
        assert!(!sector_aligned(0x9000, 0x1800));
    }
}
