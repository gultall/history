//! Bounded, continuation-owned qualification records. Timestamp capture takes
//! place at the measured event. Console I/O is batched outside publication.
use crate::desktop::{Handle, Mapping, Result, log};
use core::fmt::{self, Write};
use gultall_syscall as p;

pub(crate) const COMPARISON: bool = option_env!("GULTALL_M36J_COMPARE").is_some();
pub(crate) const ENABLED: bool = COMPARISON || option_env!("GULTALL_M36I_TRACE").is_some();

pub(crate) struct Trace {
    bytes: [u8; 4096],
    used: usize,
    file: Option<FileTrace>,
    failed: bool,
}

struct FileTrace {
    handle: Handle,
    offset: u64,
    buffer: Mapping,
}

struct Line<'a>(&'a mut [u8], usize);

impl Write for Line<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.1 + text.len();
        self.0
            .get_mut(self.1..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.1 = end;
        Ok(())
    }
}

impl Trace {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; 4096],
            used: 0,
            file: None,
            failed: false,
        }
    }

    #[allow(dead_code)] // Launcher applications' ordinary stdout may be closed.
    pub(crate) fn in_file(handle: Handle) -> Result<Self> {
        let mut trace = Self::new();
        // Fund enough private space to retain an entire qualification stroke
        // without journal writes on the measured input or publication path.
        trace.file = Some(FileTrace {
            handle,
            offset: 0,
            buffer: Mapping::new(if COMPARISON { 512 * 1024 } else { 32 * 1024 })?,
        });
        Ok(trace)
    }

    pub(crate) fn record(&mut self, args: fmt::Arguments<'_>) {
        if !ENABLED || self.failed {
            return;
        }
        let mut bytes = [0; 192];
        let mut line = Line(&mut bytes, 0);
        if writeln!(line, "M36i {args}").is_err() {
            return;
        }
        let capacity = self
            .file
            .as_ref()
            .map_or(self.bytes.len(), |file| file.buffer.size);
        if self.used + line.1 > capacity {
            self.flush();
        }
        let end = self.used + line.1;
        if let Some(file) = &mut self.file {
            // SAFETY: capacity covers the destination in the owned mapping.
            // The local source contains line.1 bytes and is disjoint.
            unsafe {
                line.0
                    .as_ptr()
                    .copy_to_nonoverlapping(file.buffer.ptr.as_ptr().add(self.used), line.1);
            }
        } else {
            self.bytes[self.used..end].copy_from_slice(&line.0[..line.1]);
        }
        self.used = end;
    }

    #[allow(dead_code)] // The compositor exports an idle comparison checkpoint.
    pub(crate) fn export(&mut self) -> bool {
        self.flush();
        self.file.is_some() && !self.failed
    }

    pub(crate) fn flush(&mut self) {
        if let Some(file) = &mut self.file {
            // SAFETY: the uniquely owned mapping contains the initialized
            // record prefix. The writes only borrow that prefix.
            let mut pending =
                unsafe { core::slice::from_raw_parts(file.buffer.ptr.as_ptr(), self.used) };
            while !pending.is_empty() {
                let desc = p::FsIoDesc {
                    size: size_of::<p::FsIoDesc>() as u64,
                    version: 1,
                    flags: 0,
                    handle: file.handle.0,
                    buffer: pending.as_ptr() as u64,
                    bytes: pending.len() as u64,
                    offset: file.offset,
                };
                // SAFETY: the counted input and descriptor are live through the write.
                let count = unsafe { p::fs_write(&desc as *const _ as u64) };
                if count <= 0 || count as usize > pending.len() {
                    self.failed = true;
                    break;
                }
                file.offset += count as u64;
                pending = &pending[count as usize..];
            }
        } else {
            let mut pending = &self.bytes[..self.used];
            while !pending.is_empty() {
                let length = pending[..pending.len().min(256)]
                    .iter()
                    .rposition(|&byte| byte == b'\n')
                    .unwrap()
                    + 1;
                log(&pending[..length]);
                pending = &pending[length..];
            }
        }
        self.used = 0;
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.flush();
    }
}
