//! ACPI 6.5 §5.2.10.1 hardware Global Lock for scoped AML operations.
//! The AML owner polls the latched PM1 release event with SCI masked.
use crate::{acpi_events, arch, boot, clock, memory, sync::Lock};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use gultall_core::acpi::{
    facs_address, facs_layout, global_lock_acquire, global_lock_release, retained_range,
};

const GBL_STS: u16 = 1 << 5;
const GBL_EN: u16 = 1 << 5;
const GBL_RLS: u16 = 1 << 2;
const SLP_EN: u16 = 1 << 13;
const SCI_EN: u16 = 1;
const MAX_NS: u64 = 250_000_000;
const AE_SUPPORT: u32 = 0x0f;
const AE_TIME: u32 = 0x11;
const AE_NOT_ACQUIRED: u32 = 0x14;

#[derive(Clone, Copy)]
struct Hardware {
    word: u64,
    status: u16,
    control: u16,
}

static HARDWARE: Lock<Option<Hardware>> = Lock::new(None);
static FACS_SPAN: Lock<Option<(u64, u64)>> = Lock::new(None);
static DECLARED: AtomicBool = AtomicBool::new(false);
static REQUIRED: AtomicBool = AtomicBool::new(false);
static PSR_ACTIVE: AtomicBool = AtomicBool::new(false);
static PSR_FIXTURE: AtomicBool = AtomicBool::new(false);
static S5_FIXTURE: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static BROKEN: AtomicBool = AtomicBool::new(false);
static POISONED: AtomicBool = AtomicBool::new(false);

pub(super) fn configure() {
    fn checked(test: bool) -> Option<Hardware> {
        let (fadt, status, control) = acpi_events::global_lock_resources()?;
        let base = facs_address(fadt).ok()??;
        let layout = facs_layout(base, memory::firmware_bytes(base, 8).ok()?).ok()?;
        retained_range(
            base,
            layout.length as u64,
            boot::memory_entries().map(|entry| (entry.base, entry.len, entry.kind)),
        )
        .ok()?;
        let mapping = memory::aml_region(base, layout.length as u64, true).ok()?;
        let word = mapping.checked_add(layout.global_lock.checked_sub(base)?)?;
        if !word.is_multiple_of(align_of::<AtomicU32>() as u64) {
            return None;
        }
        if test {
            crate::klog::public!(
                "ACPI Global Lock test: FACS word at {:#x}",
                layout.global_lock
            );
        }
        Some(Hardware {
            word,
            status,
            control,
        })
    }

    let psr_test = cfg!(feature = "m27-s5-tests") && boot::flag(b"acpi-global-lock-psr-test");
    let s5_test = cfg!(feature = "m27-s5-tests") && boot::flag(b"acpi-global-lock-test");
    let test = s5_test || psr_test;
    PSR_FIXTURE.store(psr_test, Ordering::Relaxed);
    S5_FIXTURE.store(s5_test, Ordering::Relaxed);
    REQUIRED.store(s5_test, Ordering::Relaxed);
    let address = acpi_events::fadt_facs();
    DECLARED.store(!matches!(address, Ok(None)), Ordering::Relaxed);
    *FACS_SPAN.lock() = address.ok().flatten().and_then(|base| {
        let layout = facs_layout(base, memory::firmware_bytes(base, 8).ok()?).ok()?;
        Some((base, base.checked_add(layout.length as u64)?))
    });
    let hardware = checked(test);
    *HARDWARE.lock() = hardware;
    if DECLARED.load(Ordering::Relaxed) {
        let state = if hardware.is_some() {
            "available"
        } else {
            "unavailable"
        };
        crate::klog::public!("ACPI: hardware FACS Global Lock {state}");
    }
}

pub(super) fn overlaps_facs(address: u64, length: u64) -> bool {
    let Some(end) = address.checked_add(length) else {
        return true;
    };
    FACS_SPAN
        .lock()
        .is_some_and(|(base, limit)| address < limit && end > base)
}

pub(super) fn required() -> bool {
    REQUIRED.load(Ordering::Relaxed)
}

pub(super) fn available() -> bool {
    !POISONED.load(Ordering::Relaxed) && HARDWARE.lock().is_some()
}

