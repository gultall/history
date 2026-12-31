//! Per-root recursive access to the active four-level paging hierarchy.
use super::{NX, WRITE};
use crate::{arch, sync::PreemptGuard};
use core::sync::atomic::Ordering;

pub(super) const INDEX: usize = 510;

pub(super) fn root_entry(physical: u64) -> u64 {
    physical | NX | WRITE | 1
}

pub(super) struct ActiveRoot {
    _guard: PreemptGuard,
}

impl ActiveRoot {
    /// Pins the current root for a short, nonblocking walk. The caller still
    /// serializes mutation and pins the lifetime of page-table frames.
    pub(super) fn borrow(root: u64) -> Option<Self> {
        // Early BSP construction has no kernel GS or scheduler context yet.
        if !arch::START.load(Ordering::Acquire) {
            return None;
        }
        let guard = PreemptGuard::new();
        (arch::read_cr3() == root).then_some(Self { _guard: guard })
    }

    pub(super) fn read(&self, address: u64, shift: u32) -> u64 {
        // SAFETY: the pinned root and validated parent chain map this entry.
        unsafe { entry(address, shift).read_volatile() }
    }

    pub(super) fn write(&self, address: u64, shift: u32, value: u64) {
        // SAFETY: the caller owns mutation of the pinned, aligned entry.
        unsafe { entry(address, shift).write_volatile(value) }
    }

    pub(super) fn leaf_entry(&self, address: u64) -> *mut u64 {
        entry(address, 12)
    }

    pub(super) fn table_has_entries(&self, address: u64, shift: u32) -> bool {
        let first = entry(address & !(511 << shift), shift);
        // SAFETY: the present parent pins the entire child table.
        (0..512).any(|index| unsafe { first.add(index).read_volatile() & 1 != 0 })
    }

    pub(super) fn lookup(
        &self,
        address: u64,
        required: u64,
    ) -> Result<Option<u64>, gultall_core::Error> {
        super::walk_leaf(address, required, |_, shift| self.read(address, shift))
    }
}

// Replacing the upper indices with the recursive index selects the table
// level. The original index at that level becomes the entry's byte offset.
fn entry(address: u64, shift: u32) -> *mut u64 {
    let path_bits = 48 - shift;
    let path_mask = (1 << path_bits) - 1;
    let recursive = (INDEX as u64) * (1 + (1 << 9) + (1 << 18) + (1 << 27));
    let upper_mask = ((1 << 48) - 1) & !((1 << (3 + path_bits)) - 1);
    let upper = (recursive << 12) & upper_mask;
    (0xffff_0000_0000_0000 | upper | ((address >> shift & path_mask) << 3)) as *mut u64
}
