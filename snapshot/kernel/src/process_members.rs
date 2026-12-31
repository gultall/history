//! Intrusive process membership. Console jobs and client-owned delegations
//! use separate links so membership in one domain never alters the other.
use crate::{shared::Shared, threads::Process};
use core::{cell::UnsafeCell, mem, ptr};

#[derive(Default)]
struct Links {
    previous: *mut Process,
    next: *mut Process,
}

#[derive(Default)]
pub(crate) struct Membership(UnsafeCell<Links>);

pub(crate) struct Members<const DELEGATED: bool> {
    head: *mut Process,
    tail: *mut Process,
    len: u64,
}

// SAFETY: the list owns one Shared pin per entry. The open domain lock owns its
// links. Once detached, only the destination queue or private owner uses them.
unsafe impl<const DELEGATED: bool> Send for Members<DELEGATED> {}

impl<const DELEGATED: bool> Members<DELEGATED> {
    pub const fn new() -> Self {
        Self {
            head: ptr::null_mut(),
            tail: ptr::null_mut(),
            len: 0,
        }
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    fn links(process: &Process) -> *mut Links {
        if DELEGATED {
            process.delegation_links.0.get()
        } else {
            process.job_links.0.get()
        }
    }

    /// # Safety
    /// The caller owns an unpublished process and holds the matching domain lock.
    /// Its membership links must be unused until this admission.
    pub unsafe fn link(&mut self, process: &Shared<Process>) {
        let pointer = process.as_ptr();
        mem::forget(process.clone());
        // SAFETY: runnable publication links this process exactly once, under
        // its domain lock. Existing entries and the new pin have stable addresses.
        unsafe {
            let links = &mut *Self::links(process);
            links.previous = self.tail;
            links.next = ptr::null_mut();
            if let Some(last) = self.tail.as_ref() {
                (*Self::links(last)).next = pointer;
            } else {
                self.head = pointer;
            }
        }
        self.tail = pointer;
        self.len += 1;
    }

    /// # Safety
    /// These links are owned by this domain or have never been linked.
    pub unsafe fn remove(&mut self, process: &Process) -> Option<Shared<Process>> {
        // SAFETY: caller holds the open domain or detached queue exclusively. A
        // privately prepared process may retire on spawn rollback without a
        // list pin. Otherwise its links name retained neighbors on this list.
        unsafe {
            let links = &mut *Self::links(process);
            if let Some(previous) = links.previous.as_ref() {
                (*Self::links(previous)).next = links.next;
            } else if ptr::eq(self.head, process) {
                self.head = links.next;
            } else {
                return None;
            }
            if let Some(next) = links.next.as_ref() {
                (*Self::links(next)).previous = links.previous;
            } else {
                self.tail = links.previous;
            }
            *links = Links::default();
            self.len -= 1;
            Some(Shared::from_ptr(ptr::from_ref(process).cast_mut()))
        }
    }

    /// Transfer a complete closed domain into the worker FIFO without walking it.
    pub fn append(&mut self, batch: Self) {
        if batch.len == 0 {
            return;
        }
        // SAFETY: exclusive ownership of both chains pins the adjacent entries.
        unsafe {
            if let Some(tail) = self.tail.as_ref() {
                (*Self::links(tail)).next = batch.head;
                (*Self::links(&*batch.head)).previous = self.tail;
            } else {
                self.head = batch.head;
            }
        }
        self.tail = batch.tail;
        self.len += batch.len;
    }

    pub fn pop(&mut self) -> Option<Shared<Process>> {
        // SAFETY: exclusive list ownership pins the head through removal.
        let first = unsafe { self.head.as_ref() }?;
        // SAFETY: head belongs to this exclusive list.
        unsafe { self.remove(first) }
    }
}
