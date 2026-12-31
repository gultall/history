//! M11a guest controllers. Hooks control timing/failure/removal, never manufacture
//! records or copy outputs. The C/Rust callers use production VFS/read/ioctl paths.
use crate::{
    arch, device, filesystem,
    fs_ref::Strong,
    memory,
    task::{self, Task, Trap},
    vfs::{AccessContext, Location},
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
static MOUNT: crate::sync::Lock<Option<(&'static crate::vfs::Namespace, Location)>> =
    crate::sync::Lock::new(None);
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static WAITS: AtomicU64 = AtomicU64::new(0);
static PASSED: AtomicU64 = AtomicU64::new(0);
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 5000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M11a deadline"
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
pub fn checkpoint(stage: u64) {
    let p = task::current();
    // SAFETY: current continuation pins its task and identity.
    if !p.is_null()
        && STAGE.load(Ordering::Acquire) == stage
        // SAFETY: current continuation pins its task and identity.
        && unsafe { (*p).id } == TARGET.load(Ordering::Acquire)
    {
        READY.store(true, Ordering::Release);
        wait(|| RELEASE.load(Ordering::Acquire));
    }
}
pub fn waiting() {
    WAITS.fetch_add(1, Ordering::Release);
}
fn parent() -> (filesystem::Context, Location) {
    let ctx = filesystem::context().unwrap();
    let root = ctx.snapshot();
    let parent = ctx
        .namespace
        .resolve(&AccessContext::Kernel, &root, b"/dev")
        .unwrap();
    (ctx, parent)
}
fn register() -> Strong<device::Device> {
    let (ctx, parent) = parent();
    let old = MOUNT.lock().replace((ctx.namespace, parent.clone()));
    drop(old);
    let device = device::Device::mock().unwrap();
    ctx.namespace
        .register(&parent, b"mock-events", device.clone())
        .unwrap();
    device
}
fn remove() {
    let (namespace, parent) = {
        let mount = MOUNT.lock();
        let (namespace, parent) = mount.as_ref().unwrap();
        (*namespace, parent.clone())
    };
    namespace.unregister(&parent, b"mock-events").unwrap();
}
pub fn hook(t: &Task, trap: &mut Trap) {
    trap.rax = match trap.rdi {
        0 => {
            PASSED.fetch_add(1, Ordering::Release);
            0
        }
        1 => {
            READY.store(false, Ordering::Relaxed);
            RELEASE.store(false, Ordering::Relaxed);
            TARGET.store(t.id, Ordering::Relaxed);
            STAGE.store(trap.rsi, Ordering::Release);
            0
        }
        2 => {
            wait(|| READY.load(Ordering::Acquire));
            0
        }
        3 => {
            RELEASE.store(true, Ordering::Release);
            0
        }
        4 => WAITS.load(Ordering::Acquire),
        5 => {
            wait(|| WAITS.load(Ordering::Acquire) > trap.rsi);
            0
        }
        6 => {
            remove();
            0
        }
        7 => {
            drop(register());
            0
        }
        8 => crate::threads::tests::VM_WAITS.load(Ordering::Acquire),
        9 => {
            wait(|| crate::threads::tests::VM_WAITS.load(Ordering::Acquire) > trap.rsi);
            0
        }
        10 => {
            STAGE.store(0, Ordering::Release);
            READY.store(false, Ordering::Release);
            RELEASE.store(false, Ordering::Release);
            0
        }
        _ => panic!("M11a control"),
    };
}
fn publish(p: *mut Task) {
    // SAFETY: newly constructed private task transferred exactly once.
    unsafe {
        task::publish(p, 0);
    }
}
fn run(path: &[u8], arg: u64) {
    let before = PASSED.load(Ordering::Acquire);
    let p = task::construct(path, b'D').unwrap();
    // SAFETY: private unpublished process; qualification supplies an explicit
    // startup grant context with production installation and shared Object pins.
    unsafe {
        if arg == 300 {
            let (ctx, parent) = parent();
            let loc = ctx
                .namespace
                .resolve(&AccessContext::Kernel, &parent, b"mock-events")
                .unwrap();
            let mut object = crate::threads::Object::filesystem().unwrap();
            object.fs = Some(device::OpenFile::new(loc, 43).unwrap());
            let full = crate::threads::install_exact(&(*p).space, object.clone(), 43).unwrap();
            let reduced = crate::threads::install_exact(&(*p).space, object, 1).unwrap();
            (*p).startup_record(full, reduced, arg);
        } else {
            (*p).startup_record(0, 0, arg);
        }
    }
    publish(p);
    quiesce();
    assert_eq!(
        PASSED.load(Ordering::Acquire),
        before + 1,
        "M11a caller did not finish"
    );
}
fn registration_rollback() {
    let (ctx, parent) = parent();
    let frames = memory::free_count();
    let counts = crate::heap::counts();
    let p = task::current();
    // SAFETY: current continuation pins its immutable identity.
    let id = unsafe { (*p).id };
    let mut failures = 0;
    for budget in 0..64 {
        crate::filesystem_tests::fail_after(id, budget);
        let result = (|| {
            let device = device::Device::mock()?;
            ctx.namespace.register(&parent, b"rollback-device", device)
        })();
        crate::filesystem_tests::clear_failures();
        match result {
            Ok(location) => {
                drop(location);
                ctx.namespace
                    .unregister(&parent, b"rollback-device")
                    .unwrap();
                break;
            }
            Err(e) => {
                assert_eq!(e, crate::vfs::FsError::NoMemory);
                failures += 1;
                assert!(matches!(
                    ctx.namespace
                        .resolve(&AccessContext::Kernel, &parent, b"rollback-device"),
                    Err(crate::vfs::FsError::NotFound)
                ));
            }
        }
        assert_eq!(memory::free_count(), frames);
        assert_eq!(crate::heap::counts(), counts);
    }
    assert!((6..64).contains(&failures));
    assert_eq!(memory::free_count(), frames);
    assert_eq!(crate::heap::counts(), counts);
    crate::log!(
        "M11A_TEST registration PASS failure-sites={} publication=1 frames=1 slabs=1\n",
        failures
    );
}
fn exhaust() -> u64 {
    let mut head = 0;
    while let Ok(frame) = memory::Frame::alloc() {
        // SAFETY: private frame stores the owned test chain link.
        unsafe {
            frame.test_store(head);
        }
        head = frame.into_raw();
    }
    assert_eq!(memory::free_count(), 0);
    head
}
fn release_frames(mut head: u64) {
    while head != 0 {
        // SAFETY: qualification owns every raw frame exactly once.
        unsafe {
            let frame = memory::Frame::from_raw(head);
            let next = frame.test_load();
            drop(frame);
            head = next;
        }
    }
}
pub fn integration() {
    quiesce();
    let baseline = memory::free_count();
    let counts = crate::heap::counts();
    registration_rollback();
    let device = register();
    // Device files must never enter the executable stream path.
    assert!(matches!(
        crate::executable::snapshot(
            &filesystem::context().unwrap(),
            &AccessContext::Kernel,
            b"/dev/mock-events"
        ),
        Err(crate::executable::LoadError::Filesystem(
            crate::vfs::FsError::Unsupported
        ))
    ));
    run(b"/tests/device_probe", 0);
    run(b"/tests/device_rust", 0);
    run(b"/tests/device_probe", 300);
    drop(device);
    // Probe removes/replaces its initial fixture; the current one is still live.
    remove();
    let old = MOUNT.lock().take();
    drop(old);
    assert_eq!(memory::free_count(), baseline, "M11a basic leak");
    crate::log!(
        "M11A_TEST calls PASS c=1 rust=1 namespace=1 isolation=1 blocking=1 rights=1 pointers=1 fifo=1 exhaustion=1 rollback=1\n"
    );
    for (stage, removed) in [
        (0, false),
        (1, false),
        (2, false),
        (3, false),
        (4, false),
        (7, false),
        (1, true),
        (2, true),
        (3, true),
        (4, true),
        (7, true),
    ] {
        let device = register();
        let (ctx, parent) = parent();
        let loc = ctx
            .namespace
            .resolve(&AccessContext::Kernel, &parent, b"mock-events")
            .unwrap();
        let mut object = crate::threads::Object::filesystem().unwrap();
        object.fs = Some(device::OpenFile::new(loc, 43).unwrap());
        let victim = task::construct(b"/tests/device_probe", b'D').unwrap();
        let survivor = task::construct(b"/tests/device_probe", b'D').unwrap();
        // SAFETY: both tasks are private. Production handle installation pins the
        // same Object; qualification supplies the future startup grant context.
        let process = unsafe {
            let a = crate::threads::install_exact(&(*victim).space, object.clone(), 43).unwrap();
            let b = crate::threads::install_exact(&(*survivor).space, object.clone(), 43).unwrap();
            (*victim).startup_record(a, 0, 100 + stage);
            (*survivor).startup_record(
                b,
                0,
                if removed {
                    290
                } else if stage == 0 {
                    202
                } else {
                    200 + if stage == 7 {
                        10
                    } else {
                        u64::from(stage == 4)
                    }
                },
            );
            (*victim).space.clone()
        };
        let before = PASSED.load(Ordering::Acquire);
        STAGE.store(0, Ordering::Release);
        READY.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        let waits = WAITS.load(Ordering::Acquire);
        publish(victim);
        if stage == 0 {
            wait(|| WAITS.load(Ordering::Acquire) > waits);
        } else {
            wait(|| READY.load(Ordering::Acquire) && STAGE.load(Ordering::Acquire) == stage);
            // B cannot reserve beyond A's active prefix.
            let waits = WAITS.load(Ordering::Acquire);
            publish(survivor);
            wait(|| WAITS.load(Ordering::Acquire) > waits);
        }
        let held = exhaust();
        if removed {
            remove();
        }
        process.terminate();
        if stage == 0 {
            publish(survivor);
        }
        RELEASE.store(true, Ordering::Release);
        quiesce();
        release_frames(held);
        assert_eq!(PASSED.load(Ordering::Acquire), before + 1);
        drop(process);
        crate::task::drain_retirement();
        drop(object);
        drop(device);
        if !removed {
            remove();
        }
        drop(parent);
        drop(ctx);
        let old = MOUNT.lock().take();
        drop(old);
        assert_eq!(
            memory::free_count(),
            baseline,
            "M11a cancelled reservation leak"
        );
    }
    crate::log!(
        "M11A_TEST cancellation PASS shared-open=1 blocked-peer=1 prefix=1 fifo=1 exact=1\n"
    );
    assert_eq!(crate::heap::counts(), counts);
    crate::log!("M11A_TEST complete PASS\n");
}
