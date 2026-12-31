//! Opt-in cases using the native IPC client. No host process supplies pixels.
use super::*;
use core::sync::atomic::{AtomicBool, Ordering};
#[path = "desktop_test_barrier.rs"]
mod barrier;

static LATE: AtomicBool = AtomicBool::new(false);
static EXPIRED: AtomicBool = AtomicBool::new(false);

pub fn set_late() {
    LATE.store(true, Ordering::Release);
}

pub fn before_connect_receive(deadline: u64) {
    if LATE.swap(false, Ordering::AcqRel) {
        sleep_until(deadline + 50_000_000).unwrap();
        EXPIRED.store(true, Ordering::Release);
    }
}

pub fn late_attachment() {
    if EXPIRED.swap(false, Ordering::AcqRel) {
        log(b"M17 client late attachment retired\n");
    }
}

pub fn verify_deadline(deadline: u64) {
    let observed = p::monotonic_time();
    assert!(observed >= deadline && observed - deadline <= 600_000_000);
    log(b"M17 client left reply wait within deadline tolerance\n");
}

pub fn authority() {
    let open = |path: &[u8], rights, version| {
        let d = p::FsOpenAuthorizedDesc {
            base: p::FsOpenDesc {
                size: if version == 1 { 48 } else { 56 },
                version,
                flags: 0,
                path: path.as_ptr() as u64,
                path_bytes: path.len() as u64,
                rights,
            },
            authority: 0,
        };
        // SAFETY: borrowed descriptor and pathname remain resident.
        unsafe { p::fs_open(&d as *const _ as u64) }
    };
    assert_eq!(open(b"/dev/keyboard0", 41, 1), -13);
    assert_eq!(open(b"/dev/relmouse0", 41, 1), -13);
    const PREFIX: &[u8] = b"/dev/";
    let dir = Handle::new({
        let d = p::FsOpenDesc {
            size: 48,
            version: 1,
            flags: 2,
            path: b"/dev".as_ptr() as u64,
            path_bytes: (PREFIX.len() - 1) as u64,
            rights: 4,
        };
        // SAFETY: pathname literal and initialized descriptor are readable.
        unsafe { p::fs_open(&d as *const _ as u64) }
    })
    .unwrap();
    let mut found = (false, false, false);
    let mut cookie = 0;
    let mut path = [0u8; 256];
    path[..PREFIX.len()].copy_from_slice(PREFIX);
    loop {
        let mut record = p::FsEntry {
            inode: 0,
            kind: 0,
            name_bytes: 0,
            next_cookie: 0,
        };
        let desc = p::FsEnumerateDesc {
            size: 64,
            version: 1,
            flags: 0,
            handle: dir.0,
            cookie,
            buffer: path[PREFIX.len()..].as_mut_ptr() as u64,
            capacity: (path.len() - PREFIX.len()) as u64,
            result: &mut record as *mut _ as u64,
        };
        // SAFETY: disjoint writable path bytes and record remain resident.
        let result = unsafe { p::fs_enumerate(&desc as *const _ as u64) };
        if result == 0 {
            break;
        }
        assert_eq!(result, 1);
        assert!(record.next_cookie > cookie);
        cookie = record.next_cookie;
        if record.kind != p::FS_DEVICE_KIND {
            continue;
        }
        let name = &path[PREFIX.len()..PREFIX.len() + record.name_bytes as usize];
        found.0 |= name == b"keyboard0";
        found.1 |= name == b"relmouse0";
        if name.starts_with(b"graphics-") {
            found.2 = true;
            let path = &path[..PREFIX.len() + record.name_bytes as usize];
            for version in [1, 2] {
                assert_eq!(open(path, DISPLAY_RIGHTS, version), -13);
                let meta = Handle::new(open(path, 8, version)).unwrap();
                let mut record = p::FsMetadata {
                    instance: 0,
                    inode: 0,
                    kind: 0,
                    bytes: 0,
                };
                let d = p::FsMetadataDesc {
                    size: 40,
                    version: 1,
                    flags: 0,
                    handle: meta.0,
                    output: &mut record as *mut _ as u64,
                };
                // SAFETY: private descriptor and VFS metadata output.
                assert_eq!(unsafe { p::fs_stat(&d as *const _ as u64) }, 0);
                assert_eq!(record.kind, p::FS_DEVICE_KIND);
                // SAFETY: ENOTTY precedes any copy on this metadata-only open.
                assert_eq!(unsafe { p::ioctl(meta.0, p::GRAPHICS_INFO, 0) }, -25);
            }
        }
    }
    assert_eq!(found, (true, true, true));
    let file = Handle::new(open(b"/etc/version.jsonc", 9, 1)).unwrap();
    let expected = include_bytes!("../build/version.jsonc");
    let mut bytes = [0u8; 128];
    let mut read = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: file.0,
        buffer: bytes.as_mut_ptr() as u64,
        bytes: 0,
        offset: 0,
    };
    for chunk in expected.chunks(bytes.len()) {
        read.bytes = chunk.len() as u64;
        // SAFETY: descriptor and private resident output are live through return.
        let n = status(unsafe { p::fs_read(&read as *const _ as u64) }).unwrap();
        assert_eq!(n, read.bytes);
        assert_eq!(&bytes[..chunk.len()], chunk);
        read.offset += n;
    }
    read.bytes = 1;
    // SAFETY: the final EOF probe uses the same private resident output.
    assert_eq!(unsafe { p::fs_read(&read as *const _ as u64) }, 0);
    let d = p::SeatDesc {
        size: 64,
        version: 1,
        operation: 7,
        handle: 1,
        argument: 0,
        rights: p::SEAT_CONSUME,
        output: 0,
        output_bytes: 0,
    };
    // SAFETY: descriptor only. 1 is the observed default seat identity, not authority.
    assert_eq!(unsafe { p::seat_control(&d) }, -9);
    log(b"M17 graphics metadata v1/v2 stat and ENOTTY PASS\n");
    log(b"M17 ordinary input and graphics denial, discovery and filesystem PASS\n");
}

