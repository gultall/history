//! Explicit boot-owned firmware and device mappings. Runtime AML may borrow a
//! published NVS mapping; it never allocates an aperture or edits page tables.
use super::{MMIO, NX, PAGE, Space, boot_root, detach_boot_leaf};
use crate::{heap::Owned, sync::Lock};
use gultall_core::{Error, PhysAddr};

const FIRST: u64 = MMIO + (2 << 39);
const END: u64 = MMIO + (4 << 39);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Firmware,
    Nvs,
    Device,
}

struct Mapping {
    physical: u64,
    end: u64,
    address: u64,
    kind: Kind,
    next: Option<Owned<Self>>,
}

struct Inventory {
    head: Option<Owned<Mapping>>,
    next: u64,
}

static INVENTORY: Lock<Inventory> = Lock::new(Inventory {
    head: None,
    next: FIRST,
});

pub(super) fn covers(kind: Kind, physical: u64, end: u64) -> Option<u64> {
    let inventory = INVENTORY.lock();
    let mut current = inventory.head.as_deref();
    while let Some(mapping) = current {
        if mapping.kind == kind && mapping.physical <= physical && end <= mapping.end {
            return Some(mapping.address + (physical - mapping.physical));
        }
        current = mapping.next.as_deref();
    }
    None
}

pub(super) fn reserved(page: u64) -> bool {
    let inventory = INVENTORY.lock();
    let mut current = inventory.head.as_deref();
    while let Some(mapping) = current {
        if (mapping.physical..mapping.end).contains(&page) {
            return true;
        }
        current = mapping.next.as_deref();
    }
    false
}

/// Return `(physical_page, kind)` for a published resource virtual page.
#[cfg(feature = "qualification")]
pub(super) fn describe(va: u64) -> Option<(u64, Kind)> {
    let inventory = INVENTORY.lock();
    let mut current = inventory.head.as_deref();
    while let Some(mapping) = current {
        let len = mapping.end - mapping.physical;
        if (mapping.address..mapping.address + len).contains(&va) {
            return Some((mapping.physical + (va - mapping.address), mapping.kind));
        }
        current = mapping.next.as_deref();
    }
    None
}

/// Publish a checked physical range in the device aperture. The BSP owns
/// construction. A failure detaches all unpublished leaves; firmware or the
/// device keeps ownership of the physical resource throughout.
pub(super) fn map(
    kind: Kind,
    physical: u64,
    bytes: u64,
    flags: impl Fn(u64) -> Result<u64, Error>,
) -> Result<u64, Error> {
    let root = boot_root();
    if bytes == 0 {
        return Err(Error::Invalid);
    }
    let end = physical.checked_add(bytes).ok_or(Error::Invalid)?;
    PhysAddr::new(end - 1)?;
    let start = physical & !(PAGE - 1);
    let limit = end.next_multiple_of(PAGE);
    if let Some(existing) = covers(kind, physical, end) {
        return Ok(existing);
    }
    let address = {
        let inventory = INVENTORY.lock();
        let mut current = inventory.head.as_deref();
        while let Some(mapping) = current {
            // Writable device apertures never alias firmware storage. NVS
            // and table views may share WB firmware pages.
            if (kind == Kind::Device) != (mapping.kind == Kind::Device)
                && start < mapping.end
                && mapping.physical < limit
            {
                return Err(Error::Invalid);
            }
            current = mapping.next.as_deref();
        }
        inventory.next
    };
    let next = address + (limit - start);
    if next > END {
        return Err(Error::Exhausted);
    }
    let mut owner = Owned::new(Mapping {
        physical: start,
        end: limit,
        address,
        kind,
        next: None,
    })?;
    for page in (start..limit).step_by(PAGE as usize) {
        let va = address + (page - start);
        let result = flags(page).and_then(|bits| Space::map_root(root, va, page, NX | bits));
        if let Err(error) = result {
            for undo in (address..va).step_by(PAGE as usize) {
                detach_boot_leaf(root, undo, start + (undo - address));
            }
            return Err(error);
        }
    }
    let mut inventory = INVENTORY.lock();
    assert_eq!(inventory.next, address, "BSP resource mapping reentered");
    inventory.next = next;
    owner.next = inventory.head.take();
    inventory.head = Some(owner);
    Ok(address + (physical - start))
}
