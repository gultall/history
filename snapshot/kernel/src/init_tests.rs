//! Opt-in normal-boot fault/barrier fixtures. Absent from production images.
//! No host implements service policy; init and children still use public APIs.
use crate::{
    process::Completion,
    shared::Shared,
    sync::Lock,
    task::{Task, Trap},
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
static PARKS: AtomicU64 = AtomicU64::new(0);
pub fn parked(t: &Task) {
    if t.space.critical.load(Ordering::Acquire) {
        PARKS.fetch_add(1, Ordering::Release);
    }
}
static OPEN_FAIL: AtomicBool = AtomicBool::new(false);
static READ_FAIL: AtomicBool = AtomicBool::new(false);
static BASE: Lock<Option<(u64, (usize, usize))>> = Lock::new(None);
pub fn filesystem_error(t: &Task, call: u64) -> Option<i64> {
    if !t.space.critical.load(Ordering::Acquire) {
        return None;
    }
    if call == 29 && READ_FAIL.swap(false, Ordering::AcqRel) {
        return Some(-5);
    }
    if call == 27 && OPEN_FAIL.swap(false, Ordering::AcqRel) {
        return Some(-13);
    }
    None
}
struct Pin(Option<Shared<Completion>>);
// SAFETY: Completion is Send/Sync, reference counts are atomic, and all access
// to this test-owned pin is serialized by FATAL. It has no retirement hook.
unsafe impl Send for Pin {}
static FATAL: Lock<Pin> = Lock::new(Pin(None));
static RELEASE: AtomicBool = AtomicBool::new(false);
static STAGE: AtomicU64 = AtomicU64::new(0);
fn wait(mut ready: impl FnMut() -> bool) {
    let end = crate::process::now() + 10_000_000_000;
    while !ready() {
        assert!(crate::process::now() < end, "init test barrier deadline");
        core::hint::spin_loop();
    }
}
fn release(stage: u64) {
    let done = FATAL.lock().0.as_ref().unwrap().clone();
    RELEASE.store(true, Ordering::Release);
    wait(|| done.read().is_some());
    crate::log!("INIT_TEST forced fatal completion stage={}\n", stage);
}
pub fn checkpoint(t: &Task, stage: u64) {
    if t.space.critical.load(Ordering::Acquire)
        && STAGE
            .compare_exchange(stage, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        release(stage);
    }
}
pub fn syscall(t: &Task, trap: &mut Trap) {
    match trap.rdi {
        0 => wait(|| RELEASE.load(Ordering::Acquire)),
        1 => {
            assert!(t.space.critical.load(Ordering::Acquire));
            let object =
                crate::threads::lookup(&t.space, trap.rsi, crate::process::COMPLETION, 1).unwrap();
            FATAL.lock().0 = Some(object.process.as_ref().unwrap().clone());
            STAGE.store(trap.rdx, Ordering::Release);
        }
        2 => {
            release(STAGE.load(Ordering::Acquire));
            STAGE.store(0, Ordering::Release);
        }
        8 => {
            OPEN_FAIL.store(true, Ordering::Release);
        }
        7 => {
            trap.rax = PARKS.load(Ordering::Acquire);
            return;
        }
        4 => {
            READ_FAIL.store(true, Ordering::Release);
        }
        5 => {
            *BASE.lock() = Some((crate::memory::free_count(), crate::heap::counts()));
        }
        6 => {
            assert_eq!(
                BASE.lock().unwrap(),
                (crate::memory::free_count(), crate::heap::counts()),
                "init per-file exact rollback"
            );
            crate::log!("INIT_TEST per-file exact frames/slab rollback PASS\n");
        }
        9 => {
            // Hold exhaustion until an ordinary wait has funded and linked
            // its observer. Observe the caller's own completion only.
            trap.rax = u64::from(
                t.space
                    .completion
                    .as_ref()
                    .is_some_and(|done| done.has_observer()),
            );
            return;
        }
        _ => panic!("init fixture command"),
    }
    trap.rax = 0;
}
