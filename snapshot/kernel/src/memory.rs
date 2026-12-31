//! Unique frame ownership and transactional four-level address spaces.
//! Lower-half leaves are owned by either page tables or pinned backing. Upper-half tables are permanent boot
//! mappings shared by all processes. Live metadata, walks and mutations use a per-Space sleeping lock.
mod boot_audit;
mod clean_image;
pub(crate) mod dma_page;
#[cfg(feature = "m46c-vm-profile")]
mod eager_profile;
pub(crate) mod file;
mod frame_links;
mod image;
pub(crate) mod kernel_va;
#[cfg(feature = "qualification")]
mod ownership_tests;
mod protect;
mod read_target;
mod recursive;
mod regions;
mod resource;
pub(crate) mod surface;
pub(crate) mod temporary;

use crate::{
    boot,
    directory_index::{Index, Node},
    heap::Owned,
    sync::Lock,
    threads::{SleepGuard, SleepLock},
};
use core::cell::{RefCell, UnsafeCell};
use core::sync::atomic::{AtomicU64, Ordering};
use frame_links::FrameLinks;
use gultall_core::{Error, MemoryTotals, PAGE, PhysAddr, VirtAddr};
use image::same_image;
pub(crate) use image::{ImageAdmission, ImageBacking, ImagePin};
use protect::DetachedPages;
pub(crate) use read_target::ReadTarget;
use regions::{RegionBacking, RegionState, Regions};
pub const MMIO: u64 = gultall_core::boot::LOCAL_APIC;
pub const STACK: u64 = 0x700000000000;
pub const STACK_PAGES: u64 = 8;
// The bottom page is a guard. A second absent page separates adjacent
// stacks. 32 KiB of backing leaves space for nested ext4 and DMA allocation.
pub const STACK_SPAN: u64 = (STACK_PAGES + 1) * PAGE;
pub const STACK_TOP: u64 = STACK + STACK_SPAN;
pub const WRITE: u64 = 2;
pub const USER: u64 = 4;
pub const NX: u64 = 1 << 63;
const BORROWED: u64 = 1 << 9;
const CLEAN_IMAGE: u64 = 1 << 10;
const SHARED_FILE: u64 = 1 << 11;
pub(crate) const MASK: u64 = 0x000ffffffffff000;
static FRAMES: Lock<Allocator> = Lock::new(Allocator {
    head: 0,
    zeroed: 0,
    zeroed_count: 0,
    zeroing: 0,
    #[cfg(feature = "qualification")]
    pause_zeroed: false,
    links: None,
    bootstrap: BootstrapFrames {
        entry: 0,
        next: 0,
        end: 0,
    },
    free: 0,
    total: 0,
});
pub static ROOT: AtomicU64 = AtomicU64::new(0);
// Logical dynamic committed data pages. Actual admission owns data/table frames;
// this statistic is not a second admission budget or a publication barrier.
static COMMITTED: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "qualification")]
static FAIL: AtomicU64 = AtomicU64::new(u64::MAX);
#[cfg(feature = "qualification")]
fn allocation_checkpoint() -> Result<(), Error> {
    let left = FAIL.load(Ordering::Relaxed);
    if left != u64::MAX {
        if left == 0 {
            return Err(Error::Exhausted);
        }
        FAIL.store(left - 1, Ordering::Relaxed);
    }
    Ok(())
}

struct Allocator {
    head: u64,
    zeroed: u64,
    zeroed_count: usize,
    zeroing: usize,
    #[cfg(feature = "qualification")]
    pause_zeroed: bool,
    links: Option<FrameLinks>,
    bootstrap: BootstrapFrames,
    free: u64,
    total: u64,
}

/// Startup consumes complete usable pages in ascending physical order. The
/// cursor reserves exactly that prefix until the frame database is mapped.
struct BootstrapFrames {
    entry: usize,
    next: u64,
    end: u64,
}

impl BootstrapFrames {
    fn take(&mut self) -> u64 {
        while self.next == self.end {
            let entry = boot::inventory()
                .get(self.entry)
                .expect("usable memory count disagrees with boot inventory");
            self.entry += 1;
            if entry.kind == 0
                && let Some((start, end)) = usable_pages(entry)
            {
                self.next = start;
                self.end = end;
            }
        }
        let frame = self.next;
        self.next += PAGE;
        frame
    }
}

fn usable_pages(entry: &boot::Entry) -> Option<(u64, u64)> {
    let start = entry.base.max(PAGE);
    gultall_core::page_range(start, (entry.base + entry.len).saturating_sub(start)).ok()
}

impl Allocator {
    fn pop(&mut self) -> (u64, bool) {
        assert_ne!(self.free, 0);
        self.free -= 1;
        let Some(links) = self.links else {
            return (self.bootstrap.take(), false);
        };
        let clean = self.zeroed != 0;
        let head = if clean {
            self.zeroed_count -= 1;
            &mut self.zeroed
        } else {
            &mut self.head
        };
        let physical = *head;
        assert_ne!(physical, 0);
        // SAFETY: this allocator exclusively owns links on the free list.
        *head = unsafe { links.read(physical) };
        (physical, clean)
    }

    fn push(&mut self, physical: u64) {
        let Some(links) = self.links else {
            // Bootstrap construction errors abort startup. Keep reservations
            // made before the database exists until that error is reported.
            return;
        };
        // SAFETY: the caller has surrendered all uses of the frame.
        unsafe { links.write(physical, self.head) };
        self.head = physical;
        self.free += 1;
    }
}

#[cfg(feature = "qualification")]
struct BootstrapTables {
    frames: [u64; 512],
    count: usize,
}

#[cfg(feature = "qualification")]
static BOOTSTRAP_TABLES: Lock<BootstrapTables> = Lock::new(BootstrapTables {
    frames: [0; 512],
    count: 0,
});

#[cfg(feature = "qualification")]
fn record_bootstrap_table(physical: u64) {
    let mut tables = BOOTSTRAP_TABLES.lock();
    assert!(
        tables.count < tables.frames.len(),
        "bootstrap page-table audit buffer overflow"
    );
    let index = tables.count;
    tables.frames[index] = physical;
    tables.count += 1;
}

/// Publish only frames never reserved by the bootstrap cursor. Reservations
/// include the page-table and metadata frames consumed by prepare().
pub fn install_frame_metadata() -> Result<(), Error> {
    #[cfg(not(feature = "qualification"))]
    let links = FrameLinks::prepare()?;
    #[cfg(feature = "qualification")]
    let (links, mut meta_record) = FrameLinks::prepare()?;
    {
        let mut allocator = FRAMES.lock();
        let expected = allocator.free;
        let reserved_until = allocator.bootstrap.next;
        assert!(allocator.links.replace(links).is_none());
        allocator.free = 0;
        #[cfg(feature = "qualification")]
        ownership_tests::prepare();
        for entry in boot::inventory().iter().filter(|entry| entry.kind == 0) {
            let Some((start, end)) = usable_pages(entry) else {
                continue;
            };
            for physical in (start.max(reserved_until)..end).step_by(PAGE as usize) {
                #[cfg(feature = "qualification")]
                ownership_tests::mark_free(links, physical);
                allocator.push(physical);
            }
        }
        assert_eq!(allocator.free, expected);
        #[cfg(feature = "qualification")]
        {
            let root = ROOT.load(Ordering::Acquire);
            let mut tables = BOOTSTRAP_TABLES.lock();
            for &table in &tables.frames[..tables.count] {
                ownership_tests::assign_owner(
                    links,
                    table,
                    frame_links::FrameOwner::PageTable,
                    root,
                    0,
                );
            }
            tables.count = 0;
            let mapped = links.mapped_range();
            let base = mapped.start;
            let count = ((mapped.end - base) / PAGE) as usize;
            let ptr = meta_record.as_mut_ptr().cast::<u64>();
            for index in 0..count {
                // SAFETY: FrameLinks::prepare() recorded count physical addresses.
                let physical = unsafe { ptr.add(index).read() };
                ownership_tests::assign_owner(
                    links,
                    physical,
                    frame_links::FrameOwner::FrameMetadata,
                    0,
                    base + index as u64 * PAGE,
                );
            }
        }
    }
    #[cfg(feature = "qualification")]
    drop(meta_record);
    Ok(())
}

/// Allocation is permitted only in preemptible thread context after startup.
/// Check even when an allocator can satisfy a request without acquiring a frame.
pub fn assert_allocation_context() {
    if crate::arch::START.load(Ordering::Acquire) {
        let flags = crate::arch::disable();
        let c = crate::arch::cpu();
        assert!(
            !c.in_interrupt.load(Ordering::Relaxed),
            "allocation in interrupt context"
        );
        assert_eq!(
            c.preempt.load(Ordering::Relaxed),
            0,
            "allocation in atomic context"
        );
        crate::arch::restore(flags);
    }
}

fn check_frame_allocation() -> Result<(), Error> {
    #[cfg(feature = "console-tests")]
    crate::console_tests::allocation()?;
    #[cfg(feature = "qualification")]
    {
        crate::process_tests::allocation()?;
        crate::filesystem_tests::allocation()?;
        crate::ipc::storage_tests::allocation()?;
    }
    #[cfg(feature = "qualification")]
    allocation_checkpoint()?;
    Ok(())
}

/// The caller exclusively owns the whole managed WB frame.
unsafe fn zero_frame(physical: u64) {
    // SAFETY: exclusive ownership pins the writable page for the entire
    // forward string store. Clearing one word at a time also avoids using
    // the task's SIMD state from kernel context.
    unsafe {
        access_frame(physical, true, |page| {
            core::arch::asm!(
                "cld",
                "rep stosq",
                inout("rdi") page => _,
                inout("rcx") PAGE / 8 => _,
                in("rax") 0u64,
                options(nostack),
            );
        })
    };
}

// A shared 2 MiB reserve covers a short burst of anonymous faults. Refill
// only on normal idle entry, in small batches and with no extra clock wakeups.
const ZERO_RESERVE: usize = 512;
const IDLE_ZERO_BATCH: usize = 8;

/// The current CPU has no runnable work and interrupts are masked.
pub(crate) fn refill_zeroed_on_idle() {
    let mut batch = [0; IDLE_ZERO_BATCH];
    let count = {
        let Some(mut free) = FRAMES.try_lock() else {
            return;
        };
        #[cfg(feature = "qualification")]
        if free.pause_zeroed {
            return;
        }
        if free.free < (2 * ZERO_RESERVE) as u64 {
            return;
        }
        let count = (ZERO_RESERVE - free.zeroed_count - free.zeroing).min(batch.len());
        for p in &mut batch[..count] {
            if free.head == 0 {
                break;
            }
            let links = free.links.expect("idle requires frame metadata");
            *p = free.head;
            // SAFETY: the frame lock owns the dirty free list.
            free.head = unsafe { links.read(*p) };
            free.free -= 1;
            free.zeroing += 1;
            #[cfg(feature = "qualification")]
            ownership_tests::transfer(Some(links), *p, true);
        }
        batch[..count].iter().take_while(|&&p| p != 0).count()
    };
    if count == 0 {
        return;
    }
    for &p in &batch[..count] {
        // SAFETY: the batch owns each frame until it is republished below.
        unsafe { zero_frame(p) };
    }
    let mut free = FRAMES.lock();
    let links = free.links.expect("idle requires frame metadata");
    free.zeroing -= count;
    #[cfg(feature = "qualification")]
    if free.pause_zeroed {
        for &p in &batch[..count] {
            ownership_tests::transfer(Some(links), p, false);
            free.push(p);
        }
        return;
    }
    for &p in &batch[..count] {
        #[cfg(feature = "qualification")]
        ownership_tests::transfer(Some(links), p, false);
        // SAFETY: the slot has been cleared and this code owns the frame.
        unsafe { links.write(p, free.zeroed) };
        free.zeroed = p;
    }
    free.zeroed_count += count;
    free.free += count as u64;
}

/// The reuse witness deliberately needs LIFO allocation of one particular
/// released frame. Set aside idle scrubbing just for the witnessed handoff.
#[cfg(feature = "qualification")]
pub(crate) fn test_lifo_reuse(enabled: bool) {
    let mut free = FRAMES.lock();
    assert_ne!(free.pause_zeroed, enabled);
    free.pause_zeroed = enabled;
    if enabled {
        while free.zeroed != 0 {
            let (physical, zeroed) = free.pop();
            assert!(zeroed);
            free.push(physical);
        }
    }
}

/// # Safety
/// The caller pins the whole normal-RAM frame and permits the requested
/// access for this scope. The callback cannot block or retain the pointer.
pub(crate) unsafe fn access_frame<R>(
    physical: u64,
    writable: bool,
    access: impl FnOnce(*mut u8) -> R,
) -> R {
    // SAFETY: the caller pins the frame for the entire callback.
    let mapping = unsafe { temporary::Slot::map(physical, writable) };
    access(mapping.ptr(0))
}

/// Exclusive managed page. Drop returns it; raw transfer requires exact ownership.
pub struct Frame(PhysAddr);

/// Physically contiguous managed RAM reserved before native drivers start.
/// The boot free list contains descending physical runs. Search those runs
/// without changing the allocator's normal per-frame fast path.
#[cfg(not(feature = "qualification"))]
pub(crate) struct BootFrameRange {
    base: u64,
    pages: u64,
}

