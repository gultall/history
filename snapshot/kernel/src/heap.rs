//! Fallible kernel storage. No global allocator; allocation requires preemptible
//! thread context. All returned bytes are initialized to zero. Release never
//! allocates. Small objects share slabs and each class keeps one empty slab.
//! Pressure drains detach cached slabs under their class lock and retire their
//! mappings outside it. See docs/M9a-IMPLEMENTATION.md.
// Public production interfaces are first consumed by guest qualification in M9a;
// filesystem adoption follows in M9b.
#![allow(dead_code)]
use crate::{
    memory::{self, Frame, kernel_va},
    sync::Lock,
};
use core::{
    alloc::Layout,
    marker::PhantomData,
    ops::{Deref, DerefMut},
};
use gultall_core::Error;
const PAGE: usize = 4096;
const CLASSES: &[usize] = &[
    16,
    32,
    64,
    128,
    256,
    512,
    1024,
    // Explicitly selected by qualification. Normal first-fit allocation
    // cannot reach this duplicate, so boot objects never occupy its slabs.
    #[cfg(feature = "qualification")]
    512,
];
#[cfg(feature = "qualification")]
const FIXTURE_CLASS: usize = CLASSES.len() - 1;
const END: u16 = u16::MAX;
static CLASSES_STATE: [Lock<Class>; CLASSES.len()] = [const {
    Lock::new(Class {
        head: 0,
        empty: 0,
        slabs: 0,
        live: 0,
    })
}; CLASSES.len()];
struct Class {
    head: usize,
    empty: usize,
    slabs: usize,
    live: usize,
}
#[repr(C)]
struct Header {
    prev: usize,
    next: usize,
    live: usize,
    free: u16,
}

/// Exclusive initialized storage with its original layout and private release
/// token. A pointer/slice covers exactly layout.size() contiguous virtual bytes;
/// no physical-contiguity guarantee. Supports at most one page and alignment up
/// to one page; larger contiguous requests fail with Unsupported. Zero-size
/// layouts always succeed with an aligned, non-dereferenceable sentinel.
/// Ownership cannot be reconstructed from a pointer/layout. Drop consumes the
/// original backing obligation; payload borrows must end before release.
pub struct Allocation {
    ptr: *mut u8,
    layout: Layout,
    backing: Backing,
}
enum Backing {
    Zero,
    Slot {
        header: usize,
        class: usize,
        slot: u16,
    },
    Page(kernel_va::Page),
}
// SAFETY: exclusive byte ownership moves with the descriptor; no CPU-local state.
unsafe impl Send for Allocation {}
// SAFETY: shared access exposes only initialized immutable bytes. Mutation needs &mut.
unsafe impl Sync for Allocation {}
impl Allocation {
    /// Invalid size/alignment arithmetic returns Invalid before acquiring backing.
    pub fn new(size: usize, align: usize) -> Result<Self, Error> {
        let layout = Layout::from_size_align(size, align).map_err(|_| Error::Invalid)?;
        Self::with_layout(layout)
    }
    pub fn with_layout(layout: Layout) -> Result<Self, Error> {
        memory::assert_allocation_context();
        let size = layout.size();
        let align = layout.align();
        if size == 0 {
            return Ok(Self {
                ptr: core::ptr::without_provenance_mut(align),
                layout,
                backing: Backing::Zero,
            });
        }
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::allocation()?;
        #[cfg(feature = "m33-tests")]
        crate::m33_tests::allocation()?;
        #[cfg(feature = "qualification")]
        {
            crate::vfs_tests::allocation()?;
            crate::process_tests::allocation()?;
            crate::filesystem_tests::allocation()?;
            crate::ipc::storage_tests::allocation()?;
        }
        #[cfg(feature = "console-tests")]
        crate::console_tests::allocation()?;
        if size > PAGE || align > PAGE {
            return Err(Error::Unsupported);
        }
        if let Some(class) = CLASSES.iter().position(|&s| s >= size.max(align)) {
            Self::in_slab(layout, class)
        } else {
            let page = kernel_va::Page::alloc()?;
            Ok(Self {
                ptr: page.ptr(),
                layout,
                backing: Backing::Page(page),
            })
        }
    }
    fn in_slab(layout: Layout, class: usize) -> Result<Self, Error> {
        let (header, slot) = reserve(class)?;
        let ptr = slot_ptr(header, class, slot);
        let owner = Self {
            ptr,
            layout,
            backing: Backing::Slot {
                header,
                class,
                slot,
            },
        };
        #[cfg(feature = "qualification")]
        crate::heap_tests::checkpoint(1, header);
        // SAFETY: reservation pins backing and exclusively owns these payload bytes.
        unsafe {
            ptr.write_bytes(0, layout.size());
        }
        Ok(owner)
    }

