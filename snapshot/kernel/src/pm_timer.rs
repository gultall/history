//! ACPI PM timer: one platform counter and epoch, independent of CPU/TSC/HPET.
//! The bootstrap CPU's periodic APIC tick maintains wraps, even with no
//! runnable user tasks. Sampling must occur within half a wrap (at least
//! 2.34 seconds). The bootstrap CPU stays online and ticks every nominal
//! 10 milliseconds. Boot paths sample explicitly before that tick is available.
use crate::{arch, sync::Lock};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_core::{
    Error,
    counter::{Counter, verified_sample},
};
struct State {
    port: u16,
    counter: Counter,
    mask: u32,
    failed: bool,
}
static STATE: Lock<Option<State>> = Lock::new(None);
static AVAILABLE: AtomicBool = AtomicBool::new(false);
/// BSP-only registration before wall-clock anchoring. Supports the target's
/// system-I/O timer. Unsupported GAS spaces are explicit, never truncated.
pub fn register(fadt: &[u8]) -> Result<(), Error> {
    let (port, mask) = gultall_core::acpi::pm_timer(fadt)?;
    let first = arch::inl(port) & mask;
    let mut advanced = false;
    for _ in 0..100_000 {
        let next = arch::inl(port) & mask;
        if next != first {
            advanced = true;
            break;
        }
        core::hint::spin_loop();
    }
    if !advanced {
        return Err(Error::Timeout);
    }
    let baseline = verified_sample(mask, 8, || arch::inl(port))?;
    *STATE.lock() = Some(State {
        port,
        counter: Counter::new(mask, baseline),
        mask,
        failed: false,
    });
    AVAILABLE.store(true, Ordering::Release);
    crate::system_reports::platform::port(port, 4, "acpi-pm-timer");
    crate::klog::public!(
        "CLOCK source=ACPI_PM port={:#x} bits={} hz=3579545 shared-epoch=true",
        port,
        if mask == u32::MAX { 32 } else { 24 }
    );
    Ok(())
}
pub fn available() -> bool {
    AVAILABLE.load(Ordering::Acquire)
}
pub fn now_ns() -> Result<u64, Error> {
    let mut state = STATE.lock();
    let s = state.as_mut().ok_or(Error::Unsupported)?;
    if s.failed {
        return Err(Error::Invalid);
    }
    // Some chipsets expose non-atomic multi-bit changes. Accept the middle of
    // three modularly ordered reads; bounded retries reject broken reads
    // without failing across counter wraps or host/vCPU scheduling delays.
    let value = verified_sample(s.mask, 8, || arch::inl(s.port))?;
    let ticks = match s.counter.sample(value) {
        Ok(t) => t,
        Err(e) => {
            s.failed = true;
            return Err(e);
        }
    };
    u64::try_from(u128::from(ticks) * 1_000_000_000 / 3_579_545).map_err(|_| Error::Unsupported)
}
/// IRQ-safe, bounded maintenance; no logging, allocation or subscriber work.
pub fn tick() {
    if available() {
        let _ = now_ns();
    }
}