#[cfg(not(feature = "qualification"))]
impl BootFrameRange {
    pub(crate) fn allocate(pages: u64, limit: u64) -> Result<Self, Error> {
        assert_allocation_context();
        if pages == 0 || crate::arch::START.load(Ordering::Acquire) {
            return Err(Error::Invalid);
        }
        check_frame_allocation()?;
        let mut allocator = FRAMES.lock();
        let links = allocator.links.ok_or(Error::Invalid)?;
        let mut current = allocator.head;
        let mut before = 0;
        let mut previous = 0;
        let mut count = 0;
        while current != 0 {
            // SAFETY: the allocator lock owns all dirty free-list links.
            let next = unsafe { links.read(current) };
            if current < limit {
                if count == 0 || current + PAGE != previous {
                    before = previous;
                    count = 0;
                }
                count += 1;
                if count == pages {
                    if before == 0 {
                        allocator.head = next;
                    } else {
                        // SAFETY: before is the still-free predecessor of this run.
                        unsafe { links.write(before, next) };
                    }
                    allocator.free -= pages;
                    drop(allocator);
                    let range = Self {
                        base: current,
                        pages,
                    };
                    for page in 0..pages {
                        // SAFETY: the removed run belongs exclusively to range.
                        unsafe { zero_frame(current + page * PAGE) };
                    }
                    return Ok(range);
                }
            } else {
                count = 0;
            }
            previous = current;
            current = next;
        }
        Err(Error::Exhausted)
    }

    pub(crate) fn base(&self) -> u64 {
        self.base
    }
}

#[cfg(not(feature = "qualification"))]
impl Drop for BootFrameRange {
    fn drop(&mut self) {
        let mut allocator = FRAMES.lock();
        for page in 0..self.pages {
            allocator.push(self.base + page * PAGE);
        }
    }
}

impl Frame {
    pub fn alloc() -> Result<Self, Error> {
        assert_allocation_context();
        check_frame_allocation()?;
        #[cfg(feature = "m42b-kernel-bench")]
        let begin = crate::performance::bench::frame_start();
        let (p, zeroed) = {
            let mut a = FRAMES.lock();
            if a.free == 0 {
                drop(a);
                // Reclaim detached stable mappings only when the current
                // context can acknowledge remote invalidation.
                if crate::arch::START.load(Ordering::Acquire) && crate::arch::preemptible() {
                    crate::heap::release_empty_slabs();
                    kernel_va::drain();
                    crate::filesystem::reclaim_system_cache(1);
                    clean_image::reclaim(1, |_| true);
                }
                a = FRAMES.lock();
                if a.free == 0 {
                    return Err(Error::Exhausted);
                }
            }
            let result = a.pop();
            #[cfg(feature = "qualification")]
            ownership_tests::transfer(a.links, result.0, true);
            result
        };
        #[cfg(feature = "m42b-kernel-bench")]
        let popped = begin.map(|_| crate::process::now());
        if !zeroed {
            // SAFETY: the popped frame is exclusively owned.
            unsafe { zero_frame(p) };
        }
        #[cfg(feature = "m42b-kernel-bench")]
        if let (Some(begin), Some(popped)) = (begin, popped) {
            crate::performance::bench::frame_sample(begin, popped);
        }
        Ok(Self(PhysAddr::new(p).expect("corrupt free-list address")))
    }
    pub fn physical(&self) -> PhysAddr {
        self.0
    }
    /// # Safety
    /// The fixture pins this frame and has exclusive access to its first word.
    #[cfg(any(feature = "qualification", feature = "console-tests"))]
    pub(crate) unsafe fn test_store(&self, value: u64) {
        // SAFETY: the fixture owns the aligned first word of this frame.
        unsafe { access_frame(self.0.value(), true, |p| p.cast::<u64>().write(value)) };
    }

    /// # Safety
    /// The fixture excludes writes to this frame and pins it for the read.
    #[cfg(any(feature = "qualification", feature = "console-tests"))]
    pub(crate) unsafe fn test_load(&self) -> u64 {
        // SAFETY: the fixture pins the aligned first word for this read.
        unsafe { access_frame(self.0.value(), false, |p| p.cast::<u64>().read()) }
    }
    /// Borrow this frame's initialized bytes for a bounded synchronous read.
    /// The callback must not block, change roots, or take another frame mapping.
    pub(crate) fn with_bytes<R>(&self, read: impl FnOnce(&[u8]) -> R) -> R {
        let physical = self.0.value();
        // SAFETY: borrowing the frame pins it for this scope.
        unsafe {
            access_frame(physical, false, |ptr| {
                read(core::slice::from_raw_parts(ptr, PAGE as usize))
            })
        }
    }

    pub(crate) fn write_bytes(&mut self, offset: usize, bytes: &[u8]) {
        let end = offset
            .checked_add(bytes.len())
            .expect("frame write overflow");
        self.with_bytes_mut(|frame| frame[offset..end].copy_from_slice(bytes));
    }

    pub(crate) fn clear_tail(&mut self, offset: usize) {
        self.with_bytes_mut(|frame| frame[offset..].fill(0));
    }

    /// Apply a bounded synchronous edit to a uniquely owned normal-RAM frame.
    pub(crate) fn with_bytes_mut<R>(&mut self, write: impl FnOnce(&mut [u8]) -> R) -> R {
        let physical = self.0.value();
        // SAFETY: the unique frame borrow pins exclusive access for the callback.
        unsafe {
            access_frame(physical, true, |ptr| {
                write(core::slice::from_raw_parts_mut(ptr, PAGE as usize))
            })
        }
    }

    pub(crate) fn copy_from(&mut self, source: &Self) {
        source.with_copy_source(|bytes| self.write_bytes(0, bytes));
    }

    fn with_copy_source(&self, read: impl FnOnce(&[u8])) {
        let physical = self.0.value();
        // SAFETY: the borrow pins the source while the destination uses the primary slot.
        let mapping = unsafe { temporary::Slot::copy_source(physical) };
        // SAFETY: the source borrow pins its initialized bytes for this callback.
        read(unsafe { core::slice::from_raw_parts(mapping.ptr(0), PAGE as usize) });
    }

    // These copies may race coherent userspace accesses. Assembly performs
    // raw machine accesses without creating Rust references to the shared
    // bytes. The slot and the retained frame keep both addresses valid.
    ///
    /// # Safety
    /// The frame must own ordinary byte storage that permits concurrent raw access.
    pub(crate) unsafe fn read_shared(&self, offset: usize, dst: &mut [u8]) {
        assert!(offset <= PAGE as usize && dst.len() <= PAGE as usize - offset);
        if dst.is_empty() {
            return;
        }
        // SAFETY: self pins backing and this copy does not nest frame mappings.
        let slot = unsafe { temporary::Slot::map(self.0.value(), false) };
        shared_bytes(dst.as_mut_ptr(), slot.ptr(offset as u64), dst.len());
    }

    /// # Safety
    /// The owner must allow the range to be overwritten through this alias.
    pub(crate) unsafe fn write_shared(&self, offset: usize, src: &[u8]) {
        assert!(offset <= PAGE as usize && src.len() <= PAGE as usize - offset);
        if src.is_empty() {
            return;
        }
        // SAFETY: self pins backing and this copy does not nest frame mappings.
        let slot = unsafe { temporary::Slot::map(self.0.value(), true) };
        shared_bytes(slot.ptr(offset as u64), src.as_ptr(), src.len());
    }

    pub fn into_raw(self) -> u64 {
        let p = self.0.value();
        core::mem::forget(self);
        p
    }
    /// # Safety
    /// Caller transfers the sole ownership of an allocated managed frame.
    pub unsafe fn from_raw(p: u64) -> Self {
        Self(PhysAddr::new(p).expect("invalid owned frame address"))
    }
}
fn shared_bytes(dst: *mut u8, src: *const u8, count: usize) {
    // SAFETY: private callers pin the physical frame and the distinct buffer,
    // verify both extents and keep the temporary mapping on this CPU.
    unsafe {
        core::arch::asm!("cld", "rep movsb",
            inout("rdi") dst => _, inout("rsi") src => _, inout("rcx") count => _,
            options(nostack));
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        #[cfg(feature = "m39e-mapping-tests")]
        crate::mapping_tests::reclaim_frame(self.0.value());
        {
            let mut a = FRAMES.lock();
            #[cfg(feature = "qualification")]
            ownership_tests::transfer(a.links, self.0.value(), false);
            a.push(self.0.value());
        }
    }
}
#[cfg(feature = "qualification")]
pub fn committed_count() -> u64 {
    COMMITTED.load(Ordering::Relaxed)
}
pub fn free_count() -> u64 {
    #[cfg(feature = "qualification")]
    if crate::arch::START.load(Ordering::Acquire) && crate::arch::preemptible() {
        crate::heap::release_empty_slabs();
        kernel_va::drain();
    }
    let free = FRAMES.lock();
    // Idle scrub batches remain allocator inventory. Taking an inventory
    // sample during an idle refill must not look like a client allocation.
    free.free + free.zeroing as u64
}
pub(crate) fn physical_usage() -> (u64, u64) {
    let frames = FRAMES.lock();
    (frames.total * PAGE, frames.free * PAGE)
}
#[cfg(feature = "qualification")]
pub fn fail_after(n: u64) {
    FAIL.store(n, Ordering::Relaxed);
}

pub fn init() -> MemoryTotals {
    let mut totals = MemoryTotals::new();
    for e in boot::inventory() {
        totals
            .add(e.base, e.len, e.kind == 0)
            .expect("invalid boot memory map");
    }
    {
        let mut allocator = FRAMES.lock();
        allocator.total = totals.usable / PAGE;
        allocator.free = allocator.total;
    }
    totals
}

pub fn report(totals: &MemoryTotals) {
    crate::klog::public!(
        "MEMORY supplied={} usable={} reserved={} free={}",
        totals.supplied,
        totals.usable,
        totals.supplied - totals.usable,
        free_count() * PAGE
    );
}

#[derive(Clone)]
enum ExecutablePageSource {
    Static {
        snapshot: crate::vfs::ExecutableSnapshot,
        segment: gultall_core::elf::Segment,
    },
    Image {
        admission: ImagePin,
        segment: gultall_core::elf::Segment,
    },
}

impl ExecutablePageSource {
    fn clean_page(
        &self,
        va: u64,
    ) -> Option<(
        clean_image::Key,
        &crate::fs_ref::Strong<crate::node::DiskExecutable>,
    )> {
        let image = self.disk_image()?;
        let segment = self.segment();
        // A writable ELF segment may have private relocations even after
        // RELRO sealing. Partial pages also have private zero-filled bytes.
        if segment.flags & 2 != 0
            || va < segment.address
            || va + PAGE > segment.address + segment.filesz
        {
            return None;
        }
        let offset = segment.offset + (va - segment.address);
        let (mount, inode) = image.identity();
        offset
            .is_multiple_of(PAGE)
            .then_some(((mount, inode, offset), image))
    }

    fn disk_image(&self) -> Option<&crate::fs_ref::Strong<crate::node::DiskExecutable>> {
        use crate::vfs::ExecutableSnapshot::Ext4;
        match self {
            Self::Static {
                snapshot: Ext4(image),
                ..
            } => Some(image),
            Self::Image { admission, .. } => match &admission.backing {
                ImageBacking::Snapshot(Ext4(image)) => Some(image),
                _ => None,
            },
            _ => None,
        }
    }

    fn image(&self) -> Option<&ImagePin> {
        match self {
            Self::Static { .. } => None,
            Self::Image { admission, .. } => Some(admission),
        }
    }

    fn segment(&self) -> gultall_core::elf::Segment {
        match self {
            Self::Static { segment, .. } | Self::Image { segment, .. } => *segment,
        }
    }

    fn disk_backed(&self) -> bool {
        match self {
            Self::Static { snapshot, .. } => snapshot.disk_backed(),
            Self::Image { admission, .. } => match &admission.backing {
                ImageBacking::Snapshot(snapshot) => snapshot.disk_backed(),
                ImageBacking::Staged(_) => false,
            },
        }
    }

    fn read_into(&self, at: usize, target: ReadTarget<'_>) -> Result<(), crate::vfs::FsError> {
        match self {
            Self::Static { snapshot, .. } => snapshot.read_into(at, target),
            Self::Image { admission, .. } => match &admission.backing {
                ImageBacking::Snapshot(snapshot) => snapshot.read_into(at, target),
                ImageBacking::Staged(bytes) => {
                    let ReadTarget::Frame { frame, range } = target else {
                        unreachable!("image fill requires a frame target");
                    };
                    frame
                        .with_bytes_mut(|mapped| bytes.read(at, &mut mapped[range]))
                        .map_err(|_| crate::vfs::FsError::Invalid)?;
                    Ok(())
                }
            },
        }
    }

    fn same_admission(&self, other: &Self) -> bool {
        match (self.image(), other.image()) {
            (Some(a), Some(b)) => same_image(a, b) && same_segment(self.segment(), other.segment()),
            // A legacy executable region has no runtime removal or replacement path.
            (None, None) => same_segment(self.segment(), other.segment()),
            _ => false,
        }
    }
}

