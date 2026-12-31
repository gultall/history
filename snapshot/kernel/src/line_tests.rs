//! M11c timing/failure controls and lifetime assertions. Key records and text
//! always flow through the real driver, VFS and userspace consumer.
use crate::{
    arch, memory,
    task::{self, Task, Trap},
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
static OPEN: AtomicBool = AtomicBool::new(false);
static LOSS_PAUSED: AtomicBool = AtomicBool::new(false);
static OOM_RESUME: AtomicBool = AtomicBool::new(false);
static RESUME: AtomicBool = AtomicBool::new(false);
static FAIL_OWNER: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicBool = AtomicBool::new(false);
static READY: AtomicU64 = AtomicU64::new(0);
static LINES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static DONE: AtomicU64 = AtomicU64::new(0);
fn wait(mut f: impl FnMut() -> bool) {
    let end = arch::by_index(0).ticks.load(Ordering::Relaxed) + 30000;
    while !f() {
        assert!(
            arch::by_index(0).ticks.load(Ordering::Relaxed) < end,
            "M11c deadline"
        );
        core::hint::spin_loop();
    }
}
pub fn hook(t: &Task, trap: &mut Trap) {
    let source = trap.rsi;
    assert!((1..=2).contains(&source)); // This qualification config has two devices.
    let value = trap.rdx;
    match trap.rdi {
        0 if source == 1 => wait(|| OPEN.load(Ordering::Acquire)),
        0 => {}
        1 => {
            crate::log!("M11C READY reader source={}\n", source);
            READY.fetch_or(1 << (source - 1), Ordering::Release);
        }
        2 => {
            LINES[source as usize - 1].store(value, Ordering::Release);
            if source == 1 && value == 4 {
                crate::log!("M11C READY discarded\n");
            }
            if source == 1 && value == 5 {
                crate::log!("M11C READY partial\n");
            }
            if source == 2 && value == 3 {
                OOM_RESUME.store(true, Ordering::Release);
            }
            if source == 2 && value == 4 {
                RESUME.store(true, Ordering::Release);
            }
            if source == 2 && value == 5 {
                crate::virtio_input::test_failure(1);
            }
        }
        6 if source == 1
            && value == 3
            && LINES[0].load(Ordering::Acquire) == 5
            && !LOSS_PAUSED.swap(true, Ordering::AcqRel) =>
        {
            crate::log!("M11C READY loss\n");
            wait(|| RESUME.load(Ordering::Acquire));
        }
        3 if source == 1 && value == 4096 && !FAILED.swap(true, Ordering::AcqRel) => {
            FAIL_OWNER.store(t.id, Ordering::Release);
            crate::filesystem_tests::fail_after(t.id, 0);
        }
        3 => {
            if value != 0 && value.is_multiple_of(1000) {
                crate::log!("M11C progress source={} length={}\n", source, value);
            }
        }
        4 => crate::log!("M11C READY recovered source={}\n", source),
        5 => {
            if FAIL_OWNER
                .compare_exchange(t.id, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                crate::filesystem_tests::clear_failures();
            }
        }
        7 if source == 1 => {
            crate::log!("M11C READY allocation-loss\n");
            wait(|| OOM_RESUME.load(Ordering::Acquire));
        }
        6 => {}
        9 => {
            DONE.fetch_or(1 << (source - 1), Ordering::Release);
        }
        _ => panic!("unknown line consumer hook"),
    }
    trap.rax = 0;
}
pub fn integration() {
    let baseline = memory::free_count();
    let counts = crate::heap::counts();
    let first = task::construct(b"/tests/keyboard_line_test", 1).unwrap();
    let second = task::construct(b"/tests/keyboard_line_test", 2).unwrap();
    // SAFETY: both private processes receive explicit diagnostic authority.
    unsafe {
        task::diagnostic_input(first, 1);
        task::diagnostic_input(second, 2);
    }
    // SAFETY: private task remains owned here while retaining its process pin.
    let process = unsafe { (*second).space.clone() };
    // SAFETY: transfer sole initialized task ownership to the scheduler.
    unsafe {
        task::publish(first, 0);
    }
    crate::log!("M11C READY held\n");
    wait(|| crate::virtio_input::test_sequence(1) >= 3);
    OPEN.store(true, Ordering::Release);
    wait(|| READY.load(Ordering::Acquire) == 1);
    // SAFETY: transfer second private task to another CPU when available.
    unsafe {
        task::publish(
            second,
            (arch::CPU_COUNT.load(Ordering::Acquire) as usize - 1).min(1),
        );
    }
    wait(|| READY.load(Ordering::Acquire) == 3);
    wait(|| LINES[1].load(Ordering::Acquire) == 6);
    wait(|| DONE.load(Ordering::Acquire) & 1 != 0);
    assert!(FAILED.load(Ordering::Acquire));
    process.terminate();
    wait(|| {
        task::LIVE.load(Ordering::Acquire) == 1 && task::REAP_PENDING.load(Ordering::Acquire) == 0
    });
    drop(process);
    crate::task::drain_retirement();
    assert_eq!(memory::free_count(), baseline, "consumer frames");
    // Removal frees exactly the directory Link, Membership, its one-segment
    // nine-byte Name and Inode. Hardware retains Device/Source until reboot.
    // Every consumer/open/mapping must otherwise restore the pre-run baseline.
    let after = crate::heap::counts();
    assert_eq!(after.0, counts.0, "consumer slabs");
    assert_eq!(
        after.1 + 4,
        counts.1,
        "consumer slots plus removed namespace"
    );
    crate::log!("M11C_TEST cleanup PASS exact=1 removal=1 cancellation=1 readers=2\n");
    crate::log!("M11C_TEST complete PASS\n");
}
