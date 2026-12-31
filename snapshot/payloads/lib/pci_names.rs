//! Shared PCI inventory and optional PCI ID Project name resolution.
//! The kernel supplies numeric identities independently of the database.
use crate::{buffer::Buffer, desktop::Result, fs, system_report};
use gultall_syscall as p;

#[path = "../../core/src/crc32c.rs"]
mod crc32c;

const PATH: &[u8] = b"/usr/share/hwdata/pci.bin";
const HEADER: usize = 16;
type Row = [u8; 8];

fn key([a, b, c, d, ..]: &Row) -> u32 {
    u32::from_le_bytes([*a, *b, *c, *d])
}
fn offset([.., a, b, c, d]: &Row) -> usize {
    u32::from_le_bytes([*a, *b, *c, *d]) as usize
}

/// An owned and validated snapshot. Lookups borrow the backing buffer.
pub(crate) struct Database {
    bytes: Buffer<u8>,
    device_start: usize,
    names_start: usize,
}

impl Database {
    /// Any read, allocation or validation failure leaves the numeric inventory usable.
    pub fn load() -> Result<Self> {
        Self::parse(fs::read_regular(PATH)?)
    }

    fn parse(bytes: Buffer<u8>) -> Result<Self> {
        let (data, checksum) = bytes.split_last_chunk::<4>().ok_or(-22)?;
        if data.len() < HEADER
            || &data[..4] != b"PCID"
            || crc32c::crc32c(!0, data) != u32::from_le_bytes(*checksum)
        {
            return Err(-22);
        }
        let word = |start| u32::from_le_bytes(data[start..start + 4].try_into().unwrap());
        if word(4) != 1 {
            return Err(-95);
        }
        let device_start = HEADER + word(8) as usize * size_of::<Row>();
        let names_start = device_start + word(12) as usize * size_of::<Row>();
        // Both record counts are u32 on a 64-bit target. Check their sum
        // against the snapshot before using either offset as a slice bound.
        let names = data.get(names_start..).ok_or(-22)?;
        if names.last() != Some(&0)
            || core::str::from_utf8(names)
                .map_err(|_| -22)?
                .chars()
                .any(|ch| ch != '\0' && ch.is_control())
        {
            return Err(-22);
        }
        for (table, max) in [
            (&data[HEADER..device_start], u16::MAX as u32),
            (&data[device_start..names_start], u32::MAX),
        ] {
            let mut previous = None;
            for row in table.as_chunks::<8>().0 {
                let start = offset(row);
                if key(row) > max
                    || previous.is_some_and(|k| k >= key(row))
                    || start >= names.len()
                    || names[start] == 0
                    || (start != 0 && names[start - 1] != 0)
                {
                    return Err(-22);
                }
                previous = Some(key(row));
            }
        }
        Ok(Self {
            bytes,
            device_start,
            names_start,
        })
    }

    fn find(&self, index: &[u8], id: u32) -> Option<&str> {
        let rows = index.as_chunks::<8>().0;
        let position = rows.binary_search_by_key(&id, key).ok()?;
        let tail = &self.bytes[self.names_start + offset(&rows[position])..];
        let end = tail.iter().position(|&b| b == 0)?;
        core::str::from_utf8(&tail[..end]).ok()
    }

    /// Return exact names. A known vendor can have unknown device IDs.
    pub fn lookup(&self, vendor: u16, device: u16) -> (Option<&str>, Option<&str>) {
        let vendor = u32::from(vendor);
        (
            self.find(&self.bytes[HEADER..self.device_start], vendor),
            self.find(
                &self.bytes[self.device_start..self.names_start],
                vendor << 16 | u32::from(device),
            ),
        )
    }

