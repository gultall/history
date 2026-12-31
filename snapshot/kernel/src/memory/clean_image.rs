//! Immutable ext4 image frames. The global index contains only pages pinned
//! by an in-flight fill or a present leaf. Each leaf has a pin in its Space,
//! released only after the translation has been invalidated or the root retired.
use super::{
    BORROWED, CLEAN_IMAGE, Error, Frame, MASK, Ordering, PAGE, Space, read_walk_entry, shootdown,
    write_walk_entry,
};
use crate::{
    directory_index::{Index, Node},
    fs_ref::{Pending, Retire, Strong},
    node::DiskExecutable,
    sync::Lock,
};
use core::sync::atomic::AtomicU64;

pub(super) type Key = (u64, u32, u64);
static CACHE: Lock<Index<Strong<Page>>> = Lock::new(Index::new());

struct Page {
    key: Key,
    // Mutated only under CACHE.
    users: AtomicU64,
    frame: Frame,
    _image: Strong<DiskExecutable>,
}

impl Retire for Page {
    fn retire(&mut self, _: &mut Pending) {}
}

pub(super) struct Pin {
    page: Strong<Page>,
    #[cfg(feature = "m46c-image-tests")]
    released: bool,
}

impl Pin {
    fn new(page: Strong<Page>) -> Self {
        Self {
            page,
            #[cfg(feature = "m46c-image-tests")]
            released: false,
        }
    }

    fn retain(page: &Strong<Page>) -> Self {
        // Caller holds CACHE and the index pins the published page.
        page.users.fetch_add(1, Ordering::Relaxed);
        Self::new(page.clone())
    }

    pub(super) fn lookup(key: Key) -> Option<Self> {
        CACHE
            .lock()
            .find(|page| key.cmp(&page.key))
            .map(Self::retain)
    }

    /// Coalesce concurrent misses at publication, after reading without cache
    /// or VM locks. Losing fills release their unpublished frames.
    pub(super) fn publish(
        key: Key,
        image: Strong<DiskExecutable>,
        frame: Frame,
    ) -> Result<Self, Error> {
        let page = Strong::new(Page {
            key,
            users: AtomicU64::new(1),
            frame,
            _image: image,
        })?;
        let node = Node::prepare(page.clone())?;
        let mut cache = CACHE.lock();
        if let Some(existing) = cache.find(|page| key.cmp(&page.key)) {
            return Ok(Self::retain(existing));
        }
        cache.insert(node, |a, b| a.key.cmp(&b.key));
        Ok(Self::new(page))
    }

    pub(super) fn physical(&self) -> u64 {
        self.page.frame.physical().value()
    }

    #[cfg(feature = "m46c-image-tests")]
    pub(super) fn key(&self) -> Key {
        self.page.key
    }

    fn unpin_cache(&self) -> bool {
        let removed = {
            let mut cache = CACHE.lock();
            (self.page.users.fetch_sub(1, Ordering::Relaxed) == 1)
                .then(|| cache.remove(|page| self.page.key.cmp(&page.key)))
        };
        let last = removed.is_some();
        #[cfg(feature = "m46c-image-tests")]
        if last {
            let (mount, inode, offset) = self.page.key;
            let physical = self.physical();
            crate::log!(
                "M46C LAST mount={mount} inode={inode} offset={offset:x} pa={physical:x}\n"
            );
        }
        drop(removed);
        last
    }

    #[cfg(feature = "m46c-image-tests")]
    fn release_observed(&mut self) -> bool {
        assert!(!self.released);
        self.released = true;
        self.unpin_cache()
    }
}

impl Drop for Pin {
    fn drop(&mut self) {
        #[cfg(feature = "m46c-image-tests")]
        if self.released {
            return;
        }
        self.unpin_cache();
    }
}

pub(super) struct Mapping {
    pub(super) va: u64,
    pub(super) pin: Pin,
}

impl Space {
    /// The VM guard owns this index. Every removed leaf must have passed the
    /// root shootdown before the corresponding pin is released.
    pub(super) fn release_clean_images(&self, start: u64, end: u64) -> u64 {
        // SAFETY: callers own the VM guard and do not borrow the index.
        let mappings = unsafe { &mut *self.clean_images.get() };
        let mut cursor = start;
        let mut count = 0;
        while let Some(va) = next(mappings, cursor).map(|m| m.va).filter(|&va| va < end) {
            drop(mappings.remove(|mapping| va.cmp(&mapping.va)));
            cursor = va + PAGE;
            count += 1;
        }
        count
    }

