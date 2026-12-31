//! Boot-pinned ACPI exports. Physical addresses never come from userspace.
use super::{u32at, u64at};
use crate::{boot, heap::Owned, memory};
use core::{
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};
use gultall_core::{
    Error,
    acpi::{checksum, facs_layout},
};

static HEAD: AtomicPtr<Table> = AtomicPtr::new(ptr::null_mut());
const CHUNK: usize = 512;

pub(crate) struct Table {
    physical: u64,
    pub(crate) signature: [u8; 4],
    pub(crate) ordinal: usize,
    next: Option<&'static Self>,
    contents: Contents,
}

enum Contents {
    Immutable(&'static [u8]),
    Snapshot(Option<Owned<Snapshot>>),
}

struct Snapshot {
    bytes: [u8; CHUNK],
    length: usize,
    next: Option<Owned<Self>>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        while let Some(mut next) = self.next.take() {
            self.next = next.next.take();
        }
    }
}

impl Table {
    pub(crate) fn chunk(&self, offset: usize) -> &[u8] {
        match &self.contents {
            Contents::Immutable(bytes) => bytes.get(offset..).unwrap_or_default(),
            Contents::Snapshot(head) => {
                let mut offset = offset;
                let mut entry = head.as_deref();
                while let Some(part) = entry {
                    if offset < part.length {
                        return &part.bytes[offset..part.length];
                    }
                    offset -= part.length;
                    entry = part.next.as_deref();
                }
                &[]
            }
        }
    }
}

pub(crate) fn tables() -> impl Iterator<Item = &'static Table> {
    // SAFETY: the release store publishes fully initialized objects and the
    // boot catalog is permanent. Null also represents an unavailable catalog.
    let head = unsafe { HEAD.load(Ordering::Acquire).as_ref() };
    core::iter::successors(head, |table| table.next)
}

struct Catalog(Option<&'static Table>);
impl Catalog {
    fn contains(&self, physical: u64) -> bool {
        core::iter::successors(self.0, |table| table.next).any(|table| table.physical == physical)
    }

    fn add(&mut self, physical: u64, signature: [u8; 4], contents: Contents) -> Result<(), Error> {
        if self.contains(physical) {
            return Ok(());
        }
        let ordinal = core::iter::successors(self.0, |table| table.next)
            .filter(|table| table.signature == signature)
            .count();
        let entry = Owned::new(Table {
            physical,
            signature,
            ordinal,
            next: self.0,
            contents,
        })?;
        let address = ptr::from_ref(&*entry);
        core::mem::forget(entry);
        // SAFETY: ownership was retained permanently and no code mutates the entry.
        self.0 = Some(unsafe { &*address });
        Ok(())
    }

    fn sdt(&mut self, physical: u64, bytes: &'static [u8]) -> Result<(), Error> {
        self.add(
            physical,
            bytes[..4].try_into().unwrap(),
            Contents::Immutable(bytes),
        )
    }

    fn child(&mut self, physical: u64) -> Result<(), Error> {
        if self.contains(physical) {
            return Ok(());
        }
        // FACS can occur only through a FADT; it has no SDT header/checksum.
        let bytes = sdt(physical)?;
        self.sdt(physical, bytes)?;
        if &bytes[..4] != b"FACP" {
            return Ok(());
        }
        for (narrow, wide, signature) in [(36, 132, b"FACS"), (40, 140, b"DSDT")] {
            let addresses = [
                bytes.get(wide..wide + 8).map(|bytes| u64at(bytes, 0)),
                bytes
                    .get(narrow..narrow + 4)
                    .map(|bytes| u64::from(u32at(bytes, 0))),
            ];
            for address in addresses.into_iter().flatten().filter(|&pa| pa != 0) {
                if self.contains(address) {
                    continue;
                }
                let result = if signature == b"FACS" {
                    snapshot_facs(address).and_then(|data| self.add(address, *signature, data))
                } else {
                    sdt(address).and_then(|data| {
                        if &data[..4] != signature {
                            return Err(Error::Invalid);
                        }
                        self.sdt(address, data)
                    })
                };
                report_failure(address, result);
            }
        }
        Ok(())
    }

    fn root(&mut self, physical: u64, signature: &[u8; 4], width: usize) -> Result<(), Error> {
        let bytes = sdt(physical)?;
        if &bytes[..4] != signature || !(bytes.len() - 36).is_multiple_of(width) {
            return Err(Error::Invalid);
        }
        self.sdt(physical, bytes)?;
        for entry in bytes[36..].chunks_exact(width) {
            let address = if width == 8 {
                u64at(entry, 0)
            } else {
                u64::from(u32at(entry, 0))
            };
            if address != 0 {
                report_failure(address, self.child(address));
            }
        }
        Ok(())
    }
}

fn sdt(physical: u64) -> Result<&'static [u8], Error> {
    if memory::firmware_bytes(physical, 4)? == b"FACS" {
        return Err(Error::Invalid);
    }
    let header = memory::firmware_bytes(physical, 36)?;
    let length = u32at(header, 4) as usize;
    if length < 36 {
        return Err(Error::Invalid);
    }
    let bytes = memory::firmware_bytes(physical, length)?;
    checksum(bytes)?;
    Ok(bytes)
}

