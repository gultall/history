//! Production VFS/loader tests driven by guest continuations. Hooks only control
//! timing and observe results; every ring-3 caller is itself a VFS ELF process.
use crate::{
    arch,
    executable::{self, LoadError},
    filesystem,
    fs_bytes::Bytes,
    memory,
    sync::Lock,
    task,
    vfs::{AccessContext, Kind, Location},
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
const CTX: AccessContext = AccessContext::Kernel;
static FILE: Lock<Option<Location>> = Lock::new(None);
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static MODE: AtomicU64 = AtomicU64::new(0);
static FAULT_ID: AtomicU64 = AtomicU64::new(0);
static FAULT_CODE: AtomicU64 = AtomicU64::new(0);
static FAULT_DONE: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static PASSED: AtomicU64 = AtomicU64::new(0);
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 5000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M10 deadline"
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
pub fn fault(t: &task::Trap) -> bool {
    let p = task::current();
    // SAFETY: qualification fault is called with the current task pinned.
    let id = unsafe { (*p).id };
    if id != FAULT_ID.load(Ordering::Acquire) {
        return false;
    }
    assert_eq!(t.vector, 14);
    assert_eq!(t.error & 31, FAULT_CODE.load(Ordering::Acquire));
    FAULT_DONE.store(true, Ordering::Release);
    true
}
pub fn passed() {
    PASSED.fetch_add(1, Ordering::Release);
}
pub fn checkpoint(stage: u64) {
    if STAGE.load(Ordering::Acquire) != stage {
        return;
    }
    let p = task::current();
    if p.is_null() {
        return;
    }
    // SAFETY: current execution pins the task's immutable identity.
    if unsafe { (*p).id } != TARGET.load(Ordering::Acquire) {
        return;
    }
    READY.store(true, Ordering::Release);
    wait(|| RELEASE.load(Ordering::Acquire));
}
fn arm(p: *mut task::Task, stage: u64, mode: u64) {
    RELEASE.store(false, Ordering::Relaxed);
    READY.store(false, Ordering::Relaxed);
    // SAFETY: caller owns unpublished task p.
    TARGET.store(unsafe { (*p).id }, Ordering::Relaxed);
    MODE.store(mode, Ordering::Relaxed);
    STAGE.store(stage, Ordering::Release);
}
pub fn worker() {
    match MODE.load(Ordering::Acquire) {
        1 => {
            let file = FILE.lock().as_ref().unwrap().clone();
            assert_eq!(file.write(&CTX, 0, &[0x22; 1024]).unwrap(), 1024);
            file.truncate(&CTX, 0).unwrap();
        }
        2 => {
            let p = task::construct(b"/mount/elf-copy", b'E').unwrap();
            // SAFETY: newly constructed child has no other runnable owner.
            unsafe {
                task::publish(p, 0);
            }
        }
        3 => {
            let p = task::current();
            // SAFETY: current continuation pins its process through this hook.
            unsafe {
                (*p).space.terminate();
            }
            assert!(matches!(
                task::construct_path(filesystem::context().unwrap(), b"/tests/elf_probe", 0),
                Err(LoadError::Filesystem(crate::vfs::FsError::Cancelled))
            ));
            CANCELLED.store(true, Ordering::Release);
        }
        _ => panic!("M10 worker mode"),
    }
}
fn publish(p: *mut task::Task) {
    // SAFETY: each caller transfers a freshly constructed, unpublished task once.
    unsafe {
        task::publish(p, 0);
    }
}
fn remove(ctx: &filesystem::Context, parent: &Location, name: &[u8]) {
    ctx.namespace.remove(&CTX, parent, name, false).unwrap();
}
fn ramfs_versions(ctx: &filesystem::Context, parent: &Location) {
    let name = b"versioned-ramfs";
    let file = ctx
        .namespace
        .create(&CTX, parent, name, Kind::File)
        .unwrap();
    assert_eq!(file.write(&CTX, 0, &[0x5a; 512]).unwrap(), 512);
    let version = file.executable_snapshot(&CTX).unwrap().unwrap();
    let before = memory::free_count();
    memory::fail_after(0);
    let truncated = file.truncate(&CTX, 3);
    memory::fail_after(u64::MAX);
    assert_eq!(truncated, Err(crate::vfs::FsError::NoMemory));
    assert_eq!(before, memory::free_count());
    let mut byte = [0];
    assert_eq!(file.read(&CTX, 511, &mut byte).unwrap(), 1);
    assert_eq!(byte, [0x5a]);

    file.truncate(&CTX, 3).unwrap();
    file.truncate(&CTX, 512).unwrap();
    assert_eq!(file.read(&CTX, 511, &mut byte).unwrap(), 1);
    assert_eq!(byte, [0]);
    assert_eq!(file.write(&CTX, 0, &[0x22]).unwrap(), 1);
    assert_eq!(file.read(&CTX, 0, &mut byte).unwrap(), 1);
    assert_eq!(byte, [0x22]);
    file.truncate(&CTX, 3 * 4096).unwrap();
    assert!(file.executable_snapshot(&CTX).unwrap().is_none());
    remove(ctx, parent, name);
    drop(file);

    version.read(0, &mut byte).unwrap();
    assert_eq!(byte, [0x5a]);
    version.read(511, &mut byte).unwrap();
    assert_eq!(byte, [0x5a]);
    assert_eq!(version.len(), 512);
    crate::log!("M39D_TEST ramfs COW, tail zero, sparse fallback and allocation rollback PASS\n");
}

pub fn integration() {
    quiesce();
    let baseline = memory::free_count();
    {
        let ctx = filesystem::context().unwrap();
        let root = ctx.snapshot();
        let scratch_dir = ctx.namespace.resolve(&CTX, &root, b"/tmp").unwrap();
        let mount = ctx.namespace.resolve(&CTX, &root, b"/mount").unwrap();
        ramfs_versions(&ctx, &scratch_dir);
        // Ordinary files, including invalid executable fixtures, use production
        // create/write and lookup. No bytes enter a userspace constructor directly.
        let invalid = ctx
            .namespace
            .create(&CTX, &scratch_dir, b"invalid-elf", Kind::File)
            .unwrap();
        assert_eq!(invalid.write(&CTX, 0, b"not an ELF").unwrap(), 10);
        assert!(matches!(
            task::construct_path(
                filesystem::context().unwrap(),
                b"/tmp/invalid-elf",
                b'E' as u64
            ),
            Err(LoadError::Elf(_))
        ));
        invalid.truncate(&CTX, 0).unwrap();
        assert!(matches!(
            task::construct_path(
                filesystem::context().unwrap(),
                b"/tmp/invalid-elf",
                b'E' as u64
            ),
            Err(LoadError::Elf(_))
        ));
        remove(&ctx, &scratch_dir, b"invalid-elf");
        drop(invalid);
        // Multi-page RX, RW and BSS, distinct ELF entry, independently writable
        // data in two processes. One launch traverses a mounted instance.
        let bytes =
            executable::snapshot(&ctx, &AccessContext::Kernel, b"/tests/elf_probe").unwrap();
        let file = ctx
            .namespace
            .create(&CTX, &mount, b"elf-copy", Kind::File)
            .unwrap();
        let mut at = 0;
        let mut scratch = [0; 512];
        while at < bytes.len() {
            let n = (bytes.len() - at).min(scratch.len());
            Bytes::read(&bytes, at, &mut scratch[..n]);
            assert_eq!(file.write(&CTX, at as u64, &scratch[..n]).unwrap(), n);
            at += n;
        }
        let before = PASSED.load(Ordering::Acquire);
        publish(task::construct(b"tests/./elf_probe", b'E').unwrap());
        publish(task::construct(b"/mount/../mount/elf-copy", b'E').unwrap());
        quiesce();
        assert_eq!(PASSED.load(Ordering::Acquire), before + 2);
        crate::log!(
            "M10_TEST ELF execution PASS multipage=1 bss=1 private-data=1 relative=1 mounted=1\n"
        );
        for (path, code) in [
            (b"/tests/elf_probe_nx".as_slice(), 21),
            (b"/tests/elf_probe_ro".as_slice(), 7),
        ] {
            let p = task::construct(path, b'J').unwrap();
            // SAFETY: p is unpublished and uniquely owned by this test.
            FAULT_ID.store(unsafe { (*p).id }, Ordering::Relaxed);
            FAULT_CODE.store(code, Ordering::Relaxed);
            FAULT_DONE.store(false, Ordering::Release);
            publish(p);
            quiesce();
            assert!(FAULT_DONE.load(Ordering::Acquire));
            FAULT_ID.store(0, Ordering::Release);
        }
        crate::log!("M10_TEST permissions PASS data-nx=1 text-ro=1\n");
        // Walk every frame-allocation failure through snapshot and multi-page
        // construction, proving exact rollback and no runnable publication.
        let local = memory::free_count();
        let live = task::LIVE.load(Ordering::Acquire);
        let mut n = 0;
        loop {
            memory::fail_after(n);
            let result = task::construct(b"/mount/elf-copy", b'E');
            memory::fail_after(u64::MAX);
            let success = result.is_ok();
            if let Ok(p) = result {
                // SAFETY: unpublished test result has no execution references.
                unsafe {
                    task::discard(p);
                }
            }
            quiesce();
            assert_eq!(task::LIVE.load(Ordering::Acquire), live);
            assert_eq!(memory::free_count(), local, "M10 load rollback");
            if success {
                break;
            }
            n += 1;
        }
        crate::log!(
            "M10_TEST allocation rollback PASS sites={} exact=1 unpublished=1\n",
            n
        );
        // Pause construction after immutable acquisition; truncate and unlink
        // before parsing/mapping. The resulting actual userspace image survives.
        let p = task::construct(b"/tests/loader_control", b'E').unwrap();
        arm(p, 2, 2);
        publish(p);
        wait(|| READY.load(Ordering::Acquire));
        file.truncate(&CTX, 0).unwrap();
        remove(&ctx, &mount, b"elf-copy");
        assert!(task::construct(b"/mount/elf-copy", b'E').is_err());
        RELEASE.store(true, Ordering::Release);
        quiesce();
        assert_eq!(PASSED.load(Ordering::Acquire), before + 3);
        STAGE.store(0, Ordering::Release);
        drop(file);
        drop(bytes);
        crate::log!("M10_TEST snapshot lifetime PASS truncate=1 unlink=1 executed=1\n");
        let p = task::construct(b"/tests/loader_control", b'E').unwrap();
        arm(p, 0, 3);
        publish(p);
        quiesce();
        assert!(CANCELLED.load(Ordering::Acquire));
        crate::log!("M10_TEST cancellation PASS unpublished=1\n");
        // A write is chunked, not transactional. Snapshot between commits must
        // include exactly the committed prefix and unchanged suffix.
        let file = ctx
            .namespace
            .create(&CTX, &scratch_dir, b"snapshot-race", Kind::File)
            .unwrap();
        assert_eq!(file.write(&CTX, 0, &[0x11; 1024]).unwrap(), 1024);
        *FILE.lock() = Some(file.clone());
        let p = task::construct(b"/tests/loader_control", b'E').unwrap();
        arm(p, 1, 1);
        publish(p);
        wait(|| READY.load(Ordering::Acquire));
        let snapshot =
            executable::snapshot(&ctx, &AccessContext::Kernel, b"/tmp/snapshot-race").unwrap();
        assert_eq!(snapshot.len(), 1024);
        Bytes::read(&snapshot, 0, &mut scratch);
        assert_eq!(scratch, [0x22; 512]);
        Bytes::read(&snapshot, 512, &mut scratch);
        assert_eq!(scratch, [0x11; 512]);
        assert!(task::construct(b"/tmp/snapshot-race", b'E').is_err());
        RELEASE.store(true, Ordering::Release);
        quiesce();
        STAGE.store(0, Ordering::Release);
        assert_eq!(file.metadata(&CTX).unwrap().size, 0);
        Bytes::read(&snapshot, 0, &mut scratch);
        assert_eq!(scratch, [0x22; 512]);
        Bytes::read(&snapshot, 512, &mut scratch);
        assert_eq!(scratch, [0x11; 512]);
        drop(FILE.lock().take());
        remove(&ctx, &scratch_dir, b"snapshot-race");
        crate::log!("M10_TEST snapshot chunks PASS intermediate=1 immutable=1\n");
    }
    quiesce();
    assert_eq!(memory::free_count(), baseline, "M10 integration leak");
    crate::log!("M10_TEST cleanup PASS exact=1\n");
}