    #[cfg(test)]
    pub fn fixture() -> Self {
        let mut bytes = Buffer::new();
        bytes.append(include_bytes!("../../build/pci.bin")).unwrap();
        Self::parse(bytes).unwrap()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Group {
    Display,
    Storage,
    Network,
    Audio,
    Usb,
    InputController,
    System,
    Other,
    #[allow(dead_code)] // System additionally groups published input nodes.
    Input,
    #[allow(dead_code)] // System groups attached USB peripherals separately.
    UsbDevice,
}

use Group::*;

/// Return a group and fallback label for the 24-bit class and exact IDs.
pub(crate) fn classify(class: u64, vendor: u16, device: u16) -> (Group, &'static str) {
    match (class >> 8, vendor, device) {
        (_, 0x1af4, 0x1050) => (Display, "Virtio graphics adapter"),
        (_, 0x1af4, 0x1042) => (Storage, "Virtio block device"),
        (_, 0x1af4, 0x1052) => (InputController, "Virtio input controller"),
        (0x0106, ..) => (Storage, "SATA controller"),
        (0x0108, ..) if class & 255 == 2 => (Storage, "NVMe controller"),
        (0x0100..=0x01ff, ..) => (Storage, "Storage controller"),
        (0x0200, ..) => (Network, "Ethernet controller"),
        (0x0201..=0x02ff, ..) => (Network, "Network controller"),
        (0x0300..=0x03ff, ..) => (Display, "Display controller"),
        (0x0401 | 0x0403, ..) => (Audio, "Audio controller"),
        (0x0400..=0x04ff, ..) => (Audio, "Multimedia controller"),
        (0x0600, ..) => (System, "Host bridge"),
        (0x0604, ..) => (System, "PCI bridge"),
        (0x0601..=0x06ff, ..) => (System, "Bridge"),
        (0x0800..=0x08ff, ..) => (System, "System peripheral"),
        (0x0900..=0x09ff, ..) => (InputController, "Input controller"),
        (0x0c03, ..) if class & 255 == 0x30 => (Usb, "USB xHCI controller"),
        (0x0c03, ..) => (Usb, "USB controller"),
        (0x0c05, ..) => (System, "SMBus controller"),
        _ => (Other, "PCI device"),
    }
}

/// Visit directory entries without exposing dot entries.
pub(crate) fn entries(path: &[u8], mut visit: impl FnMut(&[u8], u64) -> Result<()>) -> Result<()> {
    let dir = fs::open(path, p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
    let mut name = [0; 256];
    let mut cookie = 0;
    while let Some(row) = fs::enumerate(&dir, cookie, &mut name)? {
        cookie = row.next_cookie;
        let name = &name[..row.name_bytes as usize];
        if !matches!(name, b"." | b"..") {
            visit(name, row.kind)?;
        }
    }
    Ok(())
}

/// Visit all segment-zero functions by address, class, vendor and device.
/// A failed scan is distinct from a valid inventory with no functions.
pub(crate) fn enumerate(mut visit: impl FnMut(&str, u64, u16, u16) -> Result<()>) -> Result<()> {
    entries(b"/sys/pci", |name, _| {
        let mut path = Buffer::new();
        path.append(b"/sys/pci/")?;
        path.append(name)?;
        let (mut class, mut vendor, mut device) = (None, None, None);
        system_report::read(&path, |key, value| {
            match key {
                b"class" => class = value.number().filter(|n| *n <= 0xffffff),
                b"vendor" => vendor = value.number().and_then(|n| u16::try_from(n).ok()),
                b"device" => device = value.number().and_then(|n| u16::try_from(n).ok()),
                _ => {}
            }
            Ok(())
        })?;
        visit(
            core::str::from_utf8(name).map_err(|_| -22)?,
            class.ok_or(-22)?,
            vendor.ok_or(-22)?,
            device.ok_or(-22)?,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_and_unknown_device_ids_remain_distinct() {
        let db = Database::fixture();
        assert_eq!(
            db.lookup(0x8086, 0x56b0),
            (Some("Intel Corporation"), Some("DG2 [Arc Pro A30M]"))
        );
        assert_eq!(
            db.lookup(0x1af4, 0x1042),
            (Some("Red Hat, Inc."), Some("Virtio 1.0 block device"))
        );
        assert_eq!(db.lookup(0x1af4, 0x56b0), (Some("Red Hat, Inc."), None));
        assert_eq!(db.lookup(0, 0x1042), (None, None));
        for table in [
            &db.bytes[HEADER..db.device_start],
            &db.bytes[db.device_start..db.names_start],
        ] {
            for row in table.as_chunks::<8>().0 {
                assert!(!db.find(table, key(row)).unwrap().is_empty());
            }
        }
    }

    #[test]
    fn reject_truncation_corruption_and_invalid_indexes_even_with_matching_checksum() {
        let db = Database::fixture();
        let bytes = &db.bytes;
        for end in [0, 3, 15, 19, bytes.len() - 1] {
            let mut data = Buffer::new();
            data.append(&bytes[..end]).unwrap();
            assert!(Database::parse(data).is_err());
        }
        let mut corrupted = Database::fixture().bytes;
        corrupted[db.names_start] ^= 1;
        assert!(Database::parse(corrupted).is_err());
        // Corrupt the version, counts, key order, name offset, encoding,
        // terminal safety and final terminator individually.
        for (start, value) in [
            (4, &[2u8][..]),
            (12, &u32::MAX.to_le_bytes()),
            (HEADER + 8, &bytes[HEADER..HEADER + 4]),
            (HEADER + 4, &1u32.to_le_bytes()),
            (db.names_start, &[0xff]),
            (db.names_start, &[0x1b]),
            (bytes.len() - 5, &[1]),
        ] {
            let mut data = Buffer::new();
            data.append(&bytes[..bytes.len() - 4]).unwrap();
            data[start..start + value.len()].copy_from_slice(value);
            data.append(&crc32c::crc32c(!0, &data).to_le_bytes())
                .unwrap();
            assert!(Database::parse(data).is_err());
        }
    }
}
