//! Ring-3 process API qualification. Hooks inject allocation failure and control
//! races; all launch, grant, synchronization and observation use production calls.
use crate::{
    arch, heap, memory,
    task::{self, Task, Trap},
};
use core::sync::atomic::{AtomicU64, Ordering};
use gultall_core::Error;
static TARGET: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(u64::MAX);
static PASSED: AtomicU64 = AtomicU64::new(0);
static CHILDREN: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static READY: AtomicU64 = AtomicU64::new(0);
static RELEASE: AtomicU64 = AtomicU64::new(0);
struct Pin(Option<crate::shared::Shared<crate::process::Completion>>);
// SAFETY: Completion is Send/Sync with atomic references and no retirement hook;
// SELECTED serializes the retained pin between fixture and controller.
unsafe impl Send for Pin {}
static SELECTED: crate::sync::Lock<Pin> = crate::sync::Lock::new(Pin(None));
static RETURN_HANDLE: AtomicU64 = AtomicU64::new(0);
pub fn published(handle: u64) {
    RETURN_HANDLE.store(handle, Ordering::Release);
}
static REGISTRATION: AtomicU64 = AtomicU64::new(0);
static CHILD_RELEASE: AtomicU64 = AtomicU64::new(0);
/// Opt-in SMP barriers around actual wait registration. Locked single-result
/// cases use a non-reaper parent CPU; the paired release runs outside condition
/// so the reaper can drain both lists. Publication waits allocate nothing.
pub fn registration(done: &crate::process::Completion, boundary: u64) {
    if REGISTRATION
        .compare_exchange(boundary, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        crate::log!(
            "M12A_TEST registration barrier enter boundary={} cpu={} id={}\n",
            boundary,
            arch::cpu().index,
            done.id
        );
        CHILD_RELEASE.store(1, Ordering::Release);
        wait(|| done.read().is_some());
        crate::log!("M12A_TEST registration published boundary={}\n", boundary);
        let other = SELECTED.lock().0.as_ref().cloned();
        if let Some(other) = other {
            wait(|| other.read().is_some());
        }
    }
}
// The payload continues using ordinary process and seat calls while delivery
// is paused. All cancellation links have left the routing and job locks.
static JOB_DELIVERY: AtomicU64 = AtomicU64::new(0);
static DELEGATION_PARENT: crate::sync::Lock<Option<(u64, bool)>> = crate::sync::Lock::new(None);
static DELEGATION_DELIVERY: AtomicU64 = AtomicU64::new(0);

pub fn delegation_owner(t: &Task) -> Option<bool> {
    let mut selected = DELEGATION_PARENT.lock();
    if selected.is_some_and(|(id, _)| id == t.id) {
        selected.take().map(|(_, streams)| streams)
    } else {
        None
    }
}

pub fn delegation_cancellation_checkpoint() {
    if DELEGATION_DELIVERY
        .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        wait(|| DELEGATION_DELIVERY.load(Ordering::Acquire) == 0);
    }
}

