//! Validate retained ACPI tables and discover local APIC processors.
use crate::{boot, memory};
pub(crate) mod export;
fn bytes(pa: u64, n: usize) -> &'static [u8] {
    memory::firmware_bytes(pa, n).unwrap_or_else(|error| {
        crate::klog::public!(
            "ACPI_RANGE_ERROR physical={:#x} bytes={} error={:?}",
            pa,
            n,
            error
        );
        for e in boot::memory_entries() {
            if pa >= e.base && pa < e.base + e.len {
                crate::log!(
                    "ACPI_MEMORY base={:#x} length={:#x} kind={}\n",
                    e.base,
                    e.len,
                    e.kind
                );
            }
        }
        panic!("ACPI table access failed at {pa:#x}, bytes={n}: {error:?}");
    })
}
fn u32at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u64at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn checksum(b: &[u8]) {
    gultall_core::acpi::checksum(b).expect("ACPI checksum");
}

fn table(pa: u64) -> &'static [u8] {
    let header = bytes(pa, 36);
    let len = u32at(header, 4) as usize;
    if len < 36 {
        crate::klog::public!("ACPI rejected table at {pa:#018x}: short header length {len}");
        panic!("short ACPI header");
    }
    let b = bytes(pa, len);
    if let Err(error) = gultall_core::acpi::checksum(b) {
        crate::klog::public!("ACPI rejected table at {pa:#018x}: {error:?}");
        panic!("ACPI checksum: {error:?}");
    }
    b
}

fn walk_tables() -> impl Iterator<Item = &'static [u8]> {
    let pa = boot::rsdp();
    let rsdp = bytes(pa, 20);
    assert_eq!(&rsdp[..8], b"RSD PTR ");
    checksum(rsdp);
    assert!(rsdp[15] >= 2, "ACPI 2+ required");
    let full = bytes(pa, 36);
    let len = u32at(full, 20) as usize;
    assert!(len >= 36);
    checksum(bytes(pa, len));
    let xsdt = table(u64at(full, 24));
    assert_eq!(&xsdt[..4], b"XSDT");
    assert_eq!((xsdt.len() - 36) % 8, 0);
    xsdt[36..]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|e| table(u64at(e, 0)))
}

#[cfg(any(
    not(feature = "qualification"),
    feature = "m27-handoff-probe",
    feature = "m27-vtd-tests"
))]
pub(crate) fn tables() -> impl Iterator<Item = &'static [u8]> {
    walk_tables()
}

/// DSDT and FACS are referenced by FADT, outside the ordinary XSDT walk.
/// Check the references and diagnose failures before ACPICA loads its tables.
fn validate_fadt_references(fadt: &[u8]) {
    validate_facs(fadt);
    let address = fadt
        .get(140..148)
        .map(|bytes| u64at(bytes, 0))
        .filter(|&address| address != 0)
        .or_else(|| fadt.get(40..44).map(|b| u32at(b, 0).into()));
    if let Some(address) = address.filter(|&address| address != 0) {
        let validated = (|| {
            let header = memory::firmware_bytes(address, 36).ok()?;
            let len = u32at(header, 4) as usize;
            if &header[..4] != b"DSDT" || len < 36 {
                return None;
            }
            let full = memory::firmware_bytes(address, len).ok()?;
            gultall_core::acpi::checksum(full).ok()
        })();
        if validated.is_none() {
            crate::klog::public!("ACPI: unavailable DSDT reference at {address:#018x}");
        }
    }
}

fn validate_facs(fadt: &[u8]) {
    use gultall_core::acpi::{facs_address, facs_layout, retained_range};

    let address = match facs_address(fadt) {
        Ok(Some(address)) => address,
        Ok(None) => return,
        Err(error) => {
            crate::klog::public!("ACPI: invalid FADT FACS address: {error:?}");
            return;
        }
    };
    let validate = || {
        // Only the signature and length are immutable. Avoid a shared byte
        // slice covering the waking vectors or firmware's Global Lock word.
        let layout = facs_layout(address, memory::firmware_bytes(address, 8)?)?;
        retained_range(
            address,
            layout.length as u64,
            boot::memory_entries().map(|e| (e.base, e.len, e.kind)),
        )?;
        Ok::<_, gultall_core::Error>(layout)
    };
    match validate() {
        Ok(layout) => {
            if memory::aml_region(address, layout.length as u64, true).is_err() {
                crate::klog::event(format_args!(
                    "ACPI: FACS Global Lock ACPI NVS backing unavailable"
                ));
            }
        }
        Err(error) => {
            crate::klog::public!("ACPI: unavailable FACS reference at {address:#018x}: {error:?}");
        }
    }
}

pub fn validate() -> (&'static [u8], gultall_core::acpi::Madt<'static>) {
    let mut madt = None;
    let mut mcfg = None;
    let mut duplicate_mcfg = false;
    for t in walk_tables() {
        if &t[..4] == b"HPET"
            && t.len() >= 56
            && t[40] == 0
            && u64at(t, 44) != 0
            && let Err(e) = crate::clock::register_hpet(u64at(t, 44))
        {
            crate::klog::public!("CLOCK HPET unavailable: {:?}", e);
        }
        if &t[..4] == b"FACP" && t.len() > 108 {
            validate_fadt_references(t);
            crate::wall_clock::century_register(t[108]);
            if let Err(e) = crate::pm_timer::register(t) {
                crate::klog::public!("CLOCK ACPI_PM unavailable: {:?}", e);
            }
            crate::i8042::firmware(t);
            crate::platform_power::fadt(t);
            crate::acpi_events::fadt(t);
        }
        if &t[..4] == b"APIC" {
            assert!(madt.is_none());
            madt = Some(t);
        }
        if &t[..4] == b"ECDT" {
            crate::aml::ecdt(t);
        }
        if &t[..4] == b"MCFG" && mcfg.replace(t).is_some() {
            duplicate_mcfg = true;
        }
    }
    if duplicate_mcfg {
        crate::klog::public!("PCI: multiple ACPI MCFG tables");
    } else if let Some(table) = mcfg {
        crate::pci::ecam::discover(table);
    }
    let t = madt.expect("missing MADT");
    export::capture();
    let topology = gultall_core::acpi::Madt::parse(t).expect("invalid or unsupported MADT");
    crate::ioapic::discover(t);
    crate::klog::public!("ACPI validated MADT cpus={}", topology.cpu_count());
    (t, topology)
}
