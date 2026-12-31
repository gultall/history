//! Metadata captured by the owners of the platform resources. Viewing a report
//! does not probe hardware or change its state.
use crate::{heap::Owned, sync::Lock};
use core::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Range {
    pub start: u64,
    pub end: u64,
    pub owner: &'static str,
    pub next: Option<&'static Self>,
}
static MMIO: Lock<Option<&'static Range>> = Lock::new(None);
static PORTS: Lock<Option<&'static Range>> = Lock::new(None);
static MMIO_LOSS: AtomicBool = AtomicBool::new(false);
static PORT_LOSS: AtomicBool = AtomicBool::new(false);

fn record(
    list: &Lock<Option<&'static Range>>,
    loss: &AtomicBool,
    start: u64,
    end: u64,
    owner: &'static str,
) {
    if core::iter::successors(*list.lock(), |record| record.next)
        .any(|record| record.start == start && record.end == end && record.owner == owner)
    {
        return;
    }
    let Ok(mut node) = Owned::new(Range {
        start,
        end,
        owner,
        next: None,
    }) else {
        loss.store(true, Ordering::Release);
        return;
    };
    let mut head = list.lock();
    node.next = *head;
    let pointer = core::ptr::from_ref(&*node);
    core::mem::forget(node);
    // SAFETY: the immutable node and its backing are permanent for this boot.
    *head = Some(unsafe { &*pointer });
}

pub(crate) fn memory(start: u64, end: u64, owner: &'static str) {
    record(&MMIO, &MMIO_LOSS, start, end, owner);
}
pub(crate) fn port(start: u16, bytes: u8, owner: &'static str) {
    let start = u64::from(start);
    record(&PORTS, &PORT_LOSS, start, start + u64::from(bytes), owner);
}
pub(super) fn ranges(memory: bool) -> (Option<&'static Range>, bool) {
    if memory {
        (*MMIO.lock(), MMIO_LOSS.load(Ordering::Acquire))
    } else {
        (*PORTS.lock(), PORT_LOSS.load(Ordering::Acquire))
    }
}

// These fixed ports are selected by the native x86 platform drivers.
// Conditional ACPI resources are registered by the owning firmware drivers.
pub(super) const FIXED_PORTS: &[(u16, u16, &str)] = &[
    (0x21, 0x22, "pic-primary-mask"),
    (0xa1, 0xa2, "pic-secondary-mask"),
    (0x42, 0x44, "pit"),
    (0x61, 0x62, "pit-gate"),
    (0x60, 0x61, "i8042-data"),
    (0x64, 0x65, "i8042-status-command"),
    (0x70, 0x72, "cmos-rtc"),
    (0x3f8, 0x400, "com1"),
    (0xcf8, 0xd00, "pci-config"),
];

#[derive(Clone, Copy)]
pub(super) struct Interrupt {
    pub owner: &'static str,
    pub apic: u32,
    pub gsi: Option<u32>,
    pub masked: Option<bool>,
    pub level: Option<bool>,
    pub low: Option<bool>,
    pub pci: Option<u32>,
}
static IRQ: Lock<[Option<Interrupt>; 256]> = Lock::new([None; 256]);

pub(crate) fn ioapic(vector: u8, apic: u32, gsi: u32, flags: u32, owner: &'static str) {
    IRQ.lock()[usize::from(vector)] = Some(Interrupt {
        owner,
        apic,
        gsi: Some(gsi),
        masked: Some(true),
        level: Some(flags & (1 << 15) != 0),
        low: Some(flags & (1 << 13) != 0),
        pci: None,
    });
}
/// Publish a configured entry while the device still masks its vector.
pub(crate) fn msix(vector: usize, apic: u32, pci: u32, owner: &'static str) {
    IRQ.lock()[vector] = Some(Interrupt {
        owner,
        apic,
        gsi: None,
        masked: Some(true),
        level: None,
        low: None,
        pci: Some(pci),
    });
}
/// A driver owns each MSI-X entry for the boot. Serialize the table write
/// and its recorded state against other transitions and report readers.
/// `program` performs only the vector-control MMIO write.
pub(crate) fn program_msix_mask(vector: usize, masked: bool, program: impl FnOnce()) {
    let mut routes = IRQ.lock();
    let route = routes[vector].as_mut().expect("registered MSI-X vector");
    debug_assert!(route.pci.is_some());
    program();
    route.masked = Some(masked);
}
#[cfg(feature = "block-tests")]
pub(crate) fn msix_mask(vector: usize) -> Option<bool> {
    IRQ.lock()[vector]?.masked
}
pub(crate) fn mask(vector: usize, masked: bool) {
    if let Some(route) = &mut IRQ.lock()[vector] {
        route.masked = Some(masked);
    }
}
pub(super) fn irq(index: usize) -> Option<(usize, Interrupt)> {
    IRQ.lock()[index..]
        .iter()
        .enumerate()
        .find_map(|(i, item)| item.map(|route| (index + i, route)))
}
