//! VM-lock-owned AVL index of disjoint, half-open intervals. Cached subtree
//! bounds and maximum interior gap keep first-fit placement logarithmic.
//! Slab owners stay with their nodes through rotations and removal.
use super::{COMMITTED, Error, Ordering, PAGE};
use crate::heap::Allocation;
use core::{
    alloc::Layout,
    ops::{Deref, DerefMut},
    ptr::NonNull,
};
use gultall_core::USER_END;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RegionState {
    Reserved,
    Committed,
    Demand,
    MmapAnon,
    Stack,
    Image,
    ImageHole,
    Executable,
    File,
    Shared,
}

pub(super) enum RegionBacking {
    None,
    Shared(super::surface::Mapping),
    Executable(super::ExecutablePageSource),
    ImageHole(super::ImagePin),
    File(super::file::Source),
}

pub(super) struct Region {
    pub start: u64,
    pub end: u64,
    pub dynamic: bool,
    pub state: RegionState,
    pub permissions: u64,
    pub ceiling: u64,
    pub resident: u64,
    #[cfg(feature = "qualification")]
    pub faults: u64,
    pub backing: RegionBacking,
}

impl Region {
    pub(super) fn can_fault(&self, access: u64) -> bool {
        self.permissions & access != 0
            && matches!(
                self.state,
                RegionState::Demand
                    | RegionState::MmapAnon
                    | RegionState::Stack
                    | RegionState::Executable
                    | RegionState::Image
                    | RegionState::File
            )
    }

    pub(super) fn image(&self) -> Option<&super::ImagePin> {
        match &self.backing {
            RegionBacking::Executable(source) => source.image(),
            RegionBacking::ImageHole(image) => Some(image),
            _ => None,
        }
    }

    fn fragment(&self, start: u64, end: u64) -> Self {
        let backing = match &self.backing {
            RegionBacking::None => RegionBacking::None,
            RegionBacking::File(source) => RegionBacking::File(source.clone()),
            RegionBacking::Executable(source) => RegionBacking::Executable(source.clone()),
            _ => unreachable!("ineligible region split"),
        };
        assert!(self.state != RegionState::Committed);
        Self {
            start,
            end,
            dynamic: self.dynamic,
            state: self.state,
            permissions: self.permissions,
            ceiling: self.ceiling,
            resident: 0,
            #[cfg(feature = "qualification")]
            faults: 0,
            backing,
        }
    }

    pub(super) fn executable(&self) -> Option<&super::ExecutablePageSource> {
        match &self.backing {
            RegionBacking::Executable(source) => Some(source),
            _ => None,
        }
    }

    pub(super) fn file(&self) -> Option<&super::file::Source> {
        match &self.backing {
            RegionBacking::File(source) => Some(source),
            _ => None,
        }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        if self.state == RegionState::Committed {
            let pages = (self.end - self.start) / PAGE;
            assert!(COMMITTED.fetch_sub(pages, Ordering::Relaxed) >= pages);
        }
    }
}

// Retain the slab token inside its allocation so roots and child edges are
// pointer-sized, including the empty link. No tree node is ever shared.
struct Slot {
    node: Node,
    backing: Option<Allocation>,
}

struct Owner(NonNull<Slot>);

impl Owner {
    fn region(region: Region) -> Result<Self, Error> {
        #[cfg(feature = "qualification")]
        super::allocation_checkpoint()?;
        Self::new(Node {
            first: region.start,
            last: region.end,
            region,
            left: None,
            right: None,
            height: 1,
            gap: 0,
        })
    }

    fn new(node: Node) -> Result<Self, Error> {
        let mut backing = Allocation::with_layout(Layout::new::<Slot>())?;
        let slot = NonNull::new(backing.as_mut_ptr().cast::<Slot>()).unwrap();
        // SAFETY: the allocation is exclusive, aligned and sized for Slot.
        unsafe {
            slot.as_ptr().write(Slot {
                node,
                backing: Some(backing),
            })
        };
        Ok(Self(slot))
    }
}

impl Deref for Owner {
    type Target = Node;

    fn deref(&self) -> &Node {
        // SAFETY: this owner pins the slot and the borrow prevents mutation.
        unsafe { &self.0.as_ref().node }
    }
}

