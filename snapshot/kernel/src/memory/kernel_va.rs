//! Shared supervisor virtual allocations backed by managed frames.
//!
//! An owned page's PTE holds its physical owner until retirement. Drop
//! detaches the mapping and queues its address. After all CPUs acknowledge
//! invalidation, a drain returns both the physical frame and the virtual slot.
use super::{FRAMES, Frame, MASK, NX, PAGE, ROOT, WRITE, read_entry, shootdown, write_entry};
use crate::{arch, sync::Lock, threads::SleepLock};
use core::sync::atomic::Ordering;
use gultall_core::{Error, PhysAddr};

// Slot 386 is reserved for the BSP's existing ACPI scratch allocation.
const FIRST: u64 = 0xffff_c180_0000_0000;
const END: u64 = 0xffff_d100_0000_0000;
const DRAIN_THRESHOLD: usize = 128;

struct Arena {
    next: u64,
    free: u64,
    retired: u64,
    retired_count: usize,
    #[cfg(feature = "qualification")]
    table_frames: u64,
    #[cfg(feature = "qualification")]
    live_pages: u64,
}

static DRAIN: SleepLock = SleepLock::new();

static ARENA: Lock<Arena> = Lock::new(Arena {
    next: FIRST,
    free: 0,
    retired: 0,
    retired_count: 0,
    #[cfg(feature = "qualification")]
    table_frames: 0,
    #[cfg(feature = "qualification")]
    live_pages: 0,
});

pub(super) fn seed(root: u64) -> Result<(), Error> {
    for va in (FIRST..END).step_by(1 << 39) {
        let slot = ((va >> 39) & 511) as usize;
        assert_eq!(read_entry(root, slot), 0);
        let child = Frame::alloc()?.into_raw();
        #[cfg(feature = "qualification")]
        super::record_bootstrap_table(child);
        write_entry(root, slot, child | WRITE | 1);
    }
    Ok(())
}

/// Exclusive initialized WB kernel storage with a non-moving virtual
/// address. Raw pointers are valid only while the caller retains the owner.
pub(crate) struct Page(u64);

impl Page {
    pub(crate) fn alloc() -> Result<Self, Error> {
        Self::map(Frame::alloc()?)
    }

    /// Transfer the frame to a stable shared supervisor mapping.
    pub(crate) fn map(frame: Frame) -> Result<Self, Error> {
        if ARENA.lock().retired_count >= DRAIN_THRESHOLD {
            drain();
        }
        // Leave space reclamation and TLB waits outside the arena lock.
        if ARENA.lock().next == END {
            drain();
        }
        let mut arena = ARENA.lock();
        let root = ROOT.load(Ordering::Acquire);
        assert_ne!(root, 0);
        let address = if arena.free != 0 {
            let address = arena.free;
            let (table, slot) = existing_leaf(root, address);
            arena.free = read_entry(table, slot);
            address
        } else {
            let address = arena.next;
            if address == END {
                return Err(Error::Exhausted);
            }
            let tables_added = prepare_leaf(root, address)?;
            #[cfg(feature = "qualification")]
            {
                arena.table_frames += tables_added;
            }
            let _ = tables_added;
            arena.next += PAGE;
            address
        };
        let (table, slot) = existing_leaf(root, address);
        let physical = frame.into_raw();
        write_entry(table, slot, physical | WRITE | NX | 1);
        #[cfg(feature = "qualification")]
        {
            super::track_owner(
                physical,
                super::frame_links::FrameOwner::KernelVa,
                0,
                address,
            );
            arena.live_pages += 1;
        }
        Ok(Self(address))
    }

    pub(crate) fn ptr<T>(&self) -> *mut T {
        self.0 as *mut T
    }

    pub(crate) fn into_raw(self) -> u64 {
        let address = self.0;
        core::mem::forget(self);
        address
    }

    /// # Safety
    /// Transfer the sole mapping owner previously released by into_raw.
    pub(crate) unsafe fn from_raw(address: u64) -> Self {
        assert!((FIRST..END).contains(&address) && address.is_multiple_of(PAGE));
        Self(address)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let mut arena = ARENA.lock();
        let root = ROOT.load(Ordering::Acquire);
        let (table, slot) = existing_leaf(root, self.0);
        let entry = read_entry(table, slot);
        assert_eq!(entry & (NX | WRITE | 1), NX | WRITE | 1);
        let physical = entry & MASK;
        let guard = FRAMES.lock();
        let links = guard.links.expect("kernel VA frame metadata");
        #[cfg(feature = "qualification")]
        super::ownership_tests::clear_owner(links, physical);
        // SAFETY: the arena now owns the detached frame and its metadata entry
        // until a drain has acknowledged invalidation and returned it.
        unsafe { links.write(physical, arena.retired) };
        drop(guard);
        write_entry(table, slot, physical);
        arena.retired = self.0;
        arena.retired_count += 1;
        #[cfg(feature = "qualification")]
        {
            arena.live_pages -= 1;
        }
    }
}

