//! IRQ-safe spinlocks, with RAII restoration. Guards cannot migrate or be sent.
use crate::arch;
use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicBool, Ordering},
};
pub struct Lock<T> {
    held: AtomicBool,
    data: UnsafeCell<T>,
}
// SAFETY: access to T is exclusive under acquire/release locking; IRQ masking prevents local reentry.
unsafe impl<T: Send> Sync for Lock<T> {}
impl<T> Lock<T> {
    pub const fn new(data: T) -> Self {
        Self {
            held: AtomicBool::new(false),
            data: UnsafeCell::new(data),
        }
    }
    pub fn get_mut(&mut self) -> &mut T {
        self.data.get_mut()
    }
    /// Best-effort acquisition for fatal diagnostics. Never waits for a CPU or
    /// reenters a lock held by the faulting context; failure restores prior IF.
    pub fn try_lock(&self) -> Option<Guard<'_, T>> {
        let flags = arch::disable();
        if self
            .held
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            arch::restore(flags);
            return None;
        }
        Some(Guard {
            lock: self,
            flags,
            _local: PhantomData,
        })
    }
    pub fn lock(&self) -> Guard<'_, T> {
        let flags = arch::disable();
        while self
            .held
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        Guard {
            lock: self,
            flags,
            _local: PhantomData,
        }
    }
}
pub struct Guard<'a, T> {
    lock: &'a Lock<T>,
    flags: u64,
    _local: PhantomData<*mut ()>,
}
impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this guard exclusively holds the lock until drop.
        unsafe { &*self.lock.data.get() }
    }
}
impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this guard exclusively holds the lock until drop.
        unsafe { &mut *self.lock.data.get() }
    }
}
impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        self.lock.held.store(false, Ordering::Release);
        arch::restore(self.flags);
    }
}

/// Suppresses thread switching while leaving interrupt delivery enabled. This
/// guard must stay on its creating CPU and cannot cross a blocking operation.
pub struct PreemptGuard {
    cpu: usize,
    _local: PhantomData<*mut ()>,
}
impl PreemptGuard {
    pub fn new() -> Self {
        let flags = arch::disable();
        let c = arch::cpu();
        c.preempt.fetch_add(1, Ordering::Relaxed);
        let cpu = c.index;
        arch::restore(flags);
        Self {
            cpu,
            _local: PhantomData,
        }
    }
}
impl Drop for PreemptGuard {
    fn drop(&mut self) {
        let flags = arch::disable();
        let c = arch::cpu();
        assert_eq!(c.index, self.cpu, "preemption guard migrated");
        let depth = c.preempt.fetch_sub(1, Ordering::Relaxed);
        assert!(depth > 0);
        let schedule = depth == 1 && c.pending.load(Ordering::Relaxed) && flags & 512 != 0;
        if schedule {
            // SAFETY: outermost atomic region has ended, IF was set on entry,
            // and vector 65 saves/restores the entire interrupted continuation.
            unsafe {
                core::arch::asm!("int 0x41", options(nostack));
            }
        }
        arch::restore(flags);
    }
}
