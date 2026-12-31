//! The guest's private mappings capture each page at first fault and never
//! expose external stores to a populated page. Other backends use one owned
//! buffer. The parent has already opened the document and grants only fd 3.
use hayro::hayro_syntax::PdfData;
use std::io;

unsafe extern "C" {
    fn pread(fd: i32, buf: *mut u8, len: usize, offset: i64) -> isize;
}

#[cfg(guest)]
mod demand {
    use super::*;
    use std::sync::Arc;
    unsafe extern "C" {
        fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
        fn munmap(addr: *mut u8, len: usize) -> i32;
    }
    struct Pages {
        base: usize,
        len: usize,
    }
    impl AsRef<[u8]> for Pages {
        fn as_ref(&self) -> &[u8] {
            // SAFETY: call 60 PRIVATE grants read-only storage until unmap.
            // Each populated page is immutable even on file replacement or
            // truncate. A failed first fill terminates only this process.
            unsafe { std::slice::from_raw_parts(self.base as *const u8, self.len) }
        }
    }
    impl Drop for Pages {
        fn drop(&mut self) {
            // SAFETY: the last Arc owns the entire original mapping.
            unsafe {
                munmap(self.base as *mut u8, self.len);
            }
        }
    }
    pub fn map(len: usize) -> io::Result<PdfData> {
        // SAFETY: no fixed placement, offset zero, PROT_READ | MAP_PRIVATE.
        // An unavailable descriptor fails normally in mlibc.
        let address = unsafe { mmap(std::ptr::null_mut(), len, 1, 2, 3, 0) };
        if address as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Arc::new(Pages {
            base: address as usize,
            len,
        })
        .into())
    }
}

pub fn open(len: u64) -> io::Result<PdfData> {
    if len == 0 || len > isize::MAX as u64 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let len = len as usize;
    #[cfg(guest)]
    match demand::map(len) {
        Err(error) if error.raw_os_error() == Some(95) => {}
        result => return result,
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| io::ErrorKind::OutOfMemory)?;
    bytes.resize(len, 0);
    let mut at = 0;
    while at < len {
        let chunk = &mut bytes[at..len.min(at + 65536)];
        // SAFETY: the destination is exclusive for the entire positional read.
        let n = unsafe { pread(3, chunk.as_mut_ptr(), chunk.len(), at as i64) };
        if n <= 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        at += n as usize;
    }
    Ok(bytes.into())
}
