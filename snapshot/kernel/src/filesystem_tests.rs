//! M9c guest orchestration. Hooks inject allocation failures and control timing;
//! applications use production syscalls for all namespace/data operations.
use crate::{
    arch,
    memory::{self, Frame},
    sync::Lock,
    task::{self, Task, Trap},
};
use core::sync::atomic::{AtomicU64, Ordering};
static OWNER: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(u64::MAX);
struct Invocation {
    generation: u64,
    thread: u64,
    stage: u64,
    arrived: bool,
}
struct Checkpoint {
    generation: u64,
    invocation: Option<Invocation>,
}
static CHECKPOINT: Lock<Checkpoint> = Lock::new(Checkpoint {
    generation: 0,
    invocation: None,
});
static CPUS: AtomicU64 = AtomicU64::new(0);
static PASSED: AtomicU64 = AtomicU64::new(0);
static HELD: AtomicU64 = AtomicU64::new(0);
static BASELINE: AtomicU64 = AtomicU64::new(0);
fn current_id() -> u64 {
    let p = task::current();
    if p.is_null() {
        0
    } else {
        // SAFETY: execution pins the current task.
        unsafe { (*p).id }
    }
}
/// Per-continuation failure budget shared by filesystem/device qualification.
pub fn fail_after(owner: u64, budget: u64) {
    OWNER.store(owner, Ordering::Relaxed);
    LEFT.store(budget, Ordering::Release);
}
pub fn clear_failures() {
    OWNER.store(0, Ordering::Release);
    LEFT.store(u64::MAX, Ordering::Relaxed);
}
pub fn allocation() -> Result<(), gultall_core::Error> {
    if OWNER.load(Ordering::Relaxed) == 0 || OWNER.load(Ordering::Relaxed) != current_id() {
        return Ok(());
    }
    LEFT.try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
        if v == u64::MAX {
            Some(v)
        } else {
            v.checked_sub(1)
        }
    })
    .map(|_| ())
    .map_err(|_| gultall_core::Error::Exhausted)
}
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 5000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M9c deadline"
        );
        core::hint::spin_loop();
    }
}
pub fn checkpoint(stage: u64) {
    let id = current_id();
    let generation = {
        let mut checkpoint = CHECKPOINT.lock();
        let Some(invocation) = checkpoint
            .invocation
            .as_mut()
            .filter(|invocation| invocation.thread == id && invocation.stage == stage)
        else {
            return;
        };
        invocation.arrived = true;
        invocation.generation
    };
    wait(|| {
        CHECKPOINT
            .lock()
            .invocation
            .as_ref()
            .is_none_or(|invocation| invocation.generation != generation)
    });
}
fn arm(t: &Task, stage: u64) {
    let mut checkpoint = CHECKPOINT.lock();
    assert!(checkpoint.invocation.is_none());
    checkpoint.generation += 1;
    checkpoint.invocation = Some(Invocation {
        generation: checkpoint.generation,
        thread: t.id,
        stage,
        arrived: false,
    });
}
fn arrived(stage: Option<u64>) -> bool {
    CHECKPOINT
        .lock()
        .invocation
        .as_ref()
        .is_some_and(|invocation| {
            invocation.arrived && stage.is_none_or(|stage| invocation.stage == stage)
        })
}
fn release_checkpoint() {
    CHECKPOINT.lock().invocation = None;
}
pub fn hook(t: &Task, trap: &mut Trap) {
    let cpu = {
        let _guard = crate::sync::PreemptGuard::new();
        arch::cpu().index
    };
    CPUS.fetch_or(1u64.checked_shl(cpu as u32).unwrap_or(0), Ordering::Relaxed);
    trap.rax = match trap.rdi {
        0 => {
            PASSED.fetch_add(1, Ordering::Release);
            0
        }
        1 => {
            OWNER.store(t.id, Ordering::Relaxed);
            LEFT.store(trap.rsi, Ordering::Release);
            0
        }
        2 => {
            OWNER.store(0, Ordering::Release);
            LEFT.swap(u64::MAX, Ordering::Relaxed)
        }
        3 => {
            BASELINE.store(memory::free_count(), Ordering::Relaxed);
            0
        }
        4 => {
            assert_eq!(
                memory::free_count(),
                BASELINE.load(Ordering::Relaxed),
                "M9c failed operation leaked frames"
            );
            0
        }
        5 => {
            assert_eq!(HELD.load(Ordering::Relaxed), 0);
            let mut head = 0;
            while let Ok(frame) = Frame::alloc() {
                // SAFETY: private frame stores only the test-owned chain link.
                unsafe {
                    frame.test_store(head);
                }
                head = frame.into_raw();
            }
            HELD.store(head, Ordering::Release);
            assert_eq!(memory::free_count(), 0);
            0
        }
        6 => {
            release_frames();
            0
        }
        7 => {
            wait(|| arrived(Some(trap.rsi)));
            0
        }
        8 => {
            release_checkpoint();
            0
        }
        9 => {
            arm(t, trap.rsi);
            0
        }
        10 => {
            crate::threads::exhaust_handle_ids(&t.space);
            0
        }
        _ => panic!("unknown M9c control"),
    };
}
fn release_frames() {
    let mut head = HELD.swap(0, Ordering::AcqRel);
    while head != 0 {
        // SAFETY: test owns each raw frame exactly once, with initialized next link.
        unsafe {
            let frame = Frame::from_raw(head);
            let next = frame.test_load();
            drop(frame);
            head = next;
        }
    }
}
fn quiesce() {
    wait(crate::qualification::quiescent);
}
fn run(image: &[u8], argument: u64) {
    let before = PASSED.load(Ordering::Acquire);
    let p = task::construct(image, b'F').unwrap();
    let directory = crate::threads::Object::ipc(
        5,
        crate::ipc::Kind::Directory(crate::ipc::Directory::new().unwrap()),
    )
    .unwrap();
    // SAFETY: fully initialized private task and bootstrap data.
    unsafe {
        let grant = crate::threads::install_exact(&(*p).space, directory, 3).unwrap();
        (*p).startup_record(grant, grant, argument);
        task::publish(p, 0);
    }
    quiesce();
    assert_eq!(
        PASSED.load(Ordering::Acquire),
        before + 1,
        "M9c caller did not finish"
    );
}
pub fn integration() {
    let accounting = crate::qualification::FrameAccounting::sample();
    let baseline = accounting.free_frames;
    // Normal callers report via real console; the sentinel caller wraps only the
    // qualification completion observation after returning from the same program.
    for image in [
        b"/bin/filesystem".as_slice(),
        b"/bin/filesystem_rust".as_slice(),
    ] {
        let p = task::construct(image, b'F').unwrap();
        // SAFETY: private task transferred once to scheduler.
        unsafe {
            task::publish(p, 0);
        }
        quiesce();
        assert_eq!(memory::free_count(), baseline);
    }
    run(b"/tests/fs_errors".as_slice(), 0);
    assert_eq!(memory::free_count(), baseline);
    run(b"/tests/fs_failures".as_slice(), 0);
    assert_eq!(memory::free_count(), baseline);
    run(b"/tests/fs_races".as_slice(), 0);
    assert_eq!(memory::free_count(), baseline);
    for mode in 0..4 {
        release_checkpoint();
        let p = task::construct(b"/tests/fs_cancel".as_slice(), b'F').unwrap();
        // SAFETY: retained process pin outlives the victim; private task data.
        let process = unsafe { (*p).space.clone() };
        // SAFETY: private initialized task; publication transfers execution ownership.
        unsafe {
            (*p).startup_record(0, 0, mode);
            task::publish(p, 0);
        }
        wait(|| arrived(None));
        process.terminate();
        release_checkpoint();
        quiesce();
        drop(process);
        crate::task::drain_retirement();
        release_frames();
        run(b"/tests/fs_cancel".as_slice(), mode + 4);
        assert_eq!(memory::free_count(), baseline);
    }
    crate::log!(
        "M9C_TEST cancellation PASS before-create=1 after-create=1 prefix=512 retirement=1 zero-free=1 peer=1 exact=1\n"
    );
    if arch::CPU_COUNT.load(Ordering::Acquire) > 1 {
        assert!(
            CPUS.load(Ordering::Acquire).count_ones() >= 2,
            "filesystem callers did not execute on multiple CPUs"
        );
    }
    accounting.assert_recovered("M9c filesystem integration");
    crate::log!("M9C_TEST complete PASS\n");
}