fn same_segment(a: gultall_core::elf::Segment, b: gultall_core::elf::Segment) -> bool {
    a.address == b.address
        && a.offset == b.offset
        && a.filesz == b.filesz
        && a.memsz == b.memsz
        && a.flags == b.flags
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageError {
    Vm(Error),
    Backing,
    FileIo,
    FileEof,
}

enum PreparedPage {
    Private(Frame),
    Clean(Owned<Node<clean_image::Mapping>>),
    SharedFile(Owned<Node<file::ResidentPage>>),
}

impl PageError {
    fn copy_error(self) -> Error {
        match self {
            Self::Vm(error) => error,
            _ => Error::Invalid,
        }
    }
}

impl From<Error> for PageError {
    fn from(error: Error) -> Self {
        Self::Vm(error)
    }
}

impl From<crate::vfs::FsError> for PageError {
    fn from(error: crate::vfs::FsError) -> Self {
        match error {
            crate::vfs::FsError::NoMemory => Self::Vm(Error::Exhausted),
            crate::vfs::FsError::Cancelled => Self::Vm(Error::Invalid),
            _ => Self::Backing,
        }
    }
}

pub struct Space {
    root: Option<Frame>,
    regions: UnsafeCell<Regions>,
    detached: UnsafeCell<DetachedPages>,
    clean_images: UnsafeCell<Index<clean_image::Mapping>>,
    shared_files: UnsafeCell<Index<file::ResidentPage>>,
    vm_revision: AtomicU64,
    pub(crate) image_protection: Option<crate::login::Subject>,
    vm_lock: crate::threads::SleepLock,
    // Copy transactions pin removals across temporary releases of vm_lock.
    resident_fence: crate::threads::SleepLock,
    disk_fill: crate::threads::SleepLock,
    #[cfg(feature = "m39e-mapping-tests")]
    pub(crate) mapping_probe: crate::mapping_tests::Probe,
    resident_pages: AtomicU64,
}
impl Space {
    pub const fn empty() -> Self {
        Self {
            root: None,
            vm_lock: crate::threads::SleepLock::new(),
            resident_fence: crate::threads::SleepLock::new(),
            disk_fill: crate::threads::SleepLock::new(),
            #[cfg(feature = "m39e-mapping-tests")]
            mapping_probe: crate::mapping_tests::Probe::new(),
            regions: UnsafeCell::new(Regions::new()),
            detached: UnsafeCell::new(DetachedPages::new()),
            clean_images: UnsafeCell::new(Index::new()),
            shared_files: UnsafeCell::new(Index::new()),
            vm_revision: AtomicU64::new(0),
            image_protection: None,
            resident_pages: AtomicU64::new(0),
        }
    }
    fn root(&self) -> &Frame {
        self.root.as_ref().expect("uninitialized root")
    }
    pub fn new() -> Result<Self, Error> {
        let s = Self {
            root: Some(Frame::alloc()?),
            vm_lock: crate::threads::SleepLock::new(),
            resident_fence: crate::threads::SleepLock::new(),
            disk_fill: crate::threads::SleepLock::new(),
            #[cfg(feature = "m39e-mapping-tests")]
            mapping_probe: crate::mapping_tests::Probe::new(),
            regions: UnsafeCell::new(Regions::new()),
            detached: UnsafeCell::new(DetachedPages::new()),
            clean_images: UnsafeCell::new(Index::new()),
            shared_files: UnsafeCell::new(Index::new()),
            vm_revision: AtomicU64::new(0),
            image_protection: None,
            resident_pages: AtomicU64::new(0),
        };
        let kernel = ROOT.load(Ordering::Acquire);
        if kernel != 0 {
            // Shared upper-half address/permission fields are immutable; volatile
            // whole-entry reads also tolerate hardware-maintained Accessed bits.
            for slot in (256..512).filter(|&slot| slot != recursive::INDEX) {
                let value = read_entry(kernel, slot);
                write_entry(s.cr3().value(), slot, value);
            }
        }
        let root = s.cr3().value();
        #[cfg(feature = "qualification")]
        track_owner(root, frame_links::FrameOwner::PageTable, root, 0);
        write_entry(root, recursive::INDEX, recursive::root_entry(root));
        Ok(s)
    }
    pub fn cr3(&self) -> PhysAddr {
        self.root().physical()
    }
    pub(crate) fn resident_bytes(&self) -> u64 {
        self.resident_pages.load(Ordering::Relaxed) * PAGE
    }
    /// # Safety
    /// Qualification caller pins the granted RAM frame until this space retires.
    /// This borrowed leaf never transfers ownership and is not a general IPC API.
    #[cfg(feature = "qualification")]
    pub unsafe fn map_test_shared(&mut self, va: VirtAddr, pa: PhysAddr) -> Result<(), Error> {
        gultall_core::user_range(va.value(), PAGE)?;
        self.fixed(va.value(), PAGE)?;
        self.map_raw(va.value(), pa.value(), USER | WRITE | NX | BORROWED)?;
        self.resident_pages.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    /// Consumes the leaf frame: success transfers it to this space; failure
    /// releases it to the allocator. Any intermediate tables remain owned by
    /// this unpublished space and are reclaimed by Drop.
    pub fn map(&mut self, va: VirtAddr, frame: Frame, flags: u64) -> Result<(), Error> {
        if flags & USER != 0 {
            gultall_core::user_range(va.value(), PAGE)?;
            self.fixed(va.value(), PAGE)?;
        } else if !(STACK..0x710000000000).contains(&va.value()) {
            return Err(Error::Invalid);
        }
        self.map_raw(va.value(), frame.physical().value(), flags)?;
        frame.into_raw();
        if flags & USER != 0 {
            self.resident_pages.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
    fn map_raw(&mut self, va: u64, pa: u64, flags: u64) -> Result<(), Error> {
        Self::map_root(self.root().physical().value(), va, pa, flags)
    }
    // Caller owns an unpublished space, or the sole BSP boot mutation of ROOT.
    // Raw volatile entries also account for hardware-maintained accessed bits.
    fn map_root(root: u64, va: u64, pa: u64, flags: u64) -> Result<(), Error> {
        Self::map_root_mode(root, va, pa, flags, false)
    }
    fn map_root_mode(root: u64, va: u64, pa: u64, flags: u64, live: bool) -> Result<(), Error> {
        if va & (PAGE - 1) != 0 || pa & (PAGE - 1) != 0 {
            return Err(Error::Invalid);
        }
        let table = Self::ensure_leaf_table(root, va, live)?;
        if read_walk_entry(root, table, va, 12) & 1 != 0 {
            return Err(Error::Invalid);
        }
        Self::publish_leaf(root, table, va, pa, flags, live);
        Ok(())
    }

    fn ensure_leaf_table(root: u64, va: u64, live: bool) -> Result<u64, Error> {
        let mut table = root;
        for shift in [39, 30, 21] {
            let mut entry = read_walk_entry(root, table, va, shift);
            if entry & 1 == 0 {
                #[cfg(feature = "m39d-paging-tests")]
                crate::paging_tests::table_allocation(root, va, shift, live)?;
                #[cfg(feature = "m39e-mapping-tests")]
                crate::mapping_tests::table_allocation(root, va, shift, live)?;
                entry = Frame::alloc()?.into_raw() | 7;
                #[cfg(feature = "m39e-mapping-tests")]
                crate::mapping_tests::table_allocated(root, va, entry & MASK, live);
                #[cfg(feature = "qualification")]
                {
                    let table_phys = entry & MASK;
                    let kernel = ROOT.load(Ordering::Acquire);
                    if kernel != 0 && root != kernel {
                        track_reference(table_phys, true, true);
                        track_owner(table_phys, frame_links::FrameOwner::PageTable, root, 0);
                    } else if FRAMES.lock().links.is_some() {
                        track_owner(table_phys, frame_links::FrameOwner::PageTable, root, 0);
                    } else {
                        record_bootstrap_table(table_phys);
                    }
                }
                write_walk_entry(root, table, va, shift, entry);
                if live {
                    refresh_local(root);
                }
            }
            if entry & 128 != 0 {
                return Err(Error::Invalid);
            }
            table = entry & MASK;
        }
        Ok(table)
    }

    fn publish_leaf(root: u64, table: u64, va: u64, pa: u64, flags: u64, live: bool) {
        #[cfg(feature = "qualification")]
        if ROOT.load(Ordering::Acquire) != 0 && root != ROOT.load(Ordering::Relaxed) {
            track_reference(pa, true, flags & BORROWED == 0);
            let (owner, owner_root, owner_va) = if flags & USER != 0 {
                if flags & BORROWED != 0 {
                    (frame_links::FrameOwner::UserBorrowed, 0, 0)
                } else {
                    (frame_links::FrameOwner::UserOwned, root, va)
                }
            } else {
                (frame_links::FrameOwner::PrivateStack, root, va)
            };
            track_owner(pa, owner, owner_root, owner_va);
        }
        write_walk_entry(root, table, va, 12, pa | flags | 1);
        if live {
            refresh_local(root);
        }
    }
    pub(crate) fn lookup_root(root: u64, va: u64) -> Result<Option<u64>, Error> {
        walk_from(root, va, 1)
    }

    fn lookup_active(&self, va: u64, required: u64) -> Result<Option<u64>, Error> {
        let root = self.cr3().value();
        if let Some(view) = recursive::ActiveRoot::borrow(root) {
            return view.lookup(va, required);
        }
        // Qualification observers can hold a resident guard on an inactive
        // process. Its VM lock pins the same physical walk used at construction.
        walk_from(root, va, required)
    }
    /// Copies from resident or demand-populated pages, including file data.
    /// May sleep for backing I/O. Callers stage input before taking locks used
    /// by the pager or its backend.
    /// # Safety
    /// Caller pins this Space for the call and executes in preemptible thread
    /// context under this Space’s active root. No direct user pointer is dereferenced.
    pub unsafe fn copy_user(&self, start: u64, buf: &mut [u8]) -> Result<(), Error> {
        let vm = self.resident()?;
        #[cfg(feature = "qualification")]
        crate::threads::tests::copy_step();
        vm.read_inner(start, buf, true)
    }
}
/// Pins user mappings. Static ELF buffers can populate lazily. Anonymous and
/// file-data buffers must already be resident for this interface.
pub struct Resident<'a> {
    space: &'a Space,
    guard: RefCell<Option<crate::threads::SleepGuard<'a>>>,
    _fence: Option<crate::threads::SleepGuard<'a>>,
}
type RemovalGuards<'a> = (Option<SleepGuard<'a>>, SleepGuard<'a>);

impl Space {
    pub fn resident(&self) -> Result<Resident<'_>, Error> {
        let (fence, vm) = self.lock_removals(false)?;
        Ok(Resident {
            space: self,
            guard: RefCell::new(Some(vm)),
            _fence: fence,
        })
    }

    /// The VM lock orders transactions that predate fence activation against
    /// publication. Once activated, take the fence before the VM lock.
    fn lock_removals(&self, cleanup: bool) -> Result<RemovalGuards<'_>, Error> {
        fn acquire(lock: &SleepLock, cleanup: bool) -> Result<SleepGuard<'_>, Error> {
            if cleanup {
                Ok(lock.cleanup())
            } else {
                lock.lock()
            }
        }
        let vm = acquire(&self.vm_lock, cleanup)?;
        // SAFETY: the VM guard pins the publication flag.
        if !unsafe { (*self.regions.get()).needs_removal_fence } {
            return Ok((None, vm));
        }
        drop(vm);
        let fence = acquire(&self.resident_fence, cleanup)?;
        Ok((Some(fence), acquire(&self.vm_lock, cleanup)?))
    }

    #[cfg(feature = "console-tests")]
    pub(crate) fn vm_waiter_count(&self) -> usize {
        self.vm_lock.waiter_count() + self.resident_fence.waiter_count()
    }

    #[cfg(feature = "m39e-mapping-tests")]
    pub(crate) fn mapping_waiters(&self) -> u64 {
        (self.disk_fill.waiter_count() as u64) << 32
            | (self.vm_lock.waiter_count() as u64) << 16
            | self.resident_fence.waiter_count() as u64
    }
}
impl Resident<'_> {
    /// A short RAM transfer pins at most two already resident pages. Missing
    /// pages use the ordinary staged I/O path, which may populate them.
    pub(crate) fn io_range(
        &self,
        start: u64,
        len: usize,
        write_to_user: bool,
    ) -> Option<ResidentIo<'_>> {
        assert!((1..=PAGE as usize).contains(&len));
        gultall_core::user_range(start, len as u64).ok()?;
        let required = USER | 1 | if write_to_user { WRITE } else { 0 };
        let root = self.space.cr3().value();
        let active = recursive::ActiveRoot::borrow(root)?;
        let mut frames = [active.lookup(start, required).ok()?? & MASK, 0];
        let offset = (start % PAGE) as usize;
        if offset + len > PAGE as usize {
            let next = start + PAGE - offset as u64;
            frames[1] = active.lookup(next, required).ok()?? & MASK;
        }
        Some(ResidentIo {
            frames,
            offset,
            len,
            write_to_user,
            _pin: core::marker::PhantomData,
        })
    }

    /// Translate an aligned resident user word before taking a futex lock.
    pub(crate) fn futex_word(&self, address: u64) -> Result<FutexWord<'_>, Error> {
        gultall_core::user_range(address, 4)?;
        if address & 3 != 0 {
            return Err(Error::Invalid);
        }
        let page = self.page(address, 1, false)?;
        Ok(FutexWord {
            physical: page + (address & (PAGE - 1)),
            _pin: core::marker::PhantomData,
        })
    }

    fn page(&self, address: u64, access: u64, demand: bool) -> Result<u64, Error> {
        let required = USER | 1 | if access == 2 { WRITE } else { 0 };
        let lookup = || {
            self.space
                .lookup_active(address, required)
                .map(|leaf| leaf.map(|entry| entry & MASK))
        };
        if let Some(page) = lookup()? {
            return Ok(page);
        }
        // SAFETY: this guard owns the VM lock and found an absent translation.
        let backing = unsafe { self.space.page_backing_locked(address, access, demand)? };
        match backing {
            Some(true) => {
                // The fence keeps all earlier validations pinned. No disk
                // I/O or pager wait happens while holding the VM lock.
                drop(self.guard.borrow_mut().take().unwrap());
                let result = self.space.fill_disk(address, access, false);
                *self.guard.borrow_mut() = Some(self.space.vm_lock.cleanup());
                result.map_err(PageError::copy_error)?;
            }
            Some(false) => {
                // SAFETY: this guard owns the VM lock throughout population.
                unsafe {
                    self.space
                        .demand_page_locked(address, access, false, None)?
                };
            }
            None if demand => {
                // SAFETY: this guard owns the VM lock throughout population.
                unsafe {
                    self.space
                        .demand_page_locked(address, access, false, None)?
                };
            }
            None => return Err(Error::Invalid),
        }
        lookup()?.ok_or(Error::Invalid)
    }

    /// Validate all writable resident pages before an attachment transaction.
    /// The retained guard excludes mapping changes until delivery is finalized.
    pub fn writable(&self, start: u64, len: u64) -> Result<(), Error> {
        if len == 0 {
            return Ok(());
        }
        gultall_core::user_range(start, len)?;
        let mut offset = 0;
        while offset < len {
            let va = start + offset;
            self.page(va, 2, false)?;
            offset += (4096 - (va & 4095)).min(len - offset);
        }
        Ok(())
    }

    /// Copies user-readable mappings under the VM guard, which pins every
    /// source frame. Partial output on error stays kernel-local.
    pub fn read(&self, start: u64, bytes: &mut [u8]) -> Result<(), Error> {
        self.read_inner(start, bytes, false)
    }

    fn read_inner(&self, start: u64, bytes: &mut [u8], demand: bool) -> Result<(), Error> {
        gultall_core::user_range(start, bytes.len() as u64)?;
        let mut offset = 0;
        while offset < bytes.len() {
            let va = start + offset as u64;
            let physical = self.page(va, 1, demand)?;
            let n = (4096 - (va & 4095) as usize).min(bytes.len() - offset);
            // SAFETY: the resident guard pins the frame throughout the copy.
            let slot = unsafe { temporary::Slot::map(physical, false) };
            // SAFETY: the validated range fits in the pinned, mapped page.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    slot.ptr(va & (PAGE - 1)),
                    bytes.as_mut_ptr().add(offset),
                    n,
                );
            }
            offset += n;
        }
        Ok(())
    }
    /// May partially modify the destination on failure. Every level must grant
    /// user write access; the sleeping guard excludes release and protection changes.
    pub fn write(&self, start: u64, bytes: &[u8]) -> Result<(), Error> {
        gultall_core::user_range(start, bytes.len() as u64)?;
        let mut offset = 0;
        while offset < bytes.len() {
            let va = start + offset as u64;
            let physical = self.page(va, 2, false)?;
            let n = (4096 - (va & 4095) as usize).min(bytes.len() - offset);
            // SAFETY: the resident guard pins the writable frame throughout the copy.
            let slot = unsafe { temporary::Slot::map(physical, true) };
            // SAFETY: the validated range fits in the pinned, mapped page.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    bytes.as_ptr().add(offset),
                    slot.ptr(va & (PAGE - 1)),
                    n,
                );
            }
            offset += n;
        }
        Ok(())
    }
}

