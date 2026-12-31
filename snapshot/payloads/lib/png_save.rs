//! Save using the signed-in process's normal VFS rights. Encoding completes
//! before the destination is opened. An existing inode retains its ACL.
use crate::{Result, fs, png_encode::Png};
use gultall_syscall as p;

pub(super) fn save(
    size: (usize, usize),
    pixels: &[u32],
    path: &[u8],
    replace: Option<bool>,
) -> Result<()> {
    let (width, height) = size;
    // SAFETY: u32 has no padding, and the byte view borrows the initialized slice.
    let bytes = unsafe { core::slice::from_raw_parts(pixels.as_ptr().cast(), size_of_val(pixels)) };
    let png = Png::from_bgrx(width as u32, height as u32, bytes)?;

    let rights = p::FS_WRITE | p::FS_TRUNCATE;
    let existing = || fs::open(path, p::FS_REGULAR, rights, None);
    let create = || fs::open(path, p::FS_CREATE, rights, None);
    let file = match replace {
        Some(false) => create()?,
        Some(true) => existing()?,
        None => match existing() {
            Err(-2) => match create() {
                Err(-17) => existing()?,
                result => result?,
            },
            result => result?,
        },
    };
    let mut offset = 0;
    for chunk in png.bytes().chunks(64 * 1024) {
        let mut remaining = chunk;
        while !remaining.is_empty() {
            let desc = p::FsIoDesc {
                size: size_of::<p::FsIoDesc>() as u64,
                version: 1,
                flags: 0,
                handle: file.0,
                buffer: remaining.as_ptr() as u64,
                bytes: remaining.len() as u64,
                offset,
            };
            // SAFETY: the counted source and descriptor remain live through the write.
            let count = crate::desktop::status(unsafe { p::fs_write(&desc as *const _ as u64) })?;
            if count == 0 || count > remaining.len() as u64 {
                return Err(-5);
            }
            remaining = &remaining[count as usize..];
            offset += count;
        }
    }
    let desc = p::FsTruncateDesc {
        size: size_of::<p::FsTruncateDesc>() as u64,
        version: 1,
        flags: 0,
        handle: file.0,
        bytes: offset,
    };
    // SAFETY: descriptor and truncate-capable regular file handle are live.
    crate::desktop::status(unsafe { p::fs_truncate(&desc as *const _ as u64) }).map(drop)
}
