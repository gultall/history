//! Boot-validated ACPI operation regions. The runtime interpreter uses
//! pinned mappings without editing page tables.
use crate::{
    boot,
    heap::Owned,
    memory,
    pci::{self, Address, Function, ecam},
    sync::Lock,
};
#[cfg(not(feature = "qualification"))]
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_core::{Error, acpi::sleep};

mod amd_psr;
mod intel_gpio;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MmioKind {
    DebugBuffer,
    Gpio { s5_writable: bool, gpp_d: bool },
    IntelMchbar,
    AmdFch,
}

struct Mmio {
    base: u64,
    limit: u64,
    mapped: u64,
    kind: MmioKind,
    next: Option<Owned<Self>>,
}

static MMIO: Lock<Option<Owned<Mmio>>> = Lock::new(None);
#[cfg(not(feature = "qualification"))]
static VMWARE: AtomicBool = AtomicBool::new(false);
#[cfg(not(feature = "qualification"))]
static VIRTUALBOX: AtomicBool = AtomicBool::new(false);

pub(crate) fn overlaps_mmio(range: core::ops::Range<u64>) -> bool {
    let resources = MMIO.lock();
    let mut current = resources.as_deref();
    while let Some(resource) = current {
        if range.start < resource.limit && resource.base < range.end {
            return true;
        }
        current = resource.next.as_deref();
    }
    false
}

/// Discover standard platform hardware MMIO windows from PCI/hardware state
/// without OEM strings or table checksums.
pub(crate) fn discover_hardware_resources() {
    #[cfg(not(feature = "qualification"))]
    {
        VMWARE.store(pci::vmware(), Ordering::Relaxed);
        VIRTUALBOX.store(pci::virtualbox(), Ordering::Relaxed);
    }
    amd_psr::configure();
    discover_intel_mchbar();
    discover_amd_fch();
    #[cfg(feature = "m27-s5-tests")]
    if fixture() && boot::flag(b"acpi-amd-fch-test") {
        // Only substitute the QEMU shared BAR for discovery. All accesses
        // still go through the production FCH owner and S5 field checks.
        let dev = Function(0x1d << 11);
        if dev.read(0) == 0x1110_1af4
            && dev.word(4) & 2 != 0
            && dev.read(0x18) & !0xf == 0xd000_0000
            && dev.read(0x1c) == 0
            && add_mmio(0xd000_0000, 0xd000_1000, MmioKind::AmdFch).is_ok()
        {
            crate::klog::public!("ACPI fixture: AMD FCH shared BAR registered");
        }
    }
}

/// Pin the Intel Host Bridge MCHBAR + 0x5000 Config-TDP/RAPL page when
/// PCI 00:00.0 is an Intel Host Bridge with MHEN (bit 0 of 0x48) enabled.
fn discover_intel_mchbar() {
    let root = Function(0);
    if root.word(0) != 0x8086 || root.read(8) >> 16 != 0x0600 {
        return;
    }
    let lo = root.read(0x48);
    if lo & 1 == 0 {
        return;
    }
    let hi = root.read(0x4c);
    let mchbar = ((u64::from(hi) << 32) | u64::from(lo)) & !0x7fff;
    if mchbar < 0x1000_0000 {
        return;
    }
    let Some(base) = mchbar.checked_add(0x5000) else {
        return;
    };
    let Some(limit) = base.checked_add(0x1000) else {
        return;
    };
    let _ = add_mmio(base, limit, MmioKind::IntelMchbar);
}

/// Pin the AMD FCH PM/ACPI MMIO page (0xfed8_0000..0xfed8_1000) when the
/// AMD FCH SMBus or LPC controller is present at 00:14.0 / 00:14.3.
fn discover_amd_fch() {
    let smbus = Function(0x14 << 11);
    let lpc = Function((0x14 << 11) | (3 << 8));
    if (smbus.read(0) == 0x790b_1022 || lpc.read(0) == 0x790e_1022)
        && let Err(error) = add_mmio(0xfed8_0000, 0xfed8_1000, MmioKind::AmdFch)
    {
        crate::klog::public!("AMD FCH ACPI registers unavailable: {error:?}");
    }
}