/// The VM guard owns the user mappings for the whole RAM-file operation.
/// The physical addresses may outlive a sleep, but their slot guards may not.
pub(crate) struct ResidentIo<'a> {
    frames: [u64; 2],
    offset: usize,
    pub(crate) len: usize,
    write_to_user: bool,
    _pin: core::marker::PhantomData<&'a ()>,
}

impl ResidentIo<'_> {
    pub(crate) fn read_from_frame(&self, at: usize, frame: &Frame, within: usize, len: usize) {
        assert!(self.write_to_user);
        self.copy_frame(at, frame, within, len);
    }

    pub(crate) fn write_to_frame(&self, at: usize, frame: &mut Frame, within: usize, len: usize) {
        assert!(!self.write_to_user);
        self.copy_frame(at, frame, within, len);
    }

    fn copy_frame(&self, at: usize, frame: &Frame, within: usize, len: usize) {
        assert!(at + len <= self.len && within + len <= PAGE as usize);
        self.for_each_page(at, len, |user, user_offset, done, count| {
            let file = frame.physical().value();
            assert_ne!(file, user, "private RAM file frame is aliased by userspace");
            let (src, source_offset, dst, destination_offset) = if self.write_to_user {
                (file, within + done, user, user_offset)
            } else {
                (user, user_offset, file, within + done)
            };
            // SAFETY: the VM guard pins user frames, the inode lock and Frame
            // borrow pin the file page, and neither slot spans a blocking call.
            unsafe {
                let source = temporary::Slot::copy_source(src);
                let destination = temporary::Slot::map(dst, true);
                core::ptr::copy_nonoverlapping(
                    source.ptr(source_offset as u64),
                    destination.ptr(destination_offset as u64),
                    count,
                );
            }
        });
    }

    pub(crate) fn clear(&self, at: usize, len: usize) {
        assert!(self.write_to_user && at + len <= self.len);
        self.for_each_page(at, len, |user, offset, _, count| {
            // SAFETY: the VM guard pins a validated writable user frame.
            unsafe { access_frame(user, true, |ptr| ptr.add(offset).write_bytes(0, count)) };
        });
    }

    pub(crate) fn write_bytes(&self, at: usize, bytes: &[u8]) {
        assert!(self.write_to_user && at + bytes.len() <= self.len);
        self.for_each_page(at, bytes.len(), |user, offset, done, count| {
            // SAFETY: the VM guard pins a validated writable user frame.
            unsafe {
                access_frame(user, true, |ptr| {
                    core::ptr::copy_nonoverlapping(bytes.as_ptr().add(done), ptr.add(offset), count)
                })
            };
        });
    }

    fn for_each_page(
        &self,
        at: usize,
        len: usize,
        mut visit: impl FnMut(u64, usize, usize, usize),
    ) {
        let mut done = 0;
        while done < len {
            let absolute = self.offset + at + done;
            let offset = absolute % PAGE as usize;
            let count = (PAGE as usize - offset).min(len - done);
            visit(self.frames[absolute / PAGE as usize], offset, done, count);
            done += count;
        }
    }
}

pub(crate) struct FutexWord<'a> {
    physical: u64,
    _pin: core::marker::PhantomData<&'a ()>,
}

impl FutexWord<'_> {
    pub(crate) fn load(&self) -> u32 {
        let offset = self.physical & (PAGE - 1);
        // SAFETY: the Resident borrow pins the aligned normal-RAM frame.
        let slot = unsafe { temporary::Slot::map(self.physical - offset, false) };
        let value: u32;
        // SAFETY: the aligned word fits in the slot and the guard is live.
        // A single aligned x86 load is atomic with concurrent userspace stores.
        unsafe {
            core::arch::asm!(
                "mov {value:e}, dword ptr [{mapped}]",
                mapped = in(reg) slot.ptr(offset),
                value = lateout(reg) value,
                options(readonly, nostack, preserves_flags),
            );
        }
        value
    }
}
fn release_table(p: u64, level: u8) {
    for i in 0..512 {
        let e = read_entry(p, i);
        if e & 1 == 0 {
            continue;
        }
        #[cfg(feature = "qualification")]
        track_reference(e & MASK, false, false);
        if level == 1 && e & BORROWED != 0 {
            continue;
        }
        if level > 1 {
            release_table(e & MASK, level - 1);
        }
        // SAFETY: each lower-half table/leaf has exactly one owning parent.
        drop(unsafe { Frame::from_raw(e & MASK) });
        #[cfg(feature = "qualification")]
        crate::vm_tests::reap_step();
    }
}
#[cfg(feature = "m39d-paging-tests")]
impl Space {
    pub(crate) fn paging_probe_root(&mut self) -> Option<u64> {
        (self.root.is_some() && self.regions.get_mut().has_paging_probe())
            .then(|| self.cr3().value())
    }
}
impl Drop for Space {
    fn drop(&mut self) {
        // SAFETY: Space is private or reaper owns it after complete CPU quiescence.
        if self.root.is_none() {
            return;
        }
        #[cfg(feature = "m39d-paging-tests")]
        let trace = self.regions.get_mut().has_paging_probe();
        for i in 0..256 {
            let e = read_entry(self.cr3().value(), i);
            if e & 1 != 0 {
                #[cfg(feature = "qualification")]
                track_reference(e & MASK, false, false);
                release_table(e & MASK, 3);
                // SAFETY: this root owns each present lower-half table exactly once.
                drop(unsafe { Frame::from_raw(e & MASK) });
            }
        }
        // Shared region pins outlive every translation, including leaves of a
        // retired root that never went through an explicit unmap.
        *self.detached.get_mut() = DetachedPages::new();
        *self.clean_images.get_mut() = Index::new();
        *self.shared_files.get_mut() = Index::new();
        *self.regions.get_mut() = Regions::new();
        #[cfg(feature = "qualification")]
        clear_owner(self.cr3().value());
        #[cfg(feature = "m39d-paging-tests")]
        if trace {
            crate::paging_tests::retired(self.cr3().value());
        }
    }
}

pub(crate) fn adopt_native_root(root: u64) -> Result<(), Error> {
    assert_eq!(root, crate::arch::read_cr3());
    let handoff = boot::handoff();
    boot_audit::validate(handoff);
    detach_boot_leaf(root, handoff.transition, handoff.transition);
    kernel_va::seed(root)?;
    ROOT.store(root, Ordering::Release);
    crate::klog::public!("BOOT 5: native sparse kernel root active");
    Ok(())
}

fn boot_root() -> u64 {
    assert!(
        crate::arch::CPUS.load(Ordering::Acquire).is_null(),
        "boot mapping after CPU publication"
    );
    let root = ROOT.load(Ordering::Acquire);
    assert_ne!(root, 0, "boot mapping without kernel root");
    root
}

/// Boot-only addition to permanent kernel mappings, before process root copies.
/// Success transfers frame ownership to ROOT; failure releases the passed frame.
pub fn permanent_map(va: u64, frame: Frame) -> Result<(), Error> {
    VirtAddr::new(va)?;
    let physical = frame.physical().value();
    Space::map_root(boot_root(), va, physical, WRITE | NX)?;
    frame.into_raw();
    #[cfg(feature = "qualification")]
    if ((va >> 39) & 511) == 384 {
        track_owner(physical, frame_links::FrameOwner::Cpu, 0, va);
    }
    Ok(())
}

fn firmware_entries() -> impl Iterator<Item = (u64, u64, u64)> {
    boot::memory_entries().map(|e| {
        #[cfg(feature = "qualification")]
        {
            // Simulate firmware classifying ACPI storage as generic reserved.
            // The real RSDP page was omitted from ROOT above. Loader metadata
            // and allocator ownership stay unchanged; neither type is usable.
            let page = boot::rsdp() & !(PAGE - 1);
            if matches!(e.kind, 2 | 3) && e.base <= page && e.base + e.len >= page + PAGE {
                return (e.base, e.len, 1);
            }
        }
        (e.base, e.len, e.kind)
    })
}

#[cfg(feature = "qualification")]
pub(super) fn firmware_page_cache(page: u64) -> u64 {
    let reserved = firmware_entries()
        .any(|(base, len, kind)| kind == 1 && base < page + PAGE && base + len > page);
    if reserved { 0x18 } else { 0 }
}

/// Read a retained firmware table during BSP boot, before CPU publication. The
/// firmware owns the immutable bytes; no backing page enters the allocator.
/// Validate complete coverage, map only missing referenced pages, and preserve
/// existing aliases/cache types. New generic-reserved pages are supervisor RO,
/// NX and UC; ordinary retained firmware RAM uses WB. Partial mapping on allocation
/// failure remains owned by the permanent root. The caller decides whether
/// the table is required for boot.
pub fn firmware_bytes(pa: u64, n: usize) -> Result<&'static [u8], Error> {
    if n > isize::MAX as usize {
        return Err(Error::Invalid);
    }
    gultall_core::acpi::retained_range(pa, n as u64, firmware_entries())?;
    let mapped = resource::map(resource::Kind::Firmware, pa, n as u64, |page| {
        gultall_core::acpi::retained_range(page, PAGE, firmware_entries())?;
        let reserved = firmware_entries()
            .any(|(base, len, kind)| kind == 1 && base < page + PAGE && base + len > page);
        Ok(if reserved { 0x18 } else { 0 })
    })?;
    // SAFETY: every leaf covers validated retained table storage with an
    // immutable supervisor view. The resource registry pins these pages.
    Ok(unsafe { core::slice::from_raw_parts(mapped as *const u8, n) })
}

/// QEMU-only fixture: map the real, initially omitted firmware root through a
/// generic-reserved range view. Assert actual PTE protection, contents and reuse;
/// ordinary allocator RAM remains rejected. Normal builds do not alter the view.
#[cfg(feature = "qualification")]
pub fn qualify_firmware_mapping() {
    let pa = boot::rsdp();
    let page = pa & !(PAGE - 1);
    assert!(
        boot::memory_entries()
            .any(|e| matches!(e.kind, 2 | 3) && e.base <= page && e.base + e.len >= page + PAGE),
        "QEMU RSDP fixture must be retained ACPI RAM"
    );
    let root = boot_root();
    assert!(resource::covers(resource::Kind::Firmware, pa, pa + 20).is_none());
    let bytes = firmware_bytes(pa, 20).unwrap();
    let va = (bytes.as_ptr() as u64) & !(PAGE - 1);
    assert_eq!(&bytes[..8], b"RSD PTR ");
    gultall_core::acpi::checksum(bytes).unwrap();
    let leaf = Space::lookup_root(root, va).unwrap().unwrap();
    assert_eq!(leaf & MASK, page);
    assert_eq!(leaf & (USER | WRITE), 0);
    assert_eq!(leaf & (NX | 0x18), NX | 0x18);
    let after = free_count();
    assert_eq!(firmware_bytes(pa, 20).unwrap(), bytes);
    assert_eq!(free_count(), after);
    let ram = Frame::alloc().unwrap();
    assert!(matches!(
        firmware_bytes(ram.physical().value(), 1),
        Err(Error::Invalid)
    ));
    drop(ram);
    assert_eq!(free_count(), after);
    crate::log!("TEST firmware-mapping PASS reserved-root=1 readonly=1 reuse=1 reject-ram=1\n");
}

impl Space {
    /// Reserve immutable boot mappings/guards during private construction only.
    pub fn fixed(&mut self, start: u64, length: u64) -> Result<(), Error> {
        self.regions.get_mut().insert(start, length, false)?;
        Ok(())
    }
    /// Reserve a validated load segment during private construction. There
    /// are no page tables or leaves to publish until a permitted first access.
    pub(crate) fn executable_region(
        &mut self,
        snapshot: crate::vfs::ExecutableSnapshot,
        segment: gultall_core::elf::Segment,
    ) -> Result<(), Error> {
        let regions = self.regions.get_mut();
        regions.needs_removal_fence |= snapshot.disk_backed();
        let start = segment.start();
        regions.insert(start, segment.end() - start, false)?;
        let region = regions.starting_at(start).unwrap();
        region.state = RegionState::Executable;
        region.permissions = 1
            | if segment.flags & 2 != 0 { 2 } else { 0 }
            | if segment.flags & 1 != 0 { 4 } else { 0 };
        region.backing =
            RegionBacking::Executable(ExecutablePageSource::Static { snapshot, segment });
        Ok(())
    }

