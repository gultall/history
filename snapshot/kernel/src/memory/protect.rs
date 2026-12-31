//! Live userspace protection changes. Detached residents have no hardware
//! translation, but keep their frame owner and commitment until unmap.
use super::{
    BORROWED, CLEAN_IMAGE, Error, Frame, MASK, NX, Ordering, PAGE, RegionState, SHARED_FILE, Space,
    USER, WRITE, read_walk_entry, same_image, shootdown, vm_cancelled, with_leaf_run,
};
use crate::heap::Owned;
use core::sync::atomic::AtomicU64;

const PRESENT: u64 = 1;
const ACCESSED: u64 = 1 << 5;
const DIRTY: u64 = 1 << 6;
const SEAL_RELRO: u64 = 1;

type List = Option<Owned<DetachedPage>>;

struct DetachedPage {
    va: u64,
    frame: Option<Frame>,
    usage: u64,
    next: List,
}

pub(super) struct DetachedPages(List);

impl DetachedPages {
    pub(super) const fn new() -> Self {
        Self(None)
    }

    fn iter(&self) -> impl Iterator<Item = &DetachedPage> {
        core::iter::successors(self.0.as_deref(), |page| page.next.as_deref())
    }

    fn range(&self, start: u64, end: u64) -> impl Iterator<Item = &DetachedPage> {
        self.iter()
            .skip_while(move |page| page.va < start)
            .take_while(move |page| page.va < end)
    }

    fn merge(&mut self, mut added: List) {
        let mut link = &mut self.0;
        while let Some(mut page) = added {
            while link.as_ref().is_some_and(|current| current.va < page.va) {
                link = &mut link.as_mut().unwrap().next;
            }
            added = page.next.take();
            assert!(link.as_ref().is_none_or(|current| current.va != page.va));
            page.next = link.take();
            link = &mut link.insert(page).next;
        }
    }

    fn take_range(&mut self, start: u64, end: u64) -> List {
        let mut link = &mut self.0;
        while link.as_ref().is_some_and(|page| page.va < start) {
            link = &mut link.as_mut().unwrap().next;
        }
        let mut run = link.take();
        let mut tail = &mut run;
        while tail.as_ref().is_some_and(|page| page.va < end) {
            tail = &mut tail.as_mut().unwrap().next;
        }
        *link = tail.take();
        run
    }

    fn reverse(mut input: List) -> List {
        let mut output = None;
        while let Some(mut page) = input {
            input = page.next.take();
            page.next = output;
            output = Some(page);
        }
        output
    }

    fn release(mut run: List) -> u64 {
        let mut count = 0;
        while let Some(mut page) = run {
            run = page.next.take();
            if let Some(frame) = page.frame.take() {
                #[cfg(feature = "qualification")]
                super::clear_owner(frame.physical().value());
                drop(frame);
                count += 1;
            }
        }
        count
    }

    #[cfg(feature = "qualification")]
    pub(super) fn audit(&self, space: &Space) -> u64 {
        let root = space.cr3().value();
        let links = super::FRAMES.lock().links.unwrap();
        let mut previous = 0;
        let mut count = 0;
        // SAFETY: the qualifier owns the VM guard and peers are quiescent.
        let regions = unsafe { &mut *space.regions.get() };
        for page in self.iter() {
            let physical = page.frame.as_ref().unwrap().physical().value();
            assert!(page.va > previous && links.manages(physical));
            assert!(!super::ownership_tests::free(links, physical));
            assert_eq!(
                links.owner(physical),
                (super::frame_links::FrameOwner::DetachedUser, root, page.va)
            );
            assert_eq!(Space::lookup_root(root, page.va), Ok(None));
            assert!(
                regions
                    .containing(page.va)
                    .is_some_and(|r| r.permissions == 0 && r.resident != 0)
            );
            previous = page.va;
            count += 1;
        }
        assert_eq!(count, links.detached_for_root(root));
        assert!(count <= space.resident_pages.load(Ordering::Relaxed));
        count
    }
}

impl Drop for DetachedPages {
    fn drop(&mut self) {
        Self::release(self.0.take());
    }
}

/// Walk populated leaf tables and skip missing upper levels. The callback may
/// change a leaf, but not any parent. VM guard pins the translation structure.
fn visit_present(
    root: u64,
    mut va: u64,
    end: u64,
    mut visit: impl FnMut(u64, u64, u64) -> Result<(), Error>,
) -> Result<(), Error> {
    'range: while va < end {
        let mut table = root;
        for shift in [39, 30, 21] {
            let entry = read_walk_entry(root, table, va, shift);
            if entry & PRESENT == 0 {
                va = ((va >> shift) + 1) << shift;
                continue 'range;
            }
            assert_eq!(entry & 128, 0);
            table = entry & MASK;
        }
        let upper = end.min(((va >> 21) + 1) << 21);
        while va < upper {
            let entry = read_walk_entry(root, table, va, 12);
            if entry & PRESENT != 0 {
                visit(table, va, entry)?;
            }
            va += PAGE;
        }
    }
    Ok(())
}

