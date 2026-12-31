//! Opt-in authority fixtures, scheduling barriers and failure injection.
//! No input report or userspace behavior is emulated. Normal images exclude
//! these explicit fixture capability grants and all private syscall controls.
use crate::{shared::Shared, sync::Lock, task::Task, threads::Process};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
struct Victim(Option<Shared<Process>>);
// SAFETY: the lock owns the pinned process reference; Process synchronizes its
// shared state just as it does when tasks migrate between CPU run queues.
unsafe impl Send for Victim {}
static VICTIM: Lock<Victim> = Lock::new(Victim(None));
static HELD: AtomicBool = AtomicBool::new(false);
static RELEASE: AtomicBool = AtomicBool::new(false);
static ALLOCATOR: AtomicU64 = AtomicU64::new(0);
static BUDGET: AtomicU64 = AtomicU64::new(u64::MAX);
// Each retained frame stores the physical address of the next owned frame.
// This test-only pressure source needs no heap allocation or fixed capacity.
static PRESSURE: Lock<u64> = Lock::new(0);
static PARKED: AtomicBool = AtomicBool::new(false);
static CONTINUE: AtomicBool = AtomicBool::new(false);

// One selected continuation is paused outside production short locks. The
// controller can prove it reached a copy/effect window before revoking it.
static TARGET: AtomicU64 = AtomicU64::new(0);
static STAGE: AtomicU64 = AtomicU64::new(0);
static ARRIVED: AtomicBool = AtomicBool::new(false);
static RESUME: AtomicBool = AtomicBool::new(false);
pub static FAIL_RESET: AtomicBool = AtomicBool::new(false);
pub fn checkpoint(stage: u64) {
    let t = crate::task::current();
    if !t.is_null()
        // SAFETY: current execution pins the task identity.
        && unsafe { (*t).id } == TARGET.load(Ordering::Acquire)
        && stage == STAGE.load(Ordering::Acquire)
    {
        crate::log!(
            "AUTH checkpoint stage={} task={}\n",
            stage,
            TARGET.load(Ordering::Acquire)
        );
        ARRIVED.store(true, Ordering::Release);
        let end = crate::process::now() + 10_000_000_000;
        while !RESUME.load(Ordering::Acquire) {
            assert!(crate::process::now() < end, "authority window timeout");
            core::hint::spin_loop();
        }
    }
}

static LED_ARMED: AtomicBool = AtomicBool::new(false);
static LED_READY: AtomicBool = AtomicBool::new(false);
static LED_RELEASE: AtomicBool = AtomicBool::new(false);
/// Stop the permanent worker with accepted LED work pending, outside controller
/// locks and with interrupts enabled. The real revoker must wait for this work.
pub fn led_window() {
    if LED_ARMED.load(Ordering::Acquire) && crate::i8042::test_pending_leds() {
        LED_READY.store(true, Ordering::Release);
        let end = crate::process::now() + 10_000_000_000;
        while !LED_RELEASE.load(Ordering::Acquire) {
            assert!(
                crate::process::now() < end,
                "LED completion barrier timeout"
            );
            core::hint::spin_loop();
        }
    }
}

pub fn allocation() -> Result<(), gultall_core::Error> {
    let target = ALLOCATOR.load(Ordering::Acquire);
    if target == 0 {
        return Ok(());
    }
    let current = crate::task::current();
    // SAFETY: current execution ownership pins the task through this read.
    if current.is_null() || unsafe { (*current).id } != target {
        return Ok(());
    }
    let remaining = BUDGET.load(Ordering::Acquire);
    if remaining == 0 {
        return Err(gultall_core::Error::Exhausted);
    }
    if remaining != u64::MAX {
        BUDGET.fetch_sub(1, Ordering::AcqRel);
    }
    Ok(())
}

