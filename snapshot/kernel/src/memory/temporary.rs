//! Two temporary slots per CPU in one leaf table. The second slot
//! holds the source during a frame copy. The table has an explicit kernel
//! mapping so callers can edit their own slots with interrupts masked.
use super::{MASK, NX, PAGE, WRITE};
use crate::arch;
use core::{
    marker::PhantomData,
    sync::atomic::{AtomicBool, Ordering},
};

const BASE: u64 = gultall_core::boot::TEMPORARY;
const CONTROL: u64 = gultall_core::boot::TEMPORARY_CONTROL;
pub(crate) const CPU_CAPACITY: usize = (PAGE as usize / size_of::<u64>()) / 2;

static READY: AtomicBool = AtomicBool::new(false);

/// The BSP has installed the root containing the slot and control mappings.
pub(crate) fn enable() {
    assert!(!READY.swap(true, Ordering::Release));
}

fn owner_index() -> usize {
    // Until START the BSP alone uses temporary slots. The AP startup path
    // touches only its already mapped CPU object, stacks and device registers.
    if arch::START.load(Ordering::Acquire) {
        arch::cpu().index
    } else {
        0
    }
}

fn entry(index: usize) -> *mut u64 {
    assert!(index < 2 * CPU_CAPACITY);
    (CONTROL as *mut u64).wrapping_add(index)
}

pub(super) struct Slot {
    cpu: usize,
    root: u64,
    index: usize,
    flags: u64,
    _local: PhantomData<*mut ()>,
}

impl Slot {
    /// # Safety
    /// The caller pins the managed WB frame until this guard is dropped.
    /// Access is local to the creating CPU. No blocking, root switches, or
    /// nesting are permitted. Interrupt and NMI handlers do not use the slot.
    pub(super) unsafe fn map(physical: u64, writable: bool) -> Self {
        // SAFETY: caller pins the frame and owns the primary slot.
        unsafe { Self::acquire(physical, writable, 0) }
    }

    /// # Safety
    /// Same pin and context requirements as map. Used only for the source in
    /// a frame copy whose destination is mapped in the primary slot.
    pub(super) unsafe fn copy_source(physical: u64) -> Self {
        // SAFETY: caller pins the separate source until the copy ends.
        unsafe { Self::acquire(physical, false, CPU_CAPACITY) }
    }

    unsafe fn acquire(physical: u64, writable: bool, bank: usize) -> Self {
        assert!(
            READY.load(Ordering::Acquire),
            "temporary slot before boot handoff"
        );
        assert_eq!(physical & MASK, physical);
        let flags = arch::disable();
        let cpu = owner_index();
        let root = arch::read_cr3();
        assert!(cpu < CPU_CAPACITY);
        let index = cpu + bank;
        let slot = Self {
            cpu,
            root,
            index,
            flags,
            _local: PhantomData,
        };
        let pte = entry(index);
        // SAFETY: IF is clear and only this CPU can modify its slot.
        unsafe {
            assert_eq!(pte.read_volatile(), 0, "nested temporary frame mapping");
            pte.write_volatile(physical | NX | 1 | if writable { WRITE } else { 0 });
        }
        slot
    }

    fn check_context(&self) {
        assert_eq!(owner_index(), self.cpu);
        assert_eq!(arch::read_cr3(), self.root);
    }

    fn address(&self) -> u64 {
        BASE + self.index as u64 * PAGE
    }

    pub(super) fn ptr(&self, offset: u64) -> *mut u8 {
        assert!(offset < PAGE);
        self.check_context();
        (self.address() + offset) as *mut u8
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.check_context();
        // SAFETY: the guard has kept IF clear since acquisition.
        unsafe { entry(self.index).write_volatile(0) };
        arch::invalidate_page(self.address());
        arch::restore(self.flags);
    }
}

/// Read the controlling page directly while the BSP alone uses the slots.
pub(super) fn boot_entry(index: usize) -> u64 {
    assert!(!arch::START.load(Ordering::Acquire));
    // SAFETY: the APs have not started, and the control page has one PTE per slot.
    unsafe { entry(index).read_volatile() }
}

/// Call with interrupts masked and the scheduler or process root active.
pub(crate) fn assert_idle() {
    let cpu = owner_index();
    for index in [cpu, cpu + CPU_CAPACITY] {
        // SAFETY: only the current CPU uses its own PTEs and IF is clear.
        assert_eq!(unsafe { entry(index).read_volatile() }, 0);
    }
}

/// Observe every temporary slot pair across all CPU indices at a coordinated
/// quiescent point where all other CPUs are parked with interrupts masked.
#[cfg(feature = "qualification")]
pub(crate) fn assert_all_idle() -> usize {
    for index in 0..2 * CPU_CAPACITY {
        // SAFETY: all other CPUs are quiesced and the control page maps all
        // 512 PTEs of the temporary leaf table directly without using a slot.
        let pte = unsafe { entry(index).read_volatile() };
        assert_eq!(
            pte, 0,
            "temporary slot {index} not idle at quiescent barrier: {pte:#x}"
        );
    }
    2 * CPU_CAPACITY
}
