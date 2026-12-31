//! Timing, failure and removal controls only. The host injects real QEMU keys;
//! guest callers obtain every event through production VFS/read/ioctl paths.
use crate::{
    arch, filesystem, memory,
    task::{self, Task, Trap},
    vfs::AccessContext,
};
use core::sync::atomic::{AtomicU64, Ordering};
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static READY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static RELEASE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub fn checkpoint(stage: u64) {
    let p = task::current();
    // SAFETY: current continuation pins its identity, including cancellation.
    if !p.is_null()
        && STAGE.load(Ordering::Acquire) == stage
        // SAFETY: the current continuation pins this Task through the hook.
        && unsafe { (*p).id } == TARGET.load(Ordering::Acquire)
    {
        READY.store(true, Ordering::Release);
        wait(|| RELEASE.load(Ordering::Acquire));
    }
}
static WAITS: AtomicU64 = AtomicU64::new(0);
pub fn waiting() {
    WAITS.fetch_add(1, Ordering::Release);
}
static PASSED: AtomicU64 = AtomicU64::new(0);
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 3000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M11b deadline"
        );
        core::hint::spin_loop();
    }
}
pub fn hook(t: &Task, trap: &mut Trap) {
    trap.rax = match trap.rdi {
        0 => {
            PASSED.fetch_add(1, Ordering::Release);
            0
        }
        1 => {
            let _ = crate::virtio_input::pause(true);
            0
        }
        2 => {
            let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 300;
            while arch::by_index(0).ticks.load(Ordering::Relaxed) < end {
                core::hint::spin_loop();
            }
            let _ = crate::virtio_input::pause(false);
            0
        }
        3 => {
            let ctx = filesystem::context().unwrap();
            let parent = ctx
                .namespace
                .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/dev")
                .unwrap();
            ctx.namespace.unregister(&parent, b"keyboard0").unwrap();
            0
        }
        4 => {
            let n = trap.rsi;
            memory::fail_after(n);
            0
        }
        5 => {
            memory::fail_after(u64::MAX);
            0
        }
        6 => WAITS.load(Ordering::Acquire),
        7 => {
            wait(|| WAITS.load(Ordering::Acquire) >= trap.rsi);
            0
        }
        8 => {
            READY.store(false, Ordering::Relaxed);
            RELEASE.store(false, Ordering::Relaxed);
            TARGET.store(t.id, Ordering::Relaxed);
            STAGE.store(trap.rsi, Ordering::Release);
            0
        }
        9 => {
            wait(|| READY.load(Ordering::Acquire));
            0
        }
        10 => {
            RELEASE.store(true, Ordering::Release);
            0
        }
        11 => {
            crate::virtio_input::test_failure(trap.rsi);
            0
        }
        _ => panic!("unknown keyboard hook"),
    };
}
pub fn integration() {
    let p = task::construct(b"/tests/keyboard_probe", b'K').unwrap();
    // SAFETY: sole private task owner transfers to scheduler.
    unsafe {
        task::diagnostic_input(p, b'K' as u64);
        task::publish(p, 0);
    }
    wait(|| PASSED.load(Ordering::Acquire) == 1);
    wait(|| {
        task::LIVE.load(Ordering::Acquire) == 1 && task::REAP_PENDING.load(Ordering::Acquire) == 0
    });
    let p = task::construct(b"/tests/keyboard_rust", b'R').unwrap();
    // SAFETY: sole private task owner transfers to scheduler.
    unsafe {
        task::diagnostic_input(p, b'R' as u64);
        task::publish(p, 0);
    }
    wait(|| PASSED.load(Ordering::Acquire) == 2);
    wait(|| {
        task::LIVE.load(Ordering::Acquire) == 1 && task::REAP_PENDING.load(Ordering::Acquire) == 0
    });
    cancellation();
    registration_rollback();
    crate::log!("M11B_TEST complete PASS c=1 rust=1 real-keyboards=2\n");
}

