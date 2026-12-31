//! Quick format between checked partition-relative bounds. Write the boot
//! signatures only after the new allocation metadata has reached the device.

use super::{block_error, label::CP437};
use crate::{
    block::{Device, Span},
    filesystem,
    heap::Allocation,
};

pub(super) enum Label {
    Ext4([u8; 16]),
    Fat32(Option<[u8; 11]>),
    Exfat { units: [u16; 11], count: u8 },
}

impl Label {
    pub(super) fn parse(op: u64, bytes: &[u8]) -> Result<Self, i64> {
        let text = core::str::from_utf8(bytes).map_err(|_| -22)?;
        if text.trim() != text || text.chars().any(char::is_control) {
            return Err(-22);
        }
        match op {
            super::FORMAT => {
                let mut raw = [0; 16];
                raw.get_mut(..bytes.len())
                    .ok_or(-36)?
                    .copy_from_slice(bytes);
                Ok(Self::Ext4(raw))
            }
            super::FORMAT_FAT32 => {
                if text.is_empty() {
                    return Ok(Self::Fat32(None));
                }
                if text.eq_ignore_ascii_case("NO NAME") {
                    return Err(-22);
                }
                let mut raw = [b' '; 11];
                for (index, ch) in text.chars().enumerate() {
                    if "*?.,;:/\\|+=<>[]\"".contains(ch) {
                        return Err(-22);
                    }
                    *raw.get_mut(index).ok_or(-36)? = if ch.is_ascii() {
                        ch as u8
                    } else {
                        let code = CP437
                            .iter()
                            .position(|&unit| u32::from(unit) == u32::from(ch))
                            .ok_or(-22)?;
                        128 + code as u8
                    };
                }
                Ok(Self::Fat32(Some(raw)))
            }
            super::FORMAT_EXFAT => {
                if text.chars().any(|ch| "\"*/:<>?\\|".contains(ch)) {
                    return Err(-22);
                }
                let mut units = [0; 11];
                let mut count = 0;
                for unit in text.encode_utf16() {
                    *units.get_mut(count).ok_or(-36)? = unit;
                    count += 1;
                }
                Ok(Self::Exfat {
                    units,
                    count: count as u8,
                })
            }
            _ => unreachable!(),
        }
    }
}

pub(super) fn create(
    disk: &Span,
    first: u64,
    serial: u32,
    label: Label,
    owner: gultall_core::acl::Uuid,
) -> Result<(), i64> {
    if let Label::Ext4(raw) = label {
        return crate::ext4::format::create_labeled(disk, owner, &raw).map_err(filesystem::errno);
    }
    let size = disk.geometry().logical_size as usize;
    if !matches!(size, 512 | 1024 | 2048 | 4096) {
        return Err(-95);
    }
    let mut formatter = Formatter {
        disk,
        size,
        buffer: Allocation::new(4096, 1).map_err(|error| filesystem::errno(error.into()))?,
    };
    match label {
        Label::Fat32(raw) => formatter.fat32(first, serial, raw),
        Label::Exfat { units, count } => formatter.exfat(first, serial, units, count),
        Label::Ext4(_) => unreachable!(),
    }
}