fn update_leaf(root: u64, table: u64, va: u64, update: impl Fn(u64) -> u64) -> u64 {
    let mut previous = 0;
    with_leaf_run(root, table, va, |entry| {
        // SAFETY: the guard pins the aligned leaf slot for this atomic edit.
        // No other software writer is permitted; hardware may concurrently set A/D.
        let entry = unsafe { AtomicU64::from_ptr(entry) };
        let mut old = entry.load(Ordering::Relaxed);
        loop {
            match entry.compare_exchange_weak(old, update(old), Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(value) => {
                    previous = value;
                    break;
                }
                Err(observed) => old = observed,
            }
        }
    });
    previous
}

fn requested_flags(protection: u64) -> u64 {
    (if protection & 2 != 0 { WRITE } else { 0 }) | (if protection & 4 == 0 { NX } else { 0 })
}

fn exchange_wx(old: u64, new: u64) -> bool {
    (old & WRITE != 0 && new & NX == 0) || (old & NX == 0 && new & WRITE != 0)
}

impl Space {
    pub(super) fn revision_changed(&self) {
        // Saturation disables present-fault retry while keeping mutation infallible.
        let _ = self
            .vm_revision
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                old.checked_add(1)
            });
    }

    pub(crate) fn retry_protection(
        &self,
        address: u64,
        access: u64,
        rip: u64,
        previous: (u64, u64, u64, u64),
    ) -> Result<(u64, u64, u64, u64), Error> {
        gultall_core::user_range(address, 1)?;
        let _vm = self.vm_lock.lock()?;
        let va = address & !(PAGE - 1);
        let revision = self.vm_revision.load(Ordering::Relaxed);
        let key = (rip, va, access, revision);
        if revision == u64::MAX || key == previous {
            return Err(Error::Invalid);
        }
        // SAFETY: the guard pins current region and translation state.
        let regions = unsafe { &mut *self.regions.get() };
        let region = regions.containing(address).ok_or(Error::Invalid)?;
        if region.permissions & access == 0
            || !matches!(
                region.state,
                RegionState::Committed
                    | RegionState::Demand
                    | RegionState::Stack
                    | RegionState::MmapAnon
                    | RegionState::Image
                    | RegionState::File
            )
        {
            return Err(Error::Invalid);
        }
        let required = USER | PRESENT | if access == 2 { WRITE } else { 0 };
        match self.lookup_active(va, required)? {
            Some(leaf) if access != 4 || leaf & NX == 0 => {}
            None if region.can_fault(access) => {}
            _ => return Err(Error::Invalid),
        }
        let _local = crate::sync::PreemptGuard::new();
        crate::arch::invalidate_page(va);
        Ok(key)
    }

    pub(super) fn count_resident(&self, start: u64, end: u64) -> u64 {
        let mut present = 0;
        visit_present(self.cr3().value(), start, end, |_, _, _| {
            present += 1;
            Ok(())
        })
        .expect("resident count is infallible");
        // SAFETY: the caller holds the VM guard.
        let detached = unsafe { &*self.detached.get() };
        present + detached.range(start, end).count() as u64
    }

    pub(super) fn release_detached(&self, start: u64, end: u64) -> u64 {
        // SAFETY: caller holds the VM guard and all revoked mappings were flushed.
        DetachedPages::release(unsafe { &mut *self.detached.get() }.take_range(start, end))
    }

    pub(crate) fn mprotect(
        &self,
        start: u64,
        length: u64,
        protection: u64,
        flags: u64,
    ) -> Result<u64, i64> {
        if !matches!(protection, 0 | 1 | 3 | 5)
            || (flags != 0 && (flags != SEAL_RELRO || protection != 1))
        {
            return Err(-22);
        }
        let length = super::file::round(length)?;
        let end = gultall_core::vm::interval(start, length).map_err(|_| -22)?;
        let (_fence, _vm) = self.lock_removals(false).map_err(|_| -125)?;
        // SAFETY: the guards exclude every mutation and any loose resident copy.
        let regions = unsafe { &mut *self.regions.get() };
        let first = regions.containing(start).ok_or(-12)?;
        let image = first.image().cloned();
        if flags == SEAL_RELRO
            && !image
                .as_ref()
                .is_some_and(|image| image.relro == Some((start, end)))
        {
            return Err(-22);
        }
        let mut cursor = start;
        while cursor < end {
            let region = regions.containing(cursor).ok_or(-12)?;
            let ceiling = match region.state {
                RegionState::Committed | RegionState::Demand if region.dynamic => {
                    if region.start != start || region.end != end {
                        return Err(-22);
                    }
                    7
                }
                RegionState::MmapAnon | RegionState::File if image.is_none() => region.ceiling,
                RegionState::Image
                    if image.as_ref().is_some_and(|image| {
                        region.image().is_some_and(|other| same_image(image, other))
                    }) =>
                {
                    region.ceiling
                }
                _ => return Err(-22),
            };
            if protection & !ceiling != 0 {
                return Err(-13);
            }
            cursor = region.end;
        }
        let splits = regions.prepare_splits(start, end).map_err(|_| -12)?;
        let root = self.cr3().value();
        let detached = self.detached.get();
        let mut staged = DetachedPages::new();
        if protection == 0 {
            visit_present(root, start, end, |_, va, leaf| {
                if leaf & (CLEAN_IMAGE | SHARED_FILE) != 0 {
                    return Ok(());
                }
                let mut page = Owned::new(DetachedPage {
                    va,
                    frame: None,
                    usage: 0,
                    next: None,
                })?;
                page.next = staged.0.take();
                staged.0 = Some(page);
                Ok(())
            })
            .map_err(|_| -12)?;
        } else {
            // SAFETY: the VM guard pins every detached owner during table funding.
            let pages = unsafe { &*detached };
            for page in pages.range(start, end) {
                if Self::ensure_leaf_table(root, page.va, true).is_err() {
                    for prepared in pages.range(start, page.va + PAGE) {
                        self.unmap_one(prepared.va);
                    }
                    return Err(-12);
                }
            }
        }
        if vm_cancelled() {
            if protection != 0 {
                // SAFETY: the VM guard pins the detached owners during rollback.
                let pages = unsafe { &*detached };
                for page in pages.range(start, end) {
                    self.unmap_one(page.va);
                }
            }
            return Err(-125);
        }
        // No fallible operations follow. Split counts observe the old mapping.
        regions.split(splits, |from, to| self.count_resident(from, to));
        if protection == 0 {
            let mut staged_pages = DetachedPages::reverse(staged.0.take());
            let mut slot = staged_pages.as_deref_mut();
            visit_present(root, start, end, |table, va, leaf| {
                if leaf & (CLEAN_IMAGE | SHARED_FILE) != 0 {
                    let old = update_leaf(root, table, va, |_| 0);
                    #[cfg(feature = "qualification")]
                    super::track_reference(old & MASK, false, false);
                    assert_eq!(old & (PRESENT | USER | BORROWED), PRESENT | USER | BORROWED);
                    regions.containing(va).unwrap().resident -= 1;
                    return Ok(());
                }
                let page = slot.take().expect("pre-funded PROT_NONE frame owner");
                assert_eq!(page.va, va);
                let old = update_leaf(root, table, va, |_| 0);
                assert_eq!(old & (PRESENT | USER | BORROWED), PRESENT | USER);
                page.usage = old & (ACCESSED | DIRTY) | if old & WRITE != 0 { DIRTY } else { 0 };
                // SAFETY: the removed owned leaf transfers its unique frame token.
                page.frame = Some(unsafe { Frame::from_raw(old & MASK) });
                #[cfg(feature = "qualification")]
                {
                    super::track_reference(old & MASK, false, false);
                    super::track_owner(
                        old & MASK,
                        super::frame_links::FrameOwner::DetachedUser,
                        root,
                        va,
                    );
                }
                slot = page.next.as_deref_mut();
                Ok(())
            })
            .expect("no fallible operations after commit");
            // SAFETY: the VM guard exclusively owns the detached index.
            unsafe { &mut *detached }.merge(staged_pages);
        } else {
            let new = requested_flags(protection);
            let mut exchanged = false;
            visit_present(root, start, end, |table, va, old| {
                if exchange_wx(old, new) {
                    update_leaf(root, table, va, |entry| (entry & !WRITE) | NX);
                    exchanged = true;
                }
                Ok(())
            })
            .expect("no fallible operations after commit");
            if exchanged {
                shootdown(Some(root));
            }
            visit_present(root, start, end, |table, va, _| {
                update_leaf(root, table, va, |entry| (entry & !(WRITE | NX)) | new);
                Ok(())
            })
            .expect("no fallible operations after commit");
            // SAFETY: the VM guard exclusively owns the detached index.
            let mut restored = unsafe { &mut *detached }.take_range(start, end);
            while let Some(mut page) = restored {
                restored = page.next.take();
                let table =
                    Self::ensure_leaf_table(root, page.va, true).expect("pre-funded leaf path");
                let physical = page.frame.take().unwrap().into_raw();
                #[cfg(feature = "qualification")]
                super::clear_owner(physical);
                Self::publish_leaf(
                    root,
                    table,
                    page.va,
                    physical,
                    USER | new | page.usage,
                    true,
                );
            }
        }
        shootdown(Some(root));
        if protection == 0 {
            let released =
                self.release_clean_images(start, end) + self.release_shared_files(start, end);
            self.resident_pages.fetch_sub(released, Ordering::Relaxed);
        }
        let mut cursor = start;
        while cursor < end {
            let region = regions.starting_at(cursor).unwrap();
            region.permissions = protection;
            if flags == SEAL_RELRO {
                region.ceiling = 1;
            }
            cursor = region.end;
        }
        self.revision_changed();
        Ok(0)
    }
}