pub fn job_cancellation_checkpoint() {
    if JOB_DELIVERY
        .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        wait(|| JOB_DELIVERY.load(Ordering::Acquire) == 0);
    }
}
static HOLD_ENVIRONMENT_REAPER: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);
static ENVIRONMENT_SAMPLE: AtomicU64 = AtomicU64::new(0);
/// Test-only stall with interrupts enabled; timer preemption lets the parent
/// perform another allocation attempt while the retired child still owns RAM.
pub fn environment_reaper_checkpoint() {
    wait(|| !HOLD_ENVIRONMENT_REAPER.load(Ordering::Acquire));
}
pub fn environment_sample(phase: &str, count: u64) {
    let p = task::current();
    // SAFETY: current continuation pins immutable identity.
    if !p.is_null() && unsafe { (*p).id } == ENVIRONMENT_SAMPLE.load(Ordering::Acquire) {
        crate::log!(
            "M13B_MEMORY phase={} entries={} free={} slabs={} slots={} committed={} entry-bytes={} index-bytes={}\n",
            phase,
            count,
            memory::free_count(),
            heap::counts().0,
            heap::counts().1,
            memory::committed_count(),
            crate::process::environment_entry_bytes(),
            crate::process::environment_index_bytes()
        );
    }
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Accounting {
    free: u64,
    heap: (usize, usize),
    committed: u64,
}
fn accounting() -> Accounting {
    Accounting {
        free: memory::free_count(),
        heap: heap::counts(),
        committed: memory::committed_count(),
    }
}
static BASE: crate::sync::Lock<Option<Accounting>> = crate::sync::Lock::new(None);
pub fn allocation() -> Result<(), Error> {
    if LEFT.load(Ordering::Relaxed) == u64::MAX {
        return Ok(());
    }
    let p = task::current();
    // SAFETY: current continuation pins the immutable task identity.
    if p.is_null() || unsafe { (*p).id } != TARGET.load(Ordering::Acquire) {
        return Ok(());
    }
    let n = LEFT.load(Ordering::Relaxed);
    if n == 0 {
        return Err(Error::Exhausted);
    }
    LEFT.store(n - 1, Ordering::Relaxed);
    Ok(())
}
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 10000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M12a test deadline"
        );
        core::hint::spin_loop();
    }
}
pub fn copy_checkpoint() {
    let p = task::current();
    // SAFETY: a nonnull current pointer is pinned by this continuation.
    let target = !p.is_null() && unsafe { (*p).id } == TARGET.load(Ordering::Acquire);
    if STAGE.load(Ordering::Acquire) == 12 && target {
        let before = crate::threads::tests::VM_WAITS.load(Ordering::Acquire);
        READY.store(12, Ordering::Release);
        wait(|| crate::threads::tests::VM_WAITS.load(Ordering::Acquire) > before);
    }
}
pub fn checkpoint(stage: u64) {
    if STAGE.load(Ordering::Acquire) != stage {
        return;
    }
    let p = task::current();
    // SAFETY: current continuation pins its task, including while cancelled.
    if p.is_null() || unsafe { (*p).id } != TARGET.load(Ordering::Acquire) {
        return;
    }
    READY.store(stage, Ordering::Release);
    // SAFETY: execution pins this continuation through cancellation cleanup.
    let current = unsafe { &*p };
    wait(|| {
        RELEASE.load(Ordering::Acquire) == stage
            || current.space.terminating.load(Ordering::Acquire)
    });
}
pub fn hook(t: &Task, trap: &mut Trap) {
    trap.rax = match trap.rdi {
        0 => {
            PASSED.fetch_add(1, Ordering::Release);
            0
        }
        1 => {
            TARGET.store(t.id, Ordering::Relaxed);
            LEFT.store(trap.rsi, Ordering::Release);
            0
        }
        2 => {
            LEFT.store(u64::MAX, Ordering::Release);
            wait(crate::qualification::retirement_idle);
            0
        }
        3 => {
            wait(crate::qualification::retirement_idle);
            *BASE.lock() = Some(accounting());
            0
        }
        4 => {
            wait(crate::qualification::retirement_idle);
            let actual = accounting();
            assert_eq!(BASE.lock().unwrap(), actual, "M12a exact rollback");
            0
        }
        5 => CHILDREN.fetch_add(1, Ordering::AcqRel),
        6 => CHILDREN.load(Ordering::Acquire),
        10 => {
            TARGET.store(t.id, Ordering::Relaxed);
            READY.store(0, Ordering::Relaxed);
            RELEASE.store(0, Ordering::Relaxed);
            STAGE.store(trap.rsi, Ordering::Release);
            0
        }
        11 => {
            let stage = STAGE.load(Ordering::Acquire);
            wait(|| READY.load(Ordering::Acquire) == stage);
            0
        }
        12 => {
            RELEASE.store(STAGE.load(Ordering::Acquire), Ordering::Release);
            0
        }
        29 => {
            JOB_DELIVERY.store(1, Ordering::Release);
            0
        }
        30 => {
            wait(|| JOB_DELIVERY.load(Ordering::Acquire) == 2);
            0
        }
        31 => {
            JOB_DELIVERY.store(0, Ordering::Release);
            0
        }
        32 | 36 => {
            *DELEGATION_PARENT.lock() = Some((t.id, trap.rdi == 36));
            0
        }
        33 => {
            DELEGATION_DELIVERY.store(1, Ordering::Release);
            0
        }
        34 => {
            wait(|| DELEGATION_DELIVERY.load(Ordering::Acquire) == 2);
            0
        }
        35 => {
            DELEGATION_DELIVERY.store(0, Ordering::Release);
            0
        }
        25 => {
            HOLD_ENVIRONMENT_REAPER.store(true, Ordering::Release);
            0
        }
        26 => {
            let n = task::REAP_PENDING.load(Ordering::Acquire);
            assert!(n > 0);
            n
        }
        27 => {
            HOLD_ENVIRONMENT_REAPER.store(false, Ordering::Release);
            0
        }
        28 => {
            ENVIRONMENT_SAMPLE.store(if trap.rsi == 0 { 0 } else { t.id }, Ordering::Release);
            environment_sample("baseline", 0);
            0
        }
        15 => {
            CHILD_RELEASE.store(0, Ordering::Relaxed);
            REGISTRATION.store(trap.rsi, Ordering::Release);
            0
        }
        17 => {
            let object =
                crate::threads::lookup(&t.space, trap.rsi, crate::process::COMPLETION, 1).unwrap();
            object.process.as_ref().unwrap().id % arch::CPU_COUNT.load(Ordering::Acquire)
        }
        18 => arch::cpu().index as u64,
        24 => {
            let object = crate::threads::lookup(&t.space, trap.rsi, 4, 0).unwrap();
            crate::ipc::test_receivers(&object)
        }
        23 => {
            SELECTED.lock().0.take();
            0
        }
        22 => {
            let object =
                crate::threads::lookup(&t.space, trap.rsi, crate::process::COMPLETION, 1).unwrap();
            SELECTED.lock().0 = Some(object.process.as_ref().unwrap().clone());
            0
        }
        20 => RETURN_HANDLE.load(Ordering::Acquire),
        21 => {
            let object =
                crate::threads::lookup(&t.space, trap.rsi, crate::process::COMPLETION, 1).unwrap();
            wait(|| object.process.as_ref().unwrap().read().is_some());
            0
        }
        19 => {
            CHILD_RELEASE.store(1, Ordering::Release);
            0
        }
        16 => {
            wait(|| CHILD_RELEASE.load(Ordering::Acquire) != 0);
            0
        }
        13 => {
            STAGE.store(0, Ordering::Release);
            0
        }
        _ => panic!("M12a test command"),
    };
}
fn wait_for_probe(timer: &crate::process::TaskDeadline) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 10000;
    while !crate::qualification::quiescent() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M12a process probe deadline"
        );
        // Leave the CPU available to the probe and its disk completion worker.
        timer.park_until(crate::process::now().saturating_add(1_000_000));
    }
}
pub fn integration() {
    let completion_poll = crate::process::TaskDeadline::new().unwrap();
    let before = PASSED.load(Ordering::Acquire);
    let baseline = accounting();
    let ctx = crate::filesystem::context().unwrap();
    let parent = ctx
        .namespace
        .resolve(&crate::vfs::AccessContext::Kernel, &ctx.snapshot(), b"/dev")
        .unwrap();
    let device = crate::device::Device::mock().unwrap();
    ctx.namespace
        .register(&parent, b"process-events", device)
        .unwrap();
    let p = task::construct(b"/tests/process_probe", 0).unwrap();
    let (system, session) = crate::ipc::test_roots();
    // Use retained objects supplied explicitly to the private parent; children
    // subsequently obtain these only through real userspace startup grants.
    // SAFETY: private parent gets explicit kernel-selected roots before publication.
    unsafe {
        let grants = crate::ipc::startup(&(*p).space, &system, &session, true).unwrap();
        (*p).startup_record(grants.0, grants.1, 0);
        task::publish(p, 0);
    }
    wait_for_probe(&completion_poll);
    assert_eq!(PASSED.load(Ordering::Acquire), before + 1);
    let rust = task::construct(b"/tests/process_rust", 0).unwrap();
    // SAFETY: private Rust binding caller, deliberately no inherited handles.
    unsafe {
        task::publish(rust, 0);
    }
    wait_for_probe(&completion_poll);
    assert_eq!(PASSED.load(Ordering::Acquire), before + 2);
    for (index, path) in [
        b"/tests/environment_probe".as_slice(),
        b"/tests/environment_rust",
    ]
    .iter()
    .enumerate()
    {
        let p = task::construct(path, 0).unwrap();
        // SAFETY: exclusively owned independent native environment test process.
        unsafe {
            task::publish(p, 0);
        }
        wait_for_probe(&completion_poll);
        assert_eq!(PASSED.load(Ordering::Acquire), before + 3 + index as u64);
    }
    drop(system);
    drop(session);
    for (mode, expected) in [(1u64, 0u64), (2, 1), (3, 1), (5, 1), (6, 1), (7, 1), (8, 0)] {
        let before = CHILDREN.load(Ordering::Acquire);
        let p = task::construct(b"/tests/process_probe", mode as u8).unwrap();
        // SAFETY: private independent parent; its children use public spawn.
        unsafe {
            task::publish(p, 0);
        }
        wait_for_probe(&completion_poll);
        assert_eq!(
            CHILDREN.load(Ordering::Acquire),
            before + expected,
            "M12a cancellation child publication"
        );
        if mode == 5 {
            let done = SELECTED.lock().0.take().unwrap();
            assert_eq!(done.read(), Some([1, 17, 0]));
        }
        STAGE.store(0, Ordering::Release);
        crate::log!(
            "M12A_TEST termination race PASS mode={} child-entries={}\n",
            mode,
            expected
        );
    }
    if arch::CPU_COUNT.load(Ordering::Acquire) > 1 {
        let before = PASSED.load(Ordering::Acquire);
        let mut p = task::construct(b"/tests/process_probe", 4).unwrap();
        // Wakes return to id % CPU_COUNT, so select a non-reaper home CPU.
        // SAFETY: each candidate is exclusively owned and unpublished.
        unsafe {
            if (*p)
                .id
                .is_multiple_of(arch::CPU_COUNT.load(Ordering::Acquire))
            {
                task::discard(p);
                p = task::construct(b"/tests/process_probe", 4).unwrap();
            }
            task::publish(
                p,
                ((*p).id % arch::CPU_COUNT.load(Ordering::Acquire)) as usize,
            );
        }
        wait_for_probe(&completion_poll);
        assert_eq!(PASSED.load(Ordering::Acquire), before + 1);
    }
    ctx.namespace
        .unregister(&parent, b"process-events")
        .unwrap();
    drop(parent);
    drop(ctx);
    assert_eq!(accounting(), baseline, "M12a parent/test cleanup");
    crate::log!("M12A_TEST process API PASS public-spawn=1 grants=1 wait=1 rollback=1\n");
}