/// Only called while walking a discovered GPIO controller's _CRS on the BSP.
pub(crate) fn add_gpio(base: u64, len: u64, writable: bool) -> Result<(), Error> {
    let limit = base.checked_add(len).ok_or(Error::Invalid)?;
    if len == 0 || len > 0x10_0000 || base < 0x1000_0000 {
        return Err(Error::Invalid);
    }
    add_mmio(
        base,
        limit,
        MmioKind::Gpio {
            s5_writable: writable,
            gpp_d: false,
        },
    )
}

/// Optional firmware debug ring described by namespace `\MDBG`, `\DPTR`, `\EPTR`.
/// Require a page-aligned 64 KiB layout in an explicit firmware reservation.
pub(crate) fn add_debug_buffer(base: u64, limit: u64) -> Result<(), Error> {
    let reserved = boot::memory_entries()
        .any(|entry| entry.kind == 1 && entry.base <= base && limit <= entry.base + entry.len);
    // The opt-in emulated fixture places its synthetic buffer in a known hole.
    let simulated = fixture() && base == 0xf701_0000;
    if !base.is_multiple_of(gultall_core::PAGE)
        || limit.checked_sub(base) != Some(0x10000)
        || !(reserved || simulated)
    {
        return Err(Error::Invalid);
    }
    add_mmio(base, limit, MmioKind::DebugBuffer)
}

fn add_mmio(base: u64, limit: u64, kind: MmioKind) -> Result<(), Error> {
    if ecam::overlaps(base..limit) || crate::i2c_trackpad::amd_gpio_overlaps(base..limit) {
        return Err(Error::Invalid);
    }
    {
        let resources = MMIO.lock();
        let mut current = resources.as_deref();
        while let Some(resource) = current {
            if base < resource.limit && resource.base < limit {
                return Err(Error::Invalid);
            }
            current = resource.next.as_deref();
        }
    }
    let mapped = memory::device_map(base, limit - base)?;
    let mut resource = Owned::new(Mmio {
        base,
        limit,
        mapped,
        kind,
        next: None,
    })?;
    let mut resources = MMIO.lock();
    resource.next = resources.take();
    *resources = Some(resource);
    Ok(())
}

fn permits_mmio(resource: &Mmio, address: u64, len: u64, write: Option<u64>, s5: bool) -> bool {
    let offset = address - resource.base;
    let Some(end_offset) = offset.checked_add(len) else {
        return false;
    };
    match resource.kind {
        MmioKind::DebugBuffer => true,
        MmioKind::Gpio { s5_writable, .. } => write.is_none() || (s5 && s5_writable),
        MmioKind::IntelMchbar => {
            (offset >= 0x930 && end_offset <= 0x9b0) || (offset >= 0xf3c && end_offset <= 0xf60)
        }
        MmioKind::AmdFch => {
            let Some(value) = write else {
                return true;
            };
            if !s5 || len != 1 || value > u64::from(u8::MAX) {
                return false;
            }
            sleep::amd_fch_field(
                offset,
                || {
                    // SAFETY: only an identified byte field inside this pinned UC
                    // mapping is read. The S5 owner excludes other AML accesses
                    // through the immediate volatile store in AcpiOsWriteMemory.
                    unsafe { ((resource.mapped + offset) as *const u8).read_volatile() }
                },
                value as u8,
            )
        }
    }
}

/// Identify a refused access without publishing a physical memory map.
pub(crate) fn diagnostic_offset(address: u64) -> (&'static str, u64) {
    let resources = MMIO.lock();
    let mut current = resources.as_deref();
    while let Some(resource) = current {
        if (resource.base..resource.limit).contains(&address) {
            let owner = match resource.kind {
                MmioKind::Gpio { .. } => "Intel GPIO",
                MmioKind::IntelMchbar => "Intel MCHBAR",
                MmioKind::AmdFch => "AMD FCH",
                MmioKind::DebugBuffer => "debug ring",
            };
            return (owner, address - resource.base);
        }
        current = resource.next.as_deref();
    }
    ("page", address % gultall_core::PAGE)
}

