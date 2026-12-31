//! Diagnostic-image barriers around real input and GPU traffic. The fixture
//! never supplies input events, pixels, or successful device completions.
use crate::{memory, process, task::Task};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const POINTER: u64 = 1;
pub const UPLOAD: u64 = 2;
pub const RETIRE: u64 = 4;
pub const COPY: u64 = 8;
static ARMED: AtomicU64 = AtomicU64::new(0);
static REACHED: AtomicU64 = AtomicU64::new(0);
static RESUME: AtomicU64 = AtomicU64::new(0);
static DISPLAY: AtomicU64 = AtomicU64::new(0);
static DISPLAY_ON_PRESENT: AtomicU64 = AtomicU64::new(0);
static MEASURE_PRESENT: AtomicBool = AtomicBool::new(false);
const SKIP_INITIAL_FRAME: u64 = 1 << 63;
static FAULT: AtomicU64 = AtomicU64::new(0);
static TARGET: AtomicU64 = AtomicU64::new(u64::MAX);

pub fn vector_test() -> bool {
    option_env!("GULTALL_M16_VECTOR_TEST") == Some("1")
}

/// Fail the extra fixture keyboard after worker funding and vector reservation.
pub fn input_registration_failure(
    function: crate::pci::Function,
    pointer: bool,
    number: u64,
) -> Result<(), gultall_core::Error> {
    if vector_test() && !pointer && number == 2 {
        crate::log!("M16 input registration fault PCI={:06x}\n", function.0);
        return Err(gultall_core::Error::Exhausted);
    }
    Ok(())
}

/// Fail a single named funding/publication boundary before userspace runs.
/// Keep the stage opaque so coverage images retain the same code/data layout.
#[inline(never)]
pub fn bootstrap_failure(site: u8) -> Result<(), gultall_core::Error> {
    let Some(bytes) = core::hint::black_box(option_env!("GULTALL_M16_BOOT_FAIL")) else {
        return Ok(());
    };
    let bytes = bytes.as_bytes();
    if bytes.len() == 2
        && bytes.iter().all(u8::is_ascii_digit)
        && (bytes[0] - b'0') * 10 + bytes[1] - b'0' == site
    {
        crate::log!("GRAPHICS bootstrap fault site={}\n", site);
        return Err(gultall_core::Error::Exhausted);
    }
    Ok(())
}

