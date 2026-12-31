#![no_std]
#![no_main]

use gultall_syscall as p;

const SENTINEL: p::FsContentRevision = p::FsContentRevision {
    instance: 0xDEAD_BEEF_1111_1111,
    inode: 0xDEAD_BEEF_2222_2222,
    revision: 0xDEAD_BEEF_3333_3333,
};

static READ_ONLY_OUT: p::FsContentRevision = SENTINEL;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    use core::fmt::Write;
    struct Out;
    impl Write for Out {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            // SAFETY: borrowed string slice for diagnostic console output.
            unsafe {
                p::console_write(s.as_ptr() as u64, s.len() as u64);
            }
            Ok(())
        }
    }
    let _ = writeln!(Out, "STAT_V6_PROBE FAIL: {info}");
    p::exit_status(93)
}

fn cstr(ptr: u64) -> &'static [u8] {
    let mut len = 0usize;
    // SAFETY: kernel startup argv entries are valid NUL-terminated strings.
    while unsafe { *((ptr + len as u64) as *const u8) } != 0 {
        len += 1;
    }
    // SAFETY: counted non-null slice within the immutable startup argument record.
    unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
}

fn join_path<'a>(buf: &'a mut [u8; 256], dir: &[u8], name: &[u8]) -> &'a [u8] {
    let total = dir.len() + 1 + name.len();
    assert!(total <= buf.len());
    buf[..dir.len()].copy_from_slice(dir);
    buf[dir.len()] = b'/';
    buf[dir.len() + 1..total].copy_from_slice(name);
    &buf[..total]
}

fn open(path: &[u8], flags: u64, rights: u64) -> u64 {
    let d = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights,
    };
    // SAFETY: initialized descriptor and readable path slice stay live through the call.
    let h = unsafe { p::fs_open(&d as *const _ as u64) };
    assert!(h > 0, "fs_open failed with {h}");
    h as u64
}

fn close(h: u64) {
    // SAFETY: h is a live owned handle opened in this process.
    assert_eq!(unsafe { p::handle_close(h) }, 0);
}

fn write_at(h: u64, offset: u64, data: &[u8]) {
    let d = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: h,
        buffer: data.as_ptr() as u64,
        bytes: data.len() as u64,
        offset,
    };
    // SAFETY: initialized descriptor and readable data slice stay live through the call.
    let n = unsafe { p::fs_write(&d as *const _ as u64) };
    assert_eq!(n, data.len() as i64);
}

fn truncate(h: u64, bytes: u64) {
    let d = p::FsTruncateDesc {
        size: 40,
        version: 1,
        flags: 0,
        handle: h,
        bytes,
    };
    // SAFETY: initialized descriptor stays live through the call.
    assert_eq!(unsafe { p::fs_truncate(&d as *const _ as u64) }, 0);
}

fn try_rename(old: &[u8], new: &[u8]) -> i64 {
    let d = p::FsRenameDesc {
        size: 56,
        version: 1,
        flags: 0,
        old_path: old.as_ptr() as u64,
        old_path_bytes: old.len() as u64,
        new_path: new.as_ptr() as u64,
        new_path_bytes: new.len() as u64,
    };
    // SAFETY: initialized descriptor and both readable path slices stay live through the call.
    unsafe { p::fs_rename(&d as *const _ as u64) }
}

fn remove_ignore_missing(path: &[u8]) {
    let d = p::FsPathDesc {
        size: 40,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    };
    // SAFETY: initialized descriptor and readable path slice stay live through the call.
    let r = unsafe { p::fs_remove(&d as *const _ as u64) };
    assert!(r == 0 || r == -2, "unexpected fs_remove result {r}");
}

fn stat_v6(h: u64) -> p::FsContentRevision {
    let mut out = SENTINEL;
    let d = p::FsMetadataDesc {
        size: 40,
        version: 6,
        flags: 0,
        handle: h,
        output: &mut out as *mut _ as u64,
    };
    // SAFETY: descriptor is readable and `out` is resident and writable for 24 bytes.
    assert_eq!(unsafe { p::fs_stat(&d as *const _ as u64) }, 0);
    out
}

fn parts(r: p::FsContentRevision) -> (u64, u64, u64) {
    (r.instance, r.inode, r.revision)
}

fn stat_v6_expect_err(size: u64, flags: u64, handle: u64, expected_err: i64) {
    let mut out = SENTINEL;
    let d = p::FsMetadataDesc {
        size,
        version: 6,
        flags,
        handle,
        output: &mut out as *mut _ as u64,
    };
    // SAFETY: descriptor is readable and `out` is resident and writable for 24 bytes.
    let rc = unsafe { p::fs_stat(&d as *const _ as u64) };
    assert_eq!(rc, expected_err);
    assert_eq!(
        parts(out),
        parts(SENTINEL),
        "output was modified on error {rc}"
    );
}

fn stat_v6_raw_output_expect_err(handle: u64, output: u64, expected_err: i64) {
    let d = p::FsMetadataDesc {
        size: 40,
        version: 6,
        flags: 0,
        handle,
        output,
    };
    // SAFETY: descriptor is readable; invalid output pointers are validated by the kernel.
    let rc = unsafe { p::fs_stat(&d as *const _ as u64) };
    assert_eq!(rc, expected_err, "raw output={output:#x}");
}

