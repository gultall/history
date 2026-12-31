#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail()
}
fn fail() -> ! {
    // SAFETY: diagnostic bytes are static RX storage; exit does not return.
    unsafe {
        p::console_write(b"M9C Rust FAIL\n".as_ptr() as u64, 14);
        p::exit_status(1)
    }
}
fn check(value: bool) {
    if !value {
        fail();
    }
}
/// Native filesystem demonstration entry.
///
/// # Safety
/// Entry supplies a validated, resident, immutable kernel startup record and
/// grant array, retained through this single-threaded invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: *const p::Startup) -> i32 {
    // SAFETY: entry validated the kernel startup record; its grant array is
    // immutable resident startup storage for this process.
    unsafe {
        let s = &*startup;
        check(
            s.grant_count == 0
                || (s.grant_count == 1 && {
                    let grant = &*(s.grants as *const p::StartupGrant);
                    grant.kind == 10 && grant.rights == 4
                }),
        );
    }
    // SAFETY: descriptors and buffers are live mapped stack/RX storage. There are
    // no concurrent user accesses. Returned handles are checked before use.
    unsafe {
        let directory = b"/mount";
        let folder = p::FsOpenDesc {
            size: 48,
            version: 1,
            flags: p::FS_DIRECTORY,
            path: directory.as_ptr() as u64,
            path_bytes: directory.len() as u64,
            rights: p::FS_ENUMERATE,
        };
        let watcher = p::fs_open(&folder as *const _ as u64);
        let independent = p::fs_open(&folder as *const _ as u64);
        check(watcher > 0 && independent > 0);
        let mut generation = 0;
        let mut watch = p::FsDirectoryWatchDesc {
            size: 48,
            version: 4,
            flags: 0,
            handle: watcher as u64,
            output: &mut generation as *mut u64 as u64,
            since: 0,
        };
        check(p::fs_stat(&watch as *const _ as u64) == 0 && generation != 0);
        watch.since = generation;
        let name = b"/mount/rust";
        let mut open = p::FsOpenDesc {
            size: 48,
            version: 1,
            flags: p::FS_CREATE,
            path: name.as_ptr() as u64,
            path_bytes: name.len() as u64,
            rights: p::FS_READ | p::FS_WRITE | p::FS_METADATA | p::FS_TRUNCATE,
        };
        let h = p::fs_open(&open as *const _ as u64);
        check(h > 0);
        check(p::fs_open(&open as *const _ as u64) == -17);
        check(p::fs_stat(&watch as *const _ as u64) == 0 && generation != watch.since);
        watch.since = generation;
        let cancel = p::FsDirectoryWatchDesc {
            size: 48,
            version: 4,
            flags: p::FS_DIRECTORY_WATCH_CANCEL,
            handle: watcher as u64,
            output: 0,
            since: 0,
        };
        check(p::fs_stat(&cancel as *const _ as u64) == 0);
        check(p::fs_stat(&watch as *const _ as u64) == -125);
        watch.handle = independent as u64;
        let value = 0x1234_5678u64;
        let mut io = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: h as u64,
            buffer: &value as *const _ as u64,
            bytes: 8,
            offset: 0,
        };
        check(p::fs_write(&io as *const _ as u64) == 8);
        let mut out = 0u64;
        io.buffer = &mut out as *mut _ as u64;
        check(p::fs_read(&io as *const _ as u64) == 8 && out == value);
        let mut metadata = p::FsMetadata {
            instance: 0,
            inode: 0,
            kind: 0,
            bytes: 0,
        };
        let stat = p::FsMetadataDesc {
            size: 40,
            version: 1,
            flags: 0,
            handle: h as u64,
            output: &mut metadata as *mut _ as u64,
        };
        check(
            p::fs_stat(&stat as *const _ as u64) == 0 && metadata.bytes == 8 && metadata.kind == 1,
        );
        open.flags = 0;
        open.rights = p::FS_READ;
        let reader = p::fs_open(&open as *const _ as u64);
        check(reader > h);
        io.handle = reader as u64;
        check(p::fs_write(&io as *const _ as u64) == -13);
        check(p::handle_close(reader as u64) == 0);
        check(p::fs_read(&io as *const _ as u64) == -9);
        let trunc = p::FsTruncateDesc {
            size: 40,
            version: 1,
            flags: 0,
            handle: h as u64,
            bytes: 0,
        };
        check(p::fs_truncate(&trunc as *const _ as u64) == 0);
        let remove = p::FsPathDesc {
            size: 40,
            version: 1,
            flags: 0,
            path: name.as_ptr() as u64,
            path_bytes: name.len() as u64,
        };
        check(p::fs_remove(&remove as *const _ as u64) == 0);
        check(p::fs_stat(&watch as *const _ as u64) == 0 && generation != watch.since);
        check(p::handle_close(watcher as u64) == 0);
        check(p::handle_close(independent as u64) == 0);
        check(p::handle_close(h as u64) == 0);
        check(p::console_write(b"M9C Rust filesystem PASS\n".as_ptr() as u64, 25) == 25);
    }
    0
}
