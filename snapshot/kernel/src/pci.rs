//! PCI discovery and configuration through firmware ECAM or mechanism #1.
use crate::{arch, memory, sync::Lock};
use core::ops::Range;
use gultall_core::{Error, PAGE, PhysAddr, pci};

pub(crate) mod ecam;

// Mechanism #1 shares an address latch. Use the same exclusion for ECAM
// and ACPICA accesses to the same device configuration registers.
static CONFIG_ACCESS: Lock<()> = Lock::new(());

pub(crate) fn with_config_access<T>(operation: impl FnOnce() -> T) -> T {
    let _access = CONFIG_ACCESS.lock();
    operation()
}
#[cfg(not(feature = "qualification"))]
mod ownership;

#[cfg(not(feature = "qualification"))]
pub(crate) use ownership::{virtualbox, vmware};

#[cfg(not(feature = "qualification"))]
struct DmaStatus {
    advertised: Option<&'static str>,
    active: Option<crate::dma::ActivePlatform>,
    reason: &'static str,
}

#[cfg(not(feature = "qualification"))]
static DMA_STATUS: Lock<DmaStatus> = Lock::new(DmaStatus {
    advertised: None,
    active: None,
    reason: "no-native-storage",
});

#[cfg(not(feature = "qualification"))]
fn dma_mode(mode: crate::dma::Mode) -> &'static str {
    match mode {
        crate::dma::Mode::Vtd => "intel-vtd",
        crate::dma::Mode::Amd => "amd-vi",
        crate::dma::Mode::Direct => "direct",
    }
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn dma_status() -> (Option<&'static str>, Option<&'static str>, &'static str) {
    let status = DMA_STATUS.lock();
    (
        status.advertised,
        status
            .active
            .as_ref()
            .map(|platform| dma_mode(platform.mode())),
        status.reason,
    )
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn controller_dma_mode(function: Function) -> Option<&'static str> {
    let status = DMA_STATUS.lock();
    let platform = status.active.as_ref()?;
    platform.domain(function).map(|_| dma_mode(platform.mode()))
}

