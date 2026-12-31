//! The live installer reviews one transaction at a time. The boot and data
//! roles permit at most two distinct disks. The transaction gate is outside
//! per-disk gates and is held only by installer-related operations.
use super::{
    super::{Disk, Request},
    Draft, InstallOpen, Prepared, RETAINED_DATA,
};
use crate::{
    authority::Life,
    filesystem,
    fs_ref::Strong,
    heap::Owned,
    login::Session,
    task::Task,
    vfs::{Guard, Sleeping},
};
use core::sync::atomic::{AtomicU64, Ordering};

const SUBMIT: u64 = 0;
const CONFIRM: u64 = 3;
const ABORT: u64 = 5;
const STALE: i64 = -116;
const CANCELLED: i64 = -125;
const REVIEW_TIMEOUT: u64 = 5 * 60 * 1_000_000_000;

static REVIEW: Sleeping<Option<Review>> = Sleeping::new(None);
static IDS: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "m38c-install-close-test")]
pub(super) fn close_waiting() -> bool {
    REVIEW.has_waiters()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Pending,
    Accepted,
    Cancelled,
}

struct Entry {
    disk: &'static Disk,
    draft: Draft,
    prepared: Option<Prepared>,
    owner: Option<usize>,
}

pub(in crate::block::admin) struct Review {
    id: u64,
    session: Strong<Session>,
    caller: Strong<Life>,
    decision: Decision,
    deadline: u64,
    writes_started: bool,
    entries: [Option<Owned<Entry>>; 2],
}

impl Review {
    fn live(&self) -> bool {
        self.session.active() && self.caller.0.load(Ordering::Acquire)
    }

    fn expired(&self) -> bool {
        self.decision == Decision::Pending
            && crate::clock::monotonic_ns().is_ok_and(|now| now >= self.deadline)
    }

    fn caller(&self, task: &Task) -> bool {
        core::ptr::eq(&*self.caller, &*task.space.life)
            && task
                .space
                .login
                .as_ref()
                .is_some_and(|session| core::ptr::eq(&**session, &*self.session))
    }

    fn entry(&mut self, disk: &Disk) -> Result<&mut Entry, i64> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|entry| core::ptr::eq(entry.disk, disk))
            .map(core::ops::DerefMut::deref_mut)
            .ok_or(-13)
    }

    pub(in crate::block::admin) fn invalidate(&mut self) {
        self.decision = Decision::Cancelled;
        for entry in self.entries.iter_mut().flatten() {
            if let Some(owner) = entry.owner.take() {
                let mut state = entry.disk.state.cleanup();
                if state.install.as_ref().is_some_and(|plan| {
                    plan.owner == owner && core::ptr::eq(&*plan.process, &*self.caller)
                }) {
                    state.install = None;
                    entry.disk.installing.store(false, Ordering::Release);
                }
            }
        }
    }

    pub(super) fn bind(&mut self, open: &InstallOpen, draft: &Draft) -> Result<Prepared, i64> {
        let entry = self.entry(open.disk)?;
        if entry.owner.is_some() || !entry.draft.matches(draft) {
            return Err(STALE);
        }
        entry.prepared.take().ok_or(STALE)
    }

    pub(super) fn attached(&mut self, open: &InstallOpen) {
        self.entry(open.disk).expect("approved disk").owner = Some(open.owner());
    }

    /// The caller holds the review gate and has not yet acquired any disk
    /// gate. All participants must survive before admission of a write.
    pub(super) fn validate(&mut self, write: bool) -> Result<(), i64> {
        if !self.live() {
            return Err(CANCELLED);
        }
        for entry in self.entries.iter().flatten() {
            let owner = entry.owner.ok_or(-16)?;
            let state = entry.disk.state.lock().map_err(filesystem::errno)?;
            let plan = state
                .install
                .as_ref()
                .filter(|plan| plan.owner == owner && core::ptr::eq(&*plan.process, &*self.caller))
                .ok_or(STALE)?;
            if plan.failed || plan.revision != state.revision {
                return Err(STALE);
            }
            if write && plan.roles[RETAINED_DATA].is_some() && !plan.retained_checked {
                return Err(-13);
            }
            if !self.writes_started {
                super::verify_current_gpt(entry.disk, &state)?;
            }
        }
        if !self.live() {
            return Err(CANCELLED);
        }
        self.writes_started |= write;
        Ok(())
    }
}

pub(in crate::block::admin) fn gate(task: &Task) -> Result<Guard<'static, Option<Review>>, i64> {
    let mut slot = REVIEW.lock().map_err(filesystem::errno)?;
    let review = slot.as_mut().ok_or(-13)?;
    if !review.caller(task) || review.decision != Decision::Accepted {
        return Err(-13);
    }
    if !review.live() {
        review.invalidate();
        return Err(CANCELLED);
    }
    Ok(slot)
}

