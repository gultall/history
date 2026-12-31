//! Fallible growth on the shared VM-backed payload buffer. The qualification
//! budget counts actual mapping replacements, including growth after partial
//! initialization. Host parser tests use an independent budget per test.
use super::{Buffer, Result};
use core::ops::{Deref, DerefMut};

pub(super) struct Storage<T> {
    buffer: Buffer<T>,
}

#[cfg(init_file_allocation)]
static LIVE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

#[cfg(init_file_allocation)]
pub(super) fn mapped_bytes() -> usize {
    LIVE.load(core::sync::atomic::Ordering::Relaxed)
}

#[derive(Default)]
pub(super) struct Budget {
    #[cfg(any(test, init_storage_test))]
    pub(super) remaining: Option<usize>,
}

impl Budget {
    fn allocate(&mut self) -> Result<()> {
        #[cfg(any(test, init_storage_test))]
        if let Some(remaining) = &mut self.remaining {
            *remaining = remaining.checked_sub(1).ok_or(-12)?;
        }
        Ok(())
    }
}

impl<T> Storage<T> {
    pub(super) const fn new() -> Self {
        Self {
            buffer: Buffer::new(),
        }
    }

    pub(super) fn reserve(&mut self, count: usize, budget: &mut Budget) -> Result<()> {
        let old = self.buffer.capacity();
        #[cfg(init_file_allocation)]
        let old_bytes = self.buffer.mapped_bytes();
        if count > old {
            budget.allocate()?;
            let count = count.max(old.saturating_mul(2));
            self.buffer.reserve(count)?;
            #[cfg(init_file_allocation)]
            LIVE.fetch_add(
                self.buffer.mapped_bytes() - old_bytes,
                core::sync::atomic::Ordering::Relaxed,
            );
        }
        Ok(())
    }

    pub(super) fn push(&mut self, value: T, budget: &mut Budget) -> Result<()> {
        self.reserve(self.len().checked_add(1).ok_or(-12)?, budget)?;
        self.buffer.push(value);
        Ok(())
    }

    #[cfg(not(test))]
    pub(super) fn swap_remove(&mut self, index: usize) -> T {
        self.buffer.swap_remove(index)
    }

    #[cfg(not(test))]
    pub(super) fn pop(&mut self) -> Option<T> {
        self.buffer.pop()
    }

    #[cfg(not(test))]
    pub(super) fn clear(&mut self) {
        self.buffer.clear();
    }
}

#[cfg(init_file_allocation)]
impl<T> Drop for Storage<T> {
    fn drop(&mut self) {
        LIVE.fetch_sub(
            self.buffer.mapped_bytes(),
            core::sync::atomic::Ordering::Relaxed,
        );
    }
}

impl<T> Deref for Storage<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.buffer
    }
}

impl<T> DerefMut for Storage<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.buffer
    }
}

#[cfg(not(test))]
impl Storage<u8> {
    pub(super) fn resize(&mut self, length: usize, budget: &mut Budget) -> Result<()> {
        self.reserve(length, budget)?;
        self.buffer.truncate_bytes(length);
        while self.len() < length {
            self.buffer.push(0);
        }
        Ok(())
    }

    pub(super) fn truncate(&mut self, length: usize) {
        self.buffer.truncate_bytes(length);
    }

    pub(super) fn extend(&mut self, bytes: &[u8], budget: &mut Budget) -> Result<()> {
        self.reserve(self.len().checked_add(bytes.len()).ok_or(-12)?, budget)?;
        for &byte in bytes {
            self.buffer.push(byte);
        }
        Ok(())
    }
}
