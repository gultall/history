//! Checked modern PCI capabilities shared by virtio drivers.
use crate::{
    memory::dma_page::DmaPage,
    pci::{Function, Region},
    sync::Lock,
};
use gultall_core::Error;

/// Negotiate guest-physical DMA for an emulated modern VirtIO function.
/// Without ACCESS_PLATFORM the device uses the guest's physical addresses.
/// This contract is per function, independent of the emulated PCI bridge
/// and of translation configured for other PCI requesters.
///
/// The caller owns the reset function, has acknowledged it as the driver,
/// and keeps queues and bus mastering disabled until preparation succeeds.
/// The callback selects the low-word features the class driver implements.
pub(crate) fn negotiate_direct_dma(
    function: Function,
    common: Region,
    choose_features: impl FnOnce(u32) -> Result<u32, Error>,
) -> Result<u32, Error> {
    const VERSION_1: u32 = 1; // Feature 32, in the high feature word.
    const ACCESS_PLATFORM: u32 = 1 << 1;

    if function.word(4) & 4 != 0 {
        return Err(Error::Invalid);
    }
    if core::arch::x86_64::__cpuid(1).ecx & (1 << 31) == 0 {
        crate::klog::public!(
            "VirtIO PCI {:06x}: guest-physical DMA requires a virtual platform",
            function.0
        );
        return Err(Error::Unsupported);
    }
    common.w32(0, 1);
    let high = common.r32(4);
    if high & (VERSION_1 | ACCESS_PLATFORM) != VERSION_1 {
        crate::klog::public!(
            "VirtIO PCI {:06x}: guest-physical DMA requires VERSION_1 without ACCESS_PLATFORM (offered high features {high:#x})",
            function.0
        );
        return Err(Error::Unsupported);
    }

    common.w32(0, 0);
    let features = choose_features(common.r32(4))?;
    common.w32(8, 0);
    common.w32(12, features);
    common.w32(8, 1);
    common.w32(12, VERSION_1);
    common.w8(20, 11); // ACKNOWLEDGE | DRIVER | FEATURES_OK
    if common.r8(20) & 8 == 0 {
        return Err(Error::Unsupported);
    }
    Ok(features)
}

/// Program the selected split queue before enabling it. Virtio 1.2 §4.1.3.1
/// requires aligned 32-bit common-config accesses, low half before high half.
pub fn enable_split_queue(
    common: Region,
    descriptors: &DmaPage,
    driver: &DmaPage,
    device: &DmaPage,
) {
    enable_mapped_split_queue(
        common,
        [descriptors, driver, device].map(|f| f.physical().value()),
    );
}

/// The caller owns the DMA mappings at these device-visible addresses until
/// completion of queue reset. The selected queue is disabled on entry.
pub fn enable_mapped_split_queue(common: Region, addresses: [u64; 3]) {
    for (offset, address) in [32, 40, 48].into_iter().zip(addresses) {
        common.w32(offset, address as u32);
        common.w32(offset + 4, (address >> 32) as u32);
    }
    common.w16(28, 1);
}

#[derive(Clone, Copy)]
pub struct Pci {
    pub common: Region,
    pub config: Region,
    pub notify: Region,
    pub msix: Region,
    pub notify_multiplier: u32,
    pub msix_cap: u16,
}

const FIRST_VECTOR: usize = 67;

/// Change the first MSI-X entry of a configured virtio function and publish
/// the programmed mask state to the interrupt report.
pub(crate) fn queue_interrupt_mask(table: Region, vector: usize, masked: bool) {
    crate::system_reports::platform::program_msix_mask(vector, masked, || {
        table.w32(12, u32::from(masked));
    });
}
// Bounded by the x86 IDT. Published routes are permanent for this boot.
static VECTORS: Lock<[bool; 255 - FIRST_VECTOR]> = Lock::new([false; 255 - FIRST_VECTOR]);