pub(super) fn release_for(process: &Life) {
    let mut slot = REVIEW.cleanup();
    if slot
        .as_ref()
        .is_some_and(|review| core::ptr::eq(&*review.caller, process))
        && let Some(mut review) = slot.take()
    {
        review.invalidate();
    }
}

pub(super) fn close(open: &InstallOpen, process: &Life) {
    let mut slot = REVIEW.cleanup();
    if let Some(review) = slot
        .as_mut()
        .filter(|review| core::ptr::eq(&*review.caller, process))
        && review
            .entry(open.disk)
            .is_ok_and(|entry| entry.owner == Some(open.owner()))
    {
        review.invalidate();
    }
}

#[inline(never)]
fn submit(task: &Task, address: u64, reserved: u64) -> Result<u64, i64> {
    if reserved != 0 {
        return Err(-22);
    }
    if !task.space.installer_review || task.space.principal.is_none() {
        return Err(-13);
    }
    let session = task
        .space
        .login
        .as_ref()
        .filter(|session| session.signed_in())
        .ok_or(-13)?;
    filesystem::live(task)?;
    let [_, _, _, mode, count, entries] = filesystem::descriptor::<6>(task, address, 0)?;
    if !matches!(count, 1 | 2) || mode > 1 {
        return Err(-22);
    }
    let mut disks: [Option<Owned<Entry>>; 2] = [None, None];
    let mut roles = [0; 4];
    let mut slot = REVIEW.lock().map_err(filesystem::errno)?;
    if let Some(current) = slot.as_mut() {
        if current.live() && !current.expired() && current.decision != Decision::Cancelled {
            return Err(-16);
        }
        current.invalidate();
        *slot = None;
    }
    for i in 0..count {
        let address = entries.checked_add(i * 48).ok_or(-14)?;
        let [_, _, _, handle, revision, plan] = filesystem::descriptor::<6>(task, address, 0)?;
        let object = crate::threads::lookup(&task.space, handle, 6, filesystem::CONTROL)?;
        let file = object.fs.as_ref().ok_or(-95)?;
        let disk = file.install.as_ref().ok_or(-22)?.disk;
        if disks
            .iter()
            .flatten()
            .any(|entry| core::ptr::eq(disk, entry.disk))
        {
            return Err(-22);
        }
        let draft = Draft::capture(
            task,
            &Request {
                revision,
                cursor: 0,
                buffer: plan,
                length: 72,
            },
        )?;
        let state = disk.state.lock().map_err(filesystem::errno)?;
        if disk.in_use(&state, None) || state.install.is_some() {
            return Err(-16);
        }
        let prepared = draft.prepare(disk, &state)?;
        for (sum, part) in roles.iter_mut().zip(prepared.roles) {
            *sum += usize::from(part.is_some());
        }
        disks[i as usize] = Some(
            Owned::new(Entry {
                disk,
                draft,
                prepared: Some(prepared),
                owner: None,
            })
            .map_err(|_| -12)?,
        );
    }
    if roles[0] != 1 || roles[1] != 1 || roles[2] + roles[3] != 1 || (mode == 1 && roles[3] != 1) {
        return Err(-22);
    }
    if !session.active() {
        return Err(CANCELLED);
    }
    let id = IDS
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
            id.checked_add(1).filter(|id| *id <= i64::MAX as u64)
        })
        .map_err(|_| -75)?;
    *slot = Some(Review {
        id,
        session: session.clone(),
        caller: task.space.life.clone(),
        decision: Decision::Pending,
        deadline: crate::clock::monotonic_ns()
            .map_err(|_| -5)?
            .saturating_add(REVIEW_TIMEOUT),
        writes_started: false,
        entries: disks,
    });
    task.space
        .installation_reserved
        .store(true, Ordering::Release);
    Ok(id)
}

pub(crate) fn control(task: &Task, op: u64, a: u64, b: u64) -> Result<u64, i64> {
    if op == SUBMIT {
        return submit(task, a, b);
    }
    if !matches!((op, b), (CONFIRM, 1) | (ABORT, 0)) {
        return Err(-22);
    }
    if !task.space.installer_review {
        return Err(-13);
    }
    let mut slot = REVIEW.lock().map_err(filesystem::errno)?;
    let review = slot.as_mut().ok_or(STALE)?;
    if !review.caller(task) {
        return Err(-13);
    }
    if review.id != a {
        return Err(STALE);
    }
    if !review.live() || review.expired() {
        review.invalidate();
        *slot = None;
        return Err(CANCELLED);
    }
    if op == CONFIRM {
        if review.decision != Decision::Pending {
            return Err(STALE);
        }
        review.decision = Decision::Accepted;
    } else {
        review.invalidate();
        *slot = None;
    }
    Ok(0)
}
