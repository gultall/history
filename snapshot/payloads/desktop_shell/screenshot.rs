//! One immutable viewport moves from the shell role receiver to the VFS worker.
//! The worker uses the original, authenticated launch environment and native
//! create-exclusive writes. Neither the compositor nor the launcher UI does I/O.

use crate::{desktop::*, native_fs as fs, png_encode::Png};
use core::fmt::{self, Write};
use gultall_syscall as p;

pub(super) const LABEL: &[u8] = b"Screenshot";

pub(super) struct Snapshot {
    pub image: Mapping,
    pub width: u32,
    pub height: u32,
}

pub(super) struct Name {
    bytes: [u8; 80],
    length: usize,
}

impl Write for Name {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.length + text.len();
        self.bytes
            .get_mut(self.length..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.length = end;
        Ok(())
    }
}

impl Name {
    fn new(utc: i64, tick: u64, sequence: usize) -> Result<Self> {
        let mut name = Self {
            bytes: [0; 80],
            length: 0,
        };
        if let Some((year, month, day, hour, minute, second)) = civil_utc(utc) {
            write!(
                name,
                "~/Screenshot-{year:04}-{month:02}-{day:02}-{hour:02}{minute:02}{second:02}"
            )
            .map_err(|_| -75)?;
        } else {
            write!(name, "~/Screenshot-boot-{tick:x}").map_err(|_| -75)?;
        }
        if sequence != 0 {
            write!(name, "-{sequence}").map_err(|_| -75)?;
        }
        name.write_str(".png").map_err(|_| -75)?;
        Ok(name)
    }

    pub fn shown(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// Apply the same bounded Gregorian calendar as the native UTC clock tools.
fn civil_utc(utc: i64) -> Option<(u32, u32, u32, i64, i64, i64)> {
    // Gultall RTC policy uses an epoch within 2000 through 2099.
    if !(946_684_800..4_102_444_800).contains(&utc) {
        return None;
    }
    let mut day = (utc / 86_400 - 10_957) as u32;
    let leap = |year: u32| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let mut year = 2000;
    while day >= 365 + u32::from(leap(year)) {
        day -= 365 + u32::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for count in [
        31,
        28 + u32::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ] {
        if day < count {
            break;
        }
        day -= count;
        month += 1;
    }
    Some((
        year,
        month,
        day + 1,
        utc / 3600 % 24,
        utc / 60 % 60,
        utc % 60,
    ))
}

pub(super) fn save(home: &[u8], snapshot: Snapshot) -> Result<Name> {
    if home.strip_prefix(b"/").is_none_or(|tail| {
        tail.split(|&byte| byte == b'/')
            .any(|part| matches!(part, b"" | b"." | b"..") || part.contains(&0))
    }) {
        return Err(-22);
    }
    let count = snapshot.width as usize * snapshot.height as usize * 4;
    // SAFETY: the receiver filled every byte of the private sized snapshot.
    let pixels = unsafe { core::slice::from_raw_parts(snapshot.image.ptr.as_ptr(), count) };
    let png = Png::from_bgrx(snapshot.width, snapshot.height, pixels)?;
    drop(snapshot);

    // SAFETY: pointer-free clock call in native userspace. Unavailable RTC uses
    // a recognizable uptime label; exclusive create resolves actual collisions.
    let utc = unsafe { p::wall_time() };
    let tick = p::monotonic_time();
    let mut sequence = 0usize;
    let mut path = [0; 4096]; // Native VFS counted pathname limit.
    loop {
        let name = Name::new(utc, tick, sequence)?;
        let tail = &name.shown()[1..];
        let total = home.len().checked_add(tail.len()).ok_or(-36)?;
        if total > path.len() {
            return Err(-36);
        }
        path[..home.len()].copy_from_slice(home);
        path[home.len()..total].copy_from_slice(tail);
        let path = &path[..total];
        let file = match fs::open(path, p::FS_CREATE, p::FS_WRITE | p::FS_TRUNCATE, None) {
            Ok(file) => file,
            Err(-17) => {
                sequence = sequence.checked_add(1).ok_or(-75)?;
                continue;
            }
            Err(error) => return Err(error),
        };
        if let Err(error) = write_all(&file, png.bytes()) {
            // Retain the reserved name on error. VFS cannot atomically
            // compare a path against this handle during removal. Truncating
            // the retained inode avoids touching a concurrent replacement.
            let truncate = p::FsTruncateDesc {
                size: size_of::<p::FsTruncateDesc>() as u64,
                version: 1,
                flags: 0,
                handle: file.0,
                bytes: 0,
            };
            // SAFETY: private resident record and live truncate-capable handle.
            unsafe { p::fs_truncate(&truncate as *const _ as u64) };
            return Err(error);
        }
        return Ok(name);
    }
}

fn write_all(file: &Handle, mut source: &[u8]) -> Result<()> {
    let mut offset = 0;
    while !source.is_empty() {
        let bytes = source.len().min(64 * 1024);
        let request = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            buffer: source.as_ptr() as u64,
            bytes: bytes as u64,
            offset,
        };
        // SAFETY: the descriptor and counted immutable PNG bytes are resident.
        let written = status(unsafe { p::fs_write(&request as *const _ as u64) })? as usize;
        if written == 0 || written > bytes {
            return Err(-5);
        }
        source = &source[written..];
        offset += written as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_handle_leap_day_collision_and_missing_rtc() {
        assert_eq!(
            Name::new(1_709_251_199, 0, 0).unwrap().shown(),
            b"~/Screenshot-2024-02-29-235959.png"
        );
        assert_eq!(
            Name::new(1_709_251_199, 0, 1).unwrap().shown(),
            b"~/Screenshot-2024-02-29-235959-1.png"
        );
        assert_eq!(
            Name::new(-61, 0x1234, 0).unwrap().shown(),
            b"~/Screenshot-boot-1234.png"
        );
    }

    #[test]
    fn codec_accepts_bgrx_and_rejects_incomplete_pixels() {
        assert!(Png::from_bgrx(1, 1, &[10, 20, 30]).is_err());
        let png = Png::from_bgrx(1, 1, &[10, 20, 30, 255]).unwrap();
        assert!(png.bytes().starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png.bytes()[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
    }
}