    #[cfg(feature = "qualification")]
    pub(crate) fn test_slot() -> Result<Self, Error> {
        memory::assert_allocation_context();
        Self::in_slab(Layout::new::<[u8; 512]>(), FIXTURE_CLASS)
    }
    pub fn layout(&self) -> Layout {
        self.layout
    }
    #[cfg(feature = "qualification")]
    pub(crate) fn is_page_backed(&self) -> bool {
        matches!(self.backing, Backing::Page(_))
    }
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr
    }
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.ptr
    }
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: initialized, aligned, contiguous owned bytes pinned by this borrow.
        unsafe { core::slice::from_raw_parts(self.ptr, self.layout.size()) }
    }
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: exclusive borrow of the initialized owned payload.
        unsafe { core::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        if let Backing::Slot {
            header,
            class,
            slot,
        } = self.backing
        {
            release(header, class, slot);
        }
        // A page owner queues its mapping for deferred retirement.
    }
}
fn offset(class: usize) -> usize {
    core::mem::size_of::<Header>().next_multiple_of(CLASSES[class])
}
fn capacity(class: usize) -> usize {
    (PAGE - offset(class)) / CLASSES[class]
}
fn slot_ptr(header: usize, class: usize, slot: u16) -> *mut u8 {
    (header + offset(class) + usize::from(slot) * CLASSES[class]) as *mut u8
}
// All list/header/free-slot accesses below require the class lock, except private
// initialization. Full slabs are absent from the selection list, and remain
// pinned by their reservations. No unreserved header pointer escapes the lock.
unsafe fn insert(c: &mut Class, h: *mut Header) {
    // SAFETY: caller owns class lock and h is a pinned, unlisted slab.
    unsafe {
        (*h).prev = 0;
        (*h).next = c.head;
        if c.head != 0 {
            (*(c.head as *mut Header)).prev = h as usize;
        }
        c.head = h as usize;
    }
}
unsafe fn detach(c: &mut Class, h: *mut Header) {
    // SAFETY: caller owns class lock, h is pinned and currently listed.
    unsafe {
        if (*h).prev == 0 {
            c.head = (*h).next;
        } else {
            (*((*h).prev as *mut Header)).next = (*h).next;
        }
        if (*h).next != 0 {
            (*((*h).next as *mut Header)).prev = (*h).prev;
        }
    }
}
fn reserve(class: usize) -> Result<(usize, u16), Error> {
    let mut fresh: Option<kernel_va::Page> = None;
    loop {
        {
            let mut c = CLASSES_STATE[class].lock();
            if c.head == 0 && c.empty != 0 {
                let h = core::mem::take(&mut c.empty) as *mut Header;
                // SAFETY: the class owns this unlisted cached slab.
                unsafe { insert(&mut c, h) };
            }
            if c.head == 0
                && let Some(frame) = fresh.take()
            {
                let h = frame.ptr::<Header>();
                // SAFETY: unpublished private initialized frame becomes class-owned.
                unsafe {
                    insert(&mut c, h);
                }
                frame.into_raw();
                c.slabs += 1;
            }
            if c.head != 0 {
                let h = c.head as *mut Header;
                // SAFETY: class lock protects selection, reservation and free links.
                let slot = unsafe {
                    let slot = (*h).free;
                    (*h).free = slot_ptr(h as usize, class, slot).cast::<u16>().read();
                    (*h).live += 1;
                    c.live += 1;
                    if (*h).free == END {
                        detach(&mut c, h);
                    }
                    slot
                };
                drop(c);
                // An unused concurrent refill remains privately owned and is freed
                // outside the bookkeeping lock.
                return Ok((h as usize, slot));
            }
        }
        let frame = kernel_va::Page::alloc()?;
        let h = frame.ptr::<Header>();
        // SAFETY: unique unpublished backing; header and free slots are disjoint.
        unsafe {
            h.write(Header {
                prev: 0,
                next: 0,
                live: 0,
                free: 0,
            });
            for i in 0..capacity(class) {
                slot_ptr(h as usize, class, i as u16).cast::<u16>().write(
                    if i + 1 == capacity(class) {
                        END
                    } else {
                        (i + 1) as u16
                    },
                );
            }
        }
        fresh = Some(frame);
        #[cfg(feature = "qualification")]
        crate::heap_tests::checkpoint(4, h as usize);
    }
}
fn release(header: usize, class: usize, slot: u16) {
    let retired = {
        let mut c = CLASSES_STATE[class].lock();
        let h = header as *mut Header;
        // SAFETY: owned slot reservation pins h until this locked transition.
        // Slot payload accesses/destruction have ended. No header access escapes.
        unsafe {
            if (*h).free == END {
                insert(&mut c, h);
            }
            slot_ptr(header, class, slot).cast::<u16>().write((*h).free);
            (*h).free = slot;
            (*h).live -= 1;
            c.live -= 1;
            if (*h).live == 0 {
                detach(&mut c, h);
                let cache = c.empty == 0;
                // The isolated heap fixture checks immediate retirement and
                // exact reclaim without disturbing the production classes.
                #[cfg(feature = "qualification")]
                let cache = cache && class != FIXTURE_CLASS;
                if cache {
                    c.empty = header;
                    None
                } else {
                    c.slabs -= 1;
                    Some(kernel_va::Page::from_raw(header as u64))
                }
            } else {
                None
            }
        }
    };
    #[cfg(feature = "qualification")]
    crate::heap_tests::checkpoint(if retired.is_some() { 2 } else { 3 }, header);
    drop(retired);
}