impl DerefMut for Owner {
    fn deref_mut(&mut self) -> &mut Node {
        // SAFETY: this is the slot's sole owner with an exclusive borrow.
        unsafe { &mut self.0.as_mut().node }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: no borrows survive this owner. The original slab token
        // keeps the slot alive until every child and the region are dropped.
        unsafe {
            let slot = self.0.as_ptr();
            let backing = (*slot).backing.take().unwrap();
            core::ptr::drop_in_place(slot);
            drop(backing);
        }
    }
}

type Link = Option<Owner>;

struct Node {
    region: Region,
    left: Link,
    right: Link,
    height: u8,
    first: u64,
    last: u64,
    gap: u64,
}

impl Node {
    fn height(link: &Link) -> u8 {
        link.as_ref().map_or(0, |n| n.height)
    }

    fn update(&mut self) {
        let r = &self.region;
        self.first = self.left.as_ref().map_or(r.start, |n| n.first);
        self.last = self.right.as_ref().map_or(r.end, |n| n.last);
        let left_gap = self
            .left
            .as_ref()
            .map_or(0, |n| n.gap.max(r.start - n.last));
        let right_gap = self
            .right
            .as_ref()
            .map_or(0, |n| n.gap.max(n.first - r.end));
        self.gap = left_gap.max(right_gap);
        self.height = 1 + Self::height(&self.left).max(Self::height(&self.right));
    }

    fn slope(&self) -> i16 {
        i16::from(Self::height(&self.left)) - i16::from(Self::height(&self.right))
    }

    fn rotate_left(mut root: Owner) -> Owner {
        let mut pivot = root.right.take().unwrap();
        root.right = pivot.left.take();
        root.update();
        pivot.left = Some(root);
        pivot.update();
        pivot
    }

    fn rotate_right(mut root: Owner) -> Owner {
        let mut pivot = root.left.take().unwrap();
        root.left = pivot.right.take();
        root.update();
        pivot.right = Some(root);
        pivot.update();
        pivot
    }

    fn balance(mut root: Owner) -> Owner {
        match root.slope() {
            2 => {
                if root.left.as_ref().unwrap().slope() < 0 {
                    root.left = root.left.take().map(Self::rotate_left);
                }
                Self::rotate_right(root)
            }
            -2 => {
                if root.right.as_ref().unwrap().slope() > 0 {
                    root.right = root.right.take().map(Self::rotate_right);
                }
                Self::rotate_left(root)
            }
            _ => {
                root.update();
                root
            }
        }
    }

    fn add(root: &mut Link, node: Owner) -> Result<(), Error> {
        #[cfg(feature = "qualification")]
        crate::vm_tests::region_visit();
        let Some(at) = root else {
            *root = Some(node);
            return Ok(());
        };
        if node.region.end <= at.region.start {
            Self::add(&mut at.left, node)?;
        } else if node.region.start >= at.region.end {
            Self::add(&mut at.right, node)?;
        } else {
            return Err(Error::Invalid);
        }
        *root = root.take().map(Self::balance);
        Ok(())
    }

    fn detach_first(root: &mut Link) -> Owner {
        let mut node = root.take().expect("subtree holds successor");
        if node.left.is_none() {
            *root = node.right.take();
            return node;
        }
        let first = Self::detach_first(&mut node.left);
        *root = Some(Self::balance(node));
        first
    }

    fn remove(root: &mut Link, start: u64) -> Owner {
        #[cfg(feature = "qualification")]
        crate::vm_tests::region_visit();
        let mut node = root.take().expect("assigned interval exists");
        let removed = match start.cmp(&node.region.start) {
            core::cmp::Ordering::Less => Self::remove(&mut node.left, start),
            core::cmp::Ordering::Greater => Self::remove(&mut node.right, start),
            core::cmp::Ordering::Equal => {
                let left = node.left.take();
                let mut right = node.right.take();
                if left.is_none() || right.is_none() {
                    *root = left.or(right);
                    node.update();
                    return node;
                }
                let mut next = Self::detach_first(&mut right);
                next.left = left;
                next.right = right;
                core::mem::replace(&mut node, next)
            }
        };
        *root = Some(Self::balance(node));
        removed
    }

