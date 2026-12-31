//! Unified dynamic-image reservations and startup stack construction.
use super::{
    Error, ExecutablePageSource, Frame, NX, PAGE, RegionBacking, RegionState, Regions, Resident,
    Space, USER, WRITE,
};
use crate::{
    fs_ref::{Pending, Retire, Strong},
    heap::Segmented,
    vfs::{ExecutableSnapshot, Location},
};
use gultall_core::{elf::Segment, user_range};

#[derive(Clone)]
pub(crate) enum ImageBacking {
    Snapshot(ExecutableSnapshot),
    Staged(Strong<Segmented>),
}

/// One admission owns all its regions, including inaccessible gaps. Segment
/// addresses and the optional RELRO interval have already been biased.
pub(crate) struct ImageAdmission {
    pub(crate) module_bias: Option<u64>,
    pub(crate) location: Location,
    pub(crate) backing: ImageBacking,
    pub(crate) base: u64,
    pub(crate) length: u64,
    pub(crate) relro: Option<(u64, u64)>,
    pub(crate) runtime: bool,
}

pub(crate) type ImagePin = Strong<ImageAdmission>;

pub(super) fn same_image(a: &ImagePin, b: &ImagePin) -> bool {
    core::ptr::eq(&**a, &**b)
}

impl ImageAdmission {
    pub(crate) fn pin(self) -> Result<ImagePin, Error> {
        Strong::new(self)
    }
}

impl Retire for ImageAdmission {
    fn retire(&mut self, _: &mut Pending) {}
}

fn install(
    regions: &mut Regions,
    admission: ImagePin,
    segments: impl IntoIterator<Item = Segment>,
) -> Result<(), Error> {
    let start = admission.base;
    let end = gultall_core::vm::interval(start, admission.length)?;
    if regions.first_overlap(start, end).is_some() {
        return Err(Error::Invalid);
    }
    let mut cursor = start;
    let result = (|| {
        for segment in segments {
            if segment.start() < cursor || segment.end() > end || segment.end() <= segment.start() {
                return Err(Error::Invalid);
            }
            gap(regions, cursor, segment.start(), &admission)?;
            cursor = segment.start();
            regions.insert(cursor, segment.end() - cursor, false)?;
            let region = regions.starting_at(cursor).unwrap();
            region.state = RegionState::Image;
            region.permissions = 1
                | if segment.flags & 2 != 0 { 2 } else { 0 }
                | if segment.flags & 1 != 0 { 4 } else { 0 };
            region.ceiling = region.permissions;
            region.backing = RegionBacking::Executable(ExecutablePageSource::Image {
                admission: admission.clone(),
                segment,
            });
            cursor = segment.end();
        }
        gap(regions, cursor, end, &admission)
    })();
    if let Err(error) = result {
        while let Some(region) = regions.first_overlap(start, cursor) {
            regions.remove(region.start);
        }
        return Err(error);
    }
    regions.needs_removal_fence = true;
    Ok(())
}

fn gap(regions: &mut Regions, from: u64, to: u64, admission: &ImagePin) -> Result<(), Error> {
    if from < to {
        regions.insert(from, to - from, false)?;
        let region = regions.starting_at(from).unwrap();
        region.state = RegionState::ImageHole;
        region.backing = RegionBacking::ImageHole(admission.clone());
    }
    Ok(())
}

impl Space {
    /// A terminal fault cannot wait on a sibling doing VM work. Keep only
    /// the immutable module bytes, never a region pointer or address space.
    pub(crate) fn crash_module(&self, pc: u64) -> Option<(u64, ImageBacking, crate::crash::Path)> {
        let _guard = self.vm_lock.try_lock()?;
        // SAFETY: the VM guard exclusively protects the region index.
        let region = unsafe { &mut *self.regions.get() }.containing(pc)?;
        if region.state != RegionState::Image || region.permissions & 4 == 0 {
            return None;
        }
        let pin = region.image()?;
        Some((
            pin.module_bias?,
            pin.backing.clone(),
            pin.location.crash_path(),
        ))
    }

    pub(crate) fn initial_image_placement(
        &mut self,
        hint: u64,
        length: u64,
        align: u64,
        residue: u64,
        minimum: u64,
        exact: bool,
    ) -> Result<u64, i64> {
        self.regions
            .get_mut()
            .place_mapping(hint, length, align, residue, minimum, exact)
    }

    pub(crate) fn install_image(
        &mut self,
        admission: ImageAdmission,
        segments: impl IntoIterator<Item = Segment>,
    ) -> Result<(), Error> {
        install(self.regions.get_mut(), Strong::new(admission)?, segments)?;
        self.revision_changed();
        Ok(())
    }

    /// Retain the guard and the usable stack in Space, never in Task cleanup.
    pub(crate) fn dynamic_stack(&mut self, length: u64) -> Result<(u64, u64), Error> {
        let length = length
            .max(64 * 1024)
            .checked_next_multiple_of(PAGE)
            .ok_or(Error::Invalid)?;
        let extent = length.checked_add(PAGE).ok_or(Error::Invalid)?;
        let regions = self.regions.get_mut();
        let guard = regions.placement(extent)?;
        let base = guard + PAGE;
        regions.insert(guard, PAGE, false)?;
        if let Err(error) = regions.insert(base, length, false) {
            regions.remove(guard);
            return Err(error);
        }
        let stack = regions.starting_at(base).unwrap();
        stack.state = RegionState::Stack;
        stack.permissions = 3;
        stack.ceiling = 3;
        Ok((base, length))
    }