fn cancellation() {
    for readers in [1, 16, 64] {
        let baseline = memory::free_count();
        let counts = crate::heap::counts();
        let ctx = filesystem::context().unwrap();
        let loc = ctx
            .namespace
            .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/dev/keyboard1")
            .unwrap();
        let mut object = crate::threads::Object::filesystem().unwrap();
        object.fs = Some(crate::device::OpenFile::new(loc, 9).unwrap());
        let victim = task::construct(b"/tests/keyboard_probe", b'V').unwrap();
        let survivor = task::construct(b"/tests/keyboard_probe", b'S').unwrap();
        // SAFETY: private tasks receive reduced handles to the same open Object.
        let process = unsafe {
            let a = crate::threads::install_exact(&(*victim).space, object.clone(), 9).unwrap();
            let b = crate::threads::install_exact(&(*survivor).space, object.clone(), 9).unwrap();
            (*victim).startup_record(a, 0, 100 + readers);
            (*survivor).startup_record(b, 0, 200);
            (*victim).space.clone()
        };
        let waits = WAITS.load(Ordering::Acquire);
        // SAFETY: private task owner transfers to scheduler.
        unsafe {
            task::publish(victim, 0);
        }
        wait(|| WAITS.load(Ordering::Acquire) > waits + readers);
        let mut held = 0;
        while let Ok(frame) = memory::Frame::alloc() {
            // SAFETY: private frame is qualification-owned chain backing.
            unsafe {
                frame.test_store(held);
            }
            held = frame.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        process.terminate();
        let before = PASSED.load(Ordering::Acquire);
        // SAFETY: survivor was funded before exhaustion and retains the open.
        unsafe {
            task::publish(survivor, 0);
        }
        wait(|| PASSED.load(Ordering::Acquire) == before + 1);
        wait(|| {
            task::LIVE.load(Ordering::Acquire) == 1
                && task::REAP_PENDING.load(Ordering::Acquire) == 0
        });
        while held != 0 {
            // SAFETY: consume each raw owner exactly once after peer completion.
            unsafe {
                let frame = memory::Frame::from_raw(held);
                let next = frame.test_load();
                drop(frame);
                held = next;
            }
        }
        drop(process);
        drop(object);
        drop(ctx);
        // The explicit process pin defers final destruction beyond last-thread
        // retirement. Include that final VM-reaper continuation in the baseline.
        wait(|| task::REAP_PENDING.load(Ordering::Acquire) == 0);
        assert_eq!(memory::free_count(), baseline, "input cancellation frames");
        assert_eq!(crate::heap::counts(), counts, "input cancellation slabs");
    }
    crate::log!("M11B_TEST cancellation PASS waiters=1,16,64 shared-open=1 zero-free=1 exact=1\n");
}
fn registration_rollback() {
    let ctx = filesystem::context().unwrap();
    let parent = ctx
        .namespace
        .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/dev")
        .unwrap();
    let baseline = memory::free_count();
    let counts = crate::heap::counts();
    // SAFETY: current continuation pins its immutable identity.
    let id = unsafe { (*task::current()).id };
    let mut sites = 0;
    for budget in 0..64 {
        crate::filesystem_tests::fail_after(id, budget);
        let result = (|| {
            let source = crate::input::Source::new([0; crate::input::KEY_BYTES])?;
            let device = crate::device::Device::keyboard(source)
                .map_err(|_| gultall_core::Error::Exhausted)?;
            ctx.namespace
                .register(&parent, b"input-rollback", device)
                .map_err(|_| gultall_core::Error::Exhausted)
        })();
        crate::filesystem_tests::clear_failures();
        if let Ok(location) = result {
            drop(location);
            ctx.namespace
                .unregister(&parent, b"input-rollback")
                .unwrap();
            break;
        }
        sites += 1;
        assert_eq!(memory::free_count(), baseline);
        assert_eq!(crate::heap::counts(), counts);
    }
    assert!((7..64).contains(&sites));
    assert_eq!(memory::free_count(), baseline);
    assert_eq!(crate::heap::counts(), counts);
    let loc = ctx
        .namespace
        .resolve(&AccessContext::Kernel, &parent, b"keyboard1")
        .unwrap();
    let baseline = memory::free_count();
    let counts = crate::heap::counts();
    let mut opens = 0;
    for budget in 0..32 {
        crate::filesystem_tests::fail_after(id, budget);
        let result = crate::device::OpenFile::new(loc.clone(), 9);
        crate::filesystem_tests::clear_failures();
        match result {
            Ok(open) => {
                drop(open);
                break;
            }
            Err(e) => {
                assert_eq!(e, -12);
                opens += 1;
            }
        }
        assert_eq!(memory::free_count(), baseline);
        assert_eq!(crate::heap::counts(), counts);
    }
    assert!((4..32).contains(&opens));
    assert_eq!(memory::free_count(), baseline);
    assert_eq!(crate::heap::counts(), counts);
    crate::log!(
        "M11B_TEST open-rollback PASS allocation-sites={} exact=1\n",
        opens
    );
    crate::log!(
        "M11B_TEST registration PASS allocation-sites={} exact=1\n",
        sites
    );
}