    fn first_fit_aligned(
        &self,
        mut lower: u64,
        length: u64,
        align: u64,
        residue: u64,
    ) -> Option<u64> {
        #[cfg(feature = "qualification")]
        crate::vm_tests::region_visit();
        if lower >= self.last {
            return None;
        }
        if let Some(left) = &self.left {
            if lower < left.last
                && left.gap.max(left.first.saturating_sub(lower)) >= length
                && let Some(base) = left.first_fit_aligned(lower, length, align, residue)
            {
                return Some(base);
            }
            lower = lower.max(left.last);
        }
        if let Some(base) = aligned_fit(lower, self.region.start, length, align, residue) {
            return Some(base);
        }
        let right = self.right.as_ref()?;
        lower = lower.max(self.region.end);
        (right.gap.max(right.first.saturating_sub(lower)) >= length)
            .then(|| right.first_fit_aligned(lower, length, align, residue))
            .flatten()
    }
}

fn aligned_fit(lower: u64, upper: u64, length: u64, align: u64, residue: u64) -> Option<u64> {
    let base = lower.checked_add(residue.wrapping_sub(lower) & (align - 1))?;
    (base.checked_add(length)? <= upper).then_some(base)
}

pub(super) struct Splits {
    start: Link,
    end: Link,
}

pub(super) struct Regions {
    root: Link,
    pub(super) needs_removal_fence: bool,
}

impl Regions {
    pub(super) const fn new() -> Self {
        Self {
            root: None,
            needs_removal_fence: false,
        }
    }

    pub(super) fn placement(&self, length: u64) -> Result<u64, Error> {
        self.placement_aligned(length, PAGE, 0, PAGE)
    }

    pub(super) fn placement_aligned(
        &self,
        length: u64,
        align: u64,
        residue: u64,
        minimum: u64,
    ) -> Result<u64, Error> {
        if length == 0
            || length & (PAGE - 1) != 0
            || !align.is_power_of_two()
            || align < PAGE
            || residue >= align
            || residue & (PAGE - 1) != 0
        {
            return Err(Error::Invalid);
        }
        let minimum = minimum.max(PAGE);
        let lower = if let Some(root) = &self.root {
            if let Some(base) = root.first_fit_aligned(minimum, length, align, residue) {
                return Ok(base);
            }
            root.last.max(minimum)
        } else {
            minimum
        };
        aligned_fit(lower, USER_END, length, align, residue).ok_or(Error::Exhausted)
    }

    pub(super) fn place_mapping(
        &self,
        hint: u64,
        length: u64,
        align: u64,
        residue: u64,
        minimum: u64,
        exact: bool,
    ) -> Result<u64, i64> {
        if !align.is_power_of_two()
            || align < PAGE
            || residue >= align
            || residue & (PAGE - 1) != 0
            || length == 0
            || length & (PAGE - 1) != 0
        {
            return Err(-22);
        }
        if hint != 0 {
            let end = gultall_core::vm::interval(hint, length).map_err(|_| -22)?;
            let eligible = hint >= minimum && hint % align == residue;
            if eligible && self.first_overlap(hint, end).is_none() {
                return Ok(hint);
            }
            if exact {
                return Err(if eligible { -17 } else { -22 });
            }
        } else if exact {
            return Err(-22);
        }
        self.placement_aligned(length, align, residue, minimum)
            .map_err(|_| -12)
    }

    pub(super) fn insert(&mut self, start: u64, length: u64, dynamic: bool) -> Result<(), Error> {
        let end = gultall_core::vm::interval(start, length)?;
        let region = Region {
            start,
            end,
            dynamic,
            state: RegionState::Reserved,
            permissions: 0,
            ceiling: 0,
            resident: 0,
            #[cfg(feature = "qualification")]
            faults: 0,
            backing: RegionBacking::None,
        };
        Node::add(&mut self.root, Owner::region(region)?)
    }

    pub(super) fn containing(&mut self, address: u64) -> Option<&mut Region> {
        let mut at = self.root.as_deref_mut();
        while let Some(node) = at {
            #[cfg(feature = "qualification")]
            crate::vm_tests::region_visit();
            let r = &mut node.region;
            if address < r.start {
                at = node.left.as_deref_mut();
            } else if address >= r.end {
                at = node.right.as_deref_mut();
            } else {
                return Some(r);
            }
        }
        None
    }

    #[cfg(feature = "m39d-paging-tests")]
    pub(super) fn has_paging_probe(&mut self) -> bool {
        let address = crate::paging_tests::LATE;
        self.containing(address)
            .is_some_and(|region| region.state == RegionState::Executable)
    }

    pub(super) fn starting_at(&mut self, start: u64) -> Option<&mut Region> {
        self.containing(start).filter(|r| r.start == start)
    }

