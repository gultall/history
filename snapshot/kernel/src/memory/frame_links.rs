//! Physical allocator bookkeeping stored in an explicitly mapped kernel region.
//! Extents index complete admitted pages; physical address gaps cost no entries.
use super::{Frame, PAGE, permanent_map};
use gultall_core::{Error, page_range};

const BASE: u64 = 0xffff_c080_0000_0000;
const LIMIT: u64 = BASE + (1 << 39);
const PHYSICAL_LIMIT: u64 = 0x4000_0000_0000;

#[derive(Clone, Copy)]
struct Extent {
    first: u64,
    end: u64,
    link_index: usize,
}

#[cfg(feature = "qualification")]
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FrameOwner {
    Unmapped = 0,
    Cpu = 1,
    FrameMetadata = 2,
    BootScratch = 3,
    KernelVa = 4,
    PrivateStack = 5,
    UserOwned = 6,
    UserBorrowed = 7,
    PageTable = 8,
    DetachedUser = 9,
}

struct FrameMetadata {
    next: u64,
    #[cfg(feature = "qualification")]
    state: u16,
    #[cfg(feature = "qualification")]
    owner: FrameOwner,
    #[cfg(feature = "qualification")]
    owner_root: u64,
    #[cfg(feature = "qualification")]
    owner_va: u64,
}

#[derive(Clone, Copy)]
pub(super) struct FrameLinks {
    extent_count: usize,
    mapped_end: u64,
}

fn extents() -> impl Iterator<Item = Result<(u64, u64), Error>> {
    crate::boot::inventory()
        .iter()
        .filter(|entry| matches!(entry.kind, 0 | 8))
        .filter_map(|entry| {
            let first = entry.base.max(PAGE);
            let end = entry.base.checked_add(entry.len)?;
            let range = page_range(first, end.saturating_sub(first)).ok()?;
            Some(if range.1 <= PHYSICAL_LIMIT {
                Ok(range)
            } else {
                Err(Error::Unsupported)
            })
        })
}

impl FrameLinks {
    /// Reserve permanent backing using the bootstrap allocator. Called on the
    /// BSP with the kernel root active, before creating process roots.
    #[cfg(not(feature = "qualification"))]
    pub(super) fn prepare() -> Result<Self, Error> {
        let mut extent_count = 0;
        let mut pages = 0u64;
        for range in extents() {
            let (first, end) = range?;
            extent_count += 1;
            pages += (end - first) / PAGE;
        }
        let mut links = Self {
            extent_count,
            mapped_end: BASE,
        };
        let end = links.links_base() + pages * size_of::<FrameMetadata>() as u64;
        if end > LIMIT {
            return Err(Error::Exhausted);
        }
        let mapped_end = end.next_multiple_of(PAGE);
        links.mapped_end = mapped_end;
        for address in (BASE..mapped_end).step_by(PAGE as usize) {
            permanent_map(address, Frame::alloc()?)?;
        }
        Self::write_extents()?;
        Ok(links)
    }

    /// Reserve permanent backing using the bootstrap allocator and retain the
    /// physical frame addresses mapped for metadata so qualification can record
    /// their ownership independently of the page tables.
    #[cfg(feature = "qualification")]
    pub(super) fn prepare() -> Result<(Self, super::BootScratch), Error> {
        let mut extent_count = 0;
        let mut pages = 0u64;
        for range in extents() {
            let (first, end) = range?;
            extent_count += 1;
            pages += (end - first) / PAGE;
        }
        let mut links = Self {
            extent_count,
            mapped_end: BASE,
        };
        let end = links.links_base() + pages * size_of::<FrameMetadata>() as u64;
        if end > LIMIT {
            return Err(Error::Exhausted);
        }
        let mapped_end = end.next_multiple_of(PAGE);
        links.mapped_end = mapped_end;
        let meta_pages = ((mapped_end - BASE) / PAGE) as usize;
        let mut record = super::BootScratch::new(meta_pages * size_of::<u64>())?;
        for (index, address) in (BASE..mapped_end).step_by(PAGE as usize).enumerate() {
            let frame = Frame::alloc()?;
            let physical = frame.physical().value();
            permanent_map(address, frame)?;
            // SAFETY: record has room for meta_pages u64 physical addresses.
            unsafe { record.as_mut_ptr().cast::<u64>().add(index).write(physical) };
        }
        Self::write_extents()?;
        Ok((links, record))
    }

