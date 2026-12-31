//! Page-funded images with exclusive writable grants and immutable read grants.
//! Dynamic regions pin the corresponding grant until their PTEs retire.
use super::{
    BORROWED, COMMITTED, Error, FRAME_BATCH, FrameChain, NX, Ordering, PAGE, RegionState, Space,
    USER, WRITE, return_batch, vm_cancelled,
};
use crate::{heap::Segmented, shared::Shared};
use core::{ptr, sync::atomic::AtomicU8};

#[cfg(feature = "graphics-tests")]
pub(crate) mod render_probe {
    use super::*;
    use core::sync::atomic::{AtomicPtr, AtomicU64};

    static WATCHED: AtomicPtr<Backing> = AtomicPtr::new(ptr::null_mut());
    static RETURNED: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn inspect(space: &Space, address: u64, length: u64, arm: bool) -> Result<u64, i64> {
        let _vm = space.vm_lock.lock().map_err(|_| -125)?;
        // SAFETY: the VM lock pins the region and its read grant during inspection.
        let regions = unsafe { &mut *space.regions.get() };
        let region = regions.dynamic(address, length).map_err(errno)?;
        let super::super::RegionBacking::Shared(Mapping::Read(reader)) = &region.backing else {
            return Err(-22);
        };
        let backing = reader.0.as_ref().unwrap();
        if arm {
            WATCHED
                .compare_exchange(
                    ptr::null_mut(),
                    backing.as_ptr(),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .map_err(|_| -16)?;
            RETURNED.store(0, Ordering::Release);
            return Ok(length / PAGE);
        }
        if WATCHED.load(Ordering::Acquire) != backing.as_ptr() {
            return Err(-9);
        }
        // The mapping must be the only grant pin and that grant the sole backing
        // owner. The fixture holds no additional references of either kind.
        Ok(u64::from(
            reader.test_refs() == 1 && backing.test_refs() == 1,
        ))
    }

    pub(super) fn watches(backing: &Backing) -> bool {
        ptr::eq(WATCHED.load(Ordering::Acquire), backing)
    }

    pub(super) fn released(backing: &Backing, returned: u64) {
        assert_eq!(returned, backing.length() / PAGE);
        assert_eq!(RETURNED.swap(returned, Ordering::Release), 0);
        WATCHED.store(ptr::null_mut(), Ordering::Release);
        crate::log!(
            "M36j watched surface backing returned frames={} charge={}\n",
            returned,
            returned
        );
    }

    pub(crate) fn returned() -> u64 {
        RETURNED.load(Ordering::Acquire)
    }
}

const IDLE: u8 = 0;
const WRITING: u8 = 1;
const SEALED: u8 = 2;

pub(crate) struct Backing {
    frames: Segmented,
    pages: usize,
    phase: AtomicU8,
}

impl Backing {
    /// Allocate zeroed managed pages and own their commitment for this lifetime.
    pub fn new(length: u64) -> Result<Shared<Self>, Error> {
        gultall_core::vm::interval(PAGE, length)?;
        let pages = (length / PAGE) as usize;
        if (pages + Segmented::segment_count(pages * 8)) as u64 > super::free_count() {
            return Err(Error::Exhausted);
        }
        let mut frames = Segmented::new(pages * 8)?;
        let mut funding = FrameChain::fund(
            pages as u64,
            #[cfg(feature = "m46c-vm-profile")]
            None,
        )?;
        for entry in frames.segments_mut().flat_map(|s| s.as_chunks_mut::<8>().0) {
            *entry = funding.pop().to_ne_bytes();
        }
        let backing = Self {
            frames,
            pages,
            phase: AtomicU8::new(IDLE),
        };
        COMMITTED.fetch_add(pages as u64, Ordering::Relaxed);
        Shared::new(backing)
    }

    pub fn length(&self) -> u64 {
        self.pages as u64 * PAGE
    }

    fn frames(&self) -> impl Iterator<Item = u64> + '_ {
        self.frames
            .segments()
            .flat_map(|s| s.as_chunks::<8>().0)
            .take(self.pages)
            .map(|entry| u64::from_ne_bytes(*entry))
    }

    fn writer(backing: &Shared<Self>) -> Result<Writer, i64> {
        backing
            .phase
            .compare_exchange(IDLE, WRITING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| -16)?;
        Ok(Writer(Some(backing.clone())))
    }
}

impl Drop for Backing {
    fn drop(&mut self) {
        #[cfg(feature = "graphics-tests")]
        let mut returned = 0;
        let mut remaining = self.frames();
        let mut batch = [0; FRAME_BATCH];
        loop {
            let mut count = 0;
            for (out, physical) in batch.iter_mut().zip(&mut remaining) {
                *out = physical;
                count += 1;
            }
            if count == 0 {
                break;
            }
            // SAFETY: the backing holds unique frame ownership and cannot
            // reach final release until all grants and translations retire.
            unsafe { return_batch(&batch[..count], false) };
            #[cfg(feature = "graphics-tests")]
            {
                returned += count as u64;
            }
        }
        assert!(COMMITTED.fetch_sub(self.pages as u64, Ordering::Relaxed) >= self.pages as u64);
        #[cfg(feature = "graphics-tests")]
        if render_probe::watches(self) {
            render_probe::released(self, returned);
        }
    }
}

