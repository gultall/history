//! File-data mappings. The source grant is independent of residency.
use super::{
    Frame, PAGE, PageError, PreparedPage, RegionBacking, RegionState, Space, vm_cancelled,
};
use crate::{
    directory_index::Node,
    filesystem::{access, errno},
    fs_ref::{Pending, Retire, Strong},
    task::Task,
    vfs::MappedPage,
    vfs::{FilePages, FsError},
};

#[derive(Clone)]
pub(super) struct Source(Strong<Mapping>);

pub(super) struct ResidentPage {
    pub(super) va: u64,
    pub(super) page: Strong<MappedPage>,
}

struct Mapping {
    pages: FilePages,
    base: u64,
    offset: u64,
}

impl Retire for Mapping {
    fn retire(&mut self, _: &mut Pending) {}
}

impl Source {
    pub(super) fn same(&self, other: &Self) -> bool {
        core::ptr::eq(&*self.0, &*other.0)
    }

    /// Caller pins this source and holds fill admission with the VM lock
    /// released. A rounded span and offset were validated at map admission.
    pub(super) fn fill(
        &self,
        space: &Space,
        address: u64,
        fault: bool,
    ) -> Result<PreparedPage, PageError> {
        let offset = self.0.offset + (address - self.0.base);
        #[cfg(not(feature = "m39e-mapping-tests"))]
        let _ = (space, fault);
        #[cfg(feature = "m39e-mapping-tests")]
        crate::mapping_tests::before_read(space, address, offset, fault)?;
        if self.0.pages.shared() {
            let page = self
                .0
                .pages
                .mapped_page(offset)
                .map_err(fill_error)?
                .ok_or(PageError::FileEof)?;
            #[cfg(feature = "m39e-mapping-tests")]
            crate::mapping_tests::watch_frame(space, address, page.physical(), true);
            return Ok(PreparedPage::SharedFile(Node::prepare(ResidentPage {
                va: address,
                page,
            })?));
        }
        let mut frame = Frame::alloc()?;
        #[cfg(feature = "m39e-mapping-tests")]
        crate::mapping_tests::watch_frame(space, address, frame.physical().value(), true);
        match self.0.pages.read_frame(offset, &mut frame) {
            Ok(0) => Err(PageError::FileEof),
            Ok(_) => Ok(PreparedPage::Private(frame)),
            Err(error) => Err(fill_error(error)),
        }
    }
}

fn fill_error(error: FsError) -> PageError {
    match error {
        FsError::NoMemory => gultall_core::Error::Exhausted.into(),
        FsError::Cancelled => gultall_core::Error::Invalid.into(),
        _ => PageError::FileIo,
    }
}

pub(super) fn round(length: u64) -> Result<u64, i64> {
    if length == 0 {
        return Err(-22);
    }
    Ok(length.checked_add(PAGE - 1).ok_or(-75)? & !(PAGE - 1))
}

pub(crate) fn mmap(
    task: &Task,
    address: u64,
    length: u64,
    protection: u64,
    mode: u64,
    handle: u64,
    offset: u64,
) -> Result<u64, i64> {
    const MAP_SHARED: u64 = 1;
    const MAP_PRIVATE: u64 = 2;
    const MAP_FIXED: u64 = 0x10;
    const MAP_ANON: u64 = 0x20;
    const MAP_FIXED_NOREPLACE: u64 = 0x100000;

    let anonymous = mode & MAP_ANON != 0;
    let exact = mode & MAP_FIXED_NOREPLACE != 0;
    let visibility = mode & (MAP_SHARED | MAP_PRIVATE);
    if mode & !(MAP_SHARED | MAP_PRIVATE | MAP_FIXED | MAP_ANON | MAP_FIXED_NOREPLACE) != 0
        || !matches!(visibility, MAP_SHARED | MAP_PRIVATE)
        || mode & MAP_FIXED != 0 && exact
        || !offset.is_multiple_of(PAGE)
        || !address.is_multiple_of(PAGE)
        || !matches!(protection, 0 | 1 | 3 | 5)
        || (exact && address == 0)
    {
        return Err(-22);
    }
    let length = round(length)?;
    offset.checked_add(length).ok_or(-75)?;
    let shared = visibility == MAP_SHARED;
    if mode & MAP_FIXED != 0 || (shared && (anonymous || protection != 3)) {
        return Err(-95);
    }
    if anonymous {
        if handle != u64::MAX || offset != 0 {
            return Err(-22);
        }
        return task.space.map_anon(address, length, protection, exact);
    }
    if !shared && !matches!(protection, 0 | 1) {
        return Err(-95);
    }
    let open = crate::threads::mapping_file(&task.space, handle, shared)?;
    let file = open.fs.as_ref().unwrap();
    let pages = FilePages::admit(&file.location, &access(task), shared).map_err(errno)?;
    drop(open);
    task.space
        .map_file(address, length, protection, exact, offset, pages)
}

impl Space {
    fn map_anon(&self, hint: u64, length: u64, protection: u64, exact: bool) -> Result<u64, i64> {
        let _vm = self.vm_lock.lock().map_err(|_| -125)?;
        // SAFETY: the VM lock owns the region index.
        let regions = unsafe { &mut *self.regions.get() };
        let base = regions.place_mapping(hint, length, PAGE, 0, PAGE, exact)?;
        regions.insert(base, length, false).map_err(|_| -12)?;
        if vm_cancelled() {
            regions.remove(base);
            return Err(-125);
        }
        let region = regions.starting_at(base).unwrap();
        region.state = RegionState::MmapAnon;
        region.permissions = protection;
        region.ceiling = 7;
        self.revision_changed();
        Ok(base)
    }

