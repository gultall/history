//! Pinned, uncached PCI configuration windows described by ACPI MCFG.
use super::{Address, Function};
use crate::{heap::Owned, memory, sync::Lock};
use core::ops::Range;
use gultall_core::{Error, pci::mcfg};

#[derive(Clone, Copy)]
pub(crate) struct Window {
    allocation: mcfg::Allocation,
    pub base: u64,
    pub len: u64,
    pub mapped: u64,
}

struct Windows {
    window: Window,
    next: Option<Owned<Self>>,
}

static WINDOWS: Lock<Option<Owned<Windows>>> = Lock::new(None);

pub(crate) fn discover(table: &[u8]) {
    let Ok(allocations) = mcfg::allocations(table) else {
        crate::klog::public!("PCI: malformed ACPI MCFG allocations");
        return;
    };
    let mut windows = None;
    for allocation in allocations {
        let physical = allocation.physical();
        let mut window = Window {
            allocation,
            base: physical.start,
            len: physical.end - physical.start,
            mapped: 0,
        };
        let Ok(mut record) = Owned::new(Windows { window, next: None }) else {
            crate::klog::public!("PCI: exhausted memory for ACPI MCFG allocations");
            break;
        };
        let mcfg::Allocation {
            segment,
            first_bus,
            last_bus,
            ..
        } = allocation;
        match memory::device_map(window.base, window.len) {
            Ok(mapped) if !agrees_with_legacy_root(allocation, mapped) => {
                crate::klog::public!(
                    "PCI: ECAM segment 0000 bus 00 disagrees with the legacy root bridge"
                );
            }
            Ok(mapped) => {
                window.mapped = mapped;
                crate::klog::public!(
                    "PCI: ECAM segment {segment:04x} buses {first_bus:02x}-{last_bus:02x} at {:#x}",
                    window.base
                );
            }
            Err(error) => crate::klog::public!(
                "PCI: ECAM segment {segment:04x} buses {first_bus:02x}-{last_bus:02x} unavailable: {error:?}"
            ),
        }
        record.window = window;
        record.next = windows;
        windows = Some(record);
    }
    *WINDOWS.lock() = windows;
}

fn agrees_with_legacy_root(allocation: mcfg::Allocation, mapped: u64) -> bool {
    if allocation.segment != 0 || allocation.first_bus != 0 {
        return true;
    }
    let Some(legacy) = Function(0)
        .legacy_read(0)
        .filter(|id| id & 0xffff != 0xffff && *id != 0)
    else {
        return true;
    };
    // SAFETY: this dword is at the start of an aligned, boot-pinned device
    // aperture. Both reads take place on the BSP before driver attachment.
    unsafe { (mapped as *const u32).read_volatile() == legacy }
}

fn find(mut predicate: impl FnMut(Window) -> bool) -> Option<Window> {
    let windows = WINDOWS.lock();
    let mut next = windows.as_deref();
    while let Some(record) = next {
        if predicate(record.window) {
            return Some(record.window);
        }
        next = record.next.as_deref();
    }
    None
}

pub(crate) fn root() -> Option<Window> {
    find(|window| window.allocation.segment == 0 && window.allocation.first_bus == 0)
}

pub(crate) fn overlaps(physical: Range<u64>) -> bool {
    find(|window| gultall_core::pci::overlaps(&physical, &window.allocation.physical())).is_some()
}

pub(super) fn additional_allocations() -> impl Iterator<Item = mcfg::Allocation> {
    let mut index = 0;
    core::iter::from_fn(move || {
        let mut remaining = index;
        let window = find(|window| {
            if window.allocation.segment == 0 || window.mapped == 0 {
                return false;
            }
            if remaining == 0 {
                return true;
            }
            remaining -= 1;
            false
        })?;
        index += 1;
        Some(window.allocation)
    })
}

fn locate(address: Address) -> Option<(Window, u64)> {
    if !address.valid_bdf() {
        return None;
    }
    let bus = (address.function.0 >> 16) as u8;
    let window = find(|window| {
        window.allocation.segment == address.segment && window.allocation.buses().contains(&bus)
    })?;
    let offset =
        (u64::from(address.function.0) << 4) - (u64::from(window.allocation.first_bus) << 20);
    Some((window, offset))
}

pub(crate) fn physical_address(address: Address, register: u16) -> Option<u64> {
    let (window, offset) = locate(address)?;
    (window.mapped != 0 && register < 4096).then(|| window.base + offset + u64::from(register))
}

pub(super) fn mapped_address(address: Address, register: u16) -> Option<u64> {
    let (window, offset) = locate(address)?;
    (window.mapped != 0).then(|| window.mapped + offset + u64::from(register))
}

pub(crate) fn from_physical(
    physical: u64,
    width: u32,
) -> Option<Result<(Address, u16, u64), Error>> {
    let window = find(|window| window.allocation.physical().contains(&physical))?;
    let offset = physical - window.base;
    let bus = (offset >> 20) as u32 + u32::from(window.allocation.first_bus);
    let function = Function((bus << 16) | ((offset >> 4) as u32 & 0xff00));
    let register = (offset & 0xfff) as u16;
    let address = Address::new(window.allocation.segment, function);
    if window.mapped == 0 || !super::valid_register(register, width) {
        return Some(Err(Error::Unsupported));
    }
    Some(Ok((address, register, window.mapped + offset)))
}
