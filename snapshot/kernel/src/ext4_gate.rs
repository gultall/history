//! A writer owns the checkpoint window. Negative I/O outcomes leave the volume
//! closed to new readers and writers so partially checkpointed blocks stay private.

use crate::{
    arch,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
    vfs::{FsError, FsResult},
};

pub(super) struct CheckpointGate(Lock<State>);

struct State {
    readers: usize,
    writer: bool,
    failed: bool,
    waiting_readers: WaitQueue<true>,
    waiting_writers: WaitQueue<true>,
}

pub(super) struct Guard<'a> {
    gate: &'a CheckpointGate,
    writer: bool,
    owner: *mut Task,
}

/// The borrowed checkpoint stays exclusive through this admitted commit.
pub(super) struct Commit<'a> {
    guard: &'a Guard<'a>,
    _scope: task::StorageCommit,
}

impl Commit<'_> {
    pub(super) fn fail(&self) {
        self.guard.fail();
    }
}

impl CheckpointGate {
    pub(super) const fn new() -> Self {
        Self(Lock::new(State {
            readers: 0,
            writer: false,
            failed: false,
            waiting_readers: WaitQueue::new(),
            waiting_writers: WaitQueue::new(),
        }))
    }

    pub(super) fn read(&self) -> FsResult<Guard<'_>> {
        self.acquire(false)
    }

    pub(super) fn write(&self) -> FsResult<Guard<'_>> {
        self.acquire(true)
    }

    pub(super) fn check(&self) -> FsResult<()> {
        if self.0.lock().failed {
            Err(FsError::Io)
        } else {
            Ok(())
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn device_lost(&self) {
        let flags = arch::disable();
        let mut state = self.0.lock();
        state.failed = true;
        let mut wakes = WakeBatch::new();
        state.wake(&mut wakes);
        drop(state);
        wakes.publish();
        arch::restore(flags);
    }

    fn acquire(&self, writer: bool) -> FsResult<Guard<'_>> {
        let owner = task::current();
        // SAFETY: execution pins the current task until this call unwinds.
        let caller = unsafe { owner.as_ref() }.expect("ext4 I/O requires a running thread");
        let mut queued = false;
        loop {
            let flags = arch::disable();
            let mut state = self.0.lock();
            let result = if state.failed {
                Some(Err(FsError::Io))
            } else if caller.cancellation_requested() {
                Some(Err(FsError::Cancelled))
            } else if writer
                && !state.writer
                && state.readers == 0
                && (state.waiting_writers.front().is_null()
                    || state.waiting_writers.front() == owner)
            {
                state.writer = true;
                Some(Ok(()))
            } else if !writer && !state.writer && state.waiting_writers.front().is_null() {
                state.readers += 1;
                Some(Ok(()))
            } else {
                None
            };
            if let Some(result) = result {
                let mut wakes = WakeBatch::new();
                if writer {
                    if queued {
                        state.waiting_writers.remove(owner);
                    }
                    if result.is_err() {
                        state.wake(&mut wakes);
                    }
                } else if queued {
                    state.waiting_readers.remove(owner);
                }
                drop(state);
                wakes.publish();
                arch::restore(flags);
                return result.map(|()| Guard {
                    gate: self,
                    writer,
                    owner,
                });
            }
            task::prepare_park(owner);
            if !queued {
                if writer {
                    state.waiting_writers.push(owner);
                } else {
                    state.waiting_readers.push(owner);
                }
                queued = true;
            }
            drop(state);
            task::park(flags);
        }
    }
}

impl State {
    fn wake(&mut self, wakes: &mut WakeBatch) {
        let writer = self.waiting_writers.front();
        if self.failed {
            self.waiting_writers.wake_all(wakes);
            self.waiting_readers.wake_all(wakes);
        } else if !self.writer && writer.is_null() {
            self.waiting_readers.wake_each(wakes);
        } else if !self.writer && self.readers == 0 {
            wakes.wake(writer);
        }
    }
}

impl Guard<'_> {
    pub(super) fn cancelled(&self) -> bool {
        assert_eq!(task::current(), self.owner);
        // SAFETY: the current execution pins the guard's owner.
        unsafe { (*self.owner).cancellation_requested() }
    }

    /// Cancellation may stop preparation. After admission the owner must
    /// finish the storage protocol before releasing the checkpoint writer.
    pub(super) fn admit_commit(&self) -> FsResult<Commit<'_>> {
        assert!(self.writer);
        assert_eq!(task::current(), self.owner);
        Ok(Commit {
            guard: self,
            _scope: task::admit_storage_commit().ok_or(FsError::Cancelled)?,
        })
    }

    pub(super) fn fail(&self) {
        assert!(self.writer);
        self.gate.0.lock().failed = true;
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        assert_eq!(task::current(), self.owner);
        let flags = arch::disable();
        let mut state = self.gate.0.lock();
        if self.writer {
            state.writer = false;
        } else {
            state.readers -= 1;
        }
        let mut wakes = WakeBatch::new();
        state.wake(&mut wakes);
        drop(state);
        wakes.publish();
        arch::restore(flags);
    }
}