fn word(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn long(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn quad(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn checksum(sum: u32, byte: u8) -> u32 {
    sum.rotate_right(1).wrapping_add(u32::from(byte))
}

struct Formatter<'a> {
    disk: &'a Span,
    size: usize,
    buffer: Allocation,
}

impl Formatter<'_> {
    /// Stream sector-aligned writes using one reusable page. The initializer
    /// receives a zeroed chunk and its sector offset within this region.
    fn write(
        &mut self,
        first: u64,
        sectors: u64,
        mut fill: impl FnMut(u64, &mut [u8]),
    ) -> Result<(), i64> {
        let mut offset = 0;
        while offset < sectors {
            let count = (sectors - offset).min((self.buffer.layout().size() / self.size) as u64);
            let bytes = &mut self.buffer.as_mut_slice()[..count as usize * self.size];
            bytes.fill(0);
            fill(offset, bytes);
            self.disk
                .write(first + offset, bytes)
                .map_err(|error| block_error(error.cause()))?;
            offset += count;
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), i64> {
        self.disk.flush().map_err(block_error)
    }

    fn fat32(&mut self, first: u64, serial: u32, label: Option<[u8; 11]>) -> Result<(), i64> {
        const RESERVED: u64 = 32;
        let hidden = u32::try_from(first).map_err(|_| -95)?;
        let total = self.disk.geometry().blocks;
        let sectors = u32::try_from(total).map_err(|_| -95)?;
        let available = total.checked_sub(RESERVED).ok_or(-28)?;
        let entries = self.size as u64 / 4;
        // Use at most 32 KiB per cluster for interchange. Favor larger
        // clusters as the volume grows to limit the allocation tables.
        let size = self.size;
        let preferred = total.div_ceil(1 << 20).min((32768 / size) as u64);
        let mut layout = None;
        let mut too_large = false;
        for shift in 0..=6 {
            let cluster = 1u64 << shift;
            if cluster * size as u64 > 32768 {
                break;
            }
            let fat = (available + 2 * cluster).div_ceil(cluster * entries + 2);
            let clusters = available.saturating_sub(2 * fat) / cluster;
            too_large = clusters > 0x0fff_ffed;
            if (65525..=0x0fff_ffed).contains(&clusters) {
                layout = Some((cluster, fat, clusters));
                if cluster >= preferred {
                    break;
                }
            }
        }
        let (cluster, fat, clusters) = layout.ok_or(if too_large { -95 } else { -28 })?;
        self.write(0, RESERVED, |_, _| {})?;
        self.flush()?;
        for start in [RESERVED, RESERVED + fat] {
            self.write(start, fat, |offset, bytes| {
                if offset == 0 {
                    long(bytes, 0, 0x0fff_fff8);
                    long(bytes, 4, 0x0fff_ffff);
                    long(bytes, 8, 0x0fff_ffff);
                }
            })?;
        }
        self.write(RESERVED + 2 * fat, cluster, |offset, bytes| {
            if offset == 0
                && let Some(label) = label
            {
                bytes[..11].copy_from_slice(&label);
                if bytes[0] == 0xe5 {
                    bytes[0] = 0x05;
                }
                bytes[11] = 0x08;
            }
        })?;
        for info in [1, 7] {
            self.write(info, 1, |_, bytes| {
                long(bytes, 0, 0x4161_5252);
                long(bytes, 484, 0x6141_7272);
                long(bytes, 488, clusters as u32 - 1);
                long(bytes, 492, 3);
                long(bytes, 508, 0xaa55_0000);
            })?;
        }
        self.flush()?;
        for boot in [6, 0] {
            self.write(boot, 1, |_, bytes| {
                bytes[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
                bytes[3..11].copy_from_slice(b"Gultall ");
                word(bytes, 11, size as u16);
                bytes[13] = cluster as u8;
                word(bytes, 14, RESERVED as u16);
                bytes[16] = 2;
                bytes[21] = 0xf8;
                word(bytes, 24, 63);
                word(bytes, 26, 255);
                long(bytes, 28, hidden);
                long(bytes, 32, sectors);
                long(bytes, 36, fat as u32);
                long(bytes, 44, 2);
                word(bytes, 48, 1);
                word(bytes, 50, 6);
                bytes[64] = 0x80;
                bytes[66] = 0x29;
                long(bytes, 67, serial);
                bytes[71..82].copy_from_slice(label.as_ref().unwrap_or(b"NO NAME    "));
                bytes[82..90].copy_from_slice(b"FAT32   ");
                bytes[90..92].copy_from_slice(&[0xeb, 0xfe]);
                word(bytes, 510, 0xaa55);
            })?;
        }
        self.flush()
    }

    fn exfat(&mut self, first: u64, serial: u32, label: [u16; 11], count: u8) -> Result<(), i64> {
        const BOOT_SECTORS: u64 = 24;
        const UPCASE_BYTES: u64 = 2 * 65536;
        let total = self.disk.geometry().blocks;
        let size = self.size;
        let bytes = total.checked_mul(size as u64).ok_or(-95)?;
        if bytes < 1 << 20 {
            return Err(-28);
        }
        let cluster_bytes = match bytes {
            ..=0x1000_0000 => 4096u64,
            0x1000_0001..=0x8_0000_0000 => 32768,
            _ => 131072,
        };
        let cluster = cluster_bytes / size as u64;
        let entries = size as u64 / 4;
        let fat = (total - BOOT_SECTORS + 2 * cluster).div_ceil(cluster * entries + 1);
        let heap = BOOT_SECTORS + fat;
        let clusters = total.saturating_sub(heap) / cluster;
        if clusters > 0xffff_fff5 || heap > u64::from(u32::MAX) {
            return Err(-95);
        }
        let bitmap_bytes = clusters.div_ceil(8);
        let bitmap = bitmap_bytes.div_ceil(cluster_bytes);
        let upcase = UPCASE_BYTES.div_ceil(cluster_bytes);
        let in_use = bitmap + upcase + 1;
        if in_use > clusters {
            return Err(-28);
        }
        let upcase_first = bitmap + 2;
        let root = upcase_first + upcase;
        let start = |number| heap + (number - 2) * cluster;
        let mut header =
            Allocation::new(size, 1).map_err(|error| filesystem::errno(error.into()))?;
        let header = header.as_mut_slice();
        header.fill(0);
        header[..3].copy_from_slice(&[0xeb, 0x76, 0x90]);
        header[3..11].copy_from_slice(b"EXFAT   ");
        quad(header, 64, first);
        quad(header, 72, total);
        long(header, 80, BOOT_SECTORS as u32);
        long(header, 84, fat as u32);
        long(header, 88, heap as u32);
        long(header, 92, clusters as u32);
        long(header, 96, root as u32);
        long(header, 100, serial);
        word(header, 104, 0x0100);
        header[108] = size.trailing_zeros() as u8;
        header[109] = cluster.trailing_zeros() as u8;
        header[110] = 1;
        header[111] = 0x80;
        header[112] = (in_use * 100 / clusters) as u8;
        header[120..122].copy_from_slice(&[0xeb, 0xfe]);
        word(header, 510, 0xaa55);
        let header_sum = header
            .iter()
            .copied()
            .enumerate()
            .filter(|(offset, _)| !matches!(offset, 106 | 107 | 112))
            .fold(0, |sum, (_, byte)| checksum(sum, byte));

        self.write(0, BOOT_SECTORS, |_, _| {})?;
        self.flush()?;
        self.write(BOOT_SECTORS, fat, |offset, bytes| {
            for (index, entry) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let number = offset * entries + index as u64;
                let link = match number {
                    0 => 0xffff_fff8,
                    1 => u32::MAX,
                    n if n == upcase_first - 1 || n == root - 1 || n == root => u32::MAX,
                    n if n < root => n as u32 + 1,
                    _ => break,
                };
                entry.copy_from_slice(&link.to_le_bytes());
            }
        })?;
        self.write(heap, bitmap * cluster, |offset, bytes| {
            let first_bit = offset * size as u64 * 8;
            let remaining = in_use.saturating_sub(first_bit).min(bytes.len() as u64 * 8);
            let filled = remaining as usize / 8;
            bytes[..filled].fill(255);
            if !remaining.is_multiple_of(8) {
                bytes[filled] = (1 << (remaining % 8)) - 1;
            }
        })?;
        // Emit the full BMP table. Multi-code-point uppercase conversions
        // cannot be stored in an exFAT table and retain their identity.
        let mut upcase_sum = 0;
        self.write(start(upcase_first), upcase * cluster, |offset, bytes| {
            let table_offset = offset * size as u64;
            let len = UPCASE_BYTES
                .saturating_sub(table_offset)
                .min(bytes.len() as u64);
            for (index, entry) in bytes[..len as usize]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .enumerate()
            {
                let code = (table_offset / 2 + index as u64) as u16;
                let upper = char::from_u32(u32::from(code))
                    .and_then(|character| {
                        let mut mapped = character.to_uppercase();
                        let first = mapped.next()?;
                        if mapped.next().is_some() {
                            return None;
                        }
                        u16::try_from(first as u32).ok()
                    })
                    .unwrap_or(code);
                entry.copy_from_slice(&upper.to_le_bytes());
                upcase_sum = entry.iter().copied().fold(upcase_sum, checksum);
            }
        })?;
        self.write(start(root), cluster, |offset, bytes| {
            if offset == 0 {
                bytes[0] = 0x81;
                long(bytes, 20, 2);
                quad(bytes, 24, bitmap_bytes);
                bytes[32] = 0x82;
                long(bytes, 36, upcase_sum);
                long(bytes, 52, upcase_first as u32);
                quad(bytes, 56, UPCASE_BYTES);
                if count != 0 {
                    bytes[64] = 0x83;
                    bytes[65] = count;
                    for (index, unit) in label.into_iter().enumerate() {
                        word(bytes, 66 + index * 2, unit);
                    }
                }
            }
        })?;
        self.flush()?;
        for boot in [12, 0] {
            let mut sum = header_sum;
            // Compute in on-media order, then publish the primary sector
            // after its extended sectors and checksum have been written.
            for sector in 1..=10 {
                self.write(boot + sector, 1, |_, bytes| {
                    if sector <= 8 {
                        word(bytes, size - 2, 0xaa55);
                    }
                    sum = bytes.iter().copied().fold(sum, checksum);
                })?;
            }
            self.write(boot + 11, 1, |_, bytes| {
                for entry in bytes.as_chunks_mut::<4>().0 {
                    entry.copy_from_slice(&sum.to_le_bytes());
                }
            })?;
            self.flush()?;
            self.write(boot, 1, |_, bytes| bytes.copy_from_slice(header))?;
        }
        self.flush()
    }
}