pub fn transactions(connection: &Connection) -> Result<()> {
    connection.frame(false, 0)?;
    connection.request(BEGIN, 128, 96)?;
    let mut chunk = [0xc0; PACKET];
    chunk[..HEADER].copy_from_slice(&header(DATA, 0, 0));
    let updates = connection.updates.as_ref().unwrap().0;
    send_until(updates, &chunk, None, p::monotonic_time() + REPLY_DEADLINE)?;
    log(b"M17 partial image staged\n");
    sleep(1_500_000_000)?;
    assert_eq!(connection.request(COMMIT, 0, 0), Err(-22));
    log(b"M17 short commit rejected\n");
    sleep(600_000_000)?;
    connection.request(BEGIN, 128, 96)?;
    chunk[..HEADER].copy_from_slice(&header(DATA, 4, 0));
    send_until(updates, &chunk, None, p::monotonic_time() + REPLY_DEADLINE)?;
    assert_eq!(connection.request(COMMIT, 0, 0), Err(-22));
    log(b"M17 bad offset rejected\n");
    sleep(600_000_000)?;
    assert_eq!(connection.request(BEGIN, 127, 96), Err(-12));
    log(b"M17 failed allocation preserved image\n");
    sleep(600_000_000)?;
    connection.frame(false, 2)?;
    log(b"M17 valid replacement committed\n");
    Ok(())
}

pub fn patches(connection: &Connection) -> Result<()> {
    connection.open(b"Damage Probe")?;
    connection.frame(false, 0)?;
    log(b"M19d test base committed\n");
    sleep(500_000_000)?;

    let invalid = 128 | (10 << 32);
    let position = 7 | (10 << 32);
    let size = 19 | (11 << 32);
    assert_eq!(connection.request(BEGIN_PATCH, invalid, size), Err(-22));
    connection.request(BEGIN_PATCH, position, size)?;
    let updates = connection.updates.as_ref().unwrap().0;
    let mut chunk = [0; HEADER + 4];
    chunk[..HEADER].copy_from_slice(&header(DATA, 0, 0));
    send_until(updates, &chunk, None, p::monotonic_time() + REPLY_DEADLINE)?;
    assert_eq!(connection.request(COMMIT, 0, 0), Err(-22));
    log(b"M19d test invalid and short damage rejected\n");
    sleep(500_000_000)?;

    connection.patch(
        PixelRect {
            x: 7,
            y: 10,
            width: 19,
            height: 11,
        },
        |_| 0x00ef4581,
    )?;
    log(b"M19d test valid damage committed\n");
    sleep(2_000_000_000)?;
    Ok(())
}

pub fn budget(directory: u64) -> Result<()> {
    let file = barrier::open(false)?;
    barrier::wait(&file, 1)?;
    let mut idle = [const { None }; 13];
    for position in &mut idle {
        match Connection::new(directory) {
            Ok(connection) => {
                *position = Some(connection);
            }
            Err(-12) => break,
            Err(e) => return Err(e),
        }
    }
    log(b"M17 connection overhead exhausted\n");
    barrier::wait(&file, 2)?;
    sleep(1_600_000_000)?;
    drop(idle);
    barrier::wait(&file, 3)?;
    let connection = Connection::new(directory)?;
    connection.frame(false, 0)?;
    log(b"M17 connection admitted after cleanup\n");
    Ok(())
}

pub fn render_pin(connection: Connection) -> Result<()> {
    connection.frame(false, 0)?;
    sleep(600_000_000)?;
    connection.frame(false, 2)?;
    drop(connection);
    log(b"M17 client replaced and disconnected\n");
    loop {
        sleep(5_000_000_000)?;
    }
}

pub fn verify_old_endpoint(old: Handle) {
    let deadline = p::monotonic_time() + REPLY_DEADLINE;
    loop {
        if send(old.0, &header(CONNECT, 0, 0), None) == Err(-32) {
            log(b"M17 retired compositor endpoint denied old SEND PASS\n");
            return;
        }
        assert!(p::monotonic_time() < deadline);
        sleep(TICK).unwrap();
    }
}

pub fn budget_anchor(connection: &Connection) -> Result<()> {
    let file = barrier::open(false)?;
    connection.frame(true, 0)?;
    barrier::wait(&file, 2)?;
    sleep(250_000_000)?;
    connection.frame(true, 2)?;
    barrier::wait(&file, 3)?;
    Ok(())
}