/// Retire cached empty slabs when managed frame capacity is under pressure.
pub(crate) fn release_empty_slabs() {
    for class in &CLASSES_STATE {
        let address = {
            let mut state = class.lock();
            let address = core::mem::take(&mut state.empty);
            if address != 0 {
                state.slabs -= 1;
            }
            address
        };
        if address != 0 {
            // SAFETY: removing the cached slab transferred its sole mapping
            // owner. It has no reservations and is absent from the class list.
            drop(unsafe { kernel_va::Page::from_raw(address as u64) });
        }
    }
}

/// Fallibly allocated typed exclusive owner. Construction writes T only after
/// backing succeeds; a failed initializer releases its reservation without calling
/// T's destructor. Drop runs T's destructor before releasing the opaque backing.
pub struct Owned<T> {
    storage: Allocation,
    marker: PhantomData<T>,
}
impl<T> Owned<T> {
    pub fn new(value: T) -> Result<Self, Error> {
        Self::try_init(|| Ok(value))
    }
    pub fn try_init(init: impl FnOnce() -> Result<T, Error>) -> Result<Self, Error> {
        Self::initialize(Allocation::with_layout(Layout::new::<T>())?, init)
    }

    #[cfg(feature = "qualification")]
    pub(crate) fn is_page_backed(&self) -> bool {
        self.storage.is_page_backed()
    }

    #[cfg(feature = "qualification")]
    pub(crate) fn test_init(init: impl FnOnce() -> Result<T, Error>) -> Result<Self, Error> {
        memory::assert_allocation_context();
        let layout = Layout::new::<T>();
        assert_eq!(layout.size(), CLASSES[FIXTURE_CLASS]);
        assert!(layout.align() <= CLASSES[FIXTURE_CLASS]);
        Self::initialize(Allocation::in_slab(layout, FIXTURE_CLASS)?, init)
    }

