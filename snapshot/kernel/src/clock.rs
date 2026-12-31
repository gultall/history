//! Clock-source boundary. Civil time, deadlines and alarm delivery are consumers
//! of elapsed time; they must not infer properties from a counter instruction.
use crate::{arch, memory};
use core::sync::atomic::{AtomicU64, Ordering};
use gultall_core::Error;

#[derive(Clone, Copy)]
pub struct Properties {
    pub monotonic: bool,
    pub stable_rate: bool,
    pub shared_epoch: bool,
    pub resolution_ns: u64,
}
#[derive(Clone, Copy)]
pub enum Source {
    Hpet,
    AcpiPm,
    Tsc,
}
impl Source {
    pub fn properties(self) -> Properties {
        match self {
            Self::AcpiPm => Properties {
                monotonic: true,
                stable_rate: true,
                shared_epoch: true,
                resolution_ns: 280,
            },
            Self::Hpet => Properties {
                monotonic: true,
                stable_rate: true,
                shared_epoch: true,
                resolution_ns: PERIOD.load(Ordering::Relaxed).div_ceil(1_000_000),
            },
            // Invariant rate does not establish a shared SMP epoch. TSC remains
            // a local candidate until platform qualification establishes that.
            Self::Tsc => Properties {
                monotonic: true,
                stable_rate: core::arch::x86_64::__cpuid(0x80000000).eax >= 0x80000007
                    && core::arch::x86_64::__cpuid(0x80000007).edx & (1 << 8) != 0,
                shared_epoch: false,
                resolution_ns: 1_000_000_000u64.div_ceil(TSC_HZ.load(Ordering::Relaxed).max(1)),
            },
        }
    }
    fn counter(self) -> u64 {
        match self {
            Self::AcpiPm => unreachable!("PM conversion owns serialized sampling"),
            Self::Hpet => {
                // SAFETY: init mapped and validated a 64-bit HPET counter; the
                // immutable mapping lives until reboot, no counter reset occurs.
                unsafe { ((BASE.load(Ordering::Acquire) + 0xf0) as *const u64).read_volatile() }
            }
            Self::Tsc => arch::tsc(),
        }
    }
}
static TSC_HZ: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "m44c-attribution")]
pub(crate) fn calibrated_tsc_hz() -> Option<u64> {
    let hz = TSC_HZ.load(Ordering::Acquire);
    (hz != 0).then_some(hz)
}
static TSC_EPOCH: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);
static PERIOD: AtomicU64 = AtomicU64::new(0);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
/// Boot-only registration of the ACPI-described HPET. A 32-bit counter needs
/// wrap maintenance; this initial backend explicitly rejects it rather than
/// fabricating a shared monotonic epoch. Other sources can satisfy this contract.
pub fn register_hpet(pa: u64) -> Result<(), Error> {
    if pa & 7 != 0 || BASE.load(Ordering::Relaxed) != 0 {
        return Err(Error::Invalid);
    }
    let va = memory::device_map(pa, 0x100)?;
    // SAFETY: validated UC aperture, BSP owns initialization before AP startup.
    unsafe {
        let cap = (va as *const u64).read_volatile();
        let period = cap >> 32;
        if cap & (1 << 13) == 0 || period == 0 || period > 100_000_000 {
            return Err(Error::Unsupported);
        }
        let config = (va + 0x10) as *mut u64;
        config.write_volatile(config.read_volatile() | 1);
        PERIOD.store(period, Ordering::Relaxed);
        EPOCH.store(
            ((va + 0xf0) as *const u64).read_volatile(),
            Ordering::Relaxed,
        );
        BASE.store(va, Ordering::Release);
    }
    let p = Source::Hpet.properties();
    crate::klog::public!(
        "CLOCK source=HPET monotonic={} stable-rate={} shared-epoch={} resolution-ns={}",
        p.monotonic,
        p.stable_rate,
        p.shared_epoch,
        p.resolution_ns
    );
    Ok(())
}
/// Callers specify semantic requirements, not a hardware device name. The
/// shared-epoch requirement is mandatory for timestamps compared across CPUs.
#[derive(Clone, Copy)]
pub struct Requirements {
    pub monotonic: bool,
    pub stable_rate: bool,
    pub shared_epoch: bool,
}
#[derive(Clone, Copy)]
pub struct Clock {
    source: Source,
}
impl Clock {
    pub fn properties(self) -> Properties {
        self.source.properties()
    }
    /// A source without shared_epoch is suitable only for CPU-local elapsed
    /// measurements with migration excluded. The shared clock permits migration.
    pub fn now_ns(self) -> Result<u64, Error> {
        if matches!(self.source, Source::AcpiPm) {
            return crate::pm_timer::now_ns();
        }
        let ticks = self.source.counter();
        let ns = match self.source {
            Source::AcpiPm => unreachable!(),
            Source::Hpet => {
                u128::from(
                    ticks
                        .checked_sub(EPOCH.load(Ordering::Relaxed))
                        .ok_or(Error::Invalid)?,
                ) * u128::from(PERIOD.load(Ordering::Relaxed))
                    / 1_000_000
            }
            Source::Tsc => {
                u128::from(
                    ticks
                        .checked_sub(TSC_EPOCH.load(Ordering::Relaxed))
                        .ok_or(Error::Invalid)?,
                ) * 1_000_000_000
                    / u128::from(TSC_HZ.load(Ordering::Relaxed))
            }
        };
        u64::try_from(ns).map_err(|_| Error::Unsupported)
    }
}
pub fn request(requirements: Requirements) -> Result<Clock, Error> {
    for source in [Source::AcpiPm, Source::Tsc, Source::Hpet] {
        let available = match source {
            Source::AcpiPm => crate::pm_timer::available(),
            Source::Hpet => BASE.load(Ordering::Acquire) != 0,
            Source::Tsc => TSC_HZ.load(Ordering::Acquire) != 0,
        };
        if !available {
            continue;
        }
        let p = source.properties();
        if (!requirements.monotonic || p.monotonic)
            && (!requirements.stable_rate || p.stable_rate)
            && (!requirements.shared_epoch || p.shared_epoch)
        {
            return Ok(Clock { source });
        }
    }
    Err(Error::Unsupported)
}
/// BSP calibration using the already-supported PIT reference. No TSC frequency
/// is inferred from CPU brand or current core frequency. SMP epoch validation
/// is separate; calibration alone does not make TSC a shared clock.
pub fn calibrate_tsc() {
    if core::arch::x86_64::__cpuid(1).edx & (1 << 4) == 0 {
        crate::klog::public!("CLOCK TSC calibration unavailable: no TSC");
        return;
    }
    let old = arch::inb(0x61);
    arch::outb(0x61, old & !3);
    arch::outb(0x43, 0xb0);
    let count = 59659u16;
    arch::outb(0x42, count as u8);
    arch::outb(0x42, (count >> 8) as u8);
    let start = arch::tsc();
    arch::outb(0x61, (old & !2) | 1);
    let mut done = false;
    for _ in 0..20_000_000 {
        if arch::inb(0x61) & 0x20 != 0 {
            done = true;
            break;
        }
        core::hint::spin_loop();
    }
    let end = arch::tsc();
    arch::outb(0x61, old);
    if !done || end <= start {
        crate::klog::public!("CLOCK TSC calibration failed: no usable PIT measurement");
        return;
    }
    let hz = (u128::from(end - start) * 1_193_182 / u128::from(count)) as u64;
    if hz == 0 {
        crate::klog::public!("CLOCK TSC calibration failed: zero measured frequency");
        return;
    }
    TSC_EPOCH.store(start, Ordering::Relaxed);
    TSC_HZ.store(hz, Ordering::Release);
    let p = Source::Tsc.properties();
    crate::klog::public!(
        "CLOCK source=TSC hz={} calibration-reference=PIT stable-rate={} shared-epoch={}",
        hz,
        p.stable_rate,
        p.shared_epoch
    );
}

const BOOT_REQUIREMENTS: Requirements = Requirements {
    monotonic: true,
    stable_rate: true,
    shared_epoch: true,
};

pub(crate) fn report_boot_selection() {
    let Ok(clock) = request(BOOT_REQUIREMENTS) else {
        crate::klog::public!("CLOCK no shared monotonic source available");
        return;
    };
    let (source, reason) = match clock.source {
        Source::AcpiPm => ("ACPI_PM", "preferred shared clock"),
        Source::Hpet => ("HPET", "fallback, ACPI PM timer unavailable"),
        Source::Tsc => ("TSC", "shared clock"),
    };
    crate::klog::public!(
        "CLOCK selected={source} resolution-ns={} ({reason})",
        clock.properties().resolution_ns
    );
}
/// Common elapsed nanoseconds, non-decreasing across CPUs; equal timestamps are
/// permitted. Atomic max orders overlapping samples, not an unreliable source.
pub fn monotonic_ns() -> Result<u64, Error> {
    let clock = request(BOOT_REQUIREMENTS)?;
    debug_assert!(clock.properties().shared_epoch);
    let ns = clock.now_ns()?;
    Ok(LAST.fetch_max(ns, Ordering::AcqRel).max(ns))
}
