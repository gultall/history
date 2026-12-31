//! Fallible reference storage with stable addresses and optional deferred retirement.
//! The embedded allocation token pins backing until value destruction finishes.
use core::{
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU64, Ordering},
};
use gultall_core::Error;
#[repr(C)]
struct Node<T> {
    storage: Option<crate::heap::Allocation>,
    refs: AtomicU64,
    retire: Option<unsafe fn(*mut T)>,
    value: T,
}
pub struct Shared<T>(*mut Node<T>);
impl<T> Shared<T> {
    #[cfg(feature = "qualification")]
    pub(crate) fn layout() -> core::alloc::Layout {
        core::alloc::Layout::new::<Node<T>>()
    }
    /// Consumes value even on failure. Unsupported layouts and exhausted backing
    /// return ordinary errors; success pins a stable address until final release.
    pub fn new(value: T) -> Result<Self, Error> {
        Self::new_inner(value, None)
    }
    /// Final release transfers exclusive zero-reference storage to this hook.
    /// The hook must eventually call destroy_retired and must never resurrect it.
    pub fn new_retiring(value: T, retire: unsafe fn(*mut T)) -> Result<Self, Error> {
        Self::new_inner(value, Some(retire))
    }
    fn new_inner(value: T, retire: Option<unsafe fn(*mut T)>) -> Result<Self, Error> {
        let mut storage =
            crate::heap::Allocation::with_layout(core::alloc::Layout::new::<Node<T>>())?;
        let p = storage.as_mut_ptr().cast::<Node<T>>();
        // SAFETY: exclusive aligned storage, initialized before publication. The
        // token moves into the node without changing the node's stable address.
        unsafe {
            p.write(Node {
                storage: Some(storage),
                refs: AtomicU64::new(1),
                retire,
                value,
            });
        }
        Ok(Self(p))
    }
    /// # Safety
    /// Consumes exactly one reference previously retained with forget(clone()).
    pub unsafe fn from_ptr(value: *mut T) -> Self {
        // SAFETY: caller transfers a retained reference to this exact value.
        Self(unsafe {
            value
                .cast::<u8>()
                .sub(core::mem::offset_of!(Node<T>, value))
                .cast()
        })
    }
    /// # Safety
    /// Caller exclusively owns zero-reference storage transferred by its retirement hook.
    pub unsafe fn destroy_retired(value: *mut T) {
        // SAFETY: hook transfers the original allocation, with no surviving references.
        unsafe {
            let node = value
                .cast::<u8>()
                .sub(core::mem::offset_of!(Node<T>, value))
                .cast::<Node<T>>();
            let storage = (*node).storage.take().expect("live shared backing");
            core::ptr::drop_in_place(node);
            drop(storage);
        }
    }
    /// Retain a shared allocation from a pinned value borrow, without allocation.
    /// # Safety
    /// `value` must be the value in a live Shared allocation. Its existing owner
    /// must pin that allocation until this function has retained its own count.
    pub unsafe fn retain(value: &T) -> Self {
        // SAFETY: caller pins this exact Node<T> through the reference increment.
        let node = unsafe {
            (value as *const T)
                .cast::<u8>()
                .sub(core::mem::offset_of!(Node<T>, value))
                .cast_mut()
                .cast::<Node<T>>()
        };
        // SAFETY: the caller's existing owner keeps refs positive and storage live.
        unsafe {
            assert!((*node).refs.fetch_add(1, Ordering::Relaxed) < u64::MAX / 2);
        }
        Self(node)
    }
    #[cfg(feature = "graphics-tests")]
    pub(crate) fn test_refs(&self) -> u64 {
        // SAFETY: this owner pins the node throughout the count snapshot.
        unsafe { (*self.0).refs.load(Ordering::Acquire) }
    }

    pub fn as_ptr(&self) -> *mut T {
        // SAFETY: this reference pins the initialized allocation.
        unsafe { core::ptr::addr_of_mut!((*self.0).value) }
    }
}
impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        // SAFETY: self pins the allocation. Reference count is bounded by actual
        // addressable storage (each reference occupies memory), below u64::MAX.
        unsafe {
            assert!((*self.0).refs.fetch_add(1, Ordering::Relaxed) < u64::MAX / 2);
        }
        Self(self.0)
    }
}
impl<T> Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: reference storage pins value until the last release.
        unsafe { &(*self.0).value }
    }
}
impl<T> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        // Mutable access is only available before sharing, checked here.
        // SAFETY: self pins storage; uniqueness is checked before mutable access.
        assert_eq!(unsafe { (*self.0).refs.load(Ordering::Acquire) }, 1);
        // SAFETY: unique reference, exclusively borrowed wrapper.
        unsafe { &mut (*self.0).value }
    }
}
impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        // SAFETY: each wrapper owns one count. Last release acquires all prior
        // owners' writes before destruction in preemptible thread context.
        unsafe {
            if (*self.0).refs.fetch_sub(1, Ordering::AcqRel) == 1 {
                if let Some(retire) = (*self.0).retire {
                    retire(core::ptr::addr_of_mut!((*self.0).value));
                } else {
                    Self::destroy_retired(core::ptr::addr_of_mut!((*self.0).value));
                }
            }
        }
    }
}