    fn initialize(
        mut storage: Allocation,
        init: impl FnOnce() -> Result<T, Error>,
    ) -> Result<Self, Error> {
        let value = init()?;
        // SAFETY: exclusive adequately sized/aligned storage; no references exist yet.
        unsafe {
            storage.as_mut_ptr().cast::<T>().write(value);
        }
        Ok(Self {
            storage,
            marker: PhantomData,
        })
    }
}
impl<T, const N: usize> Owned<[T; N]> {
    /// Initialize one element at a time in the owned allocation, keeping
    /// large arrays off guard-bounded kernel stacks.
    pub(crate) fn array_init(mut init: impl FnMut() -> T) -> Result<Self, Error> {
        let mut storage = Allocation::with_layout(Layout::new::<[T; N]>())?;
        let elements = storage.as_mut_ptr().cast::<T>();
        for index in 0..N {
            // SAFETY: storage owns the aligned array and each element is
            // initialized once. The initializer is infallible (kernel panic aborts).
            unsafe { elements.add(index).write(init()) };
        }
        Ok(Self {
            storage,
            marker: PhantomData,
        })
    }
}
impl<T> Deref for Owned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: T initialized before publication, pinned by this borrow.
        unsafe { &*self.storage.as_ptr().cast::<T>() }
    }
}
impl<T> DerefMut for Owned<T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: exclusive owner borrow of initialized T.
        unsafe { &mut *self.storage.as_mut_ptr().cast::<T>() }
    }
}
impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: sole initialized T, all borrows ended; backing drops afterward.
        unsafe {
            core::ptr::drop_in_place(self.storage.as_mut_ptr().cast::<T>());
        }
    }
}

#[repr(C)]
struct Segment {
    next: usize,
    previous: usize,
    len: usize,
    physical: u64,
}
const SEGMENT_BYTES: usize = PAGE - core::mem::size_of::<Segment>();
/// Logically contiguous zero-initialized bytes in individually contiguous page
/// segments. No whole-buffer pointer/slice, virtual or physical contiguity promise.
/// Metadata lives in each owned frame; partial construction and Drop reclaim
/// iteratively without allocating. Empty buffers own no frames.
pub struct Segmented {
    head: usize,
    len: usize,
}
// SAFETY: exclusive page chain, no thread-local state or shared mutation.
unsafe impl Send for Segmented {}
// SAFETY: shared methods only read immutable initialized segments.
unsafe impl Sync for Segmented {}
impl crate::fs_ref::Retire for Segmented {
    fn retire(&mut self, _: &mut crate::fs_ref::Pending) {}
}
impl Segmented {
    pub fn segment_count(len: usize) -> usize {
        len.div_ceil(SEGMENT_BYTES)
    }
    pub fn new(len: usize) -> Result<Self, Error> {
        memory::assert_allocation_context();
        if len > isize::MAX as usize {
            return Err(Error::Invalid);
        }
        let mut result = Self { head: 0, len };
        let mut tail: *mut usize = &mut result.head;
        let mut remaining = len;
        let mut previous = 0;
        while remaining != 0 {
            let frame = Frame::alloc()?;
            let physical = frame.physical().value();
            let backing = kernel_va::Page::map(frame)?;
            let p = backing.ptr::<Segment>();
            let count = remaining.min(SEGMENT_BYTES);
            // SAFETY: private initialized page, tail points into owned result or its
            // final pinned frame. Publish ownership only after the header is ready.
            unsafe {
                p.write(Segment {
                    next: 0,
                    previous,
                    len: count,
                    physical,
                });
                tail.write(p as usize);
                tail = core::ptr::addr_of_mut!((*p).next);
            }
            previous = p as usize;
            backing.into_raw();
            remaining -= count;
        }
        Ok(result)
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn segments(&self) -> Segments<'_> {
        Segments {
            next: self.head,
            marker: PhantomData,
        }
    }
    /// Disjoint mutable payload slices, in order. The exclusive owner borrow
    /// pins the entire chain and excludes all other readers/writers.
    pub fn segments_mut(&mut self) -> SegmentsMut<'_> {
        SegmentsMut {
            next: self.head,
            marker: PhantomData,
        }
    }
    pub fn read(&self, offset: usize, dst: &mut [u8]) -> Result<(), Error> {
        self.bounds(offset, dst.len())?;
        let mut skip = offset;
        let mut copied = 0;
        for segment in self.segments() {
            if skip >= segment.len() {
                skip -= segment.len();
                continue;
            }
            let n = (segment.len() - skip).min(dst.len() - copied);
            dst[copied..copied + n].copy_from_slice(&segment[skip..skip + n]);
            copied += n;
            skip = 0;
            if copied == dst.len() {
                break;
            }
        }
        Ok(())
    }
    pub fn write(&mut self, offset: usize, src: &[u8]) -> Result<(), Error> {
        self.bounds(offset, src.len())?;
        let mut skip = offset;
        let mut copied = 0;
        let mut p = self.head;
        while p != 0 && copied < src.len() {
            // SAFETY: exclusive owner borrow, initialized pinned chain; header and
            // payload are disjoint. Bounds checked before any payload modification.
            unsafe {
                let h = p as *mut Segment;
                let count = (*h).len;
                if skip >= count {
                    skip -= count;
                } else {
                    let n = (count - skip).min(src.len() - copied);
                    core::ptr::copy_nonoverlapping(
                        src.as_ptr().add(copied),
                        (p + core::mem::size_of::<Segment>() + skip) as *mut u8,
                        n,
                    );
                    copied += n;
                    skip = 0;
                }
                p = (*h).next;
            }
        }
        Ok(())
    }
    fn bounds(&self, offset: usize, size: usize) -> Result<(), Error> {
        if offset.checked_add(size).is_none_or(|end| end > self.len) {
            Err(Error::Invalid)
        } else {
            Ok(())
        }
    }
}
impl Drop for Segmented {
    fn drop(&mut self) {
        while self.head != 0 {
            let p = self.head;
            // SAFETY: unique chain ownership. Capture link before frame release;
            // no record access follows release, even at zero free frames.
            unsafe {
                self.head = (*(p as *const Segment)).next;
                drop(kernel_va::Page::from_raw(p as u64));
            }
        }
    }
}
pub struct Segments<'a> {
    next: usize,
    marker: PhantomData<&'a Segmented>,
}
impl<'a> Segments<'a> {
    /// Physical payload addresses for DMA descriptors, paired with pinned slices.
    /// The caller must keep the Segmented owner alive until device retirement.
    pub(crate) fn next_with_physical(&mut self) -> Option<(u64, &'a [u8])> {
        if self.next == 0 {
            return None;
        }
        // SAFETY: iterator borrows the immutable owner for 'a, pinning all links.
        unsafe {
            let h = self.next as *const Segment;
            let bytes = core::slice::from_raw_parts(h.add(1).cast::<u8>(), (*h).len);
            self.next = (*h).next;
            Some(((*h).physical + size_of::<Segment>() as u64, bytes))
        }
    }
}