impl Hardware {
    fn word(self) -> &'static AtomicU32 {
        // SAFETY: validated aligned field in permanently mapped writable ACPI NVS.
        // The hardware Global Lock ABI requires atomic updates by both parties.
        unsafe { AtomicU32::from_ptr(self.word as *mut u32) }
    }

    fn acquire(self, timeout_ms: u16) -> u32 {
        if arch::inw(self.control) & SCI_EN == 0 || HELD.load(Ordering::Relaxed) {
            return AE_SUPPORT;
        }
        let Ok(start) = clock::monotonic_ns() else {
            return AE_SUPPORT;
        };
        let deadline = start.saturating_add(if timeout_ms == u16::MAX {
            MAX_NS
        } else {
            (u64::from(timeout_ms) * 1_000_000).min(MAX_NS)
        });
        let expired = || {
            super::gultall_aml_expired() != 0
                || !clock::monotonic_ns().is_ok_and(|now| now < deadline)
        };
        loop {
            let old = self.word().load(Ordering::SeqCst);
            let (new, acquired) = global_lock_acquire(old);
            if self
                .word()
                .compare_exchange(old, new, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                if acquired {
                    HELD.store(true, Ordering::Relaxed);
                    trace("acquired");
                    return 0;
                }
                // Firmware owns the lock and Pending asks it to notify us on
                // release. GBL_STS latches even with SCI masked. A stale event
                // can only cause an early retry: the next CAS still checks
                // ownership. Never cancel a Pending request on timeout.
                while arch::inw(self.status) & GBL_STS == 0 {
                    if expired() {
                        trace("timed out");
                        return AE_TIME;
                    }
                    core::hint::spin_loop();
                }
                arch::outw(self.status, GBL_STS);
            }
            if expired() {
                trace("timed out");
                return AE_TIME;
            }
        }
    }

    fn release(self) -> u32 {
        if !HELD.swap(false, Ordering::Relaxed) {
            BROKEN.store(true, Ordering::Relaxed);
            return AE_NOT_ACQUIRED;
        }
        // Clear both bits based on a single atomic observation; a racing
        // firmware Pending update must be included in the notification check.
        let old = self
            .word()
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| {
                (old & 2 != 0).then(|| global_lock_release(old).0)
            });
        let Ok(old) = old else {
            BROKEN.store(true, Ordering::Relaxed);
            return AE_NOT_ACQUIRED;
        };
        if global_lock_release(old).1 {
            // Keep SCI mode and other PM1 state, and never assert SLP_EN here.
            arch::outw(self.control, (arch::inw(self.control) & !SLP_EN) | GBL_RLS);
        }
        trace("released");
        0
    }
}

fn trace(event: &str) {
    if PSR_ACTIVE.load(Ordering::Relaxed) {
        if PSR_FIXTURE.load(Ordering::Relaxed) {
            crate::klog::public!("ACPI _PSR test: hardware Global Lock {event}");
        }
    } else if S5_FIXTURE.load(Ordering::Relaxed) {
        crate::klog::public!("ACPI S5: hardware Global Lock {event}");
    }
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_hardware_lock_active() -> u8 {
    u8::from(
        super::RUNTIME.load(Ordering::Relaxed) && (DECLARED.load(Ordering::Relaxed) || required()),
    )
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_hardware_lock_acquire(timeout_ms: u16) -> u32 {
    let hardware = *HARDWARE.lock();
    let Some(hardware) = hardware else {
        return AE_SUPPORT;
    };
    if POISONED.load(Ordering::Relaxed)
        || (!super::s5_active() && !acpi_events::mask_for_global_lock(hardware.control))
        || arch::inw(hardware.status + 2) & GBL_EN != 0
    {
        return AE_SUPPORT;
    }
    hardware.acquire(timeout_ms)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_hardware_lock_release() -> u32 {
    let hardware = *HARDWARE.lock();
    hardware.map_or(AE_SUPPORT, Hardware::release)
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_psr_lock_fixture() -> u8 {
    u8::from(PSR_FIXTURE.load(Ordering::Relaxed))
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_psr_lock_begin() -> u32 {
    let Some(hardware) = *HARDWARE.lock() else {
        return AE_SUPPORT;
    };
    if POISONED.load(Ordering::Relaxed)
        || !acpi_events::mask_for_global_lock(hardware.control)
        || arch::inw(hardware.control) & SCI_EN == 0
        || arch::inw(hardware.status + 2) & GBL_EN != 0
    {
        // Poll with GBL_EN clear so a late release after timeout cannot
        // leave SCI asserted with no handler for the event.
        return AE_SUPPORT;
    }
    PSR_ACTIVE.store(true, Ordering::Relaxed);
    0
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_psr_lock_end() -> u32 {
    let status = finish().err().unwrap_or(0);
    PSR_ACTIVE.store(false, Ordering::Relaxed);
    status
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_facs_held() -> u8 {
    u8::from(HELD.load(Ordering::Relaxed) && !BROKEN.load(Ordering::Relaxed))
}

/// Valid AML unwinds its mutex ownership. Avoid leaving the firmware locked
/// if an interpreter error returns with a hardware acquisition still active.
pub(super) fn finish() -> Result<(), u32> {
    let held = HELD.load(Ordering::Relaxed);
    if held {
        gultall_aml_hardware_lock_release();
    }
    if BROKEN.swap(false, Ordering::Relaxed) || held {
        // An incomplete AML unwind could leave stale ACPICA recursion state.
        // Reject future scopes even after releasing the firmware word.
        POISONED.store(true, Ordering::Relaxed);
        return Err(AE_NOT_ACQUIRED);
    }
    Ok(())
}

pub(super) fn failed() -> bool {
    BROKEN.load(Ordering::Relaxed)
}

/// An EC transaction can run inside a LockRule field access. Reuse the
/// enclosing firmware lock in that case and release only a lock we acquired.
pub(super) fn with_ec_lock<T>(
    required: bool,
    operation: impl FnOnce() -> Result<T, gultall_core::Error>,
) -> Result<T, gultall_core::Error> {
    use gultall_core::Error;
    if !required || HELD.load(Ordering::Relaxed) {
        return operation();
    }
    match gultall_aml_hardware_lock_acquire(u16::MAX) {
        0 => {}
        AE_TIME => return Err(Error::Timeout),
        _ => return Err(Error::Unsupported),
    }
    let result = operation();
    if gultall_aml_hardware_lock_release() != 0 {
        return Err(Error::Unsupported);
    }
    result
}
