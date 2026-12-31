//! Guest-only M6 qualification. Host code observes; production syscalls implement
//! threads/mutexes/VM. Hooks only choose race timing and assert invariants.
use super::*;
use crate::memory::{self, Frame};
use core::sync::atomic::{AtomicU64, Ordering};
pub static INTERNAL_CANCEL_RETURNS: AtomicU64 = AtomicU64::new(0);
pub static REMOTE_FLUSHES: AtomicU64 = AtomicU64::new(0);
static SHOOTDOWN_MIGRATIONS: AtomicU64 = AtomicU64::new(0);
static CLOSE_CONTENTION: AtomicU64 = AtomicU64::new(0);
static FAULT_PAGE: AtomicU64 = AtomicU64::new(0);
static FAULT_ENTER: AtomicU64 = AtomicU64::new(0);
static SHARED_DONE: AtomicBool = AtomicBool::new(false);
static INJECT_PARK: AtomicBool = AtomicBool::new(false);
static PASSED: AtomicBool = AtomicBool::new(false);
static START: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static OWNER: AtomicU64 = AtomicU64::new(0);
static MODE: AtomicU64 = AtomicU64::new(0);
pub static CONTENTIONS: AtomicU64 = AtomicU64::new(0);
pub static VM_WAITS: AtomicU64 = AtomicU64::new(0);
static SEM_WAITS: AtomicU64 = AtomicU64::new(0);
static SEM_GRANTS: AtomicU64 = AtomicU64::new(0);
static SEM_PASSED: AtomicBool = AtomicBool::new(false);
static SEM_SPURIOUS_WAKES: AtomicU64 = AtomicU64::new(0);
static SEM_SPURIOUS: AtomicBool = AtomicBool::new(false);
static FIFO_GRANTS: AtomicU64 = AtomicU64::new(0);
static PARK_WAKES: AtomicU64 = AtomicU64::new(0);
static BLOCK_WAKES: AtomicU64 = AtomicU64::new(0);
fn wait(mut condition: impl FnMut() -> bool) {
    let deadline = arch::by_index(0).ticks.load(Ordering::Relaxed) + 15000;
    while !condition() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < deadline,
            "M6 test deadline"
        );
        core::hint::spin_loop();
    }
}
fn quiesce() {
    let deadline = arch::by_index(0).ticks.load(Ordering::Relaxed) + 15000;
    while !(task::LIVE.load(Ordering::Acquire) == 1
        && task::REAP_PENDING.load(Ordering::Acquire) == 0)
    {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < deadline,
            "M6 test deadline"
        );
        if arch::CPU_COUNT.load(Ordering::Acquire) == 1 {
            // SAFETY: quiesce runs only on the preemptible driver continuation.
            let task = unsafe { &*task::current() };
            let _ = crate::process::sleep_for(task, 1_000_000);
        } else {
            core::hint::spin_loop();
        }
    }
}
pub fn syscall(t: &mut task::Trap) {
    match t.rax {
        0x139 => {
            wait(|| SEM_WAITS.load(Ordering::Acquire) >= t.rdi);
            t.rax = 0;
        }
        0x13a => {
            // SAFETY: syscall continuation pins current process.
            let process = unsafe { &(*task::current()).space };
            let object = lookup(process, t.rdi, 3, 0).unwrap();
            t.rax = install(process, object, 7).unwrap();
            SEM_SPURIOUS.store(true, Ordering::Release);
        }
        0x13b => {
            SEM_PASSED.store(true, Ordering::Release);
            t.rax = 0;
        }
        0x130 => {
            PASSED.store(true, Ordering::Release);
            t.rax = 0;
        }
        0x131 => {
            START.store(true, Ordering::Release);
            t.rax = 0;
        }
        0x132 => {
            wait(|| START.load(Ordering::Acquire));
            // SAFETY: current execution pins its task and immutable identity.
            OWNER.store(unsafe { (*task::current()).id }, Ordering::Release);
            t.rax = MODE.load(Ordering::Acquire);
        }
        0x133 => {
            wait(|| PAUSED.load(Ordering::Acquire));
            t.rax = MODE.load(Ordering::Acquire);
        }
        0x134 => {
            FAULT_PAGE.store(t.rdi, Ordering::Release);
            t.rax = 0;
        }
        0x135 => {
            // SAFETY: syscall execution pins its process; accessor takes VM lock.
            let counts = unsafe { (*task::current()).space.test_counts(t.rdi) };
            assert_eq!(counts, (1, 1));
            assert_eq!(FAULT_ENTER.load(Ordering::Acquire), 8);
            FAULT_PAGE.store(0, Ordering::Release);
            SHARED_DONE.store(true, Ordering::Release);
            t.rax = 0;
        }
        0x136 => {
            wait(|| CONTENTIONS.load(Ordering::Acquire) > CLOSE_CONTENTION.load(Ordering::Acquire));
            t.rax = 0;
        }
        0x138 => {
            PAUSED.store(true, Ordering::Release);
            wait(|| RELEASE.load(Ordering::Acquire));
            t.rax = 0;
        }
        0x137 => {
            PAUSED.store(true, Ordering::Release);
            wait(|| RELEASE.load(Ordering::Acquire));
            t.rax = 0;
        }
        _ => unreachable!(),
    }
}
pub fn fault_enter(address: u64) {
    if address & !4095 == FAULT_PAGE.load(Ordering::Acquire)
        && FAULT_PAGE.load(Ordering::Acquire) != 0
    {
        FAULT_ENTER.fetch_add(1, Ordering::AcqRel);
        wait(|| FAULT_ENTER.load(Ordering::Acquire) >= 8);
    }
}
pub fn copy_step() {
    if MODE.load(Ordering::Acquire) == 6 {
        // SAFETY: current execution pins its task.
        if unsafe { (*task::current()).id } == OWNER.load(Ordering::Acquire)
            && !PAUSED.swap(true, Ordering::AcqRel)
        {
            wait(|| RELEASE.load(Ordering::Acquire));
        }
    }
}
pub fn vm_step(shootdown: bool) {
    let mode = MODE.load(Ordering::Acquire);
    if (mode == 1 && !shootdown || mode == 2 && shootdown) && OWNER.load(Ordering::Acquire) != 0 {
        // SAFETY: current execution owns and pins the task identity.
        if unsafe { (*task::current()).id } == OWNER.load(Ordering::Acquire)
            && !PAUSED.swap(true, Ordering::AcqRel)
        {
            if mode == 2 && arch::CPU_COUNT.load(Ordering::Acquire) > 1 {
                let destination;
                {
                    let _guard = crate::sync::PreemptGuard::new();
                    destination =
                        (arch::cpu().index + 1) % arch::CPU_COUNT.load(Ordering::Acquire) as usize;
                    // SAFETY: this continuation pins its task; the preemption
                    // guard defers the requested migration until it is dropped.
                    unsafe {
                        (*task::current())
                            .target
                            .store(destination as u64, Ordering::Relaxed);
                        core::arch::asm!("int 0x41");
                    }
                }
                let _guard = crate::sync::PreemptGuard::new();
                assert_eq!(arch::cpu().index, destination);
                SHOOTDOWN_MIGRATIONS.fetch_add(1, Ordering::Relaxed);
            }
            wait(|| RELEASE.load(Ordering::Acquire));
        }
    }
}
pub fn park_window(p: *mut Task) {
    // SAFETY: this hook is on the current stack after dropping its condition lock.
    let created_thread = unsafe { (*p).completion.is_some() };
    if MODE.load(Ordering::Acquire) == 5 && created_thread && !PAUSED.swap(true, Ordering::AcqRel) {
        // Cancellation wins while the intrinsic wait is still Parking. It must
        // leave an ordinary cleanup continuation and cannot enqueue this stack.
        // SAFETY: current execution pins its process and holds no condition lock.
        unsafe {
            (*p).space.terminate();
        }
    }

    if MODE.load(Ordering::Acquire) == 9 && created_thread {
        assert_eq!(memory::free_count(), 0);
        // SAFETY: current continuation pins process, no condition lock held.
        unsafe {
            (*p).space.terminate();
        }
    }
    if INJECT_PARK.swap(false, Ordering::AcqRel) {
        let mut wakes = task::WakeBatch::new();
        wakes.wake(p);
        wakes.publish();
    }
}
pub fn wake(parking: bool) {
    if parking {
        PARK_WAKES.fetch_add(1, Ordering::Relaxed);
    } else {
        BLOCK_WAKES.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn handoff() {
    FIFO_GRANTS.fetch_add(1, Ordering::Relaxed);
}
pub fn semaphore_wait(task: &Task) {
    if SEM_SPURIOUS.swap(false, Ordering::AcqRel) {
        SEM_SPURIOUS_WAKES.fetch_add(1, Ordering::Relaxed);
        INJECT_PARK.store(true, Ordering::Release);
    }
    let ticket = SEM_WAITS.fetch_add(1, Ordering::AcqRel) + 1;
    task.wait_ticket.store(ticket, Ordering::Relaxed);
}
pub fn semaphore_handoff(p: *mut Task, last: &mut u64) {
    // SAFETY: process condition lock pins queued task and protects FIFO grant.
    let ticket = unsafe { (*p).wait_ticket.load(Ordering::Relaxed) };
    assert!(ticket > *last, "semaphore granted out of FIFO order");
    *last = ticket;
    SEM_GRANTS.fetch_add(1, Ordering::Relaxed);
}
pub fn semaphore_grant_return() {
    if MODE.load(Ordering::Acquire) == 8 {
        PAUSED.store(true, Ordering::Release);
        wait(|| RELEASE.load(Ordering::Acquire));
    }
}
pub fn integration() {
    quiesce();
    let parent = task::current();
    // SAFETY: driver continuation pins its task/process through these tests.
    let parent = unsafe { &*parent };
    let baseline = memory::free_count();
    let mut sites = 0;
    loop {
        crate::ipc::storage_tests::fail_after(sites);
        let result = task::construct_thread(parent, task::CODE, 0, 16384);
        crate::ipc::storage_tests::fail_after(u64::MAX);
        if let Ok(p) = result {
            // SAFETY: test consumes the sole unpublished constructor result.
            unsafe {
                task::discard_thread(p);
            }
            quiesce();
            assert_eq!(memory::free_count(), baseline);
            break;
        }
        quiesce();
        assert_eq!(
            memory::free_count(),
            baseline,
            "thread construction rollback"
        );
        sites += 1;
    }
    let p = task::construct_thread(parent, task::CODE, 0, 4096).unwrap();
    // SAFETY: sole unpublished owner; read immutable placement before retiring.
    let first_slot = unsafe { (*p).test_stack_base() };
    // SAFETY: discard consumes this exclusive unpublished continuation.
    unsafe {
        task::discard_thread(p);
    }
    quiesce();
    let p = task::construct_thread(parent, task::CODE, 0, 4096).unwrap();
    // SAFETY: exclusive unpublished task; a retired slot must be reusable.
    assert_eq!(unsafe { (*p).test_stack_base() }, first_slot);
    // SAFETY: discard consumes this exclusive unpublished continuation.
    unsafe {
        task::discard_thread(p);
    }
    quiesce();
    assert_eq!(memory::free_count(), baseline);
    assert_eq!(
        task::construct_thread(parent, task::DATA, 0, 4096),
        Err(Error::Invalid)
    );
    assert_eq!(
        task::construct_thread(parent, task::CODE, 0, 1),
        Err(Error::Invalid)
    );
    // Typed rights, stale handles and failed object/table allocation.
    let object = Object::new(1, 0).unwrap();
    crate::ipc::storage_tests::fail_after(0);
    assert!(matches!(Object::new(1, 0), Err(Error::Exhausted)));
    assert_eq!(
        install(&parent.space, object.clone(), 0),
        Err(Error::Exhausted)
    );
    crate::ipc::storage_tests::fail_after(u64::MAX);
    let handle = install(&parent.space, object.clone(), 0).unwrap();
    assert!(matches!(lookup(&parent.space, handle, 1, 2), Err(-13)));
    close(&parent.space, handle).unwrap();
    assert!(matches!(lookup(&parent.space, handle, 1, 0), Err(-9)));
    drop(object);
    let done = completion(parent.id).unwrap();
    let handle = install(&parent.space, done, 1).unwrap();
    assert_eq!(super::syscall(parent, 8, handle), Err(-35));
    close(&parent.space, handle).unwrap();
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M6_TEST construction PASS sites={} rights=1 stale=1 self-join=1 baseline={}\n",
        sites,
        baseline
    );

    for image in [
        b"/tests/example_c".as_slice(),
        b"/tests/example_rust".as_slice(),
    ] {
        let p = task::construct(image, b'L').unwrap();
        // SAFETY: transfer sole unpublished process to the scheduler.
        unsafe {
            task::publish(p, 0);
        }
        quiesce();
        assert_eq!(memory::free_count(), baseline);
    }

    INJECT_PARK.store(true, Ordering::Release);
    let before = CONTENTIONS.load(Ordering::Relaxed);
    let p = task::construct(b"/tests/m6_counter".as_slice(), b'6').unwrap();
    // SAFETY: transfer sole unpublished process to the scheduler.
    unsafe {
        task::publish(p, 0);
    }
    quiesce();
    assert!(PASSED.load(Ordering::Acquire));
    assert!(CONTENTIONS.load(Ordering::Relaxed) > before);
    assert!(FIFO_GRANTS.load(Ordering::Relaxed) > 0);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M6_TEST userspace PASS counter=800 threads=8 fifo-grants={} contention={} owner-death=1 close-owned=1 baseline={}\n",
        FIFO_GRANTS.load(Ordering::Relaxed),
        CONTENTIONS.load(Ordering::Relaxed) - before,
        baseline
    );

    let remote_before = REMOTE_FLUSHES.load(Ordering::Relaxed);
    let p = task::construct(b"/tests/m6_shared".as_slice(), b'6').unwrap();
    // SAFETY: transfer sole unpublished owner to scheduler.
    unsafe {
        task::publish(p, 0);
    }
    quiesce();
    assert!(SHARED_DONE.load(Ordering::Acquire));
    let remote = REMOTE_FLUSHES.load(Ordering::Relaxed) - remote_before;
    if arch::CPU_COUNT.load(Ordering::Acquire) > 1 {
        assert!(remote > 0);
    }
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M6_TEST shared-fault PASS threads=8 faults=1 resident=1 remote-flushes={} baseline={}\n",
        remote,
        baseline
    );

    PASSED.store(false, Ordering::Release);
    CLOSE_CONTENTION.store(CONTENTIONS.load(Ordering::Relaxed), Ordering::Release);
    let p = task::construct(b"/tests/m6_close".as_slice(), b'6').unwrap();
    // SAFETY: transfer sole unpublished owner to scheduler.
    unsafe {
        task::publish(p, 0);
    }
    quiesce();
    assert!(PASSED.load(Ordering::Acquire));
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M6_TEST close-wait PASS detached=1 busy=1 nonowner=1 abandoned=1 baseline={}\n",
        baseline
    );

    for mode in [1, 2, 3, 6] {
        // SAFETY: driver pins its process; public VM call acquires its sleeping lock.
        let committed = unsafe { parent.space.vm_call(3, 0, 17 * 4096, 3).unwrap() };
        START.store(false, Ordering::Release);
        PAUSED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        OWNER.store(0, Ordering::Release);
        MODE.store(mode, Ordering::Release);
        let contended = CONTENTIONS.load(Ordering::Relaxed);
        let vm_waits = VM_WAITS.load(Ordering::Relaxed);
        let cancel_returns = INTERNAL_CANCEL_RETURNS.load(Ordering::Acquire);
        let p = task::construct(b"/tests/m6_cancel".as_slice(), b'6').unwrap();
        // SAFETY: unpublished process remains pinned by the retained reference.
        let process = unsafe { (*p).space.clone() };
        // SAFETY: transfer the sole runnable owner after taking the observation pin.
        unsafe {
            task::publish(p, 0);
        }
        wait(|| {
            PAUSED.load(Ordering::Acquire)
                && CONTENTIONS.load(Ordering::Relaxed) > contended
                && (mode == 3 || VM_WAITS.load(Ordering::Relaxed) > vm_waits)
        });
        // Real physical exhaustion while owner/waiters are suspended. Teardown,
        // rollback, wake and abandonment must require no allocation.
        let mut pressure = 0;
        while let Ok(page) = Frame::alloc() {
            // SAFETY: this private frame is solely owned by the pressure list.
            unsafe {
                page.test_store(pressure);
            }
            pressure = page.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        // Previously untouched committed backing remains readable at exhaustion.
        for i in 0..17 {
            let mut byte = [1u8];
            // SAFETY: driver retains its process and the committed region.
            unsafe {
                parent
                    .space
                    .copy_user(committed + i * 4096, &mut byte)
                    .unwrap();
            }
            assert_eq!(byte, [0]);
        }
        if mode != 3 {
            process.terminate();
        }
        RELEASE.store(true, Ordering::Release);
        quiesce();
        assert!(process.terminating.load(Ordering::Acquire));
        if mode != 3 {
            assert!(INTERNAL_CANCEL_RETURNS.load(Ordering::Acquire) > cancel_returns);
        }
        drop(process);
        crate::task::drain_retirement();
        // SAFETY: the same process owns the whole committed region.
        unsafe {
            parent.space.vm_call(4, committed, 17 * 4096, 0).unwrap();
        }
        while pressure != 0 {
            // SAFETY: the intrusive pressure list owns each frame exactly once.
            unsafe {
                let page = Frame::from_raw(pressure);
                pressure = page.test_load();
                drop(page);
            }
        }
        assert_eq!(memory::free_count(), baseline);
        if mode == 3 {
            crate::log!(
                "M6_TEST cancellation PASS mode=3 demand-oom=1 mutex-waiter=1 survivor=1 zero-free=1 baseline={}\n",
                baseline
            );
        } else {
            crate::log!(
                "M6_TEST cancellation PASS mode={} vm-owner=1 vm-waiter=1 mutex-waiter=1 zero-free=1 baseline={}\n",
                mode,
                baseline
            );
        }
    }
    for mode in [4, 5] {
        PAUSED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        MODE.store(mode, Ordering::Release);
        CLOSE_CONTENTION.store(CONTENTIONS.load(Ordering::Relaxed), Ordering::Release);
        let p = task::construct(b"/tests/m6_grant".as_slice(), b'6').unwrap();
        // SAFETY: retain the process observer before transferring runnable ownership.
        let process = unsafe { (*p).space.clone() };
        // SAFETY: sole unpublished owner transfers to queue.
        unsafe {
            task::publish(p, 0);
        }
        wait(|| PAUSED.load(Ordering::Acquire));
        if mode == 4 {
            process.terminate();
            RELEASE.store(true, Ordering::Release);
        }
        quiesce();
        assert!(process.terminating.load(Ordering::Acquire));
        drop(process);
        crate::task::drain_retirement();
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M6_TEST cancel-grant PASS mode={} baseline={}\n",
            mode,
            baseline
        );
    }
    MODE.store(0, Ordering::Release);
    semaphore_integration(parent, baseline);
    assert!(PARK_WAKES.load(Ordering::Relaxed) > 0);
    assert!(BLOCK_WAKES.load(Ordering::Relaxed) > 0);
    crate::log!(
        "M6_TEST parking PASS pending={} blocked={} shootdown-migrations={}\n",
        PARK_WAKES.load(Ordering::Relaxed),
        BLOCK_WAKES.load(Ordering::Relaxed),
        SHOOTDOWN_MIGRATIONS.load(Ordering::Relaxed)
    );
}

