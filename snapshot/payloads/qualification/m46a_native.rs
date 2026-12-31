#![no_std]

use gultall_syscall as p;

unsafe extern "C" {
    fn m46a_next() -> u32;
}

#[used]
#[unsafe(link_section = ".data.rel.ro.m46a_probe")]
static CALLBACK: unsafe extern "C" fn() -> u32 = m46a_next;

#[unsafe(no_mangle)]
/// # Safety
/// The native PIE CRT supplies a validated process-owned startup record.
pub unsafe extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.version < 2 {
        return 1;
    }
    if startup.grant_count != 1 {
        return 2;
    }
    // SAFETY: startup and its grant array are process-owned.
    let handle = unsafe { startup.grant(0) };
    let base = (&raw const CALLBACK) as u64 & !4095;
    // SAFETY: this is a single-threaded fixture controlling its RELRO page.
    if unsafe { p::mprotect(base, 4096, p::PROT_READ | p::PROT_WRITE, 0) } != -13
        || unsafe { p::mprotect(base, u64::MAX, p::PROT_READ, 0) } != -75
    {
        return 3;
    }
    // SAFETY: the callback is readable in this image's RELRO segment and the
    // admitted relocation provides the declared C function.
    let callback = unsafe { (&raw const CALLBACK).read_volatile() };
    if unsafe { callback() } != 1 {
        return 4;
    }
    // Notify the parent only after touching private writable DSO state.
    let ready = b"R";
    // SAFETY: the output is a live read-only byte string.
    if unsafe { p::standard_io(1, ready.as_ptr() as u64, 1) } != 1 {
        return 5;
    }
    let mut witness = 0u8;
    let read = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle,
        buffer: (&mut witness as *mut u8) as u64,
        bytes: 1,
        offset: 0,
    };
    // SAFETY: the descriptor and writable byte are resident and live.
    if unsafe { p::fs_read((&read as *const p::FsIoDesc) as u64) } != 1 || witness != b'N' {
        return 2;
    }
    // SAFETY: same admitted callback as the first increment.
    if unsafe { callback() } != 2 {
        return 4;
    }
    // Exercise the Rust VM and image_map wrappers directly, including failure output preservation.
    let library = b"/lib/libm46a_native.so";
    let invalid = b"/lib/libm46a_malformed.so";
    let interpreter = b"/tests/m46a_native";
    let open_desc = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags: 0,
        path: library.as_ptr() as u64,
        path_bytes: library.len() as u64,
        rights: p::FS_READ,
    };
    // SAFETY: open_desc and library are valid through the syscall.
    let fd = unsafe { p::fs_open((&open_desc as *const p::FsOpenDesc) as u64) };
    if fd <= 0 {
        return 7;
    }
    // SAFETY: fd is a live read-only VFS handle; RW and RX file mappings are rejected with EOPNOTSUPP.
    if unsafe { p::mmap(0, 4096, 3, p::MAP_PRIVATE, fd as u64, 0) } != -95
        || unsafe { p::mmap(0, 4096, 5, p::MAP_PRIVATE, fd as u64, 0) } != -95
        || unsafe { p::handle_close(fd as u64) } != 0
    {
        return 8;
    }
    let mut path_buf = [b'!'; 64];
    let mut mapped = p::ImageMapResult {
        size: core::mem::size_of::<p::ImageMapResult>() as u64,
        version: 1,
        base: 7777,
        span_bytes: 0,
        load_bias: 0,
        phdr: 0,
        phnum: 0,
        phent: 0,
        fs_instance: 0,
        inode: 0,
        path: path_buf.as_mut_ptr() as u64,
        path_capacity: path_buf.len() as u64,
        path_bytes: 0,
    };
    // SAFETY: both output buffers are exclusively owned and writable across each call.
    if unsafe { p::image_map(invalid, 0, 0, &mut mapped) } != -8
        || mapped.base != 7777
        || mapped.path_bytes != 0
        || path_buf[0] != b'!'
        || unsafe { p::image_map(interpreter, 0, 0, &mut mapped) } != -95
        || mapped.base != 7777
        || path_buf[0] != b'!'
    {
        return 9;
    }
    mapped.path = (&raw mut mapped) as u64;
    if unsafe { p::image_map(library, 0, 0, &mut mapped) } != -22 || mapped.base != 7777 {
        return 10;
    }
    mapped.path = path_buf.as_mut_ptr() as u64;
    mapped.path_capacity = 1;
    if unsafe { p::image_map(library, 0, 0, &mut mapped) } != -34 || path_buf[0] != b'!' {
        return 11;
    }
    mapped.path_capacity = path_buf.len() as u64;
    if unsafe { p::image_map(library, 0, 0, &mut mapped) } != 0
        || mapped.base == 0
        || mapped.span_bytes == 0
        || mapped.path_bytes != library.len() as u64
        || &path_buf[..library.len()] != library
        || path_buf[library.len()] != 0
        || unsafe { p::munmap(mapped.base, mapped.span_bytes) } != 0
    {
        return 12;
    }
    for (stream, bytes) in [
        (1, b"M46A native PIE stdout: PASS\n".as_slice()),
        (2, b"M46A native PIE stderr: PASS\n".as_slice()),
    ] {
        // SAFETY: the call borrows a live read-only byte string.
        if unsafe { p::standard_io(stream, bytes.as_ptr() as u64, bytes.len() as u64) }
            != bytes.len() as i64
        {
            return 5;
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    p::exit_status(127)
}