impl<'a> Iterator for Segments<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        self.next_with_physical().map(|(_, bytes)| bytes)
    }
}

pub struct SegmentsMut<'a> {
    next: usize,
    marker: PhantomData<&'a mut Segmented>,
}
impl<'a> Iterator for SegmentsMut<'a> {
    type Item = &'a mut [u8];
    fn next(&mut self) -> Option<Self::Item> {
        if self.next == 0 {
            return None;
        }
        // SAFETY: exclusive owner borrow pins an acyclic uniquely owned chain.
        // Each payload is returned once; metadata is disjoint from all payloads.
        unsafe {
            let h = self.next as *mut Segment;
            self.next = (*h).next;
            Some(core::slice::from_raw_parts_mut(
                h.add(1).cast::<u8>(),
                (*h).len,
            ))
        }
    }
}

#[cfg(any(
    feature = "qualification",
    feature = "init-tests",
    feature = "console-tests"
))]
pub fn counts() -> (usize, usize) {
    let mut slabs = 0;
    let mut live = 0;
    for c in &CLASSES_STATE {
        let c = c.lock();
        // Count slabs with live reservations. The frame accounting barrier
        // separately trims cached empty slabs and drains their mappings.
        slabs += c.slabs - usize::from(c.empty != 0);
        live += c.live;
    }
    (slabs, live)
}

#[cfg(feature = "qualification")]
pub(crate) fn test_slot_counts() -> (usize, usize) {
    let class = CLASSES_STATE[FIXTURE_CLASS].lock();
    (class.slabs, class.live)
}

