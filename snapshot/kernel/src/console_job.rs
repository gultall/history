//! Jobs own one pin per admitted process. Closing admission transfers all pins
//! to the I/O worker in one splice. Normal retirement unlinks its own pin.
use crate::{
    authority::Life,
    fs_ref::{Pending, Retire, Strong},
    sync::{Guard, Lock},
    task,
    threads::{Process, WaitQueue},
};
use core::{
    mem, ptr,
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};

const OPEN: u8 = 0;
const TERMINATED: u8 = 2;
const INTERRUPTED: u8 = 3;

pub(crate) struct Job {
    pub owner: Strong<Life>,
    leader: Strong<Life>,
    identity_transition: u64,
    members: Lock<Members>,
    // Published under the membership lock. Terminal arbitration can sample it
    // under the process terminal lock without reversing the admission order.
    cause: AtomicU8,
    stopping: AtomicBool,
    stop_generation: AtomicU64,
    execution: Lock<Execution>,
}

struct Execution {
    active: usize,
    cancelling: u64,
    held: task::Queue,
    observers: WaitQueue,
}

pub(crate) type Members = crate::process_members::Members<false>;

impl Job {
    pub fn new(owner: &Process, leader: &Process) -> Result<Strong<Self>, i64> {
        Strong::new(Self {
            owner: owner.life.clone(),
            leader: leader.life.clone(),
            identity_transition: leader.identity_transition,
            members: Lock::new(Members::new()),
            cause: AtomicU8::new(OPEN),
            stopping: AtomicBool::new(false),
            stop_generation: AtomicU64::new(1),
            execution: Lock::new(Execution {
                active: 0,
                cancelling: 0,
                held: task::Queue::new(),
                observers: WaitQueue::new(),
            }),
        })
        .map_err(|_| -12)
    }

    /// A delegated runas child shares cancellation with the original job.
    /// Its identity transition does not inherit the job's terminal side channel.
    pub(crate) fn terminal_peer(&self, process: &Process) -> bool {
        self.identity_transition == process.identity_transition
            && process
                .job
                .as_deref()
                .is_some_and(|job| core::ptr::eq(job, self))
    }