fn snapshot_facs(physical: u64) -> Result<Contents, Error> {
    // Validate the checksum-less structure against one pinned ACPI NVS
    // extent, never generic reserved RAM or another neighboring extent.
    memory::aml_region(physical, 8, true)?;
    let layout = facs_layout(physical, memory::firmware_bytes(physical, 8)?)?;
    let address = memory::aml_region(physical, layout.length as u64, true)? as *const u8;
    let mut head = None;
    let mut next = &mut head;
    for offset in (0..layout.length).step_by(CHUNK) {
        let length = (layout.length - offset).min(CHUNK);
        let mut entry = Owned::new(Snapshot {
            bytes: [0; CHUNK],
            length,
            next: None,
        })?;
        // SAFETY: the checked retained mapping covers this range. Use raw
        // loads because firmware can write FACS fields. The aligned shared
        // Global Lock and waking vectors are sampled at their native widths.
        unsafe {
            let mut at = 0;
            while at < length {
                let source = address.add(offset + at);
                let sample = match offset + at {
                    12 | 16 | 36 => (u64::from(source.cast::<u32>().read_volatile()), 4),
                    24 => (source.cast::<u64>().read_volatile(), 8),
                    _ => (u64::from(source.read_volatile()), 1),
                };
                entry.bytes[at..at + sample.1].copy_from_slice(&sample.0.to_le_bytes()[..sample.1]);
                at += sample.1;
            }
        }
        next = &mut next.insert(entry).next;
    }
    Ok(Contents::Snapshot(head))
}

fn report_failure(physical: u64, result: Result<(), Error>) {
    if let Err(error) = result {
        crate::klog::public!(
            "ACPI: table at {physical:#018x} unavailable for /sys/acpi: {error:?}"
        );
    }
}

/// Called on the BSP after the normal ACPI walk validates the system root.
pub(super) fn capture() {
    let physical = boot::rsdp();
    let result = (|| {
        let header = memory::firmware_bytes(physical, 36)?;
        let rsdp = memory::firmware_bytes(physical, u32at(header, 20) as usize)?;
        checksum(rsdp)?;
        let mut catalog = Catalog(None);
        catalog.add(physical, *b"RSDP", Contents::Immutable(rsdp))?;
        let xsdt = u64at(header, 24);
        report_failure(xsdt, catalog.root(xsdt, b"XSDT", 8));
        let rsdt = u64::from(u32at(header, 16));
        if rsdt != 0 {
            report_failure(rsdt, catalog.root(rsdt, b"RSDT", 4));
        }
        HEAD.store(
            catalog
                .0
                .map_or(ptr::null_mut(), |table| ptr::from_ref(table).cast_mut()),
            Ordering::Release,
        );
        Ok(())
    })();
    report_failure(physical, result);
}