/// Snapshot-local cursor. Nearby forward/backward accesses traverse only crossed
/// links. The owner borrow pins all frames; cursor state is never shared across
/// threads. Remembering the whole current segment permits repeated component
/// comparisons without restarting at the chain head.
pub struct Cursor<'a> {
    bytes: &'a Segmented,
    state: core::cell::Cell<(usize, usize)>,
    #[cfg(feature = "qualification")]
    steps: core::cell::Cell<usize>,
}
impl Segmented {
    pub fn cursor(&self) -> Cursor<'_> {
        Cursor {
            bytes: self,
            state: core::cell::Cell::new((self.head, 0)),
            #[cfg(feature = "qualification")]
            steps: core::cell::Cell::new(0),
        }
    }
    pub fn writer(&mut self) -> Writer<'_> {
        let head = self.head;
        Writer {
            bytes: self,
            state: (head, 0),
        }
    }
}
fn locate(state: &mut (usize, usize), at: usize) -> usize {
    let mut steps = 0;
    // SAFETY: callers borrow a live chain and pass an in-bounds byte offset.
    // Headers never change during the borrow; previous/next are non-owning links.
    unsafe {
        while at < state.1 {
            state.0 = (*(state.0 as *const Segment)).previous;
            state.1 -= (*(state.0 as *const Segment)).len;
            steps += 1;
        }
        while at >= state.1 + (*(state.0 as *const Segment)).len {
            state.1 += (*(state.0 as *const Segment)).len;
            state.0 = (*(state.0 as *const Segment)).next;
            steps += 1;
        }
    }
    steps
}
impl gultall_core::elf::Reader for Cursor<'_> {
    fn len(&self) -> usize {
        self.bytes.len()
    }
    fn read(&self, mut at: usize, mut dst: &mut [u8]) {
        self.bytes.bounds(at, dst.len()).unwrap();
        let mut state = self.state.get();
        while !dst.is_empty() {
            let steps = locate(&mut state, at);
            #[cfg(feature = "qualification")]
            self.steps.set(self.steps.get() + steps);
            #[cfg(not(feature = "qualification"))]
            let _ = steps;
            // SAFETY: locate selected the pinned segment containing at. Bounds
            // limit the copy to initialized payload, disjoint from destination.
            unsafe {
                let h = state.0 as *const Segment;
                let offset = at - state.1;
                let n = dst.len().min((*h).len - offset);
                let src = core::slice::from_raw_parts(h.add(1).cast::<u8>().add(offset), n);
                dst[..n].copy_from_slice(src);
                dst = &mut dst[n..];
                at += n;
            }
        }
        self.state.set(state);
    }
}
#[cfg(feature = "qualification")]
impl Cursor<'_> {
    pub fn steps(&self) -> usize {
        self.steps.get()
    }
}
/// Exclusive cursor for sequential and reverse-order output (notably getcwd).
pub struct Writer<'a> {
    bytes: &'a mut Segmented,
    state: (usize, usize),
}
impl Writer<'_> {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }
    pub fn write(&mut self, mut at: usize, mut src: &[u8]) {
        self.bytes.bounds(at, src.len()).unwrap();
        while !src.is_empty() {
            locate(&mut self.state, at);
            // SAFETY: exclusive chain borrow; located in-bounds payload, never
            // metadata. Source is independent of this exclusively borrowed owner.
            unsafe {
                let h = self.state.0 as *mut Segment;
                let offset = at - self.state.1;
                let n = src.len().min((*h).len - offset);
                core::ptr::copy_nonoverlapping(src.as_ptr(), h.add(1).cast::<u8>().add(offset), n);
                src = &src[n..];
                at += n;
            }
        }
    }
}