    fn write_extents() -> Result<(), Error> {
        let mut link_index = 0;
        for (index, range) in extents().enumerate() {
            let (first, end) = range?;
            // SAFETY: the BSP owns the newly mapped extent storage.
            unsafe {
                (BASE as *mut Extent).add(index).write(Extent {
                    first,
                    end,
                    link_index,
                });
            }
            link_index += ((end - first) / PAGE) as usize;
        }
        Ok(())
    }

    fn links_base(self) -> u64 {
        BASE + (self.extent_count * size_of::<Extent>()) as u64
    }

    fn entry(self, physical: u64) -> *mut FrameMetadata {
        self.find(physical)
            .expect("frame lies outside managed extents")
    }

    fn find(self, physical: u64) -> Option<*mut FrameMetadata> {
        assert_eq!(physical % PAGE, 0);
        // SAFETY: prepare initialized these immutable extent descriptors.
        let extents =
            unsafe { core::slice::from_raw_parts(BASE as *const Extent, self.extent_count) };
        let index = extents.partition_point(|extent| extent.end <= physical);
        let extent = extents.get(index).filter(|e| e.first <= physical)?;
        Some(
            (self.links_base() as *mut FrameMetadata)
                .wrapping_add(extent.link_index + ((physical - extent.first) / PAGE) as usize),
        )
    }

    /// The caller owns this entry through the free-list lock or a private chain.
    pub(super) unsafe fn read(self, physical: u64) -> u64 {
        // SAFETY: caller excludes concurrent writes to the entry.
        unsafe { core::ptr::addr_of!((*self.entry(physical)).next).read() }
    }

    /// The caller owns this entry through the free-list lock or a private chain.
    pub(super) unsafe fn write(self, physical: u64, next: u64) {
        // SAFETY: caller has exclusive access to the entry.
        unsafe { core::ptr::addr_of_mut!((*self.entry(physical)).next).write(next) }
    }

    #[cfg(feature = "qualification")]
    pub(super) fn mapped_range(self) -> core::ops::Range<u64> {
        BASE..self.mapped_end
    }

    #[cfg(feature = "qualification")]
    pub(super) fn manages(self, physical: u64) -> bool {
        self.find(physical).is_some()
    }

    /// Caller holds the physical allocator lock or exclusive boot ownership.
    #[cfg(feature = "qualification")]
    pub(super) fn state(self, physical: u64) -> *mut u16 {
        // SAFETY: the extent index selects initialized, explicitly mapped metadata.
        unsafe { core::ptr::addr_of_mut!((*self.entry(physical)).state) }
    }

    /// Caller holds the physical allocator lock or exclusive boot ownership.
    #[cfg(feature = "qualification")]
    pub(super) unsafe fn set_owner(self, physical: u64, owner: FrameOwner, root: u64, va: u64) {
        let entry = self.entry(physical);
        // SAFETY: caller excludes concurrent writes to this frame's metadata.
        unsafe {
            core::ptr::addr_of_mut!((*entry).owner).write(owner);
            core::ptr::addr_of_mut!((*entry).owner_root).write(root);
            core::ptr::addr_of_mut!((*entry).owner_va).write(va);
        }
    }

    /// Caller has quiesced CPUs and holds the audited Space's VM guard.
    #[cfg(feature = "qualification")]
    pub(super) fn detached_for_root(self, root: u64) -> u64 {
        // SAFETY: prepare initialized the immutable extent descriptors.
        let extents =
            unsafe { core::slice::from_raw_parts(BASE as *const Extent, self.extent_count) };
        let mut count = 0;
        for extent in extents {
            let pages = ((extent.end - extent.first) / PAGE) as usize;
            for index in extent.link_index..extent.link_index + pages {
                let entry = (self.links_base() as *const FrameMetadata).wrapping_add(index);
                // SAFETY: each index is in the managed table and audit excludes writers.
                let (owner, owner_root) = unsafe { ((*entry).owner, (*entry).owner_root) };
                count += u64::from(owner == FrameOwner::DetachedUser && owner_root == root);
            }
        }
        count
    }

    /// Caller holds the physical allocator lock or quiescent audit ownership.
    #[cfg(feature = "qualification")]
    pub(super) fn owner(self, physical: u64) -> (FrameOwner, u64, u64) {
        let entry = self.entry(physical);
        // SAFETY: caller excludes concurrent writes to this frame's metadata.
        unsafe {
            (
                core::ptr::addr_of!((*entry).owner).read(),
                core::ptr::addr_of!((*entry).owner_root).read(),
                core::ptr::addr_of!((*entry).owner_va).read(),
            )
        }
    }
}