    /// # Safety
    /// Caller pins the process and executes in preemptible thread context under
    /// this Space’s active root.
    /// The sleeping VM lock covers metadata, page-table mutation and acknowledged
    /// invalidation through frame reuse. Call 3 owns all backing before success;
    /// call 5 retains the process-local demand-exhaustion policy.
    pub unsafe fn vm_call(
        &self,
        number: u64,
        base: u64,
        length: u64,
        permissions: u64,
    ) -> Result<u64, Error> {
        if number == 3 {
            return self.commit_region(base, length, permissions);
        }
        let (_fence, _vm) = if number == 4 {
            self.lock_removals(false)?
        } else {
            (None, self.vm_lock.lock()?)
        };
        #[cfg(feature = "qualification")]
        let _operation = crate::vm_tests::Operation::new(number);
        let root = self.cr3().value();
        let flags = crate::arch::disable();
        assert_eq!(crate::arch::read_cr3(), root);
        crate::arch::restore(flags);
        // SAFETY: VM lock above excludes metadata aliases.
        let regions = unsafe { &mut *self.regions.get() };
        match number {
            2 => {
                let start = regions.placement(base)?;
                regions.insert(start, base, true)?;
                Ok(start)
            }
            5 => {
                gultall_core::vm::permissions(permissions)?;
                let fresh = base == 0;
                let start = if fresh {
                    regions.placement(length)?
                } else {
                    base
                };
                if fresh {
                    regions.insert(start, length, true)?;
                }
                let region = regions.dynamic(start, length)?;
                if region.state != RegionState::Reserved {
                    return Err(Error::Invalid);
                }
                region.permissions = permissions;
                region.state = RegionState::Demand;
                self.revision_changed();
                Ok(start)
            }
            4 => {
                let region = regions.dynamic(base, length)?;
                if region.state != RegionState::Reserved {
                    self.detach_range(base, base + length, region.state == RegionState::Shared);
                    self.release_detached(base, base + length);
                }
                self.resident_pages
                    .fetch_sub(region.resident, Ordering::Relaxed);
                regions.remove(base);
                self.revision_changed();
                Ok(0)
            }
            _ => Err(Error::Invalid),
        }
    }
    fn commit_region(&self, base: u64, length: u64, permissions: u64) -> Result<u64, Error> {
        #[cfg(feature = "qualification")]
        let _operation = crate::vm_tests::Operation::new(3);
        let (write, execute) = gultall_core::vm::permissions(permissions)?;
        let fresh = base == 0;
        {
            let _vm = self.vm_lock.lock()?;
            // SAFETY: the VM lock owns this index.
            let regions = unsafe { &mut *self.regions.get() };
            if fresh {
                regions.placement(length)?;
            } else if regions.dynamic(base, length)?.state != RegionState::Reserved {
                return Err(Error::Invalid);
            }
        }
        // Exclusive, zeroed data pages stay private until the final mapping
        // transaction. Sibling VM calls can proceed while they are funded.
        #[cfg(feature = "m46c-vm-profile")]
        let mut sample = eager_profile::Sample::new(length);
        let mut backing = FrameChain::fund(
            length / PAGE,
            #[cfg(feature = "m46c-vm-profile")]
            Some(&mut sample),
        )?;
        #[cfg(feature = "m46c-vm-profile")]
        sample.start_tables();
        let _vm = self.vm_lock.lock()?;
        let root = self.cr3().value();
        let flags = crate::arch::disable();
        assert_eq!(crate::arch::read_cr3(), root);
        crate::arch::restore(flags);
        // SAFETY: the VM lock owns this index. Another admission or release
        // could have linearized during funding, so repeat the lookup.
        let regions = unsafe { &mut *self.regions.get() };
        let start = if fresh {
            let start = regions.placement(length)?;
            regions.insert(start, length, true)?;
            start
        } else {
            base
        };
        let region = regions.dynamic(start, length)?;
        if region.state != RegionState::Reserved {
            return Err(Error::Invalid);
        }
        let end = start + length;
        let mut va = start;
        let preparation = (|| {
            while va < end {
                if vm_cancelled() {
                    return Err(Error::Invalid);
                }
                Self::ensure_leaf_table(root, va, false)?;
                va = ((va >> 21) + 1) << 21;
            }
            Ok(())
        })();
        if let Err(error) = preparation {
            #[cfg(feature = "qualification")]
            crate::vm_tests::set_phase(3);
            self.unmap_range(start, end.min(va + PAGE));
            if fresh {
                regions.remove(start);
            }
            return Err(error);
        }

        let bits = USER | if write { WRITE } else { 0 } | if execute { 0 } else { NX };
        #[cfg(feature = "m46c-vm-profile")]
        sample.start_publish();
        let mut va = start;
        while va < end {
            let table = Self::ensure_leaf_table(root, va, false).expect("funded page-table path");
            let limit = end.min(((va >> 21) + 1) << 21);
            while va < limit {
                let stop = limit.min(va + LEAF_EDIT_PAGES * PAGE);
                with_leaf_run(root, table, va, |entry| {
                    for index in 0..((stop - va) / PAGE) as usize {
                        let physical = backing.pop();
                        #[cfg(feature = "qualification")]
                        {
                            track_reference(physical, true, true);
                            track_owner(
                                physical,
                                frame_links::FrameOwner::UserOwned,
                                root,
                                va + index as u64 * PAGE,
                            );
                        }
                        // SAFETY: this is a funded, unpublished data leaf in the pinned table.
                        unsafe { entry.add(index).write_volatile(physical | bits | 1) };
                    }
                });
                va = stop;
                #[cfg(feature = "qualification")]
                crate::threads::tests::vm_step(false);
                #[cfg(feature = "qualification")]
                crate::vm_tests::step();
            }
        }
        // Absent translations cannot be cached as present. Existing paging
        // structures retain their permissions. Refresh the caller once.
        {
            let _local = crate::sync::PreemptGuard::new();
            crate::arch::activate(PhysAddr::new(root).unwrap());
        }
        region.permissions = permissions;
        region.resident = length / PAGE;
        region.state = RegionState::Committed;
        self.resident_pages
            .fetch_add(region.resident, Ordering::Relaxed);
        COMMITTED.fetch_add(length / PAGE, Ordering::Relaxed);
        self.revision_changed();
        #[cfg(feature = "m46c-vm-profile")]
        sample.finish();
        Ok(start)
    }

    /// # Safety
    /// Caller pins the current space and runs in preemptible thread context.
    /// Access is READ=1, WRITE=2 or EXECUTE=4 from the architectural fault.
    pub(crate) unsafe fn fault_page(
        &self,
        address: u64,
        access: u64,
        fault: bool,
    ) -> Result<(), PageError> {
        #[cfg(feature = "qualification")]
        if fault {
            crate::threads::tests::fault_enter(address);
        }
        let vm = self.vm_lock.lock()?;
        // SAFETY: the guard pins region and translation metadata.
        if unsafe { self.page_backing_locked(address, access, true)? } == Some(true) {
            drop(vm);
            return self.fill_disk(address, access, fault);
        }
        // SAFETY: VM guard owns region and translation metadata.
        unsafe { self.demand_page_locked(address, access, fault, None) }.map_err(Into::into)
    }

    #[cfg(feature = "qualification")]
    pub unsafe fn demand_page(&self, address: u64, access: u64, fault: bool) -> Result<(), Error> {
        // SAFETY: callers pin the current space and run preemptibly.
        unsafe { self.fault_page(address, access, fault) }.map_err(PageError::copy_error)
    }

    // Caller owns the VM lock. Some indicates backed memory and whether
    // population requires releasing the lock.
    unsafe fn page_backing_locked(
        &self,
        address: u64,
        access: u64,
        demand: bool,
    ) -> Result<Option<bool>, Error> {
        // SAFETY: VM guard owns the metadata exclusively.
        let Some(region) = (unsafe { &mut *self.regions.get() }).containing(address) else {
            return Ok(None);
        };
        if region.state == RegionState::File {
            return if region.can_fault(access) && demand {
                Ok(Some(true))
            } else {
                Err(Error::Invalid)
            };
        }
        Ok(region.executable().map(ExecutablePageSource::disk_backed))
    }

    fn fill_disk(&self, address: u64, access: u64, fault: bool) -> Result<(), PageError> {
        assert!(
            crate::arch::preemptible(),
            "blocking disk page-in in atomic context"
        );
        // Coalesce synchronous fills in this address space. Other processes
        // have independent admission and the VM lock stays free during I/O.
        let va = address & !(PAGE - 1);
        loop {
            let fill = self.disk_fill.lock()?;
            let _vm = self.vm_lock.lock()?;
            if self.lookup_active(va, 1)?.is_some() {
                // SAFETY: VM guard owns the existing translation.
                return unsafe { self.demand_page_locked(address, access, fault, None) }
                    .map_err(Into::into);
            }
            // SAFETY: VM guard owns the metadata for the duration of this borrow.
            let region = unsafe { &mut *self.regions.get() }
                .containing(address)
                .ok_or(Error::Invalid)?;
            if !matches!(access, 1 | 2 | 4) || region.permissions & access == 0 {
                return Err(Error::Invalid.into());
            }
            if let Some(source) = region.file().cloned() {
                drop(_vm);
                let result = source.fill(self, va, fault);
                let _vm = self.vm_lock.lock()?;
                // SAFETY: VM guard protects the current region. Check admission
                // and current permissions independently after the I/O.
                let current = unsafe { &mut *self.regions.get() }
                    .containing(address)
                    .filter(|region| region.can_fault(access))
                    .and_then(|region| region.file())
                    .is_some_and(|current| current.same(&source));
                let outcome = if current {
                    match result {
                        Ok(frame) => {
                            // SAFETY: VM guard pins the matching mapping and leaf.
                            unsafe { self.demand_page_locked(address, access, fault, Some(frame)) }
                                .map_err(Into::into)
                        }
                        Err(error) => Err(error),
                    }
                } else {
                    #[cfg(feature = "m39e-mapping-tests")]
                    crate::log!(
                        "M39E STALE root={:#x} va={va:#x} space={}\n",
                        self.cr3().value(),
                        self.mapping_probe.space_id()
                    );
                    drop(_vm);
                    drop(result);
                    drop(source);
                    continue;
                };
                drop(_vm);
                drop(source);
                #[cfg(feature = "m39e-mapping-tests")]
                crate::log!(
                    "M39E DATA_FILL_RELEASE root={:#x} va={va:#x}\n",
                    self.cr3().value()
                );
                drop(fill);
                return outcome;
            }
            let Some(source) = region
                .executable()
                .filter(|source| source.disk_backed())
                .cloned()
            else {
                // A replacement can be an anonymous demand region.
                // SAFETY: VM guard owns its metadata.
                return unsafe { self.demand_page_locked(address, access, fault, None) }
                    .map_err(Into::into);
            };
            drop(_vm);
            let result = self.prepare_image_page(&source, va);
            #[cfg(feature = "qualification")]
            let result = crate::vm_tests::image_fill(self, va, result);
            #[cfg(feature = "m39d-paging-tests")]
            crate::paging_tests::cancel_executable_fill(self, va, access, fault);
            let vm = self.vm_lock.lock()?;
            // SAFETY: the guard pins the currently installed admission.
            let current = unsafe { &mut *self.regions.get() }
                .containing(address)
                .filter(|region| region.can_fault(access))
                .and_then(|region| region.executable())
                .is_some_and(|current| current.same_admission(&source));
            let outcome = if current && !vm_cancelled() {
                let outcome = match result {
                    Ok(frame) => {
                        // SAFETY: the VM guard pins the matching admission and permissions.
                        unsafe { self.demand_page_locked(address, access, fault, Some(frame)) }
                            .map_err(Into::into)
                    }
                    Err(error) => Err(error),
                };
                drop(vm);
                drop(source);
                outcome
            } else {
                drop(vm);
                drop(result);
                drop(source);
                if vm_cancelled() {
                    return Err(Error::Invalid.into());
                }
                continue;
            };
            return outcome;
        }
    }

    fn prepare_image_page(
        &self,
        source: &ExecutablePageSource,
        va: u64,
    ) -> Result<PreparedPage, PageError> {
        let fill = || -> Result<Frame, PageError> {
            let mut frame = Frame::alloc()?;
            crate::executable::fill_page(source.segment(), va, &mut frame, |at, dst| {
                #[cfg(feature = "m39d-paging-tests")]
                crate::paging_tests::disk_read(self, va)?;
                source.read_into(at, dst)
            })?;
            Ok(frame)
        };
        let Some((key, image)) = source.clean_page(va) else {
            return fill().map(PreparedPage::Private);
        };
        let pin = match clean_image::Pin::lookup(key) {
            Some(pin) => pin,
            None => clean_image::Pin::publish(key, image.clone(), fill()?)?,
        };
        Ok(PreparedPage::Clean(Node::prepare(clean_image::Mapping {
            va,
            pin,
        })?))
    }