    #[cfg(feature = "m46c-image-tests")]
    fn release_clean_image_observed(&self, va: u64) -> (Key, bool) {
        // SAFETY: callers own the VM guard and do not borrow the index.
        let mappings = unsafe { &mut *self.clean_images.get() };
        let mut node = mappings.remove(|mapping| va.cmp(&mapping.va));
        let key = node.value.pin.key();
        let last = node.value.pin.release_observed();
        drop(node);
        (key, last)
    }

    fn reclaim_clean_images(
        &self,
        target: u64,
        eligible: &impl Fn(&Mapping) -> bool,
        #[cfg(feature = "m46c-image-tests")] mut observe: Option<&mut dyn FnMut(u64, Key, bool)>,
    ) {
        let Some(_fence) = self.resident_fence.try_lock() else {
            return;
        };
        let Some(_vm) = self.vm_lock.try_lock() else {
            return;
        };
        let root = self.cr3().value();
        let mut cursor = 0;
        // Bound revocation work between acknowledgements. Retain the table
        // paths so refault does not need to fund them under pressure.
        let mut batch = [(0, 0); 32];
        loop {
            let shortfall = target.saturating_sub(super::free_count());
            if shortfall == 0 {
                break;
            }
            // SAFETY: the VM guard pins the index until the shared borrow ends.
            let mappings = unsafe { &*self.clean_images.get() };
            let limit = shortfall.min(batch.len() as u64) as usize;
            let mut count = 0;
            while count < limit {
                let Some(mapping) = next(mappings, cursor) else {
                    break;
                };
                let va = mapping.va;
                cursor = va + PAGE;
                if !eligible(mapping) {
                    continue;
                }
                let mut table = root;
                for shift in [39, 30, 21] {
                    let entry = read_walk_entry(root, table, va, shift);
                    assert_ne!(entry & 1, 0);
                    table = entry & MASK;
                }
                let old = read_walk_entry(root, table, va, 12);
                assert_eq!(
                    old & (1 | BORROWED | CLEAN_IMAGE),
                    1 | BORROWED | CLEAN_IMAGE
                );
                write_walk_entry(root, table, va, 12, 0);
                batch[count] = (va, old & MASK);
                count += 1;
            }
            if count == 0 {
                break;
            }
            let _remote = shootdown(Some(root));
            #[cfg(feature = "m46c-image-tests")]
            crate::log!("M46C REVOKED root={root:x} leaves={count} remote={_remote}\n");
            // SAFETY: the VM guard pins the regions through revocation.
            let regions = unsafe { &mut *self.regions.get() };
            for &(va, _physical) in &batch[..count] {
                #[cfg(feature = "qualification")]
                super::track_reference(_physical, false, false);
                #[cfg(feature = "m46c-image-tests")]
                if let Some(observe) = observe.as_deref_mut() {
                    let (key, last) = self.release_clean_image_observed(va);
                    observe(va, key, last);
                } else {
                    assert_eq!(self.release_clean_images(va, va + PAGE), 1);
                }
                #[cfg(not(feature = "m46c-image-tests"))]
                assert_eq!(self.release_clean_images(va, va + PAGE), 1);
                #[cfg(feature = "m46c-image-tests")]
                crate::log!("M46C EVICT root={root:x} va={va:x} pa={_physical:x}\n");
                regions.containing(va).unwrap().resident -= 1;
            }
            self.resident_pages
                .fetch_sub(count as u64, Ordering::Relaxed);
        }
    }
}

fn next(mappings: &Index<Mapping>, start: u64) -> Option<&Mapping> {
    mappings.successor(|mapping| start.saturating_sub(1).cmp(&mapping.va))
}

/// A pressure pass pins each candidate and tries the resident fence and VM
/// guard in order. Busy roots are skipped so allocation under a VM guard
/// cannot deadlock with an unrelated fault or resident copy.
pub(super) fn reclaim(target: u64, eligible: impl Fn(&Mapping) -> bool) {
    let ceiling = crate::process_observation::ceiling();
    let mut after = 0;
    while super::free_count() < target {
        let Some(process) = crate::process_observation::reclaim_candidate(after, ceiling) else {
            break;
        };
        after = process.observation.pid;
        process.space.reclaim_clean_images(
            target,
            &eligible,
            #[cfg(feature = "m46c-image-tests")]
            None,
        );
    }
}

#[cfg(feature = "m46c-image-tests")]
pub(super) fn reclaim_observed(
    eligible: impl Fn(&Mapping) -> bool,
    mut observe: impl FnMut(u64, Key, bool),
) {
    let ceiling = crate::process_observation::ceiling();
    let mut after = 0;
    while let Some(process) = crate::process_observation::reclaim_candidate(after, ceiling) {
        after = process.observation.pid;
        process
            .space
            .reclaim_clean_images(u64::MAX, &eligible, Some(&mut observe));
    }
}