    /// Job membership precedes process and scheduler locks at publication.
    pub fn admit(&self) -> Result<Guard<'_, Members>, i64> {
        let members = self.members.lock();
        if self.cause.load(Ordering::Relaxed) != OPEN
            || !self.owner.0.load(Ordering::Acquire)
            || !self.leader.0.load(Ordering::Acquire)
        {
            return Err(-125);
        }
        Ok(members)
    }

    pub fn terminal_cause(&self) -> Option<[u64; 3]> {
        match self.cause.load(Ordering::Acquire) {
            INTERRUPTED => Some([4, 130, 3]),
            TERMINATED => Some([4, 0, 2]),
            _ => None,
        }
    }

    fn terminate(&self, members: &mut Members, cause: u8) {
        if self.cause.load(Ordering::Relaxed) == OPEN {
            self.update_execution(|state, wakes| {
                state.cancelling = members.len();
                self.cause.store(cause, Ordering::Release);
                state.wake_observer(wakes);
            });
            if members.len() != 0 {
                task::cancel_job_members(mem::replace(members, Members::new()));
            }
        }
    }

    pub fn interrupt(&self) {
        let mut members = self.members.lock();
        // The route can already be installed while the first child is private.
        if members.len() != 0 {
            self.terminate(&mut members, INTERRUPTED);
        }
    }

    pub fn close(&self) {
        self.terminate(&mut self.members.lock(), TERMINATED);
    }

    pub fn process_died(process: &Process) {
        let Some(job) = &process.job else { return };
        let mut members = job.members.lock();
        // Closure transferred every remaining link to the worker. Its pins
        // can outlive ordinary I/O recovery while the worker drains the FIFO.
        if job.cause.load(Ordering::Relaxed) != OPEN {
            return;
        }
        // SAFETY: the process names this open job, which owns its links.
        let retired = unsafe { members.remove(process) };
        if ptr::eq(&*job.leader, &*process.life) {
            job.terminate(&mut members, TERMINATED);
        }
        drop(members);
        drop(retired);
    }

    /// The routed keyboard requests a stop without waiting for other CPUs.
    pub fn request_stop(&self) {
        let members = self.members.lock();
        if members.len() == 0 || self.terminal_cause().is_some() {
            return;
        }
        self.update_execution(|state, wakes| {
            if !self.stopping() {
                let generation = self.stop_generation.load(Ordering::Relaxed);
                self.stop_generation
                    .store(generation.saturating_add(1), Ordering::Release);
            }
            self.stopping.store(true, Ordering::Release);
            if state.active == 0 {
                state.wake_observer(wakes);
            }
        });
    }

    /// A pending launch snapshots this under job admission. Resuming the
    /// job never restores a prior generation.
    pub(crate) fn launch_generation(&self) -> Result<u64, i64> {
        let _members = self.admit()?;
        self.generation_while_admitted()
    }

    pub(crate) fn admit_launch(&self, expected: u64) -> Result<Guard<'_, Members>, i64> {
        let members = self.admit()?;
        if self.generation_while_admitted()? != expected {
            return Err(-125);
        }
        Ok(members)
    }

    fn generation_while_admitted(&self) -> Result<u64, i64> {
        let generation = self.stop_generation.load(Ordering::Acquire);
        if self.stopping() {
            Err(-125)
        } else if generation == u64::MAX {
            Err(-75)
        } else {
            Ok(generation)
        }
    }

    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    /// The scheduler takes a token from selection to the next safe boundary.
    pub fn enter(&self, t: &task::Task, hold: impl FnOnce(&mut task::Queue)) -> bool {
        let mut state = self.execution.lock();
        if self.stopping() && !t.cancellation_requested() {
            hold(&mut state.held);
            return false;
        }
        state.active += 1;
        true
    }

    pub fn leave(&self) {
        self.update_execution(|state, wakes| {
            state.active -= 1;
            if state.active == 0 && self.stopping() {
                state.wake_observer(wakes);
            }
        });
    }

    pub fn resume(&self) {
        self.resume_with(|| {});
    }

    /// Publish foreground lease readiness before any resumed continuation can run.
    pub fn resume_with(&self, ready: impl FnOnce()) {
        self.update_execution(|state, wakes| {
            ready();
            if self.terminal_cause().is_none() {
                self.stopping.store(false, Ordering::Release);
                task::release_job_queue(&mut state.held);
            }
            state.wake_observer(wakes);
        });
    }

    /// A process can retire independently while its job is stopped. Selection
    /// rechecks the gate for other members of the detached queue.
    pub fn wake_cancelled(&self) {
        let mut state = self.execution.lock();
        if state.cancelling == 0 {
            task::release_job_queue(&mut state.held);
        }
    }

    /// The cancellation worker has delivered the terminal request to this
    /// member. Release held continuations only once the whole batch is covered.
    pub fn cancelled_member(&self) {
        let mut state = self.execution.lock();
        state.cancelling -= 1;
        if state.cancelling == 0 {
            task::release_job_queue(&mut state.held);
        }
    }

    pub fn quiescent_stop(&self) -> bool {
        let state = self.execution.lock();
        self.stopping() && state.active == 0
    }

    /// False denotes terminal retirement. True denotes a quiescent stop.
    pub fn wait_stop(&self, t: &task::Task) -> Result<bool, i64> {
        let p = ptr::from_ref(t).cast_mut();
        loop {
            let flags = crate::arch::disable();
            let mut state = self.execution.lock();
            let ready = if t.cancellation_requested() {
                Some(Err(-125))
            } else if self.terminal_cause().is_some() {
                Some(Ok(false))
            } else if self.stopping() && state.active == 0 {
                Some(Ok(true))
            } else if !state.observers.front().is_null() {
                Some(Err(-16))
            } else {
                None
            };
            if let Some(result) = ready {
                drop(state);
                crate::arch::restore(flags);
                return result;
            }
            task::prepare_park(p);
            state.observers.push(p);
            drop(state);
            task::park_job_boundary(flags);
            self.execution.lock().observers.remove(p);
        }
    }

    fn update_execution(&self, update: impl FnOnce(&mut Execution, &mut task::WakeBatch)) {
        let flags = crate::arch::disable();
        let mut wakes = task::WakeBatch::new();
        update(&mut self.execution.lock(), &mut wakes);
        wakes.publish();
        crate::arch::restore(flags);
    }
}

impl Execution {
    /// Only one blocking foreground observer can own the lender's wait.
    fn wake_observer(&mut self, wakes: &mut task::WakeBatch) {
        let waiter = self.observers.pop();
        if !waiter.is_null() {
            wakes.wake(waiter);
        }
    }
}

impl Retire for Job {
    fn retire(&mut self, _: &mut Pending) {
        assert_eq!(self.members.get_mut().len(), 0);
        let execution = self.execution.get_mut();
        assert!(execution.held.empty());
        assert!(execution.observers.front().is_null());
        assert_eq!(execution.active, 0);
        assert_eq!(execution.cancelling, 0);
    }
}
