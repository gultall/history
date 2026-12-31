//! Short publication reservations for optimistic executable revalidation.
//! Filesystem I/O runs without holding the bookkeeping lock.

use crate::sync::Lock;

pub(crate) struct Revision(Lock<State>);

struct State {
    generation: u64,
    writers: usize,
    publications: usize,
}

impl Revision {
    pub(crate) const fn new() -> Self {
        Self(Lock::new(State {
            generation: 1,
            writers: 0,
            publications: 0,
        }))
    }

    /// Changes that can reach storage or a namespace index must hold this
    /// marker through their last visible update, including on error.
    pub(crate) fn change(&self) -> Change<'_> {
        loop {
            let mut state = self.0.lock();
            if state.publications == 0 {
                state.generation = state.generation.saturating_add(1);
                state.writers += 1;
                return Change { revision: self };
            }
            drop(state);
            core::hint::spin_loop();
        }
    }

    pub(crate) fn sample(&self) -> Option<u64> {
        let state = self.0.lock();
        (state.writers == 0 && state.generation != u64::MAX).then_some(state.generation)
    }

    /// The caller must remain on its CPU with interrupts masked until
    /// releasing the reservation. It may not block or acquire a filesystem
    /// lock during that interval.
    pub(crate) fn pin(&self, generation: u64) -> bool {
        let mut state = self.0.lock();
        if state.writers != 0 || state.generation != generation || generation == u64::MAX {
            return false;
        }
        state.publications += 1;
        true
    }

    /// Release precisely one successful pin.
    pub(crate) fn unpin(&self) {
        self.0.lock().publications -= 1;
    }
}

pub(crate) struct Change<'a> {
    revision: &'a Revision,
}

impl Drop for Change<'_> {
    fn drop(&mut self) {
        self.revision.0.lock().writers -= 1;
    }
}