fn semaphore_integration(parent: &Task, baseline: u64) {
    // Both constructor allocation sites must roll back without leaking frames.
    for site in [0, 1] {
        crate::ipc::storage_tests::fail_after(site);
        let result = Object::new(3, 0).and_then(|o| install(&parent.space, o, 7));
        crate::ipc::storage_tests::fail_after(u64::MAX);
        assert_eq!(result, Err(Error::Exhausted));
        assert_eq!(memory::free_count(), baseline);
    }
    let object = Object::new(3, 0).unwrap();
    let h = install(&parent.space, object, 0).unwrap();
    assert_eq!(super::syscall(parent, 15, h), Err(-13));
    assert_eq!(super::syscall(parent, 16, h), Err(-13));
    close(&parent.space, h).unwrap();
    assert_eq!(memory::free_count(), baseline);
    SEM_WAITS.store(0, Ordering::Release);
    SEM_GRANTS.store(0, Ordering::Release);
    let p = task::construct(b"/tests/semaphore".as_slice(), b'7').unwrap();
    // SAFETY: transfer sole unpublished continuation to scheduler.
    unsafe {
        task::publish(p, 0);
    }
    quiesce();
    assert!(SEM_PASSED.load(Ordering::Acquire));
    assert!(SEM_GRANTS.load(Ordering::Acquire) >= 8);
    assert_eq!(SEM_SPURIOUS_WAKES.load(Ordering::Acquire), 1);
    assert_eq!(memory::free_count(), baseline);
    crate::log!(
        "M7_TEST userspace PASS fifo=1 close-wait=1 overflow=1 rights=1 rollback=2 spurious=1 grants={} baseline={}\n",
        SEM_GRANTS.load(Ordering::Acquire),
        baseline
    );

    // Cancellation before grant, in Parking, and after direct grant. Every case
    // drains real free memory before cancellation and requires exact recovery.
    for mode in [7, 9, 8] {
        let object = Object::new(3, 0).unwrap();
        // SAFETY: exclusive unpublished object, initialized before handle install.
        unsafe {
            (*object.data.get()).maximum = 1;
        }
        let h = install(&parent.space, object, 7).unwrap();
        SEM_WAITS.store(0, Ordering::Release);
        START.store(true, Ordering::Release);
        PAUSED.store(false, Ordering::Release);
        RELEASE.store(false, Ordering::Release);
        MODE.store(mode, Ordering::Release);
        let p = task::construct(b"/tests/sem_cancel".as_slice(), b'7').unwrap();
        // SAFETY: pin observation reference before transferring sole runnable owner.
        let process = unsafe { (*p).space.clone() };
        // SAFETY: unpublished continuation transfers once to queue.
        unsafe {
            task::publish(p, 0);
        }
        wait(|| PAUSED.load(Ordering::Acquire));
        let mut pressure = 0;
        while let Ok(page) = Frame::alloc() {
            // SAFETY: private frame becomes one intrusive list node.
            unsafe {
                page.test_store(pressure);
            }
            pressure = page.into_raw();
        }
        assert_eq!(memory::free_count(), 0);
        assert_eq!(super::syscall(parent, 16, h), Ok(0));
        assert_eq!(super::syscall(parent, 16, h), Err(-75));
        assert_eq!(super::syscall(parent, 15, h), Ok(0));
        assert_eq!(memory::free_count(), 0);
        if mode != 9 {
            process.terminate();
        }
        RELEASE.store(true, Ordering::Release);
        quiesce();
        drop(process);
        crate::task::drain_retirement();
        while pressure != 0 {
            // SAFETY: private list owns each frame until released here.
            unsafe {
                let page = Frame::from_raw(pressure);
                pressure = page.test_load();
                drop(page);
            }
        }
        close(&parent.space, h).unwrap();
        assert_eq!(memory::free_count(), baseline);
        crate::log!(
            "M7_TEST cancellation PASS mode={} zero-free=1 acquire-release=1 baseline={}\n",
            mode,
            baseline
        );
    }
    MODE.store(0, Ordering::Release);
}