pub fn syscall(t: &Task, op: u64, a: u64, b: u64) -> Result<u64, i64> {
    match op {
        21 => {
            ARRIVED.store(false, Ordering::Relaxed);
            RESUME.store(false, Ordering::Relaxed);
            TARGET.store(t.id, Ordering::Relaxed);
            STAGE.store(a, Ordering::Release);
            Ok(0)
        }
        22 => Ok(u64::from(ARRIVED.load(Ordering::Acquire))),
        23 => {
            RESUME.store(true, Ordering::Release);
            Ok(0)
        }
        26 => crate::i8042::test_applied_leds(),
        27 => {
            LED_RELEASE.store(false, Ordering::Relaxed);
            LED_READY.store(false, Ordering::Relaxed);
            LED_ARMED.store(true, Ordering::Release);
            Ok(0)
        }
        28 => Ok(u64::from(LED_READY.load(Ordering::Acquire))),
        29 => {
            LED_ARMED.store(false, Ordering::Release);
            LED_RELEASE.store(true, Ordering::Release);
            Ok(0)
        }
        34 => {
            let o = crate::threads::lookup(&t.space, a, 14, 1)?;
            Ok(u64::from(
                o.authority
                    .as_ref()
                    .ok_or(-13)?
                    .state
                    .load(Ordering::Acquire),
            ))
        }
        35 if t.space.critical.load(Ordering::Acquire) => {
            Ok(crate::threads::fixture_handle_count(&t.space))
        }
        25 => {
            let o = crate::threads::lookup(&t.space, a, 14, 1)?;
            Ok(u64::from(o.authority.as_ref().ok_or(-13)?.test_blocked()))
        }
        24 => {
            FAIL_RESET.store(a != 0, Ordering::Release);
            Ok(0)
        }
        // Explicit opt-in fixture bootstrap only. Native operations under test
        // still use ordinary descriptor, rights and revocation paths.
        30 => crate::seat::test_control(t, a),
        33 => crate::console_session::test_session(t, a),
        31 | 32 => crate::console_session::test_authority(t, a, op == 32),
        16 => {
            let mut head = PRESSURE.lock();
            if *head != 0 {
                return Err(-16);
            }
            while let Ok(frame) = crate::memory::Frame::alloc() {
                // SAFETY: the frame is uniquely owned and not mapped to userspace.
                unsafe { frame.test_store(*head) };
                *head = frame.into_raw();
            }
            Ok(0)
        }
        17 => {
            let mut head = core::mem::take(&mut *PRESSURE.lock());
            while head != 0 {
                // SAFETY: the pressure list exclusively owns these allocated frames.
                let frame = unsafe { crate::memory::Frame::from_raw(head) };
                // SAFETY: the link was initialized before ownership entered the list.
                head = unsafe { frame.test_load() };
                drop(frame);
            }
            Ok(0)
        }
        18 => {
            CONTINUE.store(false, Ordering::Release);
            PARKED.store(true, Ordering::Release);
            let deadline = crate::process::now() + 10_000_000_000;
            while !CONTINUE.load(Ordering::Acquire) {
                assert!(
                    crate::process::now() < deadline,
                    "console pressure barrier timeout"
                );
                core::hint::spin_loop();
            }
            PARKED.store(false, Ordering::Release);
            Ok(0)
        }
        19 => Ok(u64::from(PARKED.load(Ordering::Acquire))),
        20 => {
            CONTINUE.store(true, Ordering::Release);
            Ok(0)
        }
        10 => {
            BUDGET.store(a, Ordering::Release);
            ALLOCATOR.store(t.id, Ordering::Release);
            Ok(0)
        }
        11 => {
            ALLOCATOR.store(0, Ordering::Release);
            BUDGET.store(u64::MAX, Ordering::Release);
            Ok(0)
        }
        1 => {
            {
                let mut victim = VICTIM.lock();
                if victim.0.is_some() {
                    return Err(-16);
                }
                RELEASE.store(false, Ordering::Release);
                victim.0 = Some(t.space.clone());
            }
            let vm = t.space.resident().map_err(|_| -125)?;
            HELD.store(true, Ordering::Release);
            let deadline = crate::process::now() + 10_000_000_000;
            while !RELEASE.load(Ordering::Acquire) {
                assert!(
                    crate::process::now() < deadline,
                    "console VM barrier timeout"
                );
                core::hint::spin_loop();
            }
            HELD.store(false, Ordering::Release);
            drop(vm);
            let pin = VICTIM.lock().0.take();
            drop(pin);
            Ok(0)
        }
        2 => Ok(u64::from(HELD.load(Ordering::Acquire))),
        3 => {
            let victim = VICTIM.lock().0.clone().ok_or(-2)?;
            victim.terminate();
            Ok(0)
        }
        12 => Ok(u64::from(
            t.space
                .completion
                .as_ref()
                .is_some_and(|c| c.has_observer()),
        )),
        14 => crate::console_session::pending_offer_count(t, a),
        15 => crate::console_session::activation_generation(t, a),
        13 => {
            crate::log!(
                "CONSOLE resources expected-frames={} actual-frames={} expected-slots={} actual-slots={}\n",
                a,
                crate::memory::free_count(),
                b,
                crate::heap::counts().1
            );
            Ok(0)
        }
        5 => Ok(crate::memory::free_count()),
        6 => Ok(crate::heap::counts().1 as u64),
        7 => Ok(crate::task::REAP_PENDING.load(Ordering::Acquire)),
        8 => Ok(crate::task::LIVE.load(Ordering::Acquire)),
        9 => {
            let victim = VICTIM.lock().0.clone().ok_or(-2)?;
            Ok(victim.space.vm_waiter_count() as u64)
        }
        4 => {
            RELEASE.store(true, Ordering::Release);
            Ok(0)
        }
        _ => Err(-22),
    }
}