fn run_dir(dir: &[u8]) {
    let mut a_buf = [0u8; 256];
    let mut b_buf = [0u8; 256];
    let mut neg_buf = [0u8; 256];
    let path_a = join_path(&mut a_buf, dir, b"stat_v6_a");
    let path_b = join_path(&mut b_buf, dir, b"stat_v6_b");
    let path_neg = join_path(&mut neg_buf, dir, b"stat_v6_neg");
    remove_ignore_missing(path_a);
    remove_ignore_missing(path_b);
    remove_ignore_missing(path_neg);

    // 1. Create regular file and verify stable revision when unchanged.
    let h_old = open(
        path_a,
        p::FS_CREATE,
        p::FS_READ | p::FS_WRITE | p::FS_TRUNCATE | p::FS_METADATA,
    );
    let r0 = stat_v6(h_old);
    let r1 = stat_v6(h_old);
    assert_eq!(parts(r0), parts(r1));

    // 2. Write (growing) advances revision while keeping instance/inode.
    write_at(h_old, 0, b"hello");
    let r2 = stat_v6(h_old);
    assert_eq!((r2.instance, r2.inode), (r0.instance, r0.inode));
    assert_ne!(r2.revision, r0.revision);

    // 3. Same-size write through a second handle advances revision on both handles.
    let h_second = open(path_a, p::FS_REGULAR, p::FS_WRITE | p::FS_METADATA);
    write_at(h_second, 0, b"world");
    let r3_old = stat_v6(h_old);
    let r3_second = stat_v6(h_second);
    assert_eq!(parts(r3_old), parts(r3_second));
    assert_eq!((r3_old.instance, r3_old.inode), (r0.instance, r0.inode));
    assert_ne!(r3_old.revision, r2.revision);
    close(h_second);

    // 4. Truncation (shrink then grow) advances revision each time.
    truncate(h_old, 2);
    let r4 = stat_v6(h_old);
    assert_eq!((r4.instance, r4.inode), (r0.instance, r0.inode));
    assert_ne!(r4.revision, r3_old.revision);

    truncate(h_old, 8);
    let r5 = stat_v6(h_old);
    assert_eq!((r5.instance, r5.inode), (r0.instance, r0.inode));
    assert_ne!(r5.revision, r4.revision);

    // 5. Replacement with old handle retained pins old inode and prevents reuse.
    let h_b = open(path_b, p::FS_CREATE, p::FS_WRITE | p::FS_METADATA);
    write_at(h_b, 0, b"replacement");
    close(h_b);
    let rename_rc = try_rename(path_b, path_a);
    let h_new = if rename_rc == 0 {
        open(path_a, p::FS_REGULAR, p::FS_METADATA)
    } else {
        // Ramfs does not support fs_rename (-95); replace by unlink + create.
        assert_eq!(rename_rc, -95);
        remove_ignore_missing(path_b);
        remove_ignore_missing(path_a);
        let h = open(path_a, p::FS_CREATE, p::FS_WRITE | p::FS_METADATA);
        write_at(h, 0, b"replacement");
        h
    };
    let r_old_after = stat_v6(h_old);
    let r_new = stat_v6(h_new);
    assert_eq!(parts(r_old_after), parts(r5));
    assert_eq!(r_new.instance, r5.instance);
    assert_ne!(r_new.inode, r5.inode);

    close(h_new);
    close(h_old);
    remove_ignore_missing(path_a);

    // 6. Denied, unsupported, invalid descriptor/output, and unchanged output on failure.
    let h_neg_create = open(path_neg, p::FS_CREATE, p::FS_WRITE | p::FS_METADATA);
    close(h_neg_create);

    // Missing METADATA right -> EACCES (-13)
    let h_no_meta = open(path_neg, p::FS_REGULAR, p::FS_READ);
    stat_v6_expect_err(40, 0, h_no_meta, -13);
    close(h_no_meta);

    // Invalid handle -> EBADF (-9)
    stat_v6_expect_err(40, 0, 0xFFFF_FFFF, -9);

    let h_meta = open(path_neg, p::FS_REGULAR, p::FS_METADATA);
    // Nonzero flags -> EOPNOTSUPP (-95)
    stat_v6_expect_err(40, 1, h_meta, -95);
    // Wrong descriptor size -> EINVAL (-22)
    stat_v6_expect_err(32, 0, h_meta, -22);

    // Invalid outputs -> EFAULT (-14)
    stat_v6_raw_output_expect_err(h_meta, 0, -14);
    stat_v6_raw_output_expect_err(h_meta, 0x20_0000, -14);
    stat_v6_raw_output_expect_err(h_meta, &READ_ONLY_OUT as *const _ as u64, -14);
    assert_eq!(parts(READ_ONLY_OUT), parts(SENTINEL));
    close(h_meta);

    // Directory handle -> EOPNOTSUPP (-95)
    let h_dir = open(dir, p::FS_DIRECTORY, p::FS_METADATA);
    stat_v6_expect_err(40, 0, h_dir, -95);
    close(h_dir);

    // Non-native /sys/summary -> EOPNOTSUPP (-95)
    let h_sys = open(b"/sys/summary", 0, p::FS_METADATA);
    stat_v6_expect_err(40, 0, h_sys, -95);
    close(h_sys);

    remove_ignore_missing(path_neg);
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    let argc = startup.argc as usize;
    assert!(argc >= 2, "usage: stat_v6_probe <dir>...");
    for i in 1..argc {
        // SAFETY: argv contains `argc` valid NUL-terminated string pointers.
        let dir = cstr(unsafe { *(startup.argv as *const u64).add(i) });
        run_dir(dir);
    }
    let msg = b"STAT_V6_PROBE OK\n";
    // SAFETY: static string literal is valid for console_write.
    unsafe {
        p::console_write(msg.as_ptr() as u64, msg.len() as u64);
    }
    0
}