/// Owns a segmented buffer and a radix index of its pinned data segments.
/// Lookup is bounded by machine address width (at most six 512-way levels),
/// independent of previous cursor position. Index allocation is fallible and
/// private; its Drop releases metadata before the owned data chain.
pub struct IndexedBuffer {
    bytes: Segmented,
    root: Option<kernel_va::Page>,
    levels: u32,
}
impl IndexedBuffer {
    pub fn new(bytes: Segmented) -> Result<Self, Error> {
        let pages = bytes.len.div_ceil(SEGMENT_BYTES);
        if pages == 0 {
            return Ok(Self {
                bytes,
                root: None,
                levels: 0,
            });
        }
        let levels = (usize::BITS - (pages - 1).leading_zeros())
            .div_ceil(9)
            .max(1);
        let result = Self {
            root: Some(kernel_va::Page::alloc()?),
            bytes,
            levels,
        };
        let mut segment = result.bytes.head;
        for page in 0..pages {
            let mut table = result.root.as_ref().unwrap().ptr::<usize>();
            for level in (1..levels).rev() {
                let slot = (page >> (level * 9)) & 511;
                // SAFETY: private zeroed index pages; each child is published
                // exactly once and remains owned by result's index tree.
                unsafe {
                    if table.add(slot).read() == 0 {
                        let frame = kernel_va::Page::alloc()?;
                        table.add(slot).write(frame.ptr::<usize>() as usize);
                        frame.into_raw();
                    }
                    table = table.add(slot).read() as *mut usize;
                }
            }
            // SAFETY: the immutable owned chain supplies exactly pages entries;
            // leaves borrow segment pointers, never own/free those data frames.
            unsafe {
                table.add(page & 511).write(segment);
                segment = (*(segment as *const Segment)).next;
            }
        }
        Ok(result)
    }
    pub fn segments_mut(&mut self) -> SegmentsMut<'_> {
        self.bytes.segments_mut()
    }
    /// Borrow the first contiguous segment of an in-bounds nonempty range.
    pub fn chunk(&self, at: usize, len: usize) -> &[u8] {
        self.bytes.bounds(at, len).expect("indexed buffer range");
        if len == 0 {
            return &[];
        }
        let (segment, offset) = self.locate(at);
        // SAFETY: the index and immutable owner pin the initialized payload;
        // the slice ends at the current segment or caller's range boundary.
        unsafe {
            core::slice::from_raw_parts(
                segment.add(1).cast::<u8>().add(offset),
                len.min((*segment).len - offset),
            )
        }
    }
    fn locate(&self, at: usize) -> (*mut Segment, usize) {
        let page = at / SEGMENT_BYTES;
        let mut table = self.root.as_ref().unwrap().ptr::<usize>();
        // SAFETY: callers validate a nonempty in-bounds range; construction
        // populated its path and ownership pins every index/data page.
        unsafe {
            for level in (1..self.levels).rev() {
                table = table.add((page >> (level * 9)) & 511).read() as *mut usize;
            }
            (
                table.add(page & 511).read() as *mut Segment,
                at % SEGMENT_BYTES,
            )
        }
    }
}
impl Drop for IndexedBuffer {
    fn drop(&mut self) {
        fn children(table: *const usize, levels: u32) {
            if levels <= 1 {
                return;
            }
            for slot in 0..512 {
                // SAFETY: index pages are exclusively owned until Drop. Leaves
                // are borrowed data and skipped. Recursion is architecturally
                // bounded to six levels, not proportional to the page count.
                unsafe {
                    let child = table.add(slot).read();
                    if child != 0 {
                        children(child as *const usize, levels - 1);
                        drop(kernel_va::Page::from_raw(child as u64));
                    }
                }
            }
        }
        if let Some(root) = &self.root {
            children(root.ptr::<usize>(), self.levels);
        }
    }
}
impl IndexedBuffer {
    fn read_at(&self, mut at: usize, mut dst: &mut [u8]) {
        self.bytes
            .bounds(at, dst.len())
            .expect("indexed buffer bounds");
        while !dst.is_empty() {
            let (h, offset) = self.locate(at);
            // SAFETY: bounds/index select pinned initialized payload, disjoint
            // from the caller destination; no reference exposes owned payload.
            unsafe {
                let n = dst.len().min((*h).len - offset);
                core::ptr::copy_nonoverlapping(
                    h.add(1).cast::<u8>().add(offset),
                    dst.as_mut_ptr(),
                    n,
                );
                dst = &mut dst[n..];
                at += n;
            }
        }
    }
    fn replace_at(&mut self, mut at: usize, mut src: &[u8]) -> bool {
        self.bytes
            .bounds(at, src.len())
            .expect("indexed buffer bounds");
        let mut changed = false;
        while !src.is_empty() {
            let (h, offset) = self.locate(at);
            // SAFETY: the owned index/chain pins payload; &mut self excludes
            // readers/writers. External src cannot alias this private backing.
            unsafe {
                let n = src.len().min((*h).len - offset);
                let dst = core::slice::from_raw_parts_mut(h.add(1).cast::<u8>().add(offset), n);
                if dst != &src[..n] {
                    dst.copy_from_slice(&src[..n]);
                    changed = true;
                }
                src = &src[n..];
                at += n;
            }
        }
        changed
    }
}

