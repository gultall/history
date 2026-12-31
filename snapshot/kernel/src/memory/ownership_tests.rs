//! Qualification-only ownership and private PTE reference accounting.
use super::FrameLinks;
use super::frame_links::FrameOwner;

const FREE: u16 = u16::MAX;

fn transfer_valid(state: u16, allocate: bool) -> bool {
    state == if allocate { FREE } else { 0 }
}
fn reference_valid(state: u16, add: bool, owned: bool) -> bool {
    state != FREE
        && if add {
            state < FREE - 1 && (!owned || state == 0)
        } else {
            state > 0
        }
}

pub(super) fn prepare() {
    assert!(!transfer_valid(0, true)); // duplicate allocation
    assert!(!transfer_valid(FREE, false)); // double return
    assert!(!transfer_valid(1, false)); // installed reference
    assert!(!reference_valid(1, true, true)); // duplicate owning PTE
    assert!(!reference_valid(FREE, true, false)); // free target
    assert!(reference_valid(1, true, false)); // pinned borrowed leaf
    assert!(transfer_valid(FREE, true) && transfer_valid(0, false));
}

/// Caller holds the allocator lock before the metadata is published.
pub(super) fn mark_free(links: FrameLinks, physical: u64) {
    // SAFETY: boot owns this metadata and marks each free-list member once.
    unsafe {
        links.state(physical).write(FREE);
        links.set_owner(physical, FrameOwner::Unmapped, 0, 0);
    }
}

/// Caller holds the allocator lock across ownership transfer.
pub(super) fn transfer(links: Option<FrameLinks>, physical: u64, allocate: bool) {
    let Some(links) = links else { return };
    // SAFETY: allocator lock excludes every other metadata writer.
    unsafe {
        let slot = links.state(physical);
        assert!(
            transfer_valid(slot.read(), allocate),
            "duplicate allocation/free or referenced frame return {physical:#x}"
        );
        assert_eq!(
            links.owner(physical).0,
            FrameOwner::Unmapped,
            "frame transfer with active mapping owner {physical:#x}"
        );
        slot.write(if allocate { 0 } else { FREE });
        links.set_owner(physical, FrameOwner::Unmapped, 0, 0);
    }
}

/// Caller holds the allocator lock; records live mapping or page-table ownership.
pub(super) fn assign_owner(
    links: FrameLinks,
    physical: u64,
    owner: FrameOwner,
    root: u64,
    va: u64,
) {
    let current = links.owner(physical).0;
    if owner == FrameOwner::UserBorrowed {
        assert!(
            matches!(current, FrameOwner::Unmapped | FrameOwner::UserBorrowed),
            "conflicting borrowed frame owner {current:?} for {physical:#x}"
        );
    } else {
        assert_eq!(
            current,
            FrameOwner::Unmapped,
            "conflicting frame owner {current:?} -> {owner:?} for {physical:#x} at va={va:#x}"
        );
    }
    // SAFETY: allocator lock excludes concurrent metadata writers.
    unsafe { links.set_owner(physical, owner, root, va) };
}

/// Caller holds the allocator lock; clears live mapping or page-table ownership.
pub(super) fn clear_owner(links: FrameLinks, physical: u64) {
    // SAFETY: allocator lock excludes concurrent metadata writers.
    unsafe { links.set_owner(physical, FrameOwner::Unmapped, 0, 0) };
}

/// Caller holds the allocator lock; only private PTE references are counted.
pub(super) fn reference(links: FrameLinks, physical: u64, add: bool, owned: bool) {
    // SAFETY: all private mapping targets are managed frames pinned here.
    unsafe {
        let slot = links.state(physical);
        let count = slot.read();
        assert!(
            reference_valid(count, add, owned),
            "invalid private PTE ownership transition {physical:#x}"
        );
        let next = if add { count + 1 } else { count - 1 };
        slot.write(next);
        if next == 0 {
            links.set_owner(physical, FrameOwner::Unmapped, 0, 0);
        }
    }
}

/// Caller holds the frame allocator lock. Only managed test frames are queried.
pub(super) fn free(links: FrameLinks, physical: u64) -> bool {
    // SAFETY: allocator lock excludes ownership transitions for this frame.
    unsafe { links.state(physical).read() == FREE }
}
