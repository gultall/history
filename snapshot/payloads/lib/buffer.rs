//! Fallible, page-backed arrays for native payloads. Only initialized elements are
//! exposed or dropped. Callers reserve space before publishing a new slot.
use crate::desktop::{Mapping, Result};
use core::{
    marker::PhantomData,
    ops::{Deref, DerefMut},
    ptr::NonNull,
};

pub(super) struct Buffer<T> {
    storage: Option<Mapping>,
    len: usize,
    element: PhantomData<T>,
}

impl<T> Buffer<T> {
    pub const fn new() -> Self {
        Self {
            storage: None,
            len: 0,
            element: PhantomData,
        }
    }

    fn ptr(&self) -> *mut T {
        self.storage.as_ref().map_or_else(
            || NonNull::<T>::dangling().as_ptr(),
            |storage| storage.ptr.cast::<T>().as_ptr(),
        )
    }

    pub(super) fn capacity(&self) -> usize {
        self.mapped_bytes() / size_of::<T>()
    }

    pub(super) fn mapped_bytes(&self) -> usize {
        self.storage.as_ref().map_or(0, |storage| storage.size)
    }

    pub fn reserve(&mut self, count: usize) -> Result<()> {
        assert!(size_of::<T>() > 0 && align_of::<T>() <= 4096);
        if count > self.capacity() {
            let bytes = count.checked_mul(size_of::<T>()).ok_or(-12)?;
            let storage = Mapping::new(bytes)?;
            // SAFETY: both mappings are aligned, disjoint and have room for
            // len initialized elements. Ownership moves to the new mapping.
            unsafe {
                self.ptr()
                    .copy_to_nonoverlapping(storage.ptr.cast::<T>().as_ptr(), self.len)
            };
            self.storage = Some(storage);
        }
        Ok(())
    }

    #[allow(dead_code)] // Used by payloads with incrementally growing input.
    pub fn reserve_additional(&mut self, extra: usize) -> Result<()> {
        let count = self.len.checked_add(extra).ok_or(-12)?;
        let capacity = self.capacity();
        if count > capacity {
            self.reserve(count.max(capacity.saturating_mul(2)))?;
        }
        Ok(())
    }

    pub fn push(&mut self, value: T) {
        assert!(self.len < self.capacity());
        // SAFETY: capacity includes this uninitialized element.
        unsafe { self.ptr().add(self.len).write(value) };
        self.len += 1;
    }

    #[allow(dead_code)] // Settings uses the buffer as a merge work stack.
    pub fn pop(&mut self) -> Option<T> {
        self.len = self.len.checked_sub(1)?;
        // SAFETY: the former last slot was initialized and is now excluded
        // from the buffer's owned range.
        Some(unsafe { self.ptr().add(self.len).read() })
    }

    #[allow(dead_code)] // Broker entries retire without requiring order.
    pub fn swap_remove(&mut self, index: usize) -> T {
        let last = self
            .len
            .checked_sub(1)
            .expect("swap_remove on empty buffer");
        assert!(index <= last);
        self.swap(index, last);
        self.pop().unwrap()
    }

    #[allow(dead_code)] // Editor discards the affected suffix of its syntax cache.
    pub fn truncate(&mut self, len: usize) {
        let old = self.len;
        self.len = old.min(len);
        // SAFETY: the removed tail was initialized and no longer belongs to the buffer.
        unsafe {
            core::ptr::drop_in_place(core::ptr::slice_from_raw_parts_mut(
                self.ptr().add(self.len),
                old - self.len,
            ))
        };
    }

    pub fn clear(&mut self) {
        self.truncate(0);
    }
}

impl<T> Deref for Buffer<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: the mapping is aligned and len covers initialized elements.
        unsafe { core::slice::from_raw_parts(self.ptr(), self.len) }
    }
}

impl<T> DerefMut for Buffer<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: exclusive borrow and the initialized prefix is in bounds.
        unsafe { core::slice::from_raw_parts_mut(self.ptr(), self.len) }
    }
}

impl<T> Drop for Buffer<T> {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
#[test]
fn growth_moves_owned_elements_and_failed_growth_preserves_them() {
    use std::{cell::Cell, rc::Rc};

    struct Owned(Rc<Cell<usize>>);

    impl Drop for Owned {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    let drops = Rc::new(Cell::new(0));
    let mut buffer = Buffer::new();
    buffer.reserve(1).unwrap();
    buffer.push(Owned(drops.clone()));
    buffer.reserve(4096).unwrap();
    assert_eq!(buffer.reserve(usize::MAX), Err(-12));
    assert_eq!(buffer.len(), 1);
    assert_eq!(drops.get(), 0);
    buffer.clear();
    assert_eq!(drops.get(), 1);
    buffer.push(Owned(drops.clone()));
    drop(buffer);
    assert_eq!(drops.get(), 2);
}

#[allow(dead_code)] // Used by payloads with counted byte strings.
impl Buffer<u8> {
    /// Replace a resident byte range without changing the buffer if allocation fails.
    #[allow(dead_code)]
    pub(super) fn replace_bytes(
        &mut self,
        range: core::ops::Range<usize>,
        bytes: &[u8],
    ) -> Result<()> {
        let len = self.len();
        self.reserve_additional(bytes.len().saturating_sub(range.len()))?;
        if bytes.len() < range.len() {
            self.copy_within(range.end.., range.start + bytes.len());
            self.truncate_bytes(len - range.len() + bytes.len());
        } else {
            for _ in range.len()..bytes.len() {
                self.push(0);
            }
            self.copy_within(range.end..len, range.start + bytes.len());
        }
        self[range.start..range.start + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    pub(super) fn append(&mut self, bytes: &[u8]) -> Result<()> {
        self.reserve_additional(bytes.len())?;
        for &byte in bytes {
            self.push(byte);
        }
        Ok(())
    }

    pub(super) fn truncate_bytes(&mut self, len: usize) {
        self.len = self.len.min(len);
    }
}