    fn map_file(
        &self,
        hint: u64,
        length: u64,
        protection: u64,
        exact: bool,
        offset: u64,
        pages: FilePages,
    ) -> Result<u64, i64> {
        // Allocate the backing identity before acquiring the VM lock. On
        // failure the source is dropped after the guard, even if it owns the
        // last reference to an unlinked file.
        let mut source = Strong::new(Mapping {
            pages,
            base: 0,
            offset,
        })
        .map_err(|_| -12)?;
        let _vm = self.vm_lock.lock().map_err(|_| -125)?;
        // SAFETY: the VM lock owns the region index.
        let regions = unsafe { &mut *self.regions.get() };
        let base = regions.place_mapping(hint, length, PAGE, 0, PAGE, exact)?;
        source.get_mut().unwrap().base = base;
        regions.insert(base, length, false).map_err(|_| -12)?;
        if vm_cancelled() {
            regions.remove(base);
            return Err(-125);
        }
        let region = regions.starting_at(base).unwrap();
        region.state = RegionState::File;
        region.permissions = protection;
        region.ceiling = if source.pages.shared() { 3 } else { 1 };
        #[cfg(feature = "m39e-mapping-tests")]
        {
            let (instance, inode) = source.pages.identity();
            crate::log!(
                "M39E MAP root={:#x} base={base:#x} length={length:#x} instance={instance} inode={inode} offset={offset:#x}\n",
                self.cr3().value()
            );
        }
        region.backing = RegionBacking::File(Source(source));
        regions.needs_removal_fence = true;
        self.revision_changed();
        Ok(base)
    }

    /// Synchronize an interval within a single shared mapping. Pin admission
    /// under the VM lock and perform journal I/O after releasing that lock.
    pub(crate) fn msync(&self, start: u64, length: u64, flags: u64) -> Result<u64, i64> {
        const MS_SYNC: u64 = 4;
        if flags != MS_SYNC {
            return Err(-22);
        }
        let length = round(length)?;
        let end = gultall_core::vm::interval(start, length).map_err(|_| -22)?;
        let source = {
            let _vm = self.vm_lock.lock().map_err(|_| -125)?;
            // SAFETY: the VM guard owns the region index and pins each source.
            let regions = unsafe { &mut *self.regions.get() };
            let first = regions.containing(start).ok_or(-12)?;
            let source = first
                .file()
                .filter(|source| source.0.pages.shared())
                .ok_or(-95)?
                .clone();
            let mut cursor = first.end;
            while cursor < end {
                let region = regions.containing(cursor).ok_or(-12)?;
                if !region.file().is_some_and(|other| other.same(&source)) {
                    return Err(-95);
                }
                cursor = region.end;
            }
            source
        };
        let first = source.0.offset + (start - source.0.base);
        source.0.pages.sync(first, first + length).map_err(errno)?;
        Ok(0)
    }

    /// The VM guard owns this index. Call after shootdown of the removed PTEs.
    pub(super) fn release_shared_files(&self, start: u64, end: u64) -> u64 {
        // SAFETY: the caller holds the VM guard.
        let pages = unsafe { &mut *self.shared_files.get() };
        let mut count = 0;
        while let Some(va) = pages
            .successor(|page| start.saturating_sub(1).cmp(&page.va))
            .map(|page| page.va)
            .filter(|&va| va < end)
        {
            drop(pages.remove(|page| va.cmp(&page.va)));
            count += 1;
        }
        count
    }

    pub(crate) fn munmap(&self, start: u64, length: u64) -> Result<u64, i64> {
        let length = round(length)?;
        let end = gultall_core::vm::interval(start, length).map_err(|_| -22)?;
        let retired = {
            let (_fence, _vm) = self.lock_removals(false).map_err(|_| -125)?;
            // SAFETY: the VM lock covers the plan and every translation change.
            let regions = unsafe { &mut *self.regions.get() };
            let removed = regions.remove_mappings(
                start,
                end,
                |from, to| self.count_resident(from, to),
                |from, to| {
                    let count =
                        self.detach_range(from, to, false) + self.release_detached(from, to);
                    self.resident_pages
                        .fetch_sub(count, super::Ordering::Relaxed);
                },
            )?;
            self.revision_changed();
            removed
        };
        drop(retired);
        #[cfg(feature = "m39e-mapping-tests")]
        crate::log!(
            "M39E UNMAP root={:#x} base={start:#x} length={length:#x} space={}\n",
            self.cr3().value(),
            self.mapping_probe.space_id()
        );
        Ok(0)
    }
}

/// The backend excludes new pins. Try each public root without waiting on a
/// copy that may itself need the backend. Only the caller's subsequent pin
/// count check can prove completion (a fill or retiring root can be missed).
pub(crate) fn revoke(page: &MappedPage) {
    let ceiling = crate::process_observation::ceiling();
    let mut after = 0;
    while let Some(process) = crate::process_observation::reclaim_candidate(after, ceiling) {
        after = process.observation.pid;
        let space = &process.space;
        let Some(_fence) = space.resident_fence.try_lock() else {
            continue;
        };
        let Some(_vm) = space.vm_lock.try_lock() else {
            continue;
        };
        let mut cursor = 0;
        // SAFETY: VM lock owns the index. Copy values before detachment.
        while let Some((va, matches)) = (unsafe { &*space.shared_files.get() })
            .successor(|entry| cursor.cmp(&entry.va))
            .map(|entry| (entry.va, core::ptr::eq(&*entry.page, page)))
        {
            cursor = va;
            if matches {
                assert_eq!(space.detach_range(va, va + PAGE, false), 1);
                // SAFETY: removal guards pin the containing region.
                unsafe { &mut *space.regions.get() }
                    .containing(va)
                    .unwrap()
                    .resident -= 1;
                space.resident_pages.fetch_sub(1, super::Ordering::Relaxed);
            }
        }
    }
}