impl gultall_core::framebuffer::ShadowBytes for IndexedBuffer {
    fn read(&mut self, at: usize, dst: &mut [u8]) {
        self.read_at(at, dst);
    }

    fn replace(&mut self, at: usize, src: &[u8]) -> bool {
        self.replace_at(at, src)
    }
}

#[cfg(not(feature = "qualification"))]
impl gultall_core::jsonc::Text for IndexedBuffer {
    fn len(&self) -> usize {
        self.bytes.len()
    }

    fn read(&mut self, at: usize, dst: &mut [u8]) {
        self.read_at(at, dst);
    }

    fn replace(&mut self, at: usize, src: &[u8]) {
        self.replace_at(at, src);
    }
}

/// Boot-only qualification before AP publication: owned mutable cursor boundary,
/// reverse-access and private-construction rollback on the real page allocator.
#[cfg(feature = "qualification")]
pub fn qualify_cursor_buffer() {
    use gultall_core::framebuffer::ShadowBytes;
    let len = SEGMENT_BYTES * 3 + 43;
    // Fund the shared mapping hierarchy before measuring private rollback.
    let warm = Segmented::new(SEGMENT_BYTES * 513 + 43).unwrap();
    drop(IndexedBuffer::new(warm).unwrap());
    kernel_va::drain();
    let baseline = memory::free_count();
    for fail in 0..=5 {
        memory::fail_after(fail);
        let result = Segmented::new(len).and_then(IndexedBuffer::new);
        memory::fail_after(u64::MAX);
        assert_eq!(result.is_ok(), fail == 5);
        drop(result);
        kernel_va::drain();
        assert_eq!(memory::free_count(), baseline);
    }
    let mut buffer = IndexedBuffer::new(Segmented::new(len).unwrap()).unwrap();
    let mut data = [0; 257];
    for at in (0..len).step_by(data.len()) {
        let n = data.len().min(len - at);
        for (i, b) in data[..n].iter_mut().enumerate() {
            *b = ((at + i) % 251) as u8;
        }
        buffer.replace(at, &data[..n]);
        assert!(!buffer.replace(at, &data[..n]));
    }
    for at in (0..len).rev().step_by(193) {
        let n = data.len().min(len - at);
        buffer.read(at, &mut data[..n]);
        for (i, b) in data[..n].iter().enumerate() {
            assert_eq!(*b, ((at + i) % 251) as u8);
        }
    }
    drop(buffer);
    kernel_va::drain();
    assert_eq!(memory::free_count(), baseline);
    let len = SEGMENT_BYTES * 513 + 43;
    let pages = len.div_ceil(SEGMENT_BYTES) as u64;
    for fail in pages..=pages + 3 {
        memory::fail_after(fail);
        let result = Segmented::new(len).and_then(IndexedBuffer::new);
        memory::fail_after(u64::MAX);
        assert_eq!(result.is_ok(), fail == pages + 3);
        if let Ok(mut indexed) = result {
            assert!(indexed.replace(len - 3, b"end"));
            let mut end = [0; 3];
            indexed.read(len - 3, &mut end);
            assert_eq!(&end, b"end");
            assert!(indexed.replace(0, b"top"));
        }
        kernel_va::drain();
        assert_eq!(memory::free_count(), baseline);
    }
    crate::log!("M14 shadow cursor/partial-allocation rollback PASS\n");
}
