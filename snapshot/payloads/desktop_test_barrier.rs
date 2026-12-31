//! An ordinary one-byte guest file coordinates the budget fixture phases.
#![allow(dead_code)]
use super::*;
const PATH: &[u8] = b"/m17-budget-fixture";

pub fn open(create: bool) -> Result<Handle> {
    let descriptor = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags: u64::from(create),
        path: PATH.as_ptr() as u64,
        path_bytes: PATH.len() as u64,
        rights: if create { 3 } else { 1 },
    };
    // SAFETY: initialized descriptor and static pathname remain readable.
    Handle::new(unsafe { p::fs_open(&descriptor as *const _ as u64) })
}

pub fn signal(file: &Handle, stage: u8) -> Result<()> {
    let descriptor = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: file.0,
        buffer: &stage as *const _ as u64,
        bytes: 1,
        offset: 0,
    };
    // SAFETY: resident byte is borrowed throughout the write.
    let n = status(unsafe { p::fs_write(&descriptor as *const _ as u64) })?;
    assert_eq!(n, 1);
    Ok(())
}

pub fn wait(file: &Handle, stage: u8) -> Result<()> {
    let limit = p::monotonic_time() + 12_000_000_000;
    loop {
        let mut current = 0u8;
        let descriptor = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: file.0,
            buffer: &mut current as *mut _ as u64,
            bytes: 1,
            offset: 0,
        };
        // SAFETY: the private output byte is resident and writable.
        let n = status(unsafe { p::fs_read(&descriptor as *const _ as u64) })?;
        assert_eq!(n, 1);
        if current >= stage {
            return Ok(());
        }
        if p::monotonic_time() >= limit {
            return Err(-110);
        }
        sleep(25_000_000)?;
    }
}