    pub(super) fn dynamic(&mut self, start: u64, length: u64) -> Result<&mut Region, Error> {
        let end = gultall_core::vm::interval(start, length)?;
        self.starting_at(start)
            .filter(|r| r.end == end && r.dynamic)
            .ok_or(Error::Invalid)
    }

    pub(super) fn remove(&mut self, start: u64) {
        Node::remove(&mut self.root, start);
    }

    pub(super) fn first_overlap(&self, start: u64, end: u64) -> Option<&Region> {
        let mut at = self.root.as_deref();
        let mut first = None;
        while let Some(node) = at {
            let region = &node.region;
            if region.end <= start {
                at = node.right.as_deref();
            } else {
                if region.start < end {
                    first = Some(region);
                }
                at = node.left.as_deref();
            }
        }
        first
    }

    fn prepare_split(&mut self, at: u64) -> Result<Link, Error> {
        let Some(region) = self.containing(at) else {
            return Ok(None);
        };
        if region.start == at {
            return Ok(None);
        }
        Ok(Some(Owner::region(region.fragment(at, region.end))?))
    }

    /// The caller has validated full coverage and eligibility for both cuts.
    pub(super) fn prepare_splits(&mut self, start: u64, end: u64) -> Result<Splits, Error> {
        Ok(Splits {
            start: self.prepare_split(start)?,
            end: self.prepare_split(end)?,
        })
    }

    pub(super) fn split(&mut self, splits: Splits, count: impl Fn(u64, u64) -> u64) {
        for mut right in [splits.start, splits.end].into_iter().flatten() {
            let at = right.region.start;
            let base = self
                .containing(at)
                .expect("funded split covers mapped range")
                .start;
            let mut left = Node::remove(&mut self.root, base);
            assert_eq!(left.region.end, right.region.end);
            right.region.resident = count(at, right.region.end);
            left.region.end = at;
            left.region.resident -= right.region.resident;
            left.update();
            right.update();
            Node::add(&mut self.root, left).expect("left fragment fits");
            Node::add(&mut self.root, right).expect("right fragment fits");
        }
    }

    pub(super) fn image_unmap(&self, start: u64, end: u64) -> Option<super::ImagePin> {
        let first = self.first_overlap(start, end)?;
        let image = first.image()?;
        (image.runtime && image.base == start && image.base + image.length == end)
            .then(|| image.clone())
    }

    /// Validate complete ownership and fund splits before detaching any frame.
    pub(super) fn remove_mappings(
        &mut self,
        start: u64,
        end: u64,
        count: impl Fn(u64, u64) -> u64,
        mut detach: impl FnMut(u64, u64),
    ) -> Result<Retired, i64> {
        let image = self.image_unmap(start, end);
        let mut cursor = start;
        while let Some(region) = self.first_overlap(cursor, end) {
            if let Some(ref image) = image {
                if !region
                    .image()
                    .is_some_and(|other| super::same_image(image, other))
                {
                    return Err(-22);
                }
            } else if !matches!(region.state, RegionState::File | RegionState::MmapAnon) {
                return Err(-22);
            }
            cursor = region.end;
        }
        let splits = if image.is_none() {
            #[cfg(feature = "m39e-mapping-tests")]
            if self
                .first_overlap(start, end)
                .is_some_and(|r| r.start < start && r.end > end)
            {
                // SAFETY: this syscall continuation pins the current task.
                let task = unsafe { &*crate::task::current() };
                if task
                    .space
                    .mapping_probe
                    .take(start, crate::mapping_tests::SPLIT)
                    != 0
                {
                    return Err(-12);
                }
            }
            Some(self.prepare_splits(start, end).map_err(|_| -12)?)
        } else {
            None
        };
        if super::vm_cancelled() {
            return Err(-125);
        }
        if let Some(splits) = splits {
            self.split(splits, count);
        }
        let mut retired = Retired(None);
        while let Some(base) = self.first_overlap(start, end).map(|r| r.start) {
            let mut node = Node::remove(&mut self.root, base);
            debug_assert!(node.region.start >= start && node.region.end <= end);
            detach(node.region.start, node.region.end);
            node.left = retired.0.take();
            retired.0 = Some(node);
        }
        Ok(retired)
    }
}

/// Whole removed regions keep their backing pins until the caller drops the
/// VM guard. Drain iteratively even when one call removes many mappings.
pub(super) struct Retired(Link);

impl Drop for Retired {
    fn drop(&mut self) {
        while let Some(mut node) = self.0.take() {
            self.0 = node.left.take();
        }
    }
}
