//! UTC is projected from one synchronized anchor. CMOS selector and data
//! accesses start on the BSP and are serialized by RTC on the running system.
use crate::{arch, clock, sync::Lock};
use core::sync::atomic::{AtomicU8, Ordering};
static CENTURY: AtomicU8 = AtomicU8::new(0);
static ANCHOR: Lock<Option<(u64, u64)>> = Lock::new(None);
#[cfg(not(feature = "qualification"))]
static RTC: Lock<()> = Lock::new(());
#[cfg(not(feature = "qualification"))]
const UIP: u8 = 0x80;
#[cfg(not(feature = "qualification"))]
const SET: u8 = 0x80;
pub fn century_register(register: u8) {
    CENTURY.store(register, Ordering::Relaxed);
}
fn read(register: u8) -> u8 {
    // The BSP owns CMOS at boot. At runtime RTC excludes other accesses.
    // Preserve the NMI mask and selected CMOS register.
    let old = arch::inb(0x70);
    arch::outb(0x70, (old & 0x80) | register);
    let value = arch::inb(0x71);
    arch::outb(0x70, old);
    value
}
#[cfg(not(feature = "qualification"))]
fn write(register: u8, value: u8) {
    let old = arch::inb(0x70);
    arch::outb(0x70, (old & 0x80) | register);
    arch::outb(0x71, value);
    arch::outb(0x70, old);
}
fn sample() -> Option<[u8; 9]> {
    if read(0x0a) & 0x80 != 0 {
        return None;
    }
    let c = CENTURY.load(Ordering::Relaxed);
    if c == 0 || c >= 0x80 {
        return None;
    }
    let values = [
        read(0),
        read(2),
        read(4),
        read(7),
        read(8),
        read(9),
        read(c),
        read(0x0b),
        read(0x0d),
    ];
    if read(0x0a) & 0x80 != 0 {
        return None;
    }
    Some(values)
}
pub fn init() {
    #[cfg(not(feature = "qualification"))]
    if CENTURY.load(Ordering::Relaxed) == 0 && crate::pci::virtualbox() {
        // VirtualBox omits the FADT field, but its MC146818 supplies 0x32.
        century_register(0x32);
    }
    // Bounded retries prevent broken/UIP-stuck hardware from hanging boot.
    // Two identical complete samples reject rollover/format changes.
    let mut value = None;
    for _ in 0..10000 {
        if let Some(a) = sample()
            && Some(a) == sample()
        {
            value = gultall_core::civil::rtc_epoch(a);
            break;
        }
    }
    if let Some(seconds) = value
        && let Ok(ns) = clock::monotonic_ns()
    {
        *ANCHOR.lock() = Some((seconds, ns));
        crate::klog::public!("WALL_CLOCK UTC seconds={} source=CMOS", seconds);
    } else {
        crate::klog::public!("WALL_CLOCK unavailable: invalid RTC/century/monotonic source");
    }
}
/// Seconds since Unix epoch, or ENODATA/overflow. Monotonic deadlines are separate.
pub fn now() -> Result<u64, i64> {
    sample_time()?.1
}

/// Sample UTC and monotonic time under the same anchor epoch, including for crash records.
pub(crate) fn sample_time() -> Result<(u64, Result<u64, i64>), i64> {
    let anchor = ANCHOR.lock();
    let monotonic = clock::monotonic_ns().map_err(|_| -75)?;
    Ok((monotonic, project(*anchor, monotonic)))
}

fn project(anchor: Option<(u64, u64)>, monotonic: u64) -> Result<u64, i64> {
    let (base, sampled) = anchor.ok_or(-61)?;
    let elapsed = monotonic.checked_sub(sampled).ok_or(-75)?;
    base.checked_add(elapsed / 1_000_000_000)
        .filter(|n| *n <= i64::MAX as u64)
        .ok_or(-75)
}

/// The installed account service admits one authenticated update. Publish
/// the new anchor only after verifying the RTC write. No device wait occurs
/// in the IRQ-masked transaction. EAGAIN means no writes were issued.
#[cfg(not(feature = "qualification"))]
pub(crate) fn set(seconds: u64) -> Result<(), i64> {
    use gultall_core::civil::rtc_fields;
    // Validate the epoch outside the locks. Firmware selects the encoding.
    let _ = rtc_fields(seconds, 6).ok_or(-34)?;
    let century = CENTURY.load(Ordering::Relaxed);
    if century <= 0x0d || century >= 0x80 {
        return Err(-95);
    }
    let registers = [0, 2, 4, 6, 7, 8, 9, century];
    let rtc = RTC.lock();
    let mode = read(0x0b);
    if read(0x0d) & 0x80 == 0 || mode & SET != 0 {
        return Err(-95);
    }
    if read(0x0a) & UIP != 0 {
        return Err(-11);
    }
    let requested = rtc_fields(seconds, mode).ok_or(-34)?;
    // Readback occurs while the update cycle is frozen. Register B's original
    // format and interrupt enables are restored on every path after SET.
    write(0x0b, mode | SET);
    if read(0x0b) != (mode | SET) || read(0x0a) & UIP != 0 {
        write(0x0b, mode);
        return Err(if read(0x0b) == mode { -11 } else { -117 });
    }
    let original = registers.map(read);
    let write_fields = |values: [u8; 8]| {
        for (register, value) in registers.into_iter().zip(values) {
            write(register, value);
        }
        registers.map(read) == values
    };
    if !write_fields(requested) {
        let restored = write_fields(original);
        write(0x0b, mode);
        return Err(if restored && read(0x0b) == mode {
            -5
        } else {
            -117
        });
    }
    let mut anchor = ANCHOR.lock();
    let Ok(sampled) = clock::monotonic_ns() else {
        let restored = write_fields(original);
        write(0x0b, mode);
        return Err(if restored && read(0x0b) == mode {
            -75
        } else {
            -117
        });
    };
    write(0x0b, mode);
    if read(0x0b) != mode {
        return Err(-117);
    }
    *anchor = Some((seconds, sampled));
    drop(anchor);
    drop(rtc);
    crate::klog::public!("WALL_CLOCK UTC set seconds={} source=CMOS", seconds);
    Ok(())
}