/// Exclusive claim on a vector with no published IRQ route.
pub struct Vector(usize);
impl Vector {
    pub fn reserve() -> Result<Self, Error> {
        let mut pool = VECTORS.lock();
        #[cfg(feature = "graphics-tests")]
        let pool = if crate::graphics_tests::vector_test() {
            &mut pool[..4]
        } else {
            &mut pool[..]
        };
        let slot = pool
            .iter_mut()
            .position(|used| !*used)
            .ok_or(Error::Exhausted)?;
        pool[slot] = true;
        Ok(Self(slot))
    }

    /// Commit to infallible route publication. The vector stays pinned.
    pub fn publish(self) -> usize {
        let vector = self.number();
        core::mem::forget(self);
        vector
    }

    pub fn number(&self) -> usize {
        FIRST_VECTOR + self.0
    }
}
impl Drop for Vector {
    fn drop(&mut self) {
        VECTORS.lock()[self.0] = false;
    }
}

fn cap_region(
    f: Function,
    bars: &[crate::pci::Bar; 6],
    at: u16,
    min: u64,
) -> Result<Region, Error> {
    let bar = f.byte(at + 4) as usize;
    let offset = u64::from(f.read(at + 8));
    let len = u64::from(f.read(at + 12));
    if bar >= 6 || len < min {
        return Err(Error::Invalid);
    }
    bars[bar].region(offset, len)
}
pub fn discover(f: Function, config_bytes: u64) -> Result<Pci, Error> {
    if f.byte(14) & 0x7f != 0 || f.word(6) & 0x10 == 0 {
        return Err(Error::Unsupported);
    }
    let bars = f.bars()?;
    let (mut common, mut config, mut notify, mut msix) = (None, None, None, None);
    let mut notify_multiplier = 0u32;
    let mut msix_cap = 0;
    let mut at = f.byte(0x34) as u16;
    let mut visited = [false; 256];
    while at != 0 {
        if !(0x40..=0xfc).contains(&at) || at & 3 != 0 || visited[at as usize] {
            return Err(Error::Invalid);
        }
        visited[at as usize] = true;
        match f.byte(at) {
            9 => {
                let len = f.byte(at + 2) as u16;
                if len < 16 || at + len > 256 {
                    return Err(Error::Invalid);
                }
                match f.byte(at + 3) {
                    1 => {
                        if common.is_some() {
                            return Err(Error::Invalid);
                        }
                        common = Some(cap_region(f, &bars, at, 56)?);
                    }
                    2 => {
                        if len < 20 || notify.is_some() {
                            return Err(Error::Invalid);
                        }
                        notify = Some(cap_region(f, &bars, at, 2)?);
                        notify_multiplier = f.read(at + 16);
                    }
                    4 => {
                        if config.is_some() {
                            return Err(Error::Invalid);
                        }
                        config = Some(cap_region(f, &bars, at, config_bytes)?);
                    }
                    _ => {}
                }
            }
            0x11 => {
                if at > 0xf4 || msix.is_some() {
                    return Err(Error::Invalid);
                }
                let table = f.read(at + 4);
                let pba = f.read(at + 8);
                let entries = u64::from((f.word(at + 2) & 0x7ff) + 1);
                let bar = (table & 7) as usize;
                let pb = (pba & 7) as usize;
                if bar >= 6 || pb >= 6 {
                    return Err(Error::Invalid);
                }
                // Validate/map the full hardware table and pending-bit array.
                msix = Some(bars[bar].region(u64::from(table & !7), entries * 16)?);
                bars[pb].region(u64::from(pba & !7), entries.div_ceil(64) * 8)?;
                msix_cap = at;
            }
            _ => {}
        }
        at = f.byte(at + 1) as u16;
    }
    let common = common.ok_or(Error::Unsupported)?;
    if !common.base.is_multiple_of(4) {
        return Err(Error::Invalid);
    }
    let config = config.ok_or(Error::Unsupported)?;
    let notify = notify.ok_or(Error::Unsupported)?;
    if notify.base & 1 != 0 {
        return Err(Error::Invalid);
    }
    let msix = msix.ok_or(Error::Unsupported)?;
    Ok(Pci {
        common,
        config,
        notify,
        msix,
        notify_multiplier,
        msix_cap,
    })
}
