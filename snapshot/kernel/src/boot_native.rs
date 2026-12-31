//! Validate and retain the versioned UEFI boot record.
use core::sync::atomic::{AtomicPtr, Ordering};
use gultall_core::{
    PAGE,
    boot::{Extent, Handoff, MAGIC, RECORD_VA, VERSION, XhciBar},
};

static RECORD: AtomicPtr<Handoff> = AtomicPtr::new(core::ptr::null_mut());

pub(crate) fn handoff() -> &'static Handoff {
    // SAFETY: bind publishes the validated, kernel-owned immutable mapping.
    unsafe { RECORD.load(Ordering::Acquire).as_ref() }.expect("boot handoff unavailable")
}

/// # Safety
/// Called once on the BSP, before reading any loader response.
pub(crate) unsafe fn bind(magic: u64, address: u64) {
    assert_eq!(magic, MAGIC);
    assert_eq!(address, RECORD_VA);
    // SAFETY: the native entry contract maps the fixed header before transfer.
    let handoff = unsafe { &*(address as *const Handoff) };
    assert_eq!(handoff.magic, MAGIC);
    assert_eq!(handoff.version, VERSION);
    assert_eq!(handoff.root, crate::arch::read_cr3());
    assert_eq!(handoff.table_base, handoff.root);
    assert_eq!(handoff.ap_tables_bytes, 4 * PAGE);
    assert!((PAGE..0x100000).contains(&handoff.trampoline));
    assert!(handoff.ap_root < (1 << 32));
    for (base, len) in [
        (handoff.physical, handoff.bytes),
        (handoff.kernel_base, handoff.kernel_bytes),
        (handoff.table_base, handoff.table_bytes),
        (handoff.ap_root, handoff.ap_tables_bytes),
        (handoff.stack_base, gultall_core::boot::STACK_PAGES * PAGE),
        (handoff.transition, PAGE),
        (handoff.trampoline, PAGE),
    ] {
        assert!(base >= PAGE && base.is_multiple_of(PAGE));
        assert!(len != 0 && len.is_multiple_of(PAGE));
        assert!(
            base.checked_add(len)
                .is_some_and(|end| end <= 0x4000_0000_0000)
        );
    }
    let extent_bytes = handoff
        .extent_count
        .checked_mul(size_of::<Extent>() as u64)
        .unwrap();
    let memory = handoff
        .checked_range(handoff.extents, extent_bytes)
        .expect("invalid boot extent range");
    let options = handoff
        .checked_range(handoff.options, handoff.options_len)
        .expect("invalid boot options range");
    assert!(handoff.extent_count != 0 && memory.start.is_multiple_of(align_of::<Extent>()));
    let xhci = handoff
        .checked_range(
            handoff.xhci_bars,
            handoff
                .xhci_bar_count
                .checked_mul(size_of::<XhciBar>() as u64)
                .unwrap(),
        )
        .expect("invalid boot xHCI BAR range");
    assert!(xhci.start.is_multiple_of(align_of::<XhciBar>()));
    assert!(options.end <= xhci.start && xhci.end <= memory.start);
    // SAFETY: the native entry maps handoff.bytes at the fixed record base.
    // The validated range lies inside it and is aligned for Extent.
    let extents = unsafe {
        core::slice::from_raw_parts(
            (address as *const u8)
                .wrapping_add(memory.start)
                .cast::<Extent>(),
            handoff.extent_count as usize,
        )
    };
    let mut last = 0;
    for extent in extents {
        assert!(extent.base >= last && extent.base.is_multiple_of(PAGE));
        assert!(extent.kind <= 8 && extent.len != 0 && extent.len.is_multiple_of(PAGE));
        last = extent
            .base
            .checked_add(extent.len)
            .expect("boot memory extent overflow");
    }
    for (base, len, kind) in [
        (handoff.physical, handoff.bytes, 6),
        (handoff.kernel_base, handoff.kernel_bytes, 6),
        (handoff.table_base, handoff.table_bytes, 6),
        (handoff.ap_root, handoff.ap_tables_bytes, 8),
        (
            handoff.stack_base,
            gultall_core::boot::STACK_PAGES * PAGE,
            8,
        ),
        (handoff.transition, PAGE, 8),
        (handoff.trampoline, PAGE, 8),
    ] {
        assert!(
            extents
                .iter()
                .any(|extent| extent.base == base && extent.len == len && extent.kind == kind),
            "boot allocation missing from memory inventory {base:#x}"
        );
    }
    assert!(
        RECORD
            .swap(address as *mut Handoff, Ordering::Release)
            .is_null()
    );
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn xhci_bars() -> &'static [XhciBar] {
    let record = handoff();
    // SAFETY: bind validated the array bounds and alignment in the immutable record.
    unsafe {
        core::slice::from_raw_parts(
            (RECORD_VA + record.xhci_bars) as *const XhciBar,
            record.xhci_bar_count as usize,
        )
    }
}

pub(crate) fn inventory() -> &'static [Extent] {
    let record = handoff();
    // SAFETY: bind validated the extent array bounds and alignment.
    unsafe {
        core::slice::from_raw_parts(
            (RECORD_VA + record.extents) as *const Extent,
            record.extent_count as usize,
        )
    }
}

pub(super) fn options() -> &'static [u8] {
    let record = handoff();
    // SAFETY: bind validated the command-line bounds in the immutable record.
    unsafe {
        core::slice::from_raw_parts(
            (RECORD_VA + record.options) as *const u8,
            record.options_len as usize,
        )
    }
}