    unsafe fn demand_page_locked(
        &self,
        address: u64,
        access: u64,
        _fault: bool,
        prepared: Option<PreparedPage>,
    ) -> Result<(), Error> {
        gultall_core::user_range(address, 1)?;
        let root = self.cr3().value();
        // SAFETY: the VM sleeping lock owns metadata even across suspension/migration.
        // SAFETY: VM guard excludes concurrent metadata access.
        let regions = unsafe { &mut *self.regions.get() };
        let region = regions.containing(address).ok_or(Error::Invalid)?;
        if !matches!(access, 1 | 2 | 4) {
            return Err(Error::Invalid);
        }
        let va = address & !(PAGE - 1);
        if let Some(leaf) = self.lookup_active(va, 1)? {
            if leaf & USER == 0
                || (access == 2 && leaf & WRITE == 0)
                || (access == 4 && leaf & NX != 0)
            {
                return Err(Error::Invalid);
            }
            let _local = crate::sync::PreemptGuard::new();
            crate::arch::invalidate_page(va);
            return Ok(());
        }
        if !region.can_fault(access) {
            return Err(Error::Invalid);
        }
        let frame = if let Some(frame) = prepared {
            frame
        } else {
            if region.state == RegionState::File {
                return Err(Error::Invalid);
            }
            let mut frame = Frame::alloc()?;
            if let Some(source) = region.executable() {
                debug_assert!(!source.disk_backed());
                crate::executable::fill_page(source.segment(), va, &mut frame, |at, dst| {
                    source.read_into(at, dst)
                })
                .expect("RAM snapshot reads are infallible");
            }
            PreparedPage::Private(frame)
        };
        let (write, execute) = gultall_core::vm::permissions(region.permissions)?;
        let mut bits = USER | if write { WRITE } else { 0 } | if execute { 0 } else { NX };
        let physical = match &frame {
            PreparedPage::Private(frame) => frame.physical().value(),
            PreparedPage::Clean(mapping) => {
                assert!(!write);
                bits |= BORROWED | CLEAN_IMAGE;
                mapping.value.pin.physical()
            }
            PreparedPage::SharedFile(mapping) => {
                assert!(!execute);
                bits |= BORROWED | SHARED_FILE;
                mapping.value.page.physical()
            }
        };
        if let Err(error) = Self::map_root_mode(root, va, physical, bits, true) {
            self.unmap_one(va);
            #[cfg(feature = "m39d-paging-tests")]
            if va == crate::paging_tests::FAIL {
                assert_eq!(read_entry(root, ((va >> 39) & 511) as usize), 0);
                crate::log!("M39D TABLE_ROLLBACK root={root:#x}\n");
            }
            return Err(error);
        }
        match frame {
            PreparedPage::Private(frame) => {
                frame.into_raw();
            }
            PreparedPage::Clean(mapping) => {
                // SAFETY: the VM guard owns the pin index and the leaf.
                unsafe { &mut *self.clean_images.get() }.insert(mapping, |a, b| a.va.cmp(&b.va));
            }
            PreparedPage::SharedFile(mapping) => {
                // SAFETY: the VM guard owns the pin index and the leaf.
                unsafe { &mut *self.shared_files.get() }.insert(mapping, |a, b| a.va.cmp(&b.va));
            }
        }
        #[cfg(feature = "m46c-image-tests")]
        if let Some(source) = region.executable()
            && let Some(image) = source.disk_image()
        {
            let (mount, inode) = image.identity();
            let segment = source.segment();
            let offset = segment.offset + va.saturating_sub(segment.address);
            let clean = bits & CLEAN_IMAGE != 0;
            let writable = bits & WRITE != 0;
            crate::log!(
                "M46C MAP root={root:x} mount={mount} inode={inode} offset={offset:x} pa={physical:x} clean={clean} write={writable} va={va:x}\n"
            );
        }
        #[cfg(feature = "m39e-mapping-tests")]
        if region.state == RegionState::File {
            crate::log!(
                "M39E INSTALLED root={root:#x} va={va:#x} space={}\n",
                self.mapping_probe.space_id()
            );
        }
        region.resident += 1;
        self.resident_pages.fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "m39d-paging-tests")]
        if region.executable().is_some() {
            crate::paging_tests::installed(self, va, _fault);
        }
        #[cfg(feature = "qualification")]
        if region.state == RegionState::Demand {
            if _fault {
                region.faults += 1;
            }
            crate::demand_tests::populated(_fault);
        }
        Ok(())
    }
    // Skip absent subtrees and retire at most one leaf table's entries per
    // shootdown. No backing is returned until all affected CPUs
    // acknowledge the batch or switch away under the activation protocol.
    fn unmap_range(&self, start: u64, end: u64) {
        self.detach_range(start, end, false);
    }

    fn detach_range(&self, start: u64, end: u64, borrowed: bool) -> u64 {
        let (root, mut va) = (self.cr3().value(), start);
        let mut leaves = 0;
        while va < end {
            let (next, count) = self.unmap_batch(root, va, end, borrowed);
            va = next;
            leaves += count;
        }
        leaves
    }

    fn unmap_one(&self, va: u64) {
        self.unmap_range(va, va + PAGE);
    }

    fn unmap_batch(&self, root: u64, va: u64, end: u64, borrowed: bool) -> (u64, u64) {
        // The number of entries in a leaf table plus its three ancestors.
        let mut retired = [0u64; 512 + 3];
        let mut count = 0;
        let mut leaves = 0;
        let mut borrowed_leaves = 0;
        let mut clean_leaves = 0;
        let mut file_leaves = 0;
        let mut table = root;
        let mut path = [(0u64, 0u32, 0u64); 3];
        let mut depth = 0;
        let mut next = end.min(((va >> 21) + 1) << 21);
        for shift in [39, 30, 21] {
            let e = read_walk_entry(root, table, va, shift);
            if e & 1 == 0 {
                next = ((va >> shift) + 1) << shift;
                break;
            }
            assert_eq!(e & 128, 0);
            path[depth] = (table, shift, e & MASK);
            depth += 1;
            table = e & MASK;
        }
        if depth == 3 {
            let mut at = va;
            while at < next {
                let stop = next.min(at + LEAF_EDIT_PAGES * PAGE);
                with_leaf_run(root, table, at, |first| {
                    for index in 0..((stop - at) / PAGE) as usize {
                        // SAFETY: the walk and VM serialization pin this leaf slot.
                        let (entry, old) = unsafe {
                            let entry = first.add(index);
                            (entry, entry.read_volatile())
                        };
                        if old & 1 != 0 {
                            let clean = old & CLEAN_IMAGE != 0;
                            let shared_file = old & SHARED_FILE != 0;
                            assert_eq!(old & BORROWED != 0, borrowed || clean || shared_file);
                            // SAFETY: this edit owns the same aligned slot.
                            unsafe { entry.write_volatile(0) };
                            if old & BORROWED != 0 {
                                borrowed_leaves += 1;
                                clean_leaves += u64::from(clean);
                                file_leaves += u64::from(shared_file);
                                // Borrowed targets are removed from the opposite end.
                                retired[retired.len() - borrowed_leaves] = old & MASK;
                            } else {
                                retired[count] = old & MASK;
                                count += 1;
                            }
                            leaves += 1;
                        }
                    }
                });
                at = stop;
                #[cfg(feature = "qualification")]
                crate::vm_tests::step();
            }
        }
        for &(parent, shift, child) in path[..depth].iter().rev() {
            let has_entries = if let Some(active) = recursive::ActiveRoot::borrow(root) {
                active.table_has_entries(va, shift - 9)
            } else {
                table_has_entries(child)
            };
            if has_entries {
                break;
            }
            write_walk_entry(root, parent, va, shift, 0);
            retired[count] = child;
            count += 1;
        }
        if count != 0 || borrowed_leaves != 0 {
            shootdown(Some(root));
            #[cfg(feature = "qualification")]
            crate::vm_tests::count_batch(true);
            #[cfg(feature = "qualification")]
            for &frame in &retired[retired.len() - borrowed_leaves..] {
                track_reference(frame, false, false);
            }
            if clean_leaves != 0 {
                assert_eq!(self.release_clean_images(va, next), clean_leaves);
            }
            if file_leaves != 0 {
                assert_eq!(self.release_shared_files(va, next), file_leaves);
            }
            for batch in retired[..count].chunks(FRAME_BATCH) {
                // SAFETY: owned leaves and table pages transfer from cleared PTEs.
                // Borrowed leaf frames remain owned by the region's backing pin.
                unsafe { return_batch(batch, true) };
            }
        }
        (next, leaves as u64)
    }
}

#[cfg(feature = "m46c-image-tests")]
pub(crate) fn image_reclaim_probe(
    task: &crate::task::Task,
    mount: u64,
    inode: u64,
    va: u64,
) -> u64 {
    if task.space.observation.name.bytes() != b"m46c_image" {
        return (-13i64) as u64;
    }
    let match_ui = mount != u64::MAX;
    let match_va = va != 0;
    if match_ui && match_va {
        crate::log!("M46C OLD PRIMED\n");
    }
    let mut ui_leaves = 0u64;
    let mut ui_frames = 0u64;
    let mut probe_leaves = 0u64;
    let mut probe_frames = 0u64;
    clean_image::reclaim_observed(
        |mapping| {
            let (page_mount, page_inode, _) = mapping.pin.key();
            (match_va && mapping.va == va)
                || (match_ui && page_mount == mount && u64::from(page_inode) == inode)
        },
        |evicted_va, (page_mount, page_inode, _), last| {
            if match_ui && page_mount == mount && u64::from(page_inode) == inode {
                ui_leaves += 1;
                ui_frames += u64::from(last);
            }
            if match_va && evicted_va == va {
                probe_leaves += 1;
                probe_frames += u64::from(last);
            }
        },
    );
    if match_ui && match_va {
        crate::log!(
            "M46C RECLAIM mount={mount} inode={inode} ui_leaves={ui_leaves} ui_frames={ui_frames} probe_leaves={probe_leaves} probe_frames={probe_frames}\n"
        );
    }
    if match_ui && (ui_leaves == 0 || ui_frames == 0) {
        return 0;
    }
    if match_va && (probe_leaves == 0 || probe_frames == 0) {
        return 0;
    }
    ui_frames + probe_frames
}
// Up to 128 link operations under the frame lock. Zeroing, VM operations
// and TLB waits are outside it.
const FRAME_BATCH: usize = 128;

fn lock_frame_batch() -> crate::sync::Guard<'static, Allocator> {
    #[cfg(feature = "qualification")]
    {
        let immediate = FRAMES.try_lock();
        crate::vm_tests::frame_batch_lock(immediate.is_none());
        if let Some(guard) = immediate {
            return guard;
        }
    }
    FRAMES.lock()
}

pub(crate) fn vm_cancelled() -> bool {
    // SAFETY: the running syscall continuation pins its task and process.
    unsafe {
        (&*crate::task::current())
            .space
            .terminating
            .load(Ordering::Acquire)
    }
}

/// Private chain of zeroed pages. Each frame's allocator metadata entry is
/// private to the chain until that frame is installed or returned.
struct FrameChain {
    head: u64,
    links: FrameLinks,
}

impl FrameChain {
    fn fund(
        mut pages: u64,
        #[cfg(feature = "m46c-vm-profile")] mut sample: Option<&mut eager_profile::Sample>,
    ) -> Result<Self, Error> {
        assert_allocation_context();
        let mut chain = Self {
            head: 0,
            links: FRAMES.lock().links.expect("runtime frame metadata"),
        };
        while pages != 0 {
            if vm_cancelled() {
                return Err(Error::Invalid);
            }
            let mut batch = [0u64; FRAME_BATCH];
            let count = pages.min(FRAME_BATCH as u64) as usize;
            for _ in 0..count {
                check_frame_allocation().inspect_err(|_| {
                    #[cfg(feature = "qualification")]
                    crate::vm_tests::set_phase(3);
                })?;
            }
            let zeroed = {
                let mut free = lock_frame_batch();
                if free.free < count as u64 {
                    drop(free);
                    crate::heap::release_empty_slabs();
                    kernel_va::drain();
                    crate::filesystem::reclaim_system_cache(count as u64);
                    clean_image::reclaim(count as u64, |_| true);
                    free = lock_frame_batch();
                    if free.free < count as u64 {
                        return Err(Error::Exhausted);
                    }
                }
                let zeroed = count.min(free.zeroed_count);
                for p in &mut batch[..count] {
                    *p = free.pop().0;
                    #[cfg(feature = "qualification")]
                    ownership_tests::transfer(free.links, *p, true);
                }
                zeroed
            };
            #[cfg(feature = "qualification")]
            crate::vm_tests::count_batch(false);
            #[cfg(feature = "m46c-vm-profile")]
            let before_zero = sample.as_deref().map_or(0, eager_profile::Sample::time);
            for &p in &batch[zeroed..count] {
                // SAFETY: the batch exclusively owns each removed frame.
                unsafe { zero_frame(p) };
            }
            #[cfg(feature = "m46c-vm-profile")]
            if let Some(sample) = sample.as_deref_mut() {
                sample.zeroing(before_zero);
            }
            for &p in &batch[..count] {
                chain.push(p);
            }
            pages -= count as u64;
            #[cfg(feature = "qualification")]
            crate::vm_tests::funding_step();
        }
        Ok(chain)
    }

    fn push(&mut self, physical: u64) {
        // SAFETY: the caller transfers an exclusively owned frame to this chain.
        unsafe { self.links.write(physical, self.head) };
        self.head = physical;
    }

    fn pop(&mut self) -> u64 {
        let physical = self.head;
        assert_ne!(physical, 0, "frame chain exhausted");
        // SAFETY: this chain exclusively owns the frame and its metadata.
        self.head = unsafe { self.links.read(physical) };
        physical
    }
}

impl Drop for FrameChain {
    fn drop(&mut self) {
        while self.head != 0 {
            let mut batch = [0u64; FRAME_BATCH];
            let mut count = 0;
            while count < batch.len() && self.head != 0 {
                batch[count] = self.pop();
                count += 1;
            }
            // SAFETY: these pages are detached from the chain and unpublished.
            unsafe { return_batch(&batch[..count], false) };
        }
    }
}

/// Caller transfers exclusive frames. PTE-owned frames must have been
/// detached and invalidated, and their qualification references end here.
unsafe fn return_batch(frames: &[u64], referenced: bool) {
    let _ = referenced;
    #[cfg(feature = "m39e-mapping-tests")]
    for &physical in frames {
        crate::mapping_tests::reclaim_frame(physical);
    }
    {
        let mut free = lock_frame_batch();
        for &physical in frames {
            #[cfg(feature = "qualification")]
            {
                if referenced {
                    ownership_tests::reference(free.links.unwrap(), physical, false, false);
                }
                ownership_tests::transfer(free.links, physical, false);
            }
            free.push(physical);
        }
    }
}

