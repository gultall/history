//! Slab-backed references with allocation-free, iterative graph retirement.
//! Retire implementations transfer every owning graph edge into the worklist.
use crate::heap::Allocation;
use core::{
    alloc::Layout,
    marker::PhantomData,
    mem::ManuallyDrop,
    ops::Deref,
    ptr,
    sync::atomic::{AtomicU64, Ordering},
};
use gultall_core::Error;

pub trait Retire {
    fn retire(&mut self, pending: &mut Pending);
}
#[repr(C)]
struct Header {
    refs: AtomicU64,
    next: *mut Header,
    destroy: unsafe fn(*mut Header, &mut Pending),
}
#[repr(C)]
struct Node<T> {
    header: Header,
    storage: ManuallyDrop<Allocation>,
    value: T,
}
pub struct Strong<T: Retire>(*mut Node<T>, PhantomData<T>);
// SAFETY: immutable shared ownership; T must synchronize its mutable state.
unsafe impl<T: Retire + Send + Sync> Send for Strong<T> {}
// SAFETY: shared access is restricted to T's shared interface.
unsafe impl<T: Retire + Send + Sync> Sync for Strong<T> {}
impl<T: Retire> Strong<T> {
    pub(crate) fn count(&self) -> u64 {
        // SAFETY: this owner pins the reference counter.
        unsafe { (*self.0).header.refs.load(Ordering::Acquire) }
    }

    pub(crate) fn get_mut(&mut self) -> Option<&mut T> {
        if self.count() != 1 {
            return None;
        }
        // SAFETY: the acquire count read joins previous owners' releases. With
        // no weak references, this exclusive handle is the only possible owner.
        Some(unsafe { &mut (*self.0).value })
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn as_token(&self) -> u64 {
        self.0 as u64
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn into_token(self) -> u64 {
        let token = self.as_token();
        core::mem::forget(self);
        token
    }

    /// # Safety
    /// The token must transfer one live count from into_token for this type.
    #[cfg(not(feature = "qualification"))]
    pub(crate) unsafe fn from_token(token: u64) -> Self {
        Self(token as *mut Node<T>, PhantomData)
    }
    pub fn new(value: T) -> Result<Self, Error> {
        let mut storage = Allocation::with_layout(Layout::new::<Node<T>>())?;
        let node = storage.as_mut_ptr().cast::<Node<T>>();
        // SAFETY: exclusive aligned allocation, initialized before publishing.
        unsafe {
            node.write(Node {
                header: Header {
                    refs: AtomicU64::new(1),
                    next: ptr::null_mut(),
                    destroy: destroy::<T>,
                },
                storage: ManuallyDrop::new(storage),
                value,
            });
        }
        Ok(Self(node, PhantomData))
    }
}
unsafe fn destroy<T: Retire>(header: *mut Header, pending: &mut Pending) {
    let node = header.cast::<Node<T>>();
    // SAFETY: zero refs transfers exclusive allocation to the worklist. Retire
    // empties owning edges before ordinary value destruction; token frees last.
    unsafe {
        (*node).value.retire(pending);
        ptr::drop_in_place(ptr::addr_of_mut!((*node).value));
        drop(ManuallyDrop::take(&mut (*node).storage));
    }
}
impl<T: Retire> Clone for Strong<T> {
    fn clone(&self) -> Self {
        // SAFETY: self pins the initialized node. Addressable references bound count.
        unsafe {
            assert!((*self.0).header.refs.fetch_add(1, Ordering::Relaxed) < u64::MAX / 2);
        }
        Self(self.0, PhantomData)
    }
}
impl<T: Retire> Deref for Strong<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: owned count pins value for this borrow.
        unsafe { &(*self.0).value }
    }
}
pub struct Pending {
    head: *mut Header,
}
impl Pending {
    pub fn release<T: Retire>(&mut self, value: Option<Strong<T>>) {
        if let Some(value) = value {
            let node = value.0;
            core::mem::forget(value);
            // SAFETY: consumes exactly one count. Only the last owner accesses
            // next; acquire joins prior owners before exclusive destruction.
            unsafe {
                if (*node).header.refs.fetch_sub(1, Ordering::AcqRel) == 1 {
                    (*node).header.next = self.head;
                    self.head = node.cast();
                }
            }
        }
    }
}
impl<T: Retire> Drop for Strong<T> {
    fn drop(&mut self) {
        let mut pending = Pending {
            head: ptr::null_mut(),
        };
        // SAFETY: manually transfer this wrapper's count; its fields have no Drop.
        let owner = Self(self.0, PhantomData);
        pending.release(Some(owner));
        while !pending.head.is_null() {
            let header = pending.head;
            // SAFETY: private zero-reference worklist; capture links before free.
            unsafe {
                pending.head = (*header).next;
                ((*header).destroy)(header, &mut pending);
            }
        }
    }
}