#[cfg(not(feature = "qualification"))]
fn native_storage(function: Function) -> bool {
    matches!(function.read(8) >> 8, pci::XHCI_CLASS | 0x01_08_02)
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn native_storage_functions() -> impl Iterator<Item = Function> {
    functions().filter(|&function| native_storage(function))
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn activate_native_storage(
    search: Option<crate::usb::BootSearch>,
    cpu_count: u64,
) -> Result<(), Error> {
    use crate::dma::Platform;

    if native_storage_functions().next().is_none() {
        return Ok(());
    }
    let mut tables = crate::acpi::tables().filter(|table| matches!(&table[..4], b"DMAR" | b"IVRS"));
    let table = tables.next();
    if tables.next().is_some() {
        return Err(Error::Invalid);
    }
    {
        let mut status = DMA_STATUS.lock();
        status.advertised = table.map(|table| {
            if &table[..4] == b"DMAR" {
                "intel-vtd"
            } else {
                "amd-vi"
            }
        });
        status.reason = "ownership-not-established";
    }
    let remapper_controls = Platform::remapper_controls(table)?;
    let direct_reason = match table {
        Some(table) if Platform::unusable_inactive(table)? => Some("unusable"),
        Some(_) => None,
        // The Q35 firmware describes an enabled emulated remapper in DMAR.
        // On other machines a missing table is insufficient to prove that
        // boot firmware left every remapping unit inactive.
        None if ownership::q35() && !functions().any(|f| f.read(8) >> 8 == 0x08_06_00) => {
            Some("absent")
        }
        None if (ownership::virtualbox() || ownership::vmware())
            && !functions().any(|f| {
                f.read(8) >> 8 == 0x08_06_00 || matches!(f.read(0), 0xc0de_8086 | 0xc0df_1022)
            }) =>
        {
            Some("emulated-platform")
        }
        None => return Err(Error::Unsupported),
    };
    let blocked_firmware = ownership::amd_p16s_fch();
    let (mut platform, reason) = if let Some(reason) = direct_reason {
        if blocked_firmware.is_some() {
            return Err(Error::Unsupported);
        }
        ownership::quiesce(remapper_controls, None, None)?;
        crate::klog::public!("PCI DMA: no usable IOMMU ({reason}); using direct DMA");
        // SAFETY: translation is inactive or absent, and all firmware bus
        // masters were stopped and drained before selecting direct DMA.
        (unsafe { Platform::direct() }, reason)
    } else {
        let table = table.ok_or(Error::Invalid)?;
        let mut platform = if table.starts_with(b"DMAR") {
            Platform::new(table)?
        } else {
            Platform::amd(table)?
        };
        if let Some(group) = blocked_firmware {
            platform.block_firmware_requesters(group)?;
        }
        ownership::quiesce(remapper_controls, blocked_firmware, Some(&mut platform))?;
        (platform, "device-isolation")
    };
    let usb = crate::usb::prepare(&mut platform);
    let nvme = crate::nvme::prepare(&mut platform, cpu_count);
    if usb.is_none() && nvme.is_none() {
        return Err(Error::Unsupported);
    }
    // SAFETY: boot services have ended, prepared controllers remain unable
    // to issue DMA, and other requesters are stopped or covered by the
    // AMD-Vi firmware deny policy established above.
    let active = unsafe { platform.activate()? };
    crate::klog::public!(
        "PCI DMA: {} active for native storage",
        dma_mode(active.mode())
    );
    ownership::enable_forwarding(
        crate::usb::pending_functions(usb.as_deref())
            .chain(crate::nvme::pending_functions(nvme.as_deref())),
    )?;
    crate::nvme::activate(nvme, &active);
    crate::usb::activate(usb, &active, search)?;
    let mut status = DMA_STATUS.lock();
    status.active = Some(active);
    status.reason = reason;
    Ok(())
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn retire_storage_forwarding() -> Result<(), Error> {
    ownership::retire_forwarding()
}
/// An inventory and configuration identity. Driver requester IDs still
/// use the segment-zero Function ABI.
#[derive(Clone, Copy)]
pub(crate) struct Address {
    pub segment: u16,
    pub function: Function,
}

pub(crate) fn valid_register(register: u16, width: u32) -> bool {
    matches!(width, 8 | 16 | 32) && register < 4096 && register.is_multiple_of((width / 8) as u16)
}

impl Address {
    pub(crate) fn new(segment: u16, function: Function) -> Self {
        Self { segment, function }
    }

    fn valid_bdf(self) -> bool {
        self.function.0 & !0x00ff_ff00 == 0
    }

    fn config_port(self, at: u16) -> Option<u16> {
        if self.segment != 0 || !self.valid_bdf() || at >= 256 {
            return None;
        }
        arch::outl(0xcf8, 0x8000_0000 | self.function.0 | u32::from(at & !3));
        Some(0xcfc + (at & 3))
    }

    pub(crate) fn read_config(self, at: u16, width: u32) -> Option<u32> {
        if !valid_register(at, width) {
            return None;
        }
        with_config_access(|| {
            if let Some(mapped) = ecam::mapped_address(self, at) {
                // SAFETY: the validated register lies in the pinned, uncached
                // configuration mapping and is aligned for the access width.
                return Some(unsafe {
                    match width {
                        8 => u32::from((mapped as *const u8).read_volatile()),
                        16 => u32::from((mapped as *const u16).read_volatile()),
                        _ => (mapped as *const u32).read_volatile(),
                    }
                });
            }
            let port = self.config_port(at)?;
            Some(match width {
                8 => u32::from(arch::inb(port)),
                16 => u32::from(arch::inw(port)),
                _ => arch::inl(port),
            })
        })
    }

    pub(crate) fn read(self, at: u16) -> u32 {
        self.read_config(at & !3, 32).unwrap_or(u32::MAX)
    }

    fn write_config(self, at: u16, width: u32, value: u32) {
        if !valid_register(at, width) {
            return;
        }
        with_config_access(|| {
            if let Some(mapped) = ecam::mapped_address(self, at) {
                // SAFETY: as in read_config, this is an aligned access to the
                // chosen function in a pinned, uncached configuration window.
                unsafe {
                    match width {
                        8 => (mapped as *mut u8).write_volatile(value as u8),
                        16 => (mapped as *mut u16).write_volatile(value as u16),
                        _ => (mapped as *mut u32).write_volatile(value),
                    }
                }
            } else if let Some(port) = self.config_port(at) {
                match width {
                    8 => arch::outb(port, value as u8),
                    16 => arch::outw(port, value as u16),
                    _ => arch::outl(port, value),
                }
            }
        });
    }
}

#[derive(Clone, Copy)]
pub struct Function(pub u32);
impl Function {
    #[cfg(not(feature = "qualification"))]
    fn extended_capability(self, id: u16) -> Option<u16> {
        let address = Address::new(0, self);
        let mut offset = 0x100;
        loop {
            let header = address.read_config(offset, 32)?;
            if matches!(header, 0 | u32::MAX) {
                return None;
            }
            if header as u16 == id {
                return Some(offset);
            }
            let next = (header >> 20) as u16;
            if next <= offset {
                return None;
            }
            offset = next;
        }
    }

    pub(crate) fn legacy_read(self, at: u16) -> Option<u32> {
        with_config_access(|| Some(arch::inl(Address::new(0, self).config_port(at & !3)?)))
    }

    pub fn read(self, at: u16) -> u32 {
        Address::new(0, self).read(at)
    }
    pub fn byte(self, at: u16) -> u8 {
        (self.read(at) >> ((at & 3) * 8)) as u8
    }
    pub fn word(self, at: u16) -> u16 {
        (self.read(at) >> ((at & 2) * 8)) as u16
    }
    pub fn write(self, at: u16, value: u32) {
        Address::new(0, self).write_config(at & !3, 32, value);
    }
    pub fn write_byte(self, at: u16, value: u8) {
        Address::new(0, self).write_config(at, 8, u32::from(value));
    }
    pub fn write_word(self, at: u16, value: u16) {
        Address::new(0, self).write_config(at & !1, 16, u32::from(value));
    }
    /// Find a conventional capability. Track visited dwords to reject cycles.
    pub(crate) fn capability(self, id: u8) -> Option<u16> {
        if self.word(6) & (1 << 4) == 0 || !matches!(self.byte(14) & 0x7f, 0 | 1) {
            return None;
        }
        let mut offset = self.byte(0x34);
        let mut seen = 0u64;
        while offset >= 0x40 && offset.is_multiple_of(4) {
            let bit = 1u64 << (offset / 4);
            if seen & bit != 0 {
                break;
            }
            seen |= bit;
            if self.byte(u16::from(offset)) == id {
                return Some(u16::from(offset));
            }
            offset = self.byte(u16::from(offset) + 1);
        }
        None
    }

    /// PCIe Device Status Transactions Pending, when a valid capability exists.
    pub(crate) fn transactions_pending(self) -> Option<bool> {
        self.capability(0x10)
            .filter(|&offset| offset <= 0xf4)
            .map(|offset| self.word(offset + 0x0a) & (1 << 5) != 0)
    }

    pub fn bars(self) -> Result<[Bar; 6], Error> {
        let command = self.word(4);
        self.write_word(4, command & !7);
        let mut bars = [Bar {
            base: 0,
            len: 0,
            wide: false,
        }; 6];
        let mut i = 0;
        while i < 6 {
            let at = 0x10 + i as u16 * 4;
            let value = self.read(at);
            if value & 1 != 0 {
                i += 1;
                continue;
            }
            let wide = (value >> 1) & 3 == 2;
            if (value >> 1) & 3 != 0 && !wide {
                i += 1;
                continue;
            }
            if wide && i == 5 {
                self.write_word(4, command);
                return Err(Error::Invalid);
            }
            let high = if wide { self.read(at + 4) } else { 0 };
            self.write(at, u32::MAX);
            if wide {
                self.write(at + 4, u32::MAX);
            }
            let low_mask = self.read(at) & !15;
            let high_mask = if wide { self.read(at + 4) } else { u32::MAX };
            self.write(at, value);
            if wide {
                self.write(at + 4, high);
            }
            let mask = (u64::from(high_mask) << 32) | u64::from(low_mask);
            let len = (!mask).wrapping_add(1);
            let base = (u64::from(high) << 32) | u64::from(value & !15);
            if low_mask != 0 && len.is_power_of_two() && base & (len - 1) == 0 {
                bars[i] = Bar { base, len, wide };
            }
            i += if wide { 2 } else { 1 };
        }
        self.write_word(4, command & !4); // DMA stays disabled until prepared activation.
        Ok(bars)
    }
}

/// Record the firmware-owned policy without touching link control. Native
/// PCIe host-bridge capability control has not been obtained through _OSC.
#[cfg(not(feature = "qualification"))]
pub(crate) fn report_aspm(endpoint: Function) {
    let bus = (endpoint.0 >> 16) as u8;
    let mut upstream = root_functions()
        .filter(|port| port.byte(0x0e) & 0x7f == 1 && bus != 0 && port.byte(0x19) == bus);
    let Some(port) = upstream.next().filter(|_| upstream.next().is_none()) else {
        crate::klog::public!(
            "PCIe {:06x}: direct root port unavailable; ASPM untouched",
            endpoint.0
        );
        return;
    };
    for function in [port, endpoint] {
        let link = function
            .capability(0x10)
            .filter(|&offset| offset <= 0xec)
            .map(|offset| function.word(offset + 0x10) & 3);
        let substates = function
            .extended_capability(0x001e)
            .and_then(|offset| Address::new(0, function).read_config(offset + 8, 32))
            .map(|control| control & 0xf);
        crate::klog::public!(
            "PCIe {:06x}: firmware ASPM link={link:?} L1SS={substates:?} (retained)",
            function.0
        );
    }
}
#[derive(Clone, Copy)]
pub struct Bar {
    pub base: u64,
    pub len: u64,
    wide: bool,
}
impl Bar {
    pub fn region(self, offset: u64, len: u64) -> Result<Region, Error> {
        if self.base == 0 || len == 0 || offset.checked_add(len).is_none_or(|n| n > self.len) {
            return Err(Error::Invalid);
        }
        Ok(Region {
            base: memory::device_map(self.base.checked_add(offset).ok_or(Error::Invalid)?, len)?,
            len,
        })
    }
}
/// Find an aperture for a previously sized, unassigned 64-bit BAR 0 on
/// segment zero, bus zero. Firmware and existing MMIO mappings are reserved
/// at page granularity. Existing devices are only read, including the GPU.
pub fn place_root_bar0(bar: Bar, aperture: Range<u64>) -> Result<Bar, Error> {
    if bar.base != 0 || !bar.wide || bar.len < PAGE || aperture.start < 1 << 32 {
        return Err(Error::Unsupported);
    }
    PhysAddr::new(aperture.end)?;
    for function in root_functions() {
        // These headers or an Enhanced Allocation capability can place memory
        // outside the conventional BAR and bridge registers scanned below.
        if !matches!(function.byte(0x0e) & 0x7f, 0 | 1) || enhanced_allocation(function)? {
            return Err(Error::Unsupported);
        }
    }
    let base = pci::highest_fit(aperture, bar.len, |candidate| {
        let mut conflict = None;
        let mut exclude = |reservation: Range<u64>| {
            if pci::overlaps(&reservation, &candidate) {
                conflict = Some(
                    conflict.map_or(reservation.start, |prev: u64| prev.min(reservation.start)),
                );
            }
        };
        for entry in crate::boot::memory_entries() {
            exclude(entry.base..entry.base + entry.len);
        }
        for function in root_functions() {
            visit_root_resources(function, &mut exclude);
        }
        // AML SystemMemory accesses can have already established UC pages
        // in otherwise unlisted portions of the aperture.
        for page in (candidate.start..candidate.end).step_by(PAGE as usize) {
            if memory::boot_mapping_present(page) {
                exclude(page..page + PAGE);
            }
        }
        conflict
    })
    .ok_or(Error::Exhausted)?;
    Ok(Bar { base, ..bar })
}

fn root_functions() -> impl Iterator<Item = Function> {
    bus_functions(0, 0).map(|address| address.function)
}

fn enhanced_allocation(function: Function) -> Result<bool, Error> {
    if function.word(6) & 0x10 == 0 {
        return Ok(false);
    }
    let mut at = function.byte(0x34);
    let mut seen = [false; 64]; // Conventional PCI configuration dwords.
    while at != 0 {
        let index = usize::from(at / 4);
        if !(0x40..=0xfc).contains(&at) || at & 3 != 0 || seen[index] {
            return Err(Error::Invalid);
        }
        seen[index] = true;
        if function.byte(at.into()) == 0x14 {
            return Ok(true);
        }
        at = function.byte(u16::from(at) + 1);
    }
    Ok(false)
}

fn visit_root_resources(function: Function, mut visit: impl FnMut(Range<u64>)) {
    let bridge = function.byte(0x0e) & 0x7f == 1;
    let slots = if bridge { 2 } else { 6 };
    let mut slot = 0;
    while slot < slots {
        let low = function.read(0x10 + slot * 4);
        let wide = low & 7 == 4 && slot + 1 < slots;
        let high = if wide {
            function.read(0x14 + slot * 4)
        } else {
            0
        };
        if low & 1 == 0
            && let Some(range) =
                pci::assigned_envelope(u64::from(high) << 32 | u64::from(low & !15))
        {
            visit(range);
        }
        slot += if wide { 2 } else { 1 };
    }
    if bridge {
        if let Some(r) = pci::bridge_window(function.word(0x20), function.word(0x22), 0, 0) {
            visit(r);
        }
        let (base, limit) = (function.word(0x24), function.word(0x26));
        if (base | limit) & 0xf != 0 {
            // Reserve the programmed upper extent even if type bits disagree.
            if let Some(r) =
                pci::bridge_window(base, limit, function.read(0x28), function.read(0x2c))
            {
                visit(r);
            }
        }
    }
}

impl Function {
    /// Program a previously unassigned 64-bit BAR while decode is disabled.
    /// Failure leaves the BAR unassigned with device decode still disabled.
    pub fn assign_bar0(self, bar: Bar) -> Result<(), Error> {
        let low = self.read(0x10);
        if !bar.wide || low & 7 != 4 || low & !15 != 0 || self.read(0x14) != 0 {
            return Err(Error::Invalid);
        }
        self.write_word(4, self.word(4) & !7);
        self.write(0x10, (bar.base as u32) | low);
        self.write(0x14, (bar.base >> 32) as u32);
        let actual = u64::from(self.read(0x14)) << 32 | u64::from(self.read(0x10) & !15);
        if actual != bar.base {
            self.clear_bar0();
            return Err(Error::Invalid);
        }
        Ok(())
    }

    /// Restore the unassigned value after the sole owner disabled decode.
    pub fn clear_bar0(self) {
        self.write(0x10, self.read(0x10) & 15);
        self.write(0x14, 0);
    }
}

#[derive(Clone, Copy)]
pub struct Region {
    pub base: u64,
    pub len: u64,
}
impl Region {
    fn ptr<T>(&self, at: u64) -> *mut T {
        assert!(
            at.checked_add(core::mem::size_of::<T>() as u64)
                .is_some_and(|n| n <= self.len)
        );
        assert!((self.base + at).is_multiple_of(core::mem::align_of::<T>() as u64));
        (self.base + at) as *mut T
    }
    pub fn r8(self, at: u64) -> u8 {
        // SAFETY: ptr validates width/alignment in owned UC region.
        unsafe { self.ptr::<u8>(at).read_volatile() }
    }
    pub fn r16(self, at: u64) -> u16 {
        // SAFETY: same checked MMIO region contract.
        unsafe { self.ptr::<u16>(at).read_volatile() }
    }
    pub fn r32(self, at: u64) -> u32 {
        // SAFETY: same checked MMIO region contract.
        unsafe { self.ptr::<u32>(at).read_volatile() }
    }
    #[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
    pub fn r64(self, at: u64) -> u64 {
        // SAFETY: same checked MMIO region contract.
        unsafe { self.ptr::<u64>(at).read_volatile() }
    }
    #[cfg(any(not(feature = "qualification"), feature = "m27-vtd-tests"))]
    pub fn w64(self, at: u64, v: u64) {
        // SAFETY: caller owns a register that accepts 64-bit MMIO accesses.
        unsafe { self.ptr::<u64>(at).write_volatile(v) }
    }
    pub fn w8(self, at: u64, v: u8) {
        // SAFETY: caller owns device register, ptr bounds access.
        unsafe { self.ptr::<u8>(at).write_volatile(v) }
    }
    pub fn w16(self, at: u64, v: u16) {
        // SAFETY: same checked MMIO ownership contract.
        unsafe { self.ptr::<u16>(at).write_volatile(v) }
    }
    pub fn w32(self, at: u64, v: u32) {
        // SAFETY: same checked MMIO ownership contract.
        unsafe { self.ptr::<u32>(at).write_volatile(v) }
    }
}
fn bus_functions(segment: u16, bus: u8) -> impl Iterator<Item = Address> {
    (0..32u32).flat_map(move |slot| {
        let first = u32::from(bus) << 16 | slot << 11;
        let config = Address::new(segment, Function(first));
        let count = if config.read(0) as u16 == u16::MAX {
            0
        } else if config.read(12) & (1 << 23) != 0 {
            8
        } else {
            1
        };
        (0..count)
            .map(move |number| Address::new(segment, Function(first | number << 8)))
            .filter(|address| address.read(0) as u16 != u16::MAX)
    })
}

/// Segment-zero driver candidates. Presence checks preserve the resources
/// and bus-master state of each device.
pub(crate) fn functions() -> impl Iterator<Item = Function> {
    (0..=u8::MAX).flat_map(|bus| bus_functions(0, bus).map(|address| address.function))
}

pub(crate) fn inventory() -> impl Iterator<Item = Address> {
    functions().map(|function| Address::new(0, function)).chain(
        ecam::additional_allocations().flat_map(|allocation| {
            allocation
                .buses()
                .flat_map(move |bus| bus_functions(allocation.segment, bus))
        }),
    )
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn has_conventional_upstream(function: Function) -> bool {
    let bus = (function.0 >> 16) as u8;
    bus != 0
        && functions().any(|bridge| {
            bridge.byte(0x0e) & 0x7f == 1
            && bridge.byte(0x19) != 0
            && (bridge.byte(0x19)..=bridge.byte(0x1a)).contains(&bus)
            // A root port or switch port preserves the requester ID.
            && !bridge.capability(0x10).is_some_and(|cap| {
                matches!((bridge.word(cap + 2) >> 4) & 15, 4..=6)
            })
        })
}

pub fn discover() {
    for function in functions() {
        if function.word(0) != 0x1af4 {
            continue;
        }
        let (kind, result) = match function.word(2) {
            0x1042 => ("BLOCK", crate::virtio_blk::probe(function)),
            0x105a => ("FILESYSTEM", crate::virtio_fs::probe(function)),
            0x1052 => ("INPUT", crate::virtio_input::probe(function)),
            0x1050 => ("GRAPHICS", crate::virtio_gpu::probe(function)),
            _ => continue,
        };
        if let Err(error) = result {
            crate::klog::event(format_args!("{} PCI device omitted: {:?}", kind, error));
            crate::log!("{} PCI {:06x} omitted: {:?}\n", kind, function.0, error);
        }
    }
}
