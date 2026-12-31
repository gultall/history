//! Bounded clean block cache shared by all opens on one volume. The ext4
//! checkpoint gate orders mounted readers against home-block writes.
//!
//! # VM backing identity and clean-page pinning contract (M42e / M46c)
//!
//! This home-block cache indexes clean physical blocks within one mounted
//! volume. Readers always check accepted dirty writes and unretired rolling
//! journal images before consulting this cache, and home-block checkpoints
//! invalidate modified physical blocks before retiring their journal overlay.
//!
//! Future shared VM file-page mappings (M46c) key clean pages by
//! `(mounted backing instance, retained inode incarnation, page offset)`.
//! A clean-page pin holds a reference to immutable page bytes bound to that
//! exact backing incarnation. File mutation, truncation, and block-allocation
//! reuse remove superseded entries from future lookups while existing pins
//! retain their immutable bytes through invalidation. M39d executable write
//! exclusion and the orphan registry's storage lifetime keep unlinked or
//! atomically replaced executables distinct from any replacement inode at the
//! former path.

use crate::{
    heap::{Allocation, Owned},
    sync::Lock,
};

const SETS: usize = 64;
const SLOTS: usize = 32;
const BANKS: usize = 32;

struct Entry {
    block: u32,
    bytes: Allocation,
}

type Set = [Option<Entry>; SLOTS];

type Banks = [Option<Owned<Set>>; BANKS];

/// Each bank covers 8 MiB on a 4 KiB volume. Both levels of the directory
/// and all block images are funded on demand.
pub(super) struct Cache {
    sets: [Lock<Option<Owned<Banks>>>; SETS],
    capacity: usize,
    mix_high_bits: bool,
}

impl Cache {
    pub(super) fn new() -> Self {
        Self {
            sets: core::array::from_fn(|_| Lock::new(None)),
            capacity: SETS * SLOTS,
            mix_high_bits: !crate::power_profile::legacy_ext4_cache(),
        }
    }

    /// Size the boot root before its first read. Large toolchains span many
    /// tens of MiB across compiler, linker and libraries. Cap retained block
    /// bytes at 1/16 of free memory (minimum one bank, maximum 256 MiB).
    /// Other mounts and the legacy attribution control keep one bank.
    #[cfg(not(feature = "qualification"))]
    pub(super) fn size_for_root(&mut self) {
        if self.mix_high_bits {
            let (_, free) = crate::memory::physical_usage();
            let banks = (free as usize / 16 / (4096 * SETS * SLOTS)).clamp(1, BANKS);
            self.capacity = banks * SETS * SLOTS;
        }
    }

    fn index(&self, block: u32) -> (&Lock<Option<Owned<Banks>>>, usize, usize) {
        let block = block as usize;
        // Fold the high block bits into the slot so group-relative metadata
        // at regularly spaced offsets can coexist.
        let slot = if self.mix_high_bits {
            (block ^ (block / self.capacity)) % self.capacity
        } else {
            block % self.capacity
        };
        (
            &self.sets[slot % SETS],
            slot / (SETS * SLOTS),
            (slot / SETS) % SLOTS,
        )
    }

    pub(super) fn get(&self, block: u32, dst: &mut [u8]) -> bool {
        let (set, bank, slot) = self.index(block);
        let set = set.lock();
        let Some(entry) = set
            .as_ref()
            .and_then(|banks| banks[bank].as_ref())
            .and_then(|entries| entries[slot].as_ref())
        else {
            return false;
        };
        if entry.block != block {
            return false;
        }
        dst.copy_from_slice(entry.bytes.as_slice());
        true
    }

    pub(super) fn contains(&self, block: u32) -> bool {
        let (set, bank, slot) = self.index(block);
        set.lock()
            .as_ref()
            .and_then(|banks| banks[bank].as_ref())
            .and_then(|entries| entries[slot].as_ref())
            .is_some_and(|entry| entry.block == block)
    }

    pub(super) fn insert(&self, block: u32, src: &[u8]) {
        let Ok(mut bytes) = Allocation::new(src.len(), 1) else {
            return;
        };
        bytes.as_mut_slice().copy_from_slice(src);
        self.insert_owned(block, bytes);
    }

    pub(super) fn insert_owned(&self, block: u32, bytes: Allocation) {
        let (set, bank, slot) = self.index(block);
        // Prepare missing storage outside the IRQ lock. Pressure reclaim
        // may detach the entire directory before the second lock.
        let (need_banks, need_set) = {
            let banks = set.lock();
            (
                banks.is_none(),
                banks.as_ref().is_none_or(|b| b[bank].is_none()),
            )
        };
        let mut spare_banks = need_banks
            .then(|| Owned::<Banks>::array_init(|| None).ok())
            .flatten();
        let mut spare_set = need_set
            .then(|| Owned::<Set>::array_init(|| None).ok())
            .flatten();
        if (need_banks && spare_banks.is_none()) || (need_set && spare_set.is_none()) {
            return;
        }
        let mut banks = set.lock();
        if banks.is_none() {
            *banks = spare_banks.take();
        }
        let Some(directory) = banks.as_mut() else {
            return; // Reclaimed during preparation. Insertion is optional.
        };
        let entries = &mut directory[bank];
        if entries.is_none() {
            *entries = spare_set.take();
        }
        let Some(entries) = entries.as_mut() else {
            return; // A concurrent reader installed a fresh directory.
        };
        let previous = entries[slot].replace(Entry { block, bytes });
        drop(banks);
        drop(previous);
    }

    /// Readers copy bytes while holding the set lock. Once detached, all
    /// clean entries can be dropped without I/O or waiting for borrowers.
    pub(super) fn reclaim(&self, target: u64) {
        for set in &self.sets {
            if crate::memory::free_count() >= target {
                break;
            }
            let detached = set.lock().take();
            if let Some(directory) = detached {
                drop(directory);
                crate::memory::kernel_va::drain();
            }
        }
    }

    pub(super) fn invalidate(&self, block: u32) {
        let (set, bank, slot) = self.index(block);
        let mut entries = set.lock();
        let old = entries
            .as_mut()
            .and_then(|banks| banks[bank].as_mut())
            .and_then(|entries| {
                let entry = &mut entries[slot];
                if entry.as_ref().is_some_and(|entry| entry.block == block) {
                    entry.take()
                } else {
                    None
                }
            });
        drop(entries);
        drop(old);
    }

    /// Return `(page_backed_blocks, heap_objects)` currently retained in this cache.
    #[cfg(feature = "qualification")]
    pub(super) fn stats(&self) -> (u64, u64) {
        let mut pages = 0u64;
        let mut heap_objects = 0u64;
        for set in &self.sets {
            let entries = set.lock();
            let Some(banks) = entries.as_ref() else {
                continue;
            };
            if banks.is_page_backed() {
                pages += 1;
            } else {
                heap_objects += 1;
            }
            for entries in banks.iter().flatten() {
                if entries.is_page_backed() {
                    pages += 1;
                } else {
                    heap_objects += 1;
                }
                for entry in entries.iter().flatten() {
                    if entry.bytes.is_page_backed() {
                        pages += 1;
                    } else {
                        heap_objects += 1;
                    }
                }
            }
        }
        (pages, heap_objects)
    }
}