pub(crate) struct Writer(Option<Shared<Backing>>);

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some(backing) = self.0.take() {
            assert_eq!(backing.phase.swap(IDLE, Ordering::AcqRel), WRITING);
        }
    }
}

/// This grant is created empty before revocation, then becomes immutable. Each
/// mapped reader and queued attachment retains one reference to the grant.
pub(crate) struct Reader(Option<Shared<Backing>>);

impl Reader {
    pub const fn empty() -> Self {
        Self(None)
    }

    pub fn length(&self) -> u64 {
        self.backing().length()
    }

    fn backing(&self) -> &Backing {
        self.0.as_deref().unwrap()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(backing) = self.0.take() {
            assert_eq!(backing.phase.swap(IDLE, Ordering::AcqRel), SEALED);
        }
    }
}

pub(super) enum Mapping {
    Write(Writer),
    Read(Shared<Reader>),
}

impl Mapping {
    fn backing(&self) -> &Backing {
        match self {
            Self::Write(writer) => writer.0.as_deref().unwrap(),
            Self::Read(reader) => reader.backing(),
        }
    }
}

impl Space {
    /// Publish one whole writable mapping. Competing acquisitions fail until
    /// the previous writer or all immutable read pins have retired.
    pub(crate) fn map_surface_write(&self, backing: &Shared<Backing>) -> Result<u64, i64> {
        self.map_surface(Mapping::Write(Backing::writer(backing)?))
            .map_err(errno)
    }

    /// Map a previously sealed revision read-only. The mapping owns a pin even
    /// when the process closes the handle used to create it.
    pub(crate) fn map_surface_read(&self, reader: Shared<Reader>) -> Result<u64, i64> {
        self.map_surface(Mapping::Read(reader)).map_err(errno)
    }

    fn map_surface(&self, mapping: Mapping) -> Result<u64, Error> {
        let _vm = self.vm_lock.lock()?;
        // SAFETY: this guard exclusively owns all region and PTE mutation.
        let regions = unsafe { &mut *self.regions.get() };
        let length = mapping.backing().length();
        let start = regions.placement(length)?;
        regions.insert(start, length, true)?;
        let end = start + length;
        let root = self.cr3().value();
        let mut va = start;
        // Fund all tables before exposing any surface pixels to this root.
        while va < end {
            let funded = if vm_cancelled() {
                Err(Error::Invalid)
            } else {
                Self::ensure_leaf_table(root, va, false)
            };
            if let Err(error) = funded {
                self.detach_range(start, (va + PAGE).min(end), true);
                regions.remove(start);
                return Err(error);
            }
            va = ((va >> 21) + 1) << 21;
        }
        let flags = USER
            | NX
            | BORROWED
            | if matches!(mapping, Mapping::Write(_)) {
                WRITE
            } else {
                0
            };
        let mut frames = mapping.backing().frames();
        let mut va = start;
        while va < end {
            let table = Self::ensure_leaf_table(root, va, false).expect("funded surface table");
            let limit = end.min(((va >> 21) + 1) << 21);
            while va < limit {
                Self::publish_leaf(root, table, va, frames.next().unwrap(), flags, false);
                va += PAGE;
            }
        }
        drop(frames);
        {
            let _local = crate::sync::PreemptGuard::new();
            assert_eq!(crate::arch::read_cr3(), root);
            crate::arch::activate(self.cr3());
        }
        let region = regions.dynamic(start, length).unwrap();
        region.backing = super::RegionBacking::Shared(mapping);
        region.state = RegionState::Shared;
        region.resident = length / PAGE;
        self.resident_pages
            .fetch_add(region.resident, Ordering::Relaxed);
        Ok(start)
    }

    /// Retire the caller's only writable alias under the same VM lock used
    /// by user-copy paths. The reader is still private until this returns.
    pub(crate) fn seal_surface(
        &self,
        backing: &Shared<Backing>,
        start: u64,
        reader: &mut Reader,
    ) -> Result<(), i64> {
        let (_fence, _vm) = self.lock_removals(false).map_err(|_| -125)?;
        // SAFETY: VM guard excludes user copy, mapping changes and demand faults.
        let regions = unsafe { &mut *self.regions.get() };
        let region = regions.dynamic(start, backing.length()).map_err(errno)?;
        let super::RegionBacking::Shared(Mapping::Write(writer)) = &mut region.backing else {
            return Err(-22);
        };
        if !ptr::eq::<Backing>(writer.0.as_deref().unwrap(), &**backing) {
            return Err(-22);
        }
        self.detach_range(region.start, region.end, true);
        self.resident_pages
            .fetch_sub(region.resident, Ordering::Relaxed);
        assert!(reader.0.is_none());
        reader.0 = writer.0.take();
        assert_eq!(backing.phase.swap(SEALED, Ordering::AcqRel), WRITING);
        regions.remove(start);
        Ok(())
    }
}

pub(crate) fn errno(error: Error) -> i64 {
    match error {
        Error::Exhausted => -12,
        _ => -22,
    }
}
