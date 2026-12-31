//! SMBIOS identity captured on the BSP before the loader handoff.
mod table;

use crate::{boot, memory, sync::Lock};
use table::{Entry, Identity};

// SMBIOS 3 advertises an upper bound, potentially much larger than the actual
// table. Limit the optional probe's mapping and scan cost during early boot.
const MAX_TABLE_BYTES: usize = 1024 * 1024;
static HARDWARE: Lock<Identity> = Lock::new(Identity::EMPTY);

/// Capture and own displayable fields. Boot continues with empty fields if no
/// valid table is available, including when firmware mappings cannot be created.
pub fn capture() {
    let Some(addresses) = boot::smbios_entries() else {
        crate::klog::public!("DMI: firmware supplied no SMBIOS entry point");
        return;
    };
    for (address, wide) in addresses {
        if let Some((entry, identity)) = read(address, wide) {
            *HARDWARE.lock() = identity;
            report(entry, identity);
            return;
        }
    }
    crate::klog::public!("DMI: no usable SMBIOS tables");
}

fn read(address: u64, wide: bool) -> Option<(Entry, Identity)> {
    if address == 0 {
        return None;
    }
    let prefix = memory::firmware_bytes(address, if wide { 7 } else { 6 }).ok()?;
    let length = Entry::length(prefix, wide)?;
    let entry = Entry::parse(memory::firmware_bytes(address, length).ok()?, wide)?;
    if entry.size > MAX_TABLE_BYTES || entry.address == 0 {
        return None;
    }
    let table = memory::firmware_bytes(entry.address, entry.size).ok()?;
    let identity = Identity::parse(table, entry.count, entry.end_required)?;
    Some((entry, identity))
}

fn report(entry: Entry, identity: Identity) {
    let (major, minor, doc) = entry.version;
    if let Some(doc) = doc {
        crate::klog::public!("DMI: SMBIOS {major}.{minor}.{doc}");
    } else {
        crate::klog::public!("DMI: SMBIOS {major}.{minor}");
    }
    for (name, value) in [
        ("system manufacturer", identity.manufacturer),
        ("system model", identity.product_name),
        ("board manufacturer", identity.board_manufacturer),
        ("board model", identity.board_product),
        ("BIOS vendor", identity.firmware_vendor),
        ("BIOS version", identity.firmware_version),
        ("BIOS date", identity.firmware_date),
    ] {
        if let Some(value) = value {
            let value = core::str::from_utf8(value.bytes()).expect("validated SMBIOS text");
            crate::klog::event(format_args!("DMI: {name}={value}"));
        }
    }
    if identity.total_slots != 0 && identity.unknown_slots == 0 {
        crate::klog::public!(
            "DMI: memory slots populated={}/{}",
            identity.populated_slots,
            identity.total_slots
        );
    }
}

/// A value copy of the immutable boot identity for report generation.
pub fn identity() -> Identity {
    *HARDWARE.lock()
}