pub(crate) fn mmio_address(address: u64, len: u64, write: Option<u64>, s5: bool) -> Option<u64> {
    let end = address.checked_add(len)?;
    let resources = MMIO.lock();
    let mut current = resources.as_deref();
    while let Some(resource) = current {
        if address >= resource.base && end <= resource.limit {
            return permits_mmio(resource, address, len, write, s5)
                .then_some(resource.mapped + (address - resource.base));
        }
        current = resource.next.as_deref();
    }
    None
}

pub(crate) fn pci_address(bdf: u32, reg: u32) -> Option<u64> {
    ecam::physical_address(Address::new(0, Function(bdf)), u16::try_from(reg).ok()?)
}

pub(crate) fn ecam_address(
    address: u64,
    width: u32,
    write: Option<u64>,
    s5: bool,
) -> Option<Result<u64, Error>> {
    Some(
        ecam::from_physical(address, width)?.and_then(|(address, reg, mapped)| {
            if let Some(value) = write
                && (!s5
                    || address.segment != 0
                    || !permits_write(address.function, reg, width, value))
            {
                return Err(Error::Unsupported);
            }
            Ok(mapped)
        }),
    )
}

fn downstream_bus_masters_idle(bridge: Function) -> bool {
    if bridge.byte(14) & 0x7f != 1 {
        return true;
    }
    let secondary = bridge.byte(0x19);
    let subordinate = bridge.byte(0x1a);
    if secondary == 0 || subordinate < secondary {
        return false;
    }
    let buses = u32::from(secondary)..=u32::from(subordinate);
    !pci::functions().any(|f| {
        buses.contains(&(f.0 >> 16))
            && (f.word(4) & 4 != 0 || f.transactions_pending() == Some(true))
    })
}

fn permits_write(function: Function, reg: u16, width: u32, value: u64) -> bool {
    if function.word(4) & 4 != 0 || function.transactions_pending() == Some(true) {
        return false;
    }
    // Resolve both bytes from the live PM capability. Some AnyAcc
    // operation regions split the word across two separate callbacks.
    if let Some(cap) = function.capability(1).filter(|&cap| cap <= 0xf8) {
        let pmcsr = cap + 4;
        if (pmcsr..=pmcsr + 1).contains(&reg) {
            return downstream_bus_masters_idle(function)
                && sleep::pmcsr_write(function.word(pmcsr), reg - pmcsr, width, value);
        }
    }
    // Retained narrowly scoped quirk: Intel Maple Ridge Thunderbolt S5 mailbox.
    if gultall_core::acpi::maple_ridge_s5_mailbox(true, false, false, function.read(0), reg, width)
    {
        return true;
    }
    // Opt-in QEMU fixture: synthetic mailbox offsets on a quiescent test function.
    fixture() && function.0 == 0x14 << 11 && width == 32 && (0x548..0x550).contains(&reg)
}

/// Retained narrowly scoped quirk: VMware 440BX CRST bit during S5 _PTS.
pub(crate) fn vmware_s5_write(bdf: u32, reg: u16, width: u32, value: u64) -> bool {
    #[cfg(feature = "qualification")]
    {
        let _ = (bdf, reg, width, value);
        false
    }
    #[cfg(not(feature = "qualification"))]
    {
        let bridge = Function(0);
        if bdf != 0 || reg != 0x78 || width != 32 || !VMWARE.load(Ordering::Relaxed) {
            return false;
        }
        let vendor_device = bridge.read(0);
        let previous = bridge.read(reg);
        if !gultall_core::acpi::vmware_s5_crst_write(
            true,
            true,
            (bdf, vendor_device),
            reg,
            width,
            previous,
            value,
        ) {
            return false;
        }
        bridge.write(reg, value as u32);
        true
    }
}

/// Retained narrowly scoped quirk: VirtualBox DBG0 diagnostic ports (0x3000..0x3004)
/// during S5 _PTS (discarded without issuing host I/O).
pub(crate) fn virtualbox_debug_io(s5: bool, port: u16, width: u32) -> bool {
    #[cfg(feature = "qualification")]
    {
        let _ = (s5, port, width);
        false
    }
    #[cfg(not(feature = "qualification"))]
    {
        gultall_core::acpi::virtualbox_s5_debug_io(
            s5,
            VIRTUALBOX.load(Ordering::Relaxed),
            port,
            width,
        )
    }
}

fn fixture() -> bool {
    cfg!(feature = "m27-s5-tests") && core::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0
}