fn walk_from(root: u64, va: u64, required: u64) -> Result<Option<u64>, Error> {
    let mut table = root;
    walk_leaf(va, required, |previous, shift| {
        if let Some(previous) = previous {
            table = previous & MASK;
        }
        read_entry(table, ((va >> shift) & 511) as usize)
    })
}

fn walk_leaf(
    va: u64,
    required: u64,
    mut entry_at: impl FnMut(Option<u64>, u32) -> u64,
) -> Result<Option<u64>, Error> {
    VirtAddr::new(va)?;
    let mut parent = None;
    for shift in [39, 30, 21, 12] {
        let entry = entry_at(parent, shift);
        if entry & 1 == 0 {
            return Ok(None);
        }
        if entry & required != required {
            return Err(Error::Invalid);
        }
        if shift == 12 {
            return Ok(Some(entry));
        }
        if entry & 128 != 0 {
            return Err(if required & USER != 0 {
                Error::Invalid
            } else {
                Error::Unsupported
            });
        }
        parent = Some(entry);
    }
    unreachable!()
}

fn table_has_entries(table: u64) -> bool {
    // SAFETY: the VM owner pins the table while this bounded scan uses the slot.
    unsafe {
        access_frame(table, false, |page| {
            let ptr = page.cast::<u64>();
            (0..512).any(|slot| ptr.add(slot).read_volatile() & 1 != 0)
        })
    }
}

/// Internal callers prove RAM/table lifetime, slot bounds and software ownership.
fn read_entry(table: u64, slot: usize) -> u64 {
    assert!(slot < 512);
    // SAFETY: the walk pins the aligned table frame.
    unsafe {
        access_frame(table, false, |page| {
            page.cast::<u64>().add(slot).read_volatile()
        })
    }
}
fn write_entry(table: u64, slot: usize, value: u64) {
    assert!(slot < 512);
    // SAFETY: caller pins the table and owns the aligned entry.
    unsafe {
        access_frame(table, true, |page| {
            page.cast::<u64>().add(slot).write_volatile(value)
        })
    };
}

fn read_walk_entry(root: u64, table: u64, va: u64, shift: u32) -> u64 {
    if let Some(active) = recursive::ActiveRoot::borrow(root) {
        return active.read(va, shift);
    }
    read_entry(table, ((va >> shift) & 511) as usize)
}

fn write_walk_entry(root: u64, table: u64, va: u64, shift: u32, value: u64) {
    if let Some(active) = recursive::ActiveRoot::borrow(root) {
        active.write(va, shift, value);
    } else {
        write_entry(table, ((va >> shift) & 511) as usize, value);
    }
}

// Walk callers pin the leaf table and own these PTEs. A run stays inside
// this table and the callback does not allocate, sleep, or retain the slot.
const LEAF_EDIT_PAGES: u64 = 64;
fn with_leaf_run(root: u64, table: u64, start: u64, edit: impl FnOnce(*mut u64)) {
    if let Some(active) = recursive::ActiveRoot::borrow(root) {
        edit(active.leaf_entry(start));
    } else {
        let offset = ((start >> 12) & 511) as usize;
        // SAFETY: the walk pins the leaf page until this edit returns.
        unsafe { access_frame(table, true, |page| edit(page.cast::<u64>().add(offset))) };
    }
}

fn refresh_local(root: u64) {
    let _local = crate::sync::PreemptGuard::new();
    crate::arch::activate(PhysAddr::new(root).unwrap());
}

#[cfg(feature = "qualification")]
fn track_reference(p: u64, add: bool, owned: bool) {
    let guard = FRAMES.lock();
    ownership_tests::reference(guard.links.unwrap(), p, add, owned);
}

#[cfg(feature = "qualification")]
fn track_owner(p: u64, owner: frame_links::FrameOwner, root: u64, va: u64) {
    let guard = FRAMES.lock();
    ownership_tests::assign_owner(guard.links.unwrap(), p, owner, root, va);
}

#[cfg(feature = "qualification")]
fn clear_owner(p: u64) {
    let guard = FRAMES.lock();
    ownership_tests::clear_owner(guard.links.unwrap(), p);
}

#[cfg(feature = "qualification")]
impl Space {
    pub fn test_frame_free(physical: u64) -> bool {
        let guard = FRAMES.lock();
        ownership_tests::free(guard.links.unwrap(), physical)
    }

    pub fn test_physical(&self, va: u64) -> u64 {
        Self::lookup_root(self.cr3().value(), va).unwrap().unwrap() & MASK
    }
}

/// Called once by the BSP after every CPU has abandoned all loader state.
/// Only complete transition pages become allocatable. Firmware reservations persist.
pub fn reclaim_loader() {
    boot::finish_handoff();
    let handoff = boot::handoff();
    let root = ROOT.load(Ordering::Acquire);
    detach_boot_leaf(root, handoff.trampoline, handoff.trampoline);
    for offset in (0..gultall_core::boot::STACK_PAGES * PAGE).step_by(PAGE as usize) {
        detach_boot_leaf(
            root,
            gultall_core::boot::STACK_BASE + PAGE + offset,
            handoff.stack_base + offset,
        );
    }
    let before = free_count();
    let mut pages = 0;
    for e in boot::memory_entries().filter(|e| e.kind == 8) {
        let Ok((start, end)) = gultall_core::page_range(
            e.base.max(PAGE),
            (e.base + e.len).saturating_sub(e.base.max(PAGE)),
        ) else {
            continue;
        };
        assert!(end <= 0x400000000000);
        for p in (start..end).step_by(PAGE as usize) {
            if resource::reserved(p) {
                continue;
            }
            // SAFETY: all CPUs acknowledged kernel stack/root/descriptor ownership.
            // This transition range was never managed before the barrier.
            unsafe {
                #[cfg(feature = "qualification")]
                access_frame(p, true, |page| page.write_bytes(0xa5, PAGE as usize));
                drop(Frame::from_raw(p));
            }
            pages += 1;
        }
    }
    assert_eq!(free_count(), before + pages);
    FRAMES.lock().total += pages;
    crate::klog::public!(
        "BOOT_RECLAIM pages={} bytes={} online={} loader-references=0",
        pages,
        pages * PAGE,
        crate::arch::CPU_COUNT.load(Ordering::Acquire)
    );
}

#[cfg(feature = "qualification")]
core::arch::global_asm!(
    ".global m44d_probe_alias, m44d_probe_load, m44d_probe_missing",
    ".global m44d_probe_alias_in_root",
    "m44d_probe_alias_in_root:",
    "mov r8, rsp",
    "mov r9, cr3",
    "mov rsp, rdx",
    "mov cr3, rsi",
    "call m44d_probe_alias",
    "mov cr3, r9",
    "mov rsp, r8",
    "ret",
    "m44d_probe_alias:",
    "m44d_probe_load:",
    "mov rax, [rdi]",
    "xor eax, eax",
    "ret",
    "m44d_probe_missing:",
    "mov eax, 1",
    "ret",
);

#[cfg(feature = "qualification")]
unsafe extern "C" {
    fn m44d_probe_alias(address: u64) -> u32;
    fn m44d_probe_alias_in_root(address: u64, root: u64, stack: u64) -> u32;
    static m44d_probe_load: u8;
    static m44d_probe_missing: u8;
}

#[cfg(feature = "qualification")]
pub(crate) fn recover_alias_probe(rip: &mut u64, address: u64, requested: u64) -> bool {
    if *rip != (&raw const m44d_probe_load) as u64 || address != requested {
        return false;
    }
    *rip = (&raw const m44d_probe_missing) as u64;
    true
}

#[cfg(feature = "qualification")]
static AUDIT_ACTIVE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "qualification")]
static AUDIT_RELEASE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "qualification")]
static AUDIT_OWNER: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(usize::MAX);
#[cfg(feature = "qualification")]
static AUDIT_ARRIVED: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "qualification")]
pub(crate) fn qualify_sparse_runtime() {
    crate::heap::release_empty_slabs();
    kernel_va::drain();
    // SAFETY: the executing syscall owns its task across preemption and migration.
    let task = unsafe { &*crate::task::current() };
    let resident = task.space.resident_bytes();
    let committed = committed_count();
    // SAFETY: the qualification syscall owns this active root and allocation.
    let retained = unsafe { task.space.vm_call(3, 0, PAGE, 3) }.unwrap();
    assert_eq!(task.space.mprotect(retained, PAGE, 0, 0), Ok(0));
    assert_eq!(task.space.resident_bytes(), resident + PAGE);
    let _vm = task.space.vm_lock.lock().unwrap();
    let root = ROOT.load(Ordering::Acquire);
    let process = crate::arch::read_cr3();
    assert_ne!(root, process);
    let sample = FRAMES.lock().head;
    assert_ne!(sample, 0);
    let alias = 0xffff_8000_0000_0000 + sample;
    for root in [root, process] {
        assert!((256..384).all(|slot| read_entry(root, slot) == 0));
        assert_eq!(Space::lookup_root(root, alias), Ok(None));
    }
    let _pin = crate::sync::PreemptGuard::new();
    let me = crate::arch::cpu().index;
    let count = crate::arch::CPU_COUNT.load(Ordering::Acquire) as usize;
    assert!((1..=256).contains(&count));
    AUDIT_ARRIVED.store(0, Ordering::Release);
    AUDIT_RELEASE.store(false, Ordering::Release);
    AUDIT_OWNER.store(me, Ordering::Release);
    AUDIT_ACTIVE.store(true, Ordering::Release);
    core::sync::atomic::fence(Ordering::SeqCst);
    let mut targets = [0u64; 256];
    for (i, target) in targets.iter_mut().enumerate().take(count) {
        if i == me {
            continue;
        }
        let c = crate::arch::by_index(i);
        let request = c.tlb_request.fetch_add(1, Ordering::AcqRel) + 1;
        assert_ne!(request, 0, "TLB request identity exhausted");
        *target = request;
        crate::arch::ipi(c);
    }
    let expected = (count - 1) as u64;
    while AUDIT_ARRIVED.load(Ordering::Acquire) < expected {
        core::hint::spin_loop();
    }
    let (slots_checked, negative_checks) = {
        let flags = crate::arch::disable();
        let before = temporary::assert_all_idle();
        // SAFETY: this Space is pinned by the executing task and its VM guard;
        // every other CPU is parked at its qualification shootdown barrier.
        let detached = unsafe { &*task.space.detached.get() }.audit(&task.space);
        assert!(detached != 0);
        let neg = boot_audit::runtime(
            root,
            process,
            me,
            count,
            task.space.resident_bytes() / PAGE,
            detached,
        );
        let after = temporary::assert_all_idle();
        assert_eq!(before, after);
        // SAFETY: both owned roots have no entry for the sampled page. The probe's
        // qualified trap path accepts only a supervisor non-present read at this PC.
        unsafe {
            assert_eq!(m44d_probe_alias(alias), 1);
            // Use the CPU's shared startup stack across the CR3 switch. The
            // process-private syscall stack is absent from the kernel root.
            assert_eq!(
                m44d_probe_alias_in_root(alias, root, crate::arch::cpu().boot_top),
                1
            );
        }
        crate::arch::restore(flags);
        (after, neg)
    };
    AUDIT_ACTIVE.store(false, Ordering::Release);
    AUDIT_RELEASE.store(true, Ordering::Release);
    for (i, &target) in targets.iter().enumerate().take(count) {
        if i == me {
            continue;
        }
        let c = crate::arch::by_index(i);
        while c.tlb_done.load(Ordering::Acquire) < target {
            core::hint::spin_loop();
        }
    }
    drop(_pin);
    drop(_vm);
    // SAFETY: the qualification syscall still owns the allocation and root.
    assert_eq!(unsafe { task.space.vm_call(4, retained, PAGE, 0) }, Ok(0));
    assert_eq!(task.space.resident_bytes(), resident);
    assert_eq!(committed_count(), committed);
    crate::log!(
        "M44D runtime aliases PASS kernel=1 process=1 free-sample=1 faults=2 slots-idle={} cpus-quiesced={} negative-checks={}\n",
        slots_checked,
        count,
        negative_checks,
    );
}

fn detach_boot_leaf(root: u64, va: u64, physical: u64) {
    let mut table = root;
    for shift in [39, 30, 21] {
        let entry = read_entry(table, ((va >> shift) & 511) as usize);
        assert_eq!(entry & 129, 1);
        table = entry & MASK;
    }
    let slot = ((va >> 12) & 511) as usize;
    assert_eq!(read_entry(table, slot) & (MASK | 1), physical | 1);
    write_entry(table, slot, 0);
    // All APs switched from their loader root and use only their mapped
    // startup resources. Only the BSP has used loader aliases in this root.
    crate::arch::invalidate_page(va);
}