/// Retire the detached pages visible at this barrier. Subsequent detachments
/// stay queued for another drain. The arena lock is never held for a TLB wait.
pub(crate) fn drain() {
    let started = arch::START.load(Ordering::Acquire);
    if started && !arch::preemptible() {
        return;
    }
    // A drain is a barrier for work already in flight as well as queued work.
    // Drop still queues independently under the short arena lock.
    let _drain = started.then(|| DRAIN.cleanup());
    let mut current = {
        let mut arena = ARENA.lock();
        arena.retired_count = 0;
        core::mem::take(&mut arena.retired)
    };
    if current == 0 {
        return;
    }
    let root = ROOT.load(Ordering::Acquire);
    if started {
        shootdown(None);
    } else {
        // Only the BSP uses heap mappings until startup publishes START.
        arch::activate(PhysAddr::new(root).unwrap());
    }
    let links = FRAMES.lock().links.expect("kernel VA frame metadata");
    while current != 0 {
        let physical = {
            let mut arena = ARENA.lock();
            let (table, slot) = existing_leaf(root, current);
            let physical = read_entry(table, slot);
            assert_ne!(physical, 0);
            assert_eq!(physical & MASK, physical);
            // SAFETY: only this drain owns the detached list and its entries.
            let next = unsafe { links.read(physical) };
            write_entry(table, slot, arena.free);
            arena.free = current;
            current = next;
            physical
        };
        // SAFETY: no live kernel owner or stale CPU translation remains.
        drop(unsafe { Frame::from_raw(physical) });
    }
}

fn existing_leaf(root: u64, address: u64) -> (u64, usize) {
    let mut table = root;
    for shift in [39, 30, 21] {
        let entry = read_entry(table, ((address >> shift) & 511) as usize);
        assert_eq!(entry & 129, 1);
        table = entry & MASK;
    }
    (table, ((address >> 12) & 511) as usize)
}

fn prepare_leaf(root: u64, address: u64) -> Result<u64, Error> {
    let top = read_entry(root, ((address >> 39) & 511) as usize);
    assert_eq!(top & 129, 1);
    let pdpt = top & MASK;
    let pdpt_slot = ((address >> 30) & 511) as usize;
    let pd_slot = ((address >> 21) & 511) as usize;
    let middle = read_entry(pdpt, pdpt_slot);
    if middle & 1 == 0 {
        let pd = Frame::alloc()?;
        let pt = Frame::alloc()?;
        let pd_phys = pd.into_raw();
        let pt_phys = pt.into_raw();
        #[cfg(feature = "qualification")]
        {
            super::track_owner(pd_phys, super::frame_links::FrameOwner::PageTable, root, 0);
            super::track_owner(pt_phys, super::frame_links::FrameOwner::PageTable, root, 0);
        }
        // Publish no shared link until all backing has been allocated.
        write_entry(pd_phys, pd_slot, pt_phys | WRITE | 1);
        write_entry(pdpt, pdpt_slot, pd_phys | WRITE | 1);
        return Ok(2);
    } else {
        assert_eq!(middle & 128, 0);
        let pd = middle & MASK;
        if read_entry(pd, pd_slot) & 1 == 0 {
            let pt_phys = Frame::alloc()?.into_raw();
            #[cfg(feature = "qualification")]
            super::track_owner(pt_phys, super::frame_links::FrameOwner::PageTable, root, 0);
            write_entry(pd, pd_slot, pt_phys | WRITE | 1);
            return Ok(1);
        }
    }
    Ok(0)
}

#[cfg(feature = "qualification")]
pub(crate) fn table_frames() -> u64 {
    ARENA.lock().table_frames
}

#[cfg(feature = "qualification")]
pub(crate) fn stats() -> (u64, u64, u64) {
    let arena = ARENA.lock();
    (
        arena.live_pages,
        arena.retired_count as u64,
        arena.table_frames,
    )
}

#[cfg(feature = "qualification")]
pub(super) fn audit_bounds() -> (u64, u64, u64, usize) {
    let arena = ARENA.lock();
    (FIRST, arena.next, arena.live_pages, arena.retired_count)
}

#[cfg(feature = "qualification")]
pub(crate) fn qualify() {
    use super::Space;
    drain();
    let page = Page::alloc().unwrap();
    let address = page.0;
    let root = ROOT.load(Ordering::Acquire);
    let process_root = arch::read_cr3();
    assert_ne!(process_root, root);
    let leaf = Space::lookup_root(root, address).unwrap().unwrap();
    assert_eq!(leaf & (super::USER | NX | WRITE | 1), NX | WRITE | 1);
    assert_eq!(
        Space::lookup_root(process_root, address).unwrap().unwrap() & (MASK | NX | WRITE | 1),
        leaf & (MASK | NX | WRITE | 1)
    );
    let physical = leaf & MASK;
    // SAFETY: the fixture owns the page and its writable mapping.
    unsafe {
        assert_eq!(page.ptr::<u64>().read_volatile(), 0);
        page.ptr::<u64>().write_volatile(u64::MAX);
    }
    let flags = arch::disable();
    drop(page);
    assert_eq!(Space::lookup_root(process_root, address), Ok(None));
    assert!(!Space::test_frame_free(physical));
    arch::restore(flags);

    drain();
    assert!(Space::test_frame_free(physical));
    let recycled = Page::alloc().unwrap();
    assert_eq!(recycled.0, address);
    // SAFETY: the fixture owns the recycled page.
    assert_eq!(unsafe { recycled.ptr::<u64>().read_volatile() }, 0);
    drop(recycled);
    drain();
    crate::log!("M44D kernel VA PASS shared=1 detached=1 pinned=1 recycled=1 zeroed=1\n");
}