    /// Reserve zeroed, user read-only startup pages in an unpublished Space.
    pub(crate) fn initial_readonly_region(&self, length: u64) -> Result<u64, Error> {
        if length == 0 {
            return Err(Error::Invalid);
        }
        let length = length
            .checked_next_multiple_of(PAGE)
            .ok_or(Error::Invalid)?;
        let root = self.cr3().value();
        let _vm = self.vm_lock.lock()?;
        // SAFETY: the guard owns the region index.
        let regions = unsafe { &mut *self.regions.get() };
        let base = regions.placement(length)?;
        regions.insert(base, length, false)?;
        let result = (|| {
            let mut va = base;
            while va < base + length {
                let frame = Frame::alloc()?;
                Self::map_root(root, va, frame.physical().value(), USER | NX)?;
                frame.into_raw();
                self.resident_pages.fetch_add(1, super::Ordering::Relaxed);
                va += PAGE;
            }
            Ok(base)
        })();
        if result.is_err() {
            let count = self.detach_range(base, base + length, false);
            self.resident_pages
                .fetch_sub(count, super::Ordering::Relaxed);
            regions.remove(base);
        }
        result
    }

    /// Read resident startup data without activating the unpublished root.
    pub(crate) fn initial_read(&self, start: u64, bytes: &mut [u8]) -> Result<(), Error> {
        self.resident()?.read(start, bytes)
    }

    /// Materialize and write the initial vector of a private dynamic stack.
    pub(crate) fn initial_stack_write(&self, start: u64, mut bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        user_range(start, bytes.len() as u64)?;
        let root = self.cr3().value();
        let _vm = self.vm_lock.lock()?;
        // SAFETY: the guard owns the region index.
        let stack = unsafe { &mut *self.regions.get() }
            .containing(start)
            .ok_or(Error::Invalid)?;
        if stack.state != RegionState::Stack || start + bytes.len() as u64 > stack.end {
            return Err(Error::Invalid);
        }
        let mut va = start;
        while !bytes.is_empty() {
            let page = va & !(PAGE - 1);
            let offset = (va - page) as usize;
            let amount = bytes.len().min(PAGE as usize - offset);
            let physical = if let Some(leaf) = Self::lookup_root(root, page)? {
                leaf & super::MASK
            } else {
                let frame = Frame::alloc()?;
                let physical = frame.physical().value();
                Self::map_root(root, page, physical, USER | WRITE | NX)?;
                frame.into_raw();
                stack.resident += 1;
                self.resident_pages.fetch_add(1, super::Ordering::Relaxed);
                physical
            };
            // SAFETY: the unpublished Space owns the stack frame exclusively.
            let alias = unsafe { super::temporary::Slot::map(physical, true) };
            // SAFETY: the page owns this disjoint range and stays mapped for the copy.
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), alias.ptr(offset as u64), amount)
            };
            va += amount as u64;
            bytes = &bytes[amount..];
        }
        Ok(())
    }

    /// Resolve output backing while no final mapping span has been chosen.
    pub(crate) fn prefault_writable(&self, start: u64, length: u64) -> Result<(), Error> {
        if length == 0 {
            return Ok(());
        }
        user_range(start, length)?;
        let pinned = self.resident()?;
        let mut address = start;
        let end = start + length;
        while address < end {
            pinned.page(address, 2, true)?;
            address = (address & !(PAGE - 1)) + PAGE;
        }
        Ok(())
    }
}

impl Resident<'_> {
    pub(crate) fn image_placement(
        &self,
        hint: u64,
        length: u64,
        align: u64,
        residue: u64,
        minimum: u64,
        exact: bool,
    ) -> Result<u64, i64> {
        // SAFETY: Resident retains the VM mutation guard throughout publication.
        let regions = unsafe { &*self.space.regions.get() };
        regions.place_mapping(hint, length, align, residue, minimum, exact)
    }

    pub(crate) fn install_image(
        &self,
        admission: &ImagePin,
        segments: impl IntoIterator<Item = Segment>,
    ) -> Result<(), Error> {
        // SAFETY: Resident retains the VM mutation guard throughout publication.
        let regions = unsafe { &mut *self.space.regions.get() };
        install(regions, admission.clone(), segments)?;
        self.space.revision_changed();
        Ok(())
    }

    /// Validate a resident output span without populating pages or dropping
    /// either mapping guard. Subsequent writes cannot need a pager.
    pub(crate) fn writable_now(&self, start: u64, length: u64) -> Result<(), Error> {
        if length == 0 {
            return Ok(());
        }
        user_range(start, length)?;
        let mut address = start;
        let end = start + length;
        while address < end {
            self.space
                .lookup_active(address, USER | WRITE | 1)?
                .ok_or(Error::Invalid)?;
            address = (address & !(PAGE - 1)) + PAGE;
        }
        Ok(())
    }
}