pub fn pause(stage: u64) {
    if ARMED.fetch_and(!stage, Ordering::AcqRel) & stage == 0 {
        return;
    }
    REACHED.fetch_or(stage, Ordering::Release);
    crate::log!("M16 diagnostic paused stage={}\n", stage);
    let deadline = process::now() + 15_000_000_000;
    while RESUME.load(Ordering::Acquire) & stage == 0 {
        assert!(process::now() < deadline, "M16 diagnostic barrier timeout");
        core::hint::spin_loop();
    }
}
pub fn display_changed(device: u32) -> bool {
    DISPLAY.load(Ordering::Acquire) == u64::from(device) + 1
}
pub fn present_submitted(device: u32) {
    if MEASURE_PRESENT.swap(false, Ordering::AcqRel) {
        crate::log!(
            "M17 DMA in-flight PCI={:06x} free-frames={} live-slots={}\n",
            device,
            memory::free_count(),
            crate::heap::counts().1,
        );
    }
    let key = u64::from(device) + 1;
    if DISPLAY_ON_PRESENT
        .compare_exchange(
            key | SKIP_INITIAL_FRAME,
            key,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
    {
        return;
    }
    if DISPLAY_ON_PRESENT
        .compare_exchange(key, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        DISPLAY.store(key, Ordering::Release);
    }
}
pub fn ack_display(device: u32) {
    let _ = DISPLAY.compare_exchange(
        u64::from(device) + 1,
        0,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
}
pub fn fault(device: u32) -> u64 {
    if TARGET.load(Ordering::Acquire) == u64::from(device) {
        FAULT.load(Ordering::Acquire)
    } else {
        0
    }
}
const REVOKE_PROBE: bool = option_env!("GULTALL_M36J_REVOKE_PROBE").is_some();
static WRITER_ROOT: AtomicU64 = AtomicU64::new(0);
static REVOKE_STAGE: AtomicU64 = AtomicU64::new(0);

/// The target CPU is warming an actual writer mapping in this root. The
/// diagnostic deliberately keeps that root active until service_tlb can flush it.
fn await_writer_shootdown(task: &Task) -> Result<u64, i64> {
    let _guard = crate::sync::PreemptGuard::new();
    assert_eq!(crate::arch::cpu().index, 1);
    WRITER_ROOT.store(task.space.cr3().value(), Ordering::Release);
    REVOKE_STAGE.store(1, Ordering::Release);
    let deadline = process::now() + 5_000_000_000;
    while REVOKE_STAGE.load(Ordering::Acquire) != 4 {
        assert!(
            process::now() < deadline,
            "surface seal failed to send a remote shootdown"
        );
        core::hint::spin_loop();
    }
    Ok(0)
}

pub(crate) fn before_tlb_ack(cpu: usize, root: u64) {
    if !REVOKE_PROBE || cpu != 1 || root != WRITER_ROOT.load(Ordering::Acquire) {
        return;
    }
    if REVOKE_STAGE
        .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    crate::log!("M36j holding a remote writer TLB acknowledgement\n");
    let start = process::now();
    while process::now() - start < 850_000_000 {
        core::hint::spin_loop();
    }
    assert_eq!(
        REVOKE_STAGE.load(Ordering::Acquire),
        3,
        "writer root did not reenter"
    );
    REVOKE_STAGE.store(4, Ordering::Release);
}

fn revoke_probe_syscall(task: &Task, op: u64, a: u64) -> Result<u64, i64> {
    match op {
        14 if a <= 2 && a < crate::arch::CPU_COUNT.load(Ordering::Acquire) => {
            {
                let _guard = crate::sync::PreemptGuard::new();
                task.target.store(a, Ordering::Relaxed);
                // SAFETY: this is the current task and the selected CPU is online.
                // The outermost guard services the deferred migration on drop.
                unsafe { core::arch::asm!("int 0x41") };
            }
            let _guard = crate::sync::PreemptGuard::new();
            Ok(crate::arch::cpu().index as u64)
        }
        15 => await_writer_shootdown(task),
        16 => Ok(REVOKE_STAGE.load(Ordering::Acquire)),
        17 => {
            let switches;
            {
                let _guard = crate::sync::PreemptGuard::new();
                let cpu = crate::arch::cpu();
                assert_eq!(cpu.index, 2);
                switches = cpu.switches.load(Ordering::Relaxed);
                task.target.store(2, Ordering::Relaxed);
                // SAFETY: regular scheduler entry. It loads the boot root
                // before dispatch and flushes the selected user's root again.
                // The diagnostic avoids taking this space's held VM lock.
                unsafe { core::arch::asm!("int 0x41") };
            }
            let _guard = crate::sync::PreemptGuard::new();
            let cpu = crate::arch::cpu();
            assert_eq!(cpu.index, 2);
            assert_eq!(
                cpu.active_root.load(Ordering::Acquire),
                WRITER_ROOT.load(Ordering::Acquire)
            );
            assert!(cpu.switches.load(Ordering::Relaxed) > switches);
            assert_eq!(REVOKE_STAGE.load(Ordering::Acquire), 2);
            REVOKE_STAGE.store(3, Ordering::Release);
            crate::log!(
                "M36j writer root switched away and reentered before TLB acknowledgement\n"
            );
            Ok(0)
        }
        18 => {
            let mut byte = [0];
            // SAFETY: the VM copy validates the user address after seal returned.
            assert!(unsafe { task.space.copy_user(a, &mut byte) }.is_err());
            Ok(0)
        }
        _ => Err(-22),
    }
}

pub fn syscall(t: &Task, op: u64, a: u64, b: u64) -> Result<u64, i64> {
    match op {
        0 => Ok(memory::free_count()),
        1 if a & !(POINTER | UPLOAD | RETIRE | COPY) == 0 => {
            REACHED.store(0, Ordering::Relaxed);
            RESUME.store(0, Ordering::Relaxed);
            ARMED.store(a, Ordering::Release);
            Ok(0)
        }
        2 => Ok(REACHED.load(Ordering::Acquire)),
        3 => {
            RESUME.fetch_or(a, Ordering::Release);
            Ok(0)
        }
        4 if a <= u32::MAX.into() => {
            DISPLAY.store(a + 1, Ordering::Release);
            Ok(0)
        }
        5 if a <= u32::MAX.into() && b <= 2 => {
            FAULT.store(b, Ordering::Relaxed);
            TARGET.store(a, Ordering::Release);
            Ok(0)
        }
        6 => Ok(t.space.vm_waiter_count() as u64),
        7 if a <= u32::MAX.into() => {
            DISPLAY_ON_PRESENT.store((a + 1) | SKIP_INITIAL_FRAME, Ordering::Release);
            Ok(0)
        }
        8 => {
            // Init calls this before it binds input or starts any service. On
            // fault boots the omitted GPU has no runnable worker or DMA.
            if option_env!("GULTALL_M16_BOOT_FAIL").is_some() {
                crate::task::drain_retirement();
                let (frames, slots) = (memory::free_count(), crate::heap::counts().1);
                crate::log!(
                    "GRAPHICS bootstrap free-frames={} live-slots={}\n",
                    frames,
                    slots
                );
            }
            Ok(0)
        }
        9 => {
            crate::task::drain_retirement();
            Ok(0)
        }
        10 if a == 0 && b == 0 => {
            MEASURE_PRESENT.store(true, Ordering::Release);
            Ok(0)
        }
        11 | 12
            if matches!(
                (
                    option_env!("GULTALL_M36J_RENDER_PIN"),
                    option_env!("GULTALL_M36J_SESSION_PIN")
                ),
                (Some("1"), _) | (_, Some("1"))
            ) =>
        {
            memory::surface::render_probe::inspect(&t.space, a, b, op == 11)
        }
        13 if matches!(
            (
                option_env!("GULTALL_M36J_RENDER_PIN"),
                option_env!("GULTALL_M36J_SESSION_PIN")
            ),
            (Some("1"), _) | (_, Some("1"))
        ) =>
        {
            Ok(memory::surface::render_probe::returned())
        }
        14..=18 if REVOKE_PROBE => revoke_probe_syscall(t, op, a),
        _ => Err(-22),
    }
}
