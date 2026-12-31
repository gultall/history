#![no_std]
//! Safe owners and slice-based bindings for the statically linked Gultall POSIX subset.
//! Errors contain the negative native errno described in the C contract.

use core::ffi::{CStr, c_char};
use core::marker::PhantomData;
use core::ptr::null;

type Result<T> = core::result::Result<T, i64>;

#[repr(C)]
struct FileState {
    handle: u64,
    offset: u64,
}

pub const PROT_READ: u32 = 1;
pub const PROT_WRITE: u32 = 2;
pub const MAP_SHARED: u32 = 1;
pub const MS_SYNC: u32 = 4;
pub const MAP_PRIVATE: u32 = 2;

#[repr(C)]
struct ChildState {
    handle: u64,
}

/// Metadata observed through the caller's VFS context.
#[derive(Default)]
#[repr(C)]
pub struct Stat {
    pub device: u64,
    pub inode: u64,
    /// 1 regular, 2 directory, 3 device, 4 symbolic link.
    pub kind: u64,
    pub size: u64,
}

/// A terminal child result. Faults and cancellation retain native detail codes.
#[derive(Default)]
#[repr(C)]
pub struct Completion {
    /// 1 exited, 2 faulted, 3 out of memory, 4 terminated.
    pub kind: u64,
    pub status: u64,
    pub detail: u64,
}

/// One borrowed C string in a spawn vector.
#[repr(transparent)]
pub struct Arg<'a>(*const c_char, PhantomData<&'a CStr>);

impl<'a> From<&'a CStr> for Arg<'a> {
    fn from(value: &'a CStr) -> Self {
        Self(value.as_ptr(), PhantomData)
    }
}

unsafe extern "C" {
    fn gultall_posix_open(path: *const c_char, mode: u32, out: *mut FileState) -> i64;
    fn gultall_posix_close(file: *mut FileState) -> i64;
    fn gultall_posix_read(file: *mut FileState, buffer: *mut u8, size: usize) -> i64;
    fn gultall_posix_write(file: *mut FileState, buffer: *const u8, size: usize) -> i64;
    fn gultall_posix_mmap(
        addr: *const u8,
        length: usize,
        prot: u32,
        mode: u32,
        file: *const FileState,
        offset: u64,
    ) -> i64;
    fn gultall_posix_munmap(addr: *const u8, length: usize) -> i64;
    fn gultall_posix_msync(addr: *const u8, length: usize, flags: u32) -> i64;
    fn gultall_posix_stat_path(path: *const c_char, out: *mut Stat) -> i64;
    fn gultall_posix_unlink(path: *const c_char) -> i64;
    fn gultall_posix_getcwd(buffer: *mut u8, size: usize) -> i64;
    fn gultall_posix_stream_read(buffer: *mut u8, size: usize) -> i64;
    fn gultall_posix_stream_write(stream: u32, buffer: *const u8, size: usize) -> i64;
    fn gultall_posix_spawn(
        path: *const c_char,
        argv: *const *const c_char,
        argc: usize,
        env: *const *const c_char,
        envc: usize,
        input: *const FileState,
        output: *const FileState,
        diagnostic: *const FileState,
        out: *mut ChildState,
    ) -> i64;
    fn gultall_posix_wait(child: *const ChildState, out: *mut Completion) -> i64;
    fn gultall_posix_child_close(child: *mut ChildState) -> i64;
}

fn result(value: i64) -> Result<usize> {
    if value < 0 {
        Err(value)
    } else {
        Ok(value as usize)
    }
}

/// An owned existing regular file and its independent sequential cursor.
/// Reads and writes return the delivered prefix and advance by that amount.
pub struct File(FileState);

#[repr(u32)]
pub enum Mode {
    Read,
    Write,
    /// Request both data rights, as required for a writable shared mapping.
    ReadWrite,
}

impl File {
    pub fn open(path: &CStr, mode: Mode) -> Result<Self> {
        let mut state = FileState {
            handle: 0,
            offset: 0,
        };
        // SAFETY: path is a live C string and state is exclusively borrowed.
        result(unsafe { gultall_posix_open(path.as_ptr(), mode as u32, &mut state) })?;
        Ok(Self(state))
    }

    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        // SAFETY: both the owned file state and the output slice are exclusive.
        result(unsafe { gultall_posix_read(&mut self.0, buffer.as_mut_ptr(), buffer.len()) })
    }

    pub fn write(&mut self, buffer: &[u8]) -> Result<usize> {
        // SAFETY: file state is exclusive and the input slice lives through the call.
        result(unsafe { gultall_posix_write(&mut self.0, buffer.as_ptr(), buffer.len()) })
    }

    /// Map private read-only or shared writable file data without changing
    /// the cursor. Offset is measured in bytes. The mapping survives close.
    /// Use a null address for kernel-selected placement.
    ///
    /// # Safety
    /// Access only within the logical bounds and coordinate access with
    /// unmap and conflicting users of the mapped file. Cast the raw address
    /// to a mutable pointer only with writable protection. EOF, I/O and
    /// exhaustion can fault on first touch. Shared mappings can extend past
    /// EOF without growing the file. A shrink can invalidate resident pages.
    /// Coordinate resize to avoid faults on whole pages beyond current EOF.
    pub unsafe fn mmap(
        &self,
        addr: *const u8,
        length: usize,
        prot: u32,
        mode: u32,
        offset: u64,
    ) -> Result<*const u8> {
        // SAFETY: C borrows a valid FileState and treats addr as an address
        // hint, never dereferencing it.
        let base =
            result(unsafe { gultall_posix_mmap(addr, length, prot, mode, &self.0, offset) })?;
        Ok(core::ptr::with_exposed_provenance(base))
    }
}

