//! Hardware-discovered AMD MP1 BIOS-to-SMU mailbox over root-complex SMN
//! (PCI 00:00.0 offset 0xb8/0xbc). Serialized with PCI config accesses and
//! gated on the physical FACS Global Lock in `amd_psr_smu.h`.
use super::{Function, ecam};
use core::{
    ptr,
    sync::atomic::{AtomicU64, Ordering},
};

const SELECTOR: u64 = 0xb8;
const DATA: u64 = 0xbc;
static BASE: AtomicU64 = AtomicU64::new(0);
static MAPPED: AtomicU64 = AtomicU64::new(0);

/// Discover an AMD Zen Host Bridge at segment 0, 00:00.0 and pin its ECAM
/// base for mediated MP1 SMU mailbox access without table fingerprints.
pub(super) fn configure() {
    let Some(ecam) = ecam::root() else {
        return;
    };
    let root = Function(0);
    let Some(id) = root.legacy_read(0) else {
        return;
    };
    if ecam.len < gultall_core::PAGE
        || ecam.mapped == 0
        || (id & 0xffff) != 0x1022
        || root.read(8) >> 16 != 0x0600
    {
        return;
    }
    let mapped = ecam.mapped;
    // SAFETY: the mapper has pinned a page-aligned, uncached PCI aperture.
    // Verify that ECAM identifies the same host bridge as mechanism #1.
    if unsafe { (mapped as *const u32).read_volatile() } != id {
        return;
    }
    BASE.store(ecam.base, Ordering::Relaxed);
    MAPPED.store(mapped, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
extern "C" fn gultall_aml_amd_psr_smu_base() -> u64 {
    BASE.load(Ordering::Relaxed)
}

/// Issue one approved selector/data exchange. The serialized C interpreter
/// supplies the selector and data after validating the complete field access
/// under the physical FACS lock.
#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_aml_amd_psr_smu_transfer(
    index: u32,
    write: u8,
    value: *mut u32,
) -> u8 {
    let mapped = MAPPED.load(Ordering::Relaxed);
    if mapped == 0 {
        return 0;
    }
    crate::pci::with_config_access(|| {
        // SAFETY: the exact two registers are inside the pinned uncached root
        // page. The C caller holds the firmware lock and passes a live scalar.
        unsafe {
            ptr::write_volatile((mapped + SELECTOR) as *mut u32, index);
            if write != 0 {
                ptr::write_volatile((mapped + DATA) as *mut u32, value.read());
            } else {
                value.write(ptr::read_volatile((mapped + DATA) as *const u32));
            }
        }
    });
    1
}
