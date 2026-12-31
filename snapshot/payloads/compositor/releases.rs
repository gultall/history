//! Coalesced release events for the two spares on one window connection.
//! Image references publish events without acquiring the scene mutex or
//! performing IPC on the renderer. The ordinary peer event worker sends them.
use super::{Mapping, Result, SURFACE_SPARES, wake_window_events};
use core::{
    mem::{forget, size_of},
    ptr::NonNull,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

struct Queue {
    refs: AtomicUsize,
    ready: [AtomicU64; SURFACE_SPARES],
}

pub(super) struct Releases(NonNull<Queue>);

// SAFETY: the queue is pinned by references and mutated only through atomics.
unsafe impl Send for Releases {}

impl Releases {
    pub fn new() -> Result<Self> {
        let mapping = Mapping::new(size_of::<Queue>())?;
        let pointer = mapping.ptr.cast::<Queue>();
        // SAFETY: the private aligned page is large enough for the queue.
        unsafe {
            pointer.as_ptr().write(Queue {
                refs: AtomicUsize::new(1),
                ready: [const { AtomicU64::new(0) }; SURFACE_SPARES],
            })
        };
        forget(mapping);
        Ok(Self(pointer))
    }

    fn queue(&self) -> &Queue {
        // SAFETY: this reference pins the allocated queue.
        unsafe { self.0.as_ref() }
    }

    pub fn pending(&self) -> Option<(usize, u64)> {
        self.queue()
            .ready
            .iter()
            .enumerate()
            .find_map(|(slot, revision)| {
                let revision = revision.load(Ordering::Acquire);
                (revision != 0).then_some((slot, revision))
            })
    }

    pub fn sent(&self, slot: usize, revision: u64) {
        // A newer release can arrive while delivery is outside the scene lock.
        let _ = self.queue().ready[slot].compare_exchange(
            revision,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub fn announce(&self, slot: usize, revision: u64) {
        self.queue().ready[slot].fetch_max(revision, Ordering::Release);
        wake_window_events();
    }
}

impl Clone for Releases {
    fn clone(&self) -> Self {
        self.queue().refs.fetch_add(1, Ordering::Relaxed);
        Self(self.0)
    }
}

impl Drop for Releases {
    fn drop(&mut self) {
        if self.queue().refs.fetch_sub(1, Ordering::AcqRel) == 1 {
            drop(Mapping {
                ptr: self.0.cast(),
                size: 4096,
            });
        }
    }
}

/// Placed after the immutable read mapping so it runs after that mapping's Drop.
pub(super) struct Notice {
    pub queue: Releases,
    pub slot: usize,
    pub revision: u64,
    pub published: bool,
}

impl Drop for Notice {
    fn drop(&mut self) {
        if self.published {
            self.queue.announce(self.slot, self.revision);
        }
    }
}

#[test]
fn an_older_send_cannot_clear_a_newer_release() {
    let releases = Releases::new().unwrap();
    let ready = &releases.queue().ready[0];
    ready.store(6, Ordering::Release);
    assert_eq!(releases.pending(), Some((0, 6)));
    ready.store(8, Ordering::Release);
    releases.sent(0, 6);
    assert_eq!(releases.pending(), Some((0, 8)));
    releases.sent(0, 8);
    assert_eq!(releases.pending(), None);
}