/// Bounded, allocation-free IPI work. The request acquire precedes the flushing
/// CR3 reload; release acknowledgement precedes any initiator's frame reuse.
pub fn service_tlb() {
    let c = crate::arch::cpu();
    let request = c.tlb_request.load(Ordering::Acquire);
    if request != c.tlb_done.load(Ordering::Relaxed) {
        #[cfg(feature = "qualification")]
        if AUDIT_ACTIVE.load(Ordering::Acquire) && c.index != AUDIT_OWNER.load(Ordering::Acquire) {
            temporary::assert_idle();
            AUDIT_ARRIVED.fetch_add(1, Ordering::AcqRel);
            while !AUDIT_RELEASE.load(Ordering::Acquire) {
                core::hint::spin_loop();
            }
        }
        #[cfg(feature = "qualification")]
        crate::vm_tests::surface_tlb_barrier(c.index, crate::arch::read_cr3());
        #[cfg(feature = "graphics-tests")]
        crate::graphics_tests::before_tlb_ack(c.index, crate::arch::read_cr3());
        crate::arch::activate(PhysAddr::new(crate::arch::read_cr3()).unwrap());
        c.tlb_done.store(request, Ordering::Release);
    }
}
/// Invalidate the selected active roots and return the number of remote
/// acknowledgements observed by this continuation.
fn shootdown(root: Option<u64>) -> usize {
    if root.is_none() {
        assert!(crate::arch::preemptible());
    }
    // Store/fence/load pairs with membership-store/CR3-load in select().
    // If we miss a joining CPU, its flushing activation follows this PTE store.
    core::sync::atomic::fence(Ordering::SeqCst);
    // Whole-root invalidation on CPUs belonging to this Space. No global lock,
    // mailbox overwrite, allocation, IRQ-safe guard or migration pin spans waits.
    // Independent Spaces can request the same CPU concurrently: its monotonic
    // acknowledgement subsumes every earlier request.
    let mut remote = 0;
    for i in 0..crate::arch::CPU_COUNT.load(Ordering::Acquire) as usize {
        let flags = crate::arch::disable();
        let c = crate::arch::by_index(i);
        if root.is_some_and(|root| c.active_root.load(Ordering::SeqCst) != root) {
            crate::arch::restore(flags);
            continue;
        }
        let request = c.tlb_request.fetch_add(1, Ordering::AcqRel) + 1;
        assert_ne!(request, 0, "TLB request identity exhausted");
        if i == crate::arch::cpu().index {
            service_tlb();
        } else {
            remote += 1;
            #[cfg(feature = "qualification")]
            crate::threads::tests::REMOTE_FLUSHES.fetch_add(1, Ordering::Relaxed);
            crate::arch::ipi(c);
        }
        crate::arch::restore(flags);
        #[cfg(feature = "qualification")]
        if root.is_some() {
            crate::threads::tests::vm_step(true);
        }
        while c.tlb_done.load(Ordering::Acquire) < request {
            core::hint::spin_loop();
        }
    }
    remote
}
impl Space {
    /// Construct a guarded user stack plus a guarded supervisor stack under the shared
    /// VM lock. All failures roll back metadata, leaves and empty table paths.
    pub fn thread_stack(&self, entry: u64, length: u64) -> Result<(u64, u64, u64), Error> {
        if length == 0 || length & (PAGE - 1) != 0 {
            return Err(Error::Invalid);
        }
        gultall_core::user_range(entry, 1)?;
        let extent = length.checked_add(2 * PAGE).ok_or(Error::Invalid)?;
        let _vm = self.vm_lock.lock()?;
        if let Some(leaf) = Self::lookup_root(self.cr3().value(), entry)? {
            if leaf & USER == 0 || leaf & NX != 0 {
                return Err(Error::Invalid);
            }
        } else {
            // SAFETY: the VM lock protects the region index.
            let regions = unsafe { &mut *self.regions.get() };
            if !regions
                .containing(entry)
                .is_some_and(|region| region.can_fault(4))
            {
                return Err(Error::Invalid);
            }
        }
        // Reuse vacant guarded supervisor slots. The initial stack and every
        // live/retired-but-pinned thread retain present leaves until reclamation.
        // The VM lock excludes concurrent construction and removal while scanning.
        let mut base = STACK;
        loop {
            let top = base.checked_add(STACK_SPAN).ok_or(Error::Exhausted)?;
            if top >= 0x710000000000 {
                return Err(Error::Exhausted);
            }
            let mut vacant = true;
            for i in 1..=STACK_PAGES {
                if Self::lookup_root(self.cr3().value(), base + i * PAGE)?.is_some() {
                    vacant = false;
                    break;
                }
            }
            if vacant {
                break;
            }
            base += STACK_SPAN + PAGE;
        }
        // SAFETY: the VM sleeping lock exclusively owns region metadata.
        let regions = unsafe { &mut *self.regions.get() };
        let user = regions.placement(extent)?;
        regions.insert(user, extent, false)?;
        let mut last = 0;
        let mut failed_user = user + PAGE;
        let result = (|| {
            for va in (user + PAGE..user + PAGE + length).step_by(PAGE as usize) {
                failed_user = va;
                let frame = Frame::alloc()?;
                Self::map_root_mode(
                    self.cr3().value(),
                    va,
                    frame.physical().value(),
                    USER | WRITE | NX,
                    true,
                )?;
                frame.into_raw();
            }
            for i in 1..=STACK_PAGES {
                let frame = Frame::alloc()?;
                last = frame.physical().value();
                Self::map_root_mode(self.cr3().value(), base + i * PAGE, last, WRITE | NX, true)?;
                frame.into_raw();
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.unmap_range(user, user + extent);
            // Prune a partial path even when its leaf was never published.
            for i in 1..=STACK_PAGES {
                self.unmap_one(base + i * PAGE);
            }
            self.unmap_one(failed_user);
            regions.remove(user);
            return Err(error);
        }
        regions.starting_at(user).unwrap().resident = length / PAGE;
        self.resident_pages
            .fetch_add(length / PAGE, Ordering::Relaxed);
        Ok((base, user, last))
    }
    /// Reaper context only, after this thread's stack/root has become quiescent.
    /// Siblings may still execute; removal is serialized and acknowledged.
    pub fn remove_thread_stack(&self, base: u64, user: u64) {
        if self.root.is_none() {
            return;
        }
        let (_fence, _vm) = self
            .lock_removals(true)
            .expect("reaper cannot be cancelled");
        // SAFETY: VM guard excludes concurrent metadata access.
        let regions = unsafe { &mut *self.regions.get() };
        if let Some(region) = regions.starting_at(user) {
            self.unmap_range(region.start, region.end);
            self.resident_pages
                .fetch_sub(region.resident, Ordering::Relaxed);
            regions.remove(user);
        }
        for i in 1..=STACK_PAGES {
            self.unmap_one(base + i * PAGE);
        }
    }
}

#[cfg(feature = "qualification")]
impl Space {
    pub fn test_counts(&self, address: u64) -> (u64, u64) {
        let _vm = self.vm_lock.lock().expect("qualification observer is live");
        // SAFETY: VM lock pins and exclusively owns region metadata.
        let regions = unsafe { &mut *self.regions.get() };
        let region = regions.starting_at(address).expect("missing test region");
        (region.faults, region.resident)
    }
}

/// BSP-only permanent UC device aperture, before CPU/root publication. Never
/// create a conflicting WB RAM alias. Mapping failures retain only page tables
/// in the permanent boot root; no device DMA is enabled by mapping.
pub fn device_map(pa: u64, bytes: u64) -> Result<u64, Error> {
    if bytes == 0 || pa < 0x100000 {
        return Err(Error::Invalid);
    }
    let unrounded_end = pa.checked_add(bytes).ok_or(Error::Invalid)?;
    PhysAddr::new(unrounded_end - 1)?;
    let start = pa & !(PAGE - 1);
    let end = unrounded_end.next_multiple_of(PAGE);
    let lapic = crate::arch::local_apic_phys();
    if start == lapic && end == lapic + PAGE {
        return Ok(MMIO + pa - lapic);
    }
    if start < lapic + PAGE && lapic < end {
        return Err(Error::Invalid);
    }
    for e in boot::memory_entries() {
        if matches!(e.kind, 0 | 2 | 3 | 5 | 6 | 7 | 8) && start < e.base + e.len && end > e.base {
            return Err(Error::Invalid);
        }
    }
    let address = resource::map(resource::Kind::Device, pa, bytes, |_| Ok(WRITE | 0x18))?;
    crate::system_reports::platform::memory(pa, unrounded_end, "device-mmio");
    Ok(address)
}

/// Check a page in the private boot root before assigning a new PCI BAR.
pub fn boot_mapping_present(pa: u64) -> bool {
    pa == crate::arch::local_apic_phys() || resource::reserved(pa)
}

impl Space {
    /// Populate a dynamic region in an unpublished address space. Failure leaves
    /// partial mappings owned by that space for discard; it must not be published.
    pub fn private_region(&mut self, bytes: u64) -> Result<u64, Error> {
        let length = bytes.checked_add(4095).ok_or(Error::Invalid)? & !4095;
        let regions = self.regions.get_mut();
        let base = regions.placement(length)?;
        regions.insert(base, length, true)?;
        for va in (base..base + length).step_by(4096) {
            let frame = Frame::alloc()?;
            self.map_raw(va, frame.physical().value(), USER | WRITE | NX)?;
            frame.into_raw();
        }
        let region = self.regions.get_mut().starting_at(base).unwrap();
        region.state = RegionState::Committed;
        region.permissions = 3;
        region.resident = length / PAGE;
        self.resident_pages
            .fetch_add(region.resident, Ordering::Relaxed);
        COMMITTED.fetch_add(length / 4096, Ordering::Relaxed);
        Ok(base)
    }
    /// # Safety
    /// Caller exclusively owns this unpublished address space and writes only
    /// into a previously allocated private resident mapping.
    pub unsafe fn private_write(&self, mut at: u64, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let entry = Self::lookup_root(self.cr3().value(), at).unwrap().unwrap();
            let n = bytes.len().min(4096 - (at & 4095) as usize);
            // SAFETY: exclusive mapping ownership, checked private frame extent.
            unsafe {
                access_frame(entry & MASK, true, |page| {
                    core::ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        page.add((at & 4095) as usize),
                        n,
                    );
                });
            }
            at += n as u64;
            bytes = &bytes[n..];
        }
    }
}

/// BSP-only virtual allocation for a boot interpreter that requires contiguous
/// buffers. Each mapped page is owned; teardown returns data and table frames.
/// Keep this PML4 slot disjoint from the direct map, stacks, MMIO and image.
const BOOT_SCRATCH: u64 = 0xffffc10000000000;
static SCRATCH_NEXT: AtomicU64 = AtomicU64::new(BOOT_SCRATCH);

#[cfg(feature = "qualification")]
pub(super) fn boot_scratch_range() -> core::ops::Range<u64> {
    BOOT_SCRATCH..SCRATCH_NEXT.load(Ordering::Acquire)
}
pub struct BootScratch {
    start: u64,
    end: u64,
}

impl BootScratch {
    pub fn new(bytes: usize) -> Result<Self, Error> {
        let root = boot_root();
        let len = (bytes as u64)
            .checked_next_multiple_of(PAGE)
            .ok_or(Error::Invalid)?;
        let start = SCRATCH_NEXT.load(Ordering::Relaxed);
        let limit = start.checked_add(len).ok_or(Error::Exhausted)?;
        if len == 0 || limit > BOOT_SCRATCH + (1 << 39) {
            return Err(Error::Exhausted);
        }
        let mut owned = Self { start, end: start };
        while owned.end < limit {
            let frame = Frame::alloc()?;
            let physical = frame.physical().value();
            if let Err(error) = Space::map_root(root, owned.end, physical, WRITE | NX) {
                boot_scratch_unmap(root, owned.end);
                return Err(error);
            }
            frame.into_raw();
            #[cfg(feature = "qualification")]
            if FRAMES.lock().links.is_some() {
                track_owner(physical, frame_links::FrameOwner::BootScratch, 0, owned.end);
            }
            owned.end += PAGE;
        }
        SCRATCH_NEXT.store(limit, Ordering::Relaxed);
        Ok(owned)
    }

    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.start as *mut u8
    }
}

impl Drop for BootScratch {
    fn drop(&mut self) {
        let root = boot_root();
        for va in (self.start..self.end).step_by(PAGE as usize) {
            boot_scratch_unmap(root, va);
        }
        let next = SCRATCH_NEXT.load(Ordering::Relaxed);
        if next == self.end {
            SCRATCH_NEXT.store(self.start, Ordering::Relaxed);
        }
    }
}

fn boot_scratch_unmap(root: u64, va: u64) {
    let mut parent = root;
    let mut path = [(0, 0, 0); 4];
    let mut depth = 0;
    for shift in [39, 30, 21, 12] {
        let slot = ((va >> shift) & 511) as usize;
        let entry = read_entry(parent, slot);
        if entry & 1 == 0 {
            break;
        }
        assert!(shift == 12 || entry & 128 == 0);
        let child = entry & MASK;
        path[depth] = (parent, slot, child);
        depth += 1;
        parent = child;
    }
    for (level, &(parent, slot, child)) in path[..depth].iter().enumerate().rev() {
        if level < 3 && table_has_entries(child) {
            break;
        }
        write_entry(parent, slot, 0);
        crate::arch::invalidate_page(va);
        #[cfg(feature = "qualification")]
        if FRAMES.lock().links.is_some() {
            clear_owner(child);
        }
        // SAFETY: BSP is the sole walker and just detached and invalidated
        // this privately owned leaf or the empty table that previously held it.
        drop(unsafe { Frame::from_raw(child) });
    }
}

/// Map a checked operation region for the synchronous firmware interpreter.
/// NVS is firmware-owned RW reserved RAM and already mapped WB. Other
/// supported operation regions use the same no-alias policy as device MMIO.
/// Firmware tables and managed RAM cannot be used as writable regions.
pub fn aml_region(pa: u64, len: u64, runtime: bool) -> Result<u64, Error> {
    let end = pa.checked_add(len).ok_or(Error::Invalid)?;
    if len == 0 || end > 0x400000000000 {
        return Err(Error::Invalid);
    }
    if boot::memory_entries().any(|e| e.kind == 3 && pa >= e.base && end <= e.base + e.len) {
        // The boot inventory already mapped each pinned ACPI NVS extent WB.
        return resource::covers(resource::Kind::Nvs, pa, end).ok_or(Error::Invalid);
    }
    if runtime {
        return Err(Error::Unsupported);
    }
    device_map(pa, len)
}

/// Map ACPI NVS storage before enabling runtime AML or publishing process roots.
pub fn prepare_firmware_resources() -> Result<(), Error> {
    for entry in boot::memory_entries().filter(|entry| entry.kind == 3) {
        resource::map(resource::Kind::Nvs, entry.base, entry.len, |_| Ok(WRITE))?;
    }
    Ok(())
}