/// Remove file mappings in the rounded interval.
///
/// # Safety
/// Coordinate with other threads and end all references into the interval
/// before removal. When reading a raw mapping, keep reads within the logical
/// bounds and on readable pages. EOF, I/O and memory failures can fault.
pub unsafe fn munmap(addr: *const u8, length: usize) -> Result<()> {
    // SAFETY: caller has ended references and coordinated all accesses.
    result(unsafe { gultall_posix_munmap(addr, length) }).map(|_| ())
}

/// Synchronize a page-aligned range in one shared mapping with MS_SYNC.
///
/// # Safety
/// Coordinate mapping replacement and concurrent writers to control which
/// mapping and stores are synchronized.
pub unsafe fn msync(addr: *const u8, length: usize, flags: u32) -> Result<()> {
    // SAFETY: C passes the address by value, and the kernel validates it.
    result(unsafe { gultall_posix_msync(addr, length, flags) }).map(|_| ())
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: the state owns the handle and is inaccessible after drop.
        unsafe { gultall_posix_close(&mut self.0) };
    }
}

pub fn stat(path: &CStr) -> Result<Stat> {
    let mut data = Stat::default();
    // SAFETY: path is a live C string and data is exclusively borrowed.
    result(unsafe { gultall_posix_stat_path(path.as_ptr(), &mut data) })?;
    Ok(data)
}

pub fn unlink(path: &CStr) -> Result<()> {
    // SAFETY: path remains readable through the call.
    result(unsafe { gultall_posix_unlink(path.as_ptr()) }).map(|_| ())
}

/// Write the physical absolute path and its NUL terminator into caller storage.
pub fn getcwd(buffer: &mut [u8]) -> Result<&CStr> {
    // SAFETY: buffer is exclusive and its full size is passed to C.
    let count = result(unsafe { gultall_posix_getcwd(buffer.as_mut_ptr(), buffer.len()) })?;
    CStr::from_bytes_with_nul(&buffer[..=count]).map_err(|_| -5)
}

/// Read native stdin. Console input uses native seat-event records.
pub fn stdin(buffer: &mut [u8]) -> Result<usize> {
    // SAFETY: buffer is exclusively borrowed for the transfer.
    result(unsafe { gultall_posix_stream_read(buffer.as_mut_ptr(), buffer.len()) })
}

#[repr(u32)]
pub enum Output {
    Stdout = 1,
    Stderr = 2,
}

pub fn write_stream(stream: Output, buffer: &[u8]) -> Result<usize> {
    // SAFETY: buffer is readable for the transfer.
    result(unsafe { gultall_posix_stream_write(stream as u32, buffer.as_ptr(), buffer.len()) })
}

/// Spawn stream selection. An omitted binding inherits the available direction.
#[derive(Default)]
pub struct Streams<'a> {
    pub input: Option<&'a File>,
    pub output: Option<&'a File>,
    pub diagnostic: Option<&'a File>,
}

/// An owned wait capability. Dropping it releases observation of the child.
pub struct Child(ChildState);

impl Child {
    pub fn spawn(
        path: &CStr,
        argv: &[Arg<'_>],
        env: &[Arg<'_>],
        streams: Streams<'_>,
    ) -> Result<Self> {
        let mut state = ChildState { handle: 0 };
        let file =
            |binding: Option<&File>| -> *const FileState { binding.map_or(null(), |f| &f.0) };
        // SAFETY: Arg has pointer layout and borrows live strings. The streams
        // borrow their owned handles until the child acquires its own bindings.
        result(unsafe {
            gultall_posix_spawn(
                path.as_ptr(),
                argv.as_ptr().cast(),
                argv.len(),
                env.as_ptr().cast(),
                env.len(),
                file(streams.input),
                file(streams.output),
                file(streams.diagnostic),
                &mut state,
            )
        })?;
        Ok(Self(state))
    }

    /// Wait indefinitely for the immutable terminal result.
    pub fn wait(&self) -> Result<Completion> {
        let mut data = Completion::default();
        // SAFETY: the child state is borrowed and result storage is exclusive.
        result(unsafe { gultall_posix_wait(&self.0, &mut data) })?;
        Ok(data)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: this owner has exclusive access to the completion capability.
        unsafe { gultall_posix_child_close(&mut self.0) };
    }
}
