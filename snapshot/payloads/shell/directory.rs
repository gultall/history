//! One counted VFS directory entry per step. Callers decide which errors are
//! fatal and whether directory entries with special names are useful.
use super::{Buffer, Handle, Result, reserve, status};
use gultall_syscall as p;

pub(super) struct Entries {
    cookie: u64,
    bytes: Buffer<u8>,
}

impl Entries {
    pub fn new() -> Self {
        Self {
            cookie: 0,
            bytes: Buffer::new(),
        }
    }

    pub fn reset(&mut self) {
        self.cookie = 0;
    }

    pub fn next(&mut self, directory: &Handle) -> Result<Option<(&[u8], u64)>> {
        loop {
            if self.bytes.is_empty() {
                self.grow()?;
            }
            let mut entry = p::FsEntry {
                inode: 0,
                kind: 0,
                name_bytes: 0,
                next_cookie: 0,
            };
            let call = p::FsEnumerateDesc {
                size: 64,
                version: 1,
                flags: 0,
                handle: directory.0,
                cookie: self.cookie,
                buffer: self.bytes.as_mut_ptr() as u64,
                capacity: self.bytes.len() as u64,
                result: &mut entry as *mut _ as u64,
            };
            // SAFETY: output ranges are resident, disjoint and exclusively writable.
            match unsafe { p::fs_enumerate(&call as *const _ as u64) } {
                -34 => self.grow()?,
                0 => return Ok(None),
                1 => {
                    self.cookie = entry.next_cookie;
                    let name = self.bytes.get(..entry.name_bytes as usize).ok_or(-5)?;
                    return Ok(Some((name, entry.kind)));
                }
                code => return Err(status(code).err().unwrap_or(-5)),
            }
        }
    }

    fn grow(&mut self) -> Result<()> {
        let extra = self.bytes.len().max(256);
        reserve(&mut self.bytes, extra)?;
        for _ in 0..extra {
            self.bytes.push(0);
        }
        Ok(())
    }
}
