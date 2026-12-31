//! Byte endpoints and flat capability directories. Condition guards never span
//! allocation, user copies, reference destruction, sleeping locks or run queues.
use crate::{
    arch,
    memory::{self, kernel_va},
    shared::Shared,
    sync::{Guard, Lock},
    task::{self, Task, WakeBatch},
    threads::{self, Object, Process, WaitQueue},
};
use core::{
    cell::UnsafeCell,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU64, Ordering},
};
use gultall_core::Error;
pub const ENDPOINT: u8 = 4;
pub const DIRECTORY: u8 = 5;
const RECEIVE: u64 = 2;
fn errno(e: Error) -> i64 {
    if e == Error::Exhausted { -12 } else { -22 }
}
fn cancelled(t: &Task) -> bool {
    t.space.terminating.load(Ordering::Acquire)
}

/// CPU ownership only for actual IRQ-masked guard lifetimes. VM ownership lives
/// on Task, so migration while holding a sleeping guard remains correctly tracked.
fn vm_order_valid() -> bool {
    if !arch::START.load(Ordering::Acquire) {
        return true;
    }
    let flags = arch::disable();
    let valid = arch::cpu().ipc_conditions.load(Ordering::Relaxed) == 0;
    arch::restore(flags);
    valid
}
pub fn assert_vm_order() {
    assert!(vm_order_valid(), "condition -> VM inversion");
}
pub(crate) struct Condition<T> {
    inner: Lock<T>,
    endpoint: bool,
}
pub(crate) struct ConditionGuard<'a, T>(Guard<'a, T>);
impl<T> Condition<T> {
    pub(crate) fn new(t: T, endpoint: bool) -> Self {
        Self {
            inner: Lock::new(t),
            endpoint,
        }
    }
    pub(crate) fn lock(&self) -> ConditionGuard<'_, T> {
        if !self.endpoint {
            let p = task::current();
            if !p.is_null() {
                // SAFETY: current continuation is pinned even across migration.
                let depth = unsafe { (*p).vm_owned.load(Ordering::Relaxed) };
                assert_eq!(depth, 0, "VM -> object condition inversion");
            }
        }
        let guard = self.inner.lock();
        assert_eq!(
            arch::cpu().ipc_conditions.fetch_add(1, Ordering::Relaxed),
            0,
            "nested object conditions"
        );
        ConditionGuard(guard)
    }
}
impl<T> Deref for ConditionGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T> DerefMut for ConditionGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
impl<T> Drop for ConditionGuard<'_, T> {
    fn drop(&mut self) {
        assert_eq!(
            arch::cpu().ipc_conditions.fetch_sub(1, Ordering::Relaxed),
            1
        );
    }
}
// Page lists avoid contiguous physical allocation and arbitrary capacity ceilings.
const PAGE_BYTES: usize = gultall_core::PAGE as usize;
const CHUNK: usize = PAGE_BYTES - core::mem::size_of::<*mut Page>();
#[repr(C)]
struct Page {
    next: *mut Page,
    bytes: [u8; CHUNK],
}
struct Bytes {
    backing: BytesBacking,
    len: u64,
    sensitive: bool,
}
enum BytesBacking {
    Contiguous(crate::heap::Allocation),
    Pages(*mut Page),
}
// SAFETY: list topology is immutable after construction; payload access is either
// private staging or protected by the endpoint's exclusive slot reservation.
unsafe impl Send for Bytes {}
impl Bytes {
    fn new(len: u64, sensitive: bool) -> Result<Self, i64> {
        if len <= PAGE_BYTES as u64 {
            return Ok(Self {
                backing: BytesBacking::Contiguous(
                    crate::heap::Allocation::new(len as usize, 1).map_err(errno)?,
                ),
                len,
                sensitive,
            });
        }
        let mut b = Self {
            backing: BytesBacking::Pages(core::ptr::null_mut()),
            len,
            sensitive: false,
        };
        let BytesBacking::Pages(ref mut first) = b.backing else {
            unreachable!();
        };
        let mut link = first as *mut *mut Page;
        let mut left = len;
        while left != 0 {
            let f = kernel_va::Page::alloc().map_err(errno)?;
            let p = f.ptr::<Page>();
            // SAFETY: zeroed private frame; link points into owned list or b.
            unsafe {
                (*p).next = core::ptr::null_mut();
                *link = p;
                link = &mut (*p).next;
            }
            f.into_raw();
            left = left.saturating_sub(CHUNK as u64);
        }
        Ok(b)
    }
    /// Both backing kinds yield the same chunk boundaries, so independent
    /// storage owners can copy a short message into a larger reserved slot.
    /// Callers must pin the owner and reserve exclusive access before writing.
    fn chunks(&self, len: u64) -> impl Iterator<Item = (*mut u8, usize, u64)> + '_ {
        assert!(len <= self.len);
        let mut page = match self.backing {
            BytesBacking::Contiguous(_) => core::ptr::null_mut(),
            BytesBacking::Pages(first) => first,
        };
        let mut offset = 0;
        core::iter::from_fn(move || {
            if offset == len {
                return None;
            }
            let n = (len - offset).min(CHUNK as u64) as usize;
            // SAFETY: validated length fits owned storage. The page list is
            // immutable, and this only computes payload addresses.
            let ptr = unsafe {
                match &self.backing {
                    BytesBacking::Contiguous(storage) => {
                        storage.as_ptr().cast_mut().add(offset as usize)
                    }
                    BytesBacking::Pages(_) => {
                        let ptr = core::ptr::addr_of_mut!((*page).bytes).cast();
                        page = (*page).next;
                        ptr
                    }
                }
            };
            let chunk = (ptr, n, offset);
            offset += n as u64;
            Some(chunk)
        })
    }
    fn source(t: &Task, address: u64, len: u64, sensitive: bool) -> Result<Self, i64> {
        if len != 0 {
            gultall_core::user_range(address, len).map_err(|_| -14)?;
        }
        let b = Self::new(len, sensitive)?;
        for (p, n, off) in b.chunks(len) {
            if cancelled(t) {
                return Err(-125);
            }
            // SAFETY: private staging storage, current process pinned by call.
            unsafe {
                t.space
                    .copy_user(address + off, core::slice::from_raw_parts_mut(p, n))
                    .map_err(|_| -14)
            }?;
        }
        Ok(b)
    }

    /// The caller must have exclusive ownership of the payload, either by
    /// holding the sole reference or by holding its slot reservation.
    unsafe fn erase(&self, len: u64) {
        if self.sensitive {
            for (bytes, count, _) in self.chunks(len) {
                for offset in 0..count {
                    // SAFETY: bounded by the live, exclusively reserved payload.
                    unsafe { bytes.add(offset).write_volatile(0) };
                }
            }
        }
    }
}
impl Drop for Bytes {
    fn drop(&mut self) {
        // SAFETY: destruction exclusively owns these bytes.
        unsafe { self.erase(self.len) };
        let BytesBacking::Pages(ref mut first) = self.backing else {
            return;
        };
        while !first.is_null() {
            // SAFETY: unique final owner; detach before freeing preemptibly.
            unsafe {
                let p = *first;
                *first = (*p).next;
                drop(kernel_va::Page::from_raw(p as u64));
            }
        }
    }
}
#[repr(C)]
struct Slot {
    storage: Option<crate::heap::Allocation>,
    next: *mut Slot,
    bytes: Bytes,
    len: u64,
    batch: Option<Shared<threads::Batch>>,
    sender: crate::login::SenderWire,
}
const CLOSED: u64 = 1 << 63;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Authentication {
    None,
    Bootstrap,
    Runas,
}

pub struct Endpoint {
    authority: AtomicU64,
    maximum: u64,
    slots: u64,
    attachments: u64,
    sensitive: bool,
    authentication: Authentication,
    policy: EndpointPolicy,
    graph: UnsafeCell<*mut threads::Batch>,
    retire_next: UnsafeCell<*mut Endpoint>,
    state: Condition<Queue>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndpointPolicy {
    Ordinary,
    LocalReceive,
    RequireLocalReply,
}
struct Queue {
    head: *mut Slot,
    tail: *mut Slot,
    count: u64,
    producing: bool,
    consuming: bool,
    wait: WaitQueue,
}
// SAFETY: all queue state is under its endpoint condition lock.
unsafe impl Send for Queue {}
impl Endpoint {
    fn extended(slots: u64, maximum: u64, attachments: u64) -> Result<Shared<Self>, i64> {
        Self::with_storage(slots, maximum, attachments, false, Authentication::None)
    }

    fn with_storage(
        slots: u64,
        maximum: u64,
        attachments: u64,
        sensitive: bool,
        authentication: Authentication,
    ) -> Result<Shared<Self>, i64> {
        Self::with_policy(
            slots,
            maximum,
            attachments,
            sensitive,
            authentication,
            EndpointPolicy::Ordinary,
        )
    }

    fn with_policy(
        slots: u64,
        maximum: u64,
        attachments: u64,
        sensitive: bool,
        authentication: Authentication,
        policy: EndpointPolicy,
    ) -> Result<Shared<Self>, i64> {
        if attachments > (isize::MAX as u64 / 4096) {
            return Err(-22);
        }
        if slots == 0
            || maximum == 0
            || maximum > i64::MAX as u64
            || (sensitive && maximum > PAGE_BYTES as u64)
        {
            return Err(-22);
        }
        // Reject impossible total backing sizes without walking/allocating them.
        slots
            .checked_mul(maximum.checked_add(CHUNK as u64 - 1).ok_or(-22)? / CHUNK as u64)
            .and_then(|n| n.checked_add(slots))
            .and_then(|n| n.checked_mul(4096))
            .filter(|&n| n <= isize::MAX as u64)
            .ok_or(-22)?;
        let mut first = core::ptr::null_mut();
        let mut last: *mut Slot = core::ptr::null_mut();
        let mut endpoint = Self {
            authority: AtomicU64::new(0),
            maximum,
            slots: 0,
            attachments,
            sensitive,
            authentication,
            policy,
            graph: UnsafeCell::new(core::ptr::null_mut()),
            retire_next: UnsafeCell::new(core::ptr::null_mut()),
            state: Condition::new(
                Queue {
                    head: first,
                    tail: first,
                    count: 0,
                    producing: false,
                    consuming: false,
                    wait: WaitQueue::new(),
                },
                true,
            ),
        };
        for _ in 0..slots {
            let bytes = Bytes::new(maximum, sensitive)?;
            let mut storage =
                crate::heap::Allocation::with_layout(core::alloc::Layout::new::<Slot>())
                    .map_err(errno)?;
            let p = storage.as_mut_ptr().cast::<Slot>();
            // SAFETY: constructor exclusively owns ring; partial ring stays valid.
            unsafe {
                if first.is_null() {
                    first = p;
                }
                p.write(Slot {
                    storage: Some(storage),
                    next: first,
                    bytes,
                    len: 0,
                    batch: None,
                    sender: crate::login::SenderWire::default(),
                });
                if !last.is_null() {
                    (*last).next = p;
                }
            }
            last = p;
            endpoint.slots += 1;
            let q = endpoint.state.inner.get_mut();
            q.head = first;
            q.tail = first;
        }
        if attachments == 0 {
            Shared::new(endpoint).map_err(errno)
        } else {
            Shared::new_retiring(endpoint, attachments::retire).map_err(errno)
        }
    }
    fn closed(&self) -> bool {
        self.authority.load(Ordering::Acquire) & CLOSED != 0
    }
    #[cfg(feature = "qualification")]
    fn receivers(&self) -> u64 {
        self.authority.load(Ordering::Acquire) & !CLOSED
    }
    fn shutdown(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let q = self.state.lock();
        self.authority.fetch_or(CLOSED, Ordering::AcqRel);
        q.wait.wake_each(&mut wakes);
        drop(q);
        wakes.publish();
        arch::restore(flags);
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        assert!(self.graph.get_mut().is_null());
        let q = self.state.inner.get_mut();
        assert!(!q.producing && !q.consuming && q.wait.front().is_null());
        for _ in 0..self.slots {
            // SAFETY: final reference; reservations and waiting calls pin endpoint.
            unsafe {
                let p = q.head;
                q.head = (*p).next;
                let storage = (*p).storage.take().expect("live slot backing");
                core::ptr::drop_in_place(p);
                drop(storage);
            }
        }
    }
}
pub enum Kind {
    Endpoint(Shared<Endpoint>),
    Directory(Shared<Directory>),
}
/// An installed RECEIVE authority. Acquisition is the installation linearization
/// point, after all fallible handle backing/identity work. Table linking is infallible.
pub struct ReceiveGrant {
    endpoint: Shared<Endpoint>,
    active: bool,
    terminal: bool,
}
pub fn handle_acquire(object: &Object, rights: u64) -> Result<Option<ReceiveGrant>, i64> {
    if rights & RECEIVE != 0
        && let Some(Kind::Endpoint(e)) = &object.ipc
    {
        let mut old = e.authority.load(Ordering::Acquire);
        loop {
            if old & CLOSED != 0 {
                return Err(-32);
            }
            if old == CLOSED - 1 {
                return Err(-12);
            }
            match e.authority.compare_exchange_weak(
                old,
                old + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Ok(Some(ReceiveGrant {
                        endpoint: e.clone(),
                        active: true,
                        terminal: false,
                    }));
                }
                Err(now) => old = now,
            }
        }
    }
    Ok(None)
}
impl ReceiveGrant {
    /// Table lock may be held. This lock-free authority transaction must precede
    /// table detach: a stale-handle observation cannot precede terminal closure.
    /// It claims no wakes and never acquires an endpoint/VM lock or drops a pin.
    pub fn detach(&mut self) {
        if !self.active {
            return;
        }
        let mut old = self.endpoint.authority.load(Ordering::Acquire);
        loop {
            let count = old & !CLOSED;
            assert!(count > 0);
            let next = if count == 1 { CLOSED } else { old - 1 };
            match self.endpoint.authority.compare_exchange_weak(
                old,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.active = false;
                    self.terminal = count == 1;
                    return;
                }
                Err(now) => old = now,
            }
        }
    }
}
impl Drop for ReceiveGrant {
    fn drop(&mut self) {
        // Process destruction is already exclusive; ordinary close detaches
        // under the table lock and reaches this wake path only after unlocking.
        self.detach();
        if self.terminal {
            self.endpoint.shutdown();
        }
    }
}
#[cfg(feature = "qualification")]
pub(crate) fn test_receivers(o: &Object) -> u64 {
    endpoint(o).receivers()
}
fn endpoint(o: &Object) -> &Endpoint {
    match o.ipc.as_ref().unwrap() {
        Kind::Endpoint(e) => e,
        _ => unreachable!(),
    }
}

/// A runas request endpoint is the only scoped object usable by the
/// separate broker. Bootstrap init creates it and installs RECEIVE at spawn.
pub(crate) fn is_runas_endpoint(o: &Object) -> bool {
    matches!(&o.ipc, Some(Kind::Endpoint(endpoint)) if endpoint.authentication == Authentication::Runas)
}

pub(crate) fn local_receive(o: &Object) -> bool {
    matches!(&o.ipc, Some(Kind::Endpoint(e)) if e.policy == EndpointPolicy::LocalReceive)
}

pub(crate) fn requires_local_reply(o: &Object) -> bool {
    matches!(&o.ipc, Some(Kind::Endpoint(e)) if e.policy == EndpointPolicy::RequireLocalReply)
}
/// A client provides ordinary nonsensitive IPC storage for its counted
/// command. Neither a sensitive endpoint nor a service endpoint is a carrier.
pub(crate) fn is_runas_payload(o: &Object) -> bool {
    matches!(&o.ipc, Some(Kind::Endpoint(e)) if !e.sensitive
        && e.authentication == Authentication::None && e.attachments == 0)
}

pub(crate) fn runas_payload_size(task: &Task, handle: u64) -> Result<u64, i64> {
    let object = threads::lookup_runas_payload(&task.space, handle)?;
    let endpoint = endpoint(&object);
    let queue = endpoint.state.lock();
    if queue.count == 0 || queue.consuming {
        return Err(-11);
    }
    // SAFETY: the endpoint lock pins the queued head and its length.
    Ok(unsafe { (*queue.head).len })
}
fn send(t: &Task, e: &Endpoint, address: u64, len: u64) -> Result<u64, i64> {
    if len > e.maximum {
        return Err(-90);
    }
    let staging = Bytes::source(t, address, len, e.sensitive)?;
    send_prepared(t, e, &staging, len, None)
}
fn send_prepared(
    t: &Task,
    e: &Endpoint,
    staging: &Bytes,
    len: u64,
    batch: Option<&Shared<threads::Batch>>,
) -> Result<u64, i64> {
    let sender = if e.authentication != Authentication::None {
        crate::login::message_sender(t)
    } else {
        crate::login::SenderWire::default()
    };
    let slot = {
        let mut q = e.state.lock();
        if e.closed() {
            return Err(-32);
        }
        if q.producing || q.count == e.slots {
            return Err(-11);
        }
        q.producing = true;
        q.tail
    };
    #[cfg(feature = "qualification")]
    tests::checkpoint(t, 1);
    // No fallible allocation, VM lock, user access or peer dependency after reserve.
    // SAFETY: exclusive tail reservation owns its payload through finalization.
    let result = unsafe {
        staging
            .chunks(len)
            .zip((*slot).bytes.chunks(len))
            .try_for_each(|((src, n, _), (dst, _, _))| {
                if cancelled(t) {
                    return Err(-125);
                }
                core::ptr::copy_nonoverlapping(src, dst, n);
                #[cfg(feature = "qualification")]
                tests::checkpoint(t, 6);
                Ok(())
            })
    };
    let flags = arch::disable();
    let mut wakes = WakeBatch::new();
    let mut q = e.state.lock();
    assert!(q.producing && q.tail == slot);
    q.producing = false;
    let result = if e.closed() {
        Err(-32)
    } else if cancelled(t) {
        Err(-125)
    } else {
        result
    };
    if result.is_ok() {
        // SAFETY: reservation owns slot and condition lock publishes its bytes.
        unsafe {
            (*slot).len = len;
            (*slot).sender = sender;
            if let Some(batch) = batch {
                attachments::graph_link(e, batch);
                (*slot).batch = Some(batch.clone());
            }
            q.tail = (*slot).next;
        }
        q.count += 1;
        if !q.wait.front().is_null() {
            wakes.wake(q.wait.front());
        }
    } else {
        // SAFETY: still the unpublished tail under the condition lock.
        unsafe { (*slot).bytes.erase(len) };
    }
    drop(q);
    wakes.publish();
    arch::restore(flags);
    result.map(|()| len)
}
fn receive(t: &Task, e: &Endpoint, address: u64, capacity: u64) -> Result<u64, i64> {
    receive_inner(t, e, address, capacity, None)
}
fn receive_inner(
    t: &Task,
    e: &Endpoint,
    address: u64,
    capacity: u64,
    output: Option<attachments::Output>,
) -> Result<u64, i64> {
    if output.is_none() && capacity < e.maximum {
        return Err(-90);
    }
    if capacity != 0 {
        gultall_core::user_range(address, capacity).map_err(|_| -14)?;
    }
    let p = t as *const Task as *mut Task;
    let mut registered = false;
    loop {
        #[cfg(feature = "qualification")]
        tests::checkpoint(t, 4);
        #[cfg(feature = "qualification")]
        if registered {
            tests::checkpoint(t, 11);
        }
        // VM ownership comes before a head reservation and is released before park.
        // Retained FIFO admission uses protocol links; VM/GRAPH contention uses
        // the distinct internal-lock lane, preserving this receiver's position.
        let vm = t.space.resident();
        // Pin the observed control block to prevent ABA while waiting for GRAPH.
        // Byte-only heads never participate in the retention graph transaction.
        let observed = if output.is_some() && vm.is_ok() {
            let q = e.state.lock();
            if q.count != 0 && !q.consuming {
                // SAFETY: endpoint lock pins the queued slot and batch reference.
                unsafe { (*q.head).batch.clone() }
            } else {
                None
            }
        } else {
            None
        };
        let graph = if observed.is_some() {
            Some(attachments::GRAPH.lock())
        } else {
            None
        };
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut q = e.state.lock();
        if cancelled(t) || vm.is_err() || graph.as_ref().is_some_and(Result::is_err) {
            if registered {
                q.wait.remove(p);
            }
            if !q.wait.front().is_null() {
                wakes.wake(q.wait.front());
            }
            drop(q);
            wakes.publish();
            arch::restore(flags);
            drop(graph);
            drop(vm);
            return Err(-125);
        }
        let eligible = q.wait.front().is_null() || q.wait.front() == p;
        if q.count > 0 && !q.consuming && eligible {
            if output.is_some() {
                // SAFETY: endpoint condition pins current head metadata. An owned
                // observed reference prevents allocator reuse of its identity.
                let current = unsafe { (*q.head).batch.as_ref().map(Shared::as_ptr) };
                if current != observed.as_ref().map(Shared::as_ptr) {
                    drop(q);
                    arch::restore(flags);
                    drop(graph);
                    drop(vm);
                    drop(observed);
                    continue;
                }
            }
            if registered {
                q.wait.remove(p);
            }
            // SAFETY: the endpoint condition pins the current head metadata.
            let slot = q.head;
            // SAFETY: condition protects the queued batch and immutable count.
            let (len, count) = unsafe {
                (
                    (*slot).len,
                    (*slot).batch.as_ref().map_or(0, |b| (*b.data.get()).count),
                )
            };
            if capacity < len || output.map_or(count != 0, |o| o.capacity < count) {
                if registered {
                    q.wait.remove(p);
                }
                if !q.wait.front().is_null() {
                    wakes.wake(q.wait.front());
                }
                drop(q);
                wakes.publish();
                arch::restore(flags);
                return Err(-90);
            }
            q.consuming = true;
            #[cfg(feature = "qualification")]
            tests::served(t);
            let slot = q.head;
            // SAFETY: head condition and reservation pin record/length.
            let len = unsafe { (*slot).len };
            drop(q);
            arch::restore(flags);
            let vm = vm.unwrap();
            #[cfg(feature = "qualification")]
            tests::checkpoint(t, 2);
            // SAFETY: reservation pins slot; continuation retains a distinct batch
            // reference through postpublication bookkeeping, never entry access.
            let batch = unsafe { (*slot).batch.clone() };
            let mut pending = false;
            #[cfg(feature = "qualification")]
            let mut publication = (0, 0);
            let copied = (|| {
                if let Some(o) = output {
                    o.validate(&vm, address, capacity)?;
                }
                if let Some(b) = &batch {
                    b.prepare_ids(&t.space)?;
                    threads::Batch::link(b, &t.space);
                    pending = true;
                    #[cfg(feature = "qualification")]
                    {
                        // SAFETY: receive exclusively owns pending entry contents.
                        publication = unsafe { ((*b.data.get()).first_id, (*b.data.get()).count) };
                        attachment_tests::checkpoint(t, 1, publication.0, publication.1);
                    }
                }
                // SAFETY: exclusive head reservation; no sender can reuse storage.
                unsafe {
                    for (src, n, off) in (*slot).bytes.chunks(len) {
                        if cancelled(t) {
                            return Err(-125);
                        }
                        vm.write(address + off, core::slice::from_raw_parts(src, n))
                            .map_err(|_| -14)?;
                        #[cfg(feature = "qualification")]
                        tests::checkpoint(t, 7);
                    }
                }
                if let Some(o) = output {
                    // SAFETY: head reservation pins this immutable sender
                    // snapshot until delivery commits or is rolled back.
                    let sender = unsafe { (*slot).sender };
                    o.copy(&vm, batch.as_ref(), len, sender)?;
                }
                #[cfg(feature = "qualification")]
                attachment_tests::checkpoint(t, 2, publication.0, publication.1);
                Ok(())
            })();
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut q = e.state.lock();
            assert!(q.consuming && q.head == slot);
            q.consuming = false;
            let copied = if cancelled(t) { Err(-125) } else { copied };
            let mut slot_batch = None;
            if copied.is_ok() {
                q.count -= 1;
                // SAFETY: completed copy commits removal before slot reuse.
                unsafe {
                    (*slot).bytes.erase(len);
                    q.head = (*slot).next;
                    if let Some(b) = &batch {
                        attachments::graph_unlink(e, b);
                        slot_batch = (*slot).batch.take();
                        // Delivery linearization: all initialized entries appear
                        // together. No entry access or fallible action follows.
                        b.state.store(threads::COMMITTED, Ordering::Release);
                    }
                }
            }
            if !q.wait.front().is_null() {
                wakes.wake(q.wait.front());
            }
            drop(q);
            wakes.publish();
            arch::restore(flags);
            #[cfg(feature = "qualification")]
            if copied.is_ok() {
                attachment_tests::checkpoint(t, 3, publication.0, publication.1);
            }
            if copied.is_err() && pending {
                threads::Batch::rollback(batch.as_ref().unwrap(), &t.space);
            }
            drop(graph);
            drop(vm);
            drop(slot_batch);
            drop(batch);
            drop(observed);
            #[cfg(feature = "qualification")]
            tests::checkpoint(t, 3);
            return copied.map(|()| len);
        }
        if e.closed() && q.count == 0 {
            if registered {
                q.wait.remove(p);
            }
            drop(q);
            arch::restore(flags);
            drop(graph);
            drop(vm);
            return Err(-32);
        }
        if output.is_some_and(|options| options.nonblocking) {
            drop(q);
            arch::restore(flags);
            drop(graph);
            drop(vm);
            drop(observed);
            return Err(-11);
        }
        // Drop VM before registration; recheck the condition to close this window.
        drop(q);
        arch::restore(flags);
        drop(graph);
        drop(vm);
        drop(observed);
        #[cfg(feature = "qualification")]
        tests::checkpoint(t, 9);
        let flags = arch::disable();
        let mut q = e.state.lock();
        if cancelled(t)
            || (q.count > 0 && !q.consuming && (q.wait.front().is_null() || q.wait.front() == p))
            || (e.closed() && q.count == 0)
        {
            drop(q);
            arch::restore(flags);
            continue;
        }
        task::prepare_park(p);
        if !registered {
            q.wait.push(p);
            #[cfg(feature = "qualification")]
            tests::registered(t);
            registered = true;
        }
        drop(q);
        #[cfg(feature = "qualification")]
        tests::parking(t);
        task::park_job_boundary(flags);
    }
}

pub struct Directory {
    state: Condition<Names>,
}
struct Names {
    entries: *mut Entry,
    revision: u64,
    closed: bool,
    wait: WaitQueue,
}
#[repr(C)]
struct Entry {
    next: UnsafeCell<*mut Entry>,
    name: Bytes,
    object: Shared<Object>,
    rights: u64,
}
/// Handle-owned provenance, never stored on an endpoint or directory entry.
/// Directory -> Entry -> Endpoint has no back-reference; handle pins introduce
/// no reference cycle. Unlink authority is independent of endpoint rights.
#[derive(Clone)]
pub struct Binding {
    directory: Shared<Directory>,
    entry: Shared<Entry>,
    unlink: bool,
}
impl Binding {
    pub fn can_unlink(&self) -> bool {
        self.unlink
    }
    fn remove(&self) -> Result<u64, i64> {
        let mut s = self.directory.state.lock();
        if s.closed {
            return Err(-125);
        }
        let p = self.entry.as_ptr();
        // SAFETY: condition protects membership/links; this binding pins p even
        // after detach. Pointer identity cannot be reused while this pin exists.
        let detached = unsafe {
            let mut link = &mut s.entries as *mut *mut Entry;
            while !(*link).is_null() && *link != p {
                link = (**link).next.get();
            }
            if (*link).is_null() {
                return Err(-2);
            }
            *link = self.entry.next.get().read();
            Shared::from_ptr(p)
        };
        // Once saturated, no new publications are permitted. Finds use pinned
        // membership checks in that state; deletions must still make progress.
        s.revision = s.revision.saturating_add(1);
        drop(s);
        drop(detached);
        Ok(0)
    }
}
// SAFETY: directory condition lock protects list and waiter links.
unsafe impl Send for Names {}
impl Directory {
    pub(crate) fn new() -> Result<Shared<Self>, i64> {
        Shared::new(Self {
            state: Condition::new(
                Names {
                    entries: core::ptr::null_mut(),
                    revision: 0,
                    closed: false,
                    wait: WaitQueue::new(),
                },
                false,
            ),
        })
        .map_err(errno)
    }
    /// Kernel-owned session teardown. Handles already opened retain their objects.
    pub fn teardown(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut s = self.state.lock();
        s.closed = true;
        s.wait.wake_all(&mut wakes);
        let entries = core::mem::replace(&mut s.entries, core::ptr::null_mut());
        drop(s);
        wakes.publish();
        arch::restore(flags);
        destroy_entries(entries);
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        self.teardown();
    }
}
/// Caller holds the directory condition, which owns one retained list count.
unsafe fn pin_entry(p: *mut Entry) -> Option<Shared<Entry>> {
    if p.is_null() {
        return None;
    }
    // SAFETY: borrow the list's count without consuming it; clone adds a pin.
    let borrowed = core::mem::ManuallyDrop::new(unsafe { Shared::from_ptr(p) });
    Some(Shared::clone(&borrowed))
}
fn destroy_entries(mut p: *mut Entry) {
    while !p.is_null() {
        // SAFETY: detached list owns exactly one count per entry. Comparisons
        // retain their own pins and never follow links after a revision change.
        unsafe {
            let entry = Shared::from_ptr(p);
            p = entry.next.get().read();
            drop(entry);
        }
    }
}
fn directory(o: &Object) -> &Directory {
    match o.ipc.as_ref().unwrap() {
        Kind::Directory(d) => d,
        _ => unreachable!(),
    }
}
fn name(t: &Task, address: u64, len: u64) -> Result<Bytes, i64> {
    if len == 0 {
        return Err(-22);
    }
    let b = Bytes::source(t, address, len, false)?;
    let mut dots = true;
    for (p, n, _) in b.chunks(len) {
        // SAFETY: private copied name storage.
        for &c in unsafe { core::slice::from_raw_parts(p, n) } {
            if !c.is_ascii_alphanumeric() && c != b'_' && c != b'-' && c != b'.' {
                return Err(-22);
            }
            dots &= c == b'.';
        }
    }
    if dots && len <= 2 {
        return Err(-22);
    }
    Ok(b)
}
fn same(a: &Bytes, b: &Bytes) -> bool {
    if a.len != b.len {
        return false;
    }
    a.chunks(a.len)
        .zip(b.chunks(b.len))
        .all(|((p, n, _), (q, _, _))| {
            // SAFETY: immutable names pinned by caller and entry references; no condition is held.
            unsafe { core::slice::from_raw_parts(p, n) == core::slice::from_raw_parts(q, n) }
        })
}
impl Directory {
    /// Comparisons and final pin release are preemptible. A revision change
    /// restarts traversal before following any possibly detached successor.
    /// A matching pin remains valid after unlink, as required by open semantics.
    fn find(&self, t: &Task, name: &Bytes) -> Result<(Option<Shared<Entry>>, u64), i64> {
        'restart: loop {
            let (mut cursor, revision) = {
                let s = self.state.lock();
                if s.closed || cancelled(t) {
                    return Err(-125);
                }
                // SAFETY: condition pins the current list head through retain.
                (unsafe { pin_entry(s.entries) }, s.revision)
            };
            loop {
                let Some(entry) = cursor else {
                    return Ok((None, revision));
                };
                if cancelled(t) {
                    return Err(-125);
                }
                if same(&entry.name, name) {
                    return Ok((Some(entry), revision));
                }
                let next = {
                    let s = self.state.lock();
                    if s.closed {
                        return Err(-125);
                    }
                    if s.revision != revision {
                        continue 'restart;
                    }
                    // Saturation prevents further insertion but permits unlink.
                    // Verify membership before following a successor in that case.
                    if revision == u64::MAX {
                        let mut p = s.entries;
                        // SAFETY: condition pins the list; entry's pin excludes ABA.
                        unsafe {
                            while !p.is_null() && p != entry.as_ptr() {
                                p = (*p).next.get().read();
                            }
                        }
                        if p.is_null() {
                            continue 'restart;
                        }
                    }
                    // SAFETY: unchanged revision (or checked membership at
                    // saturation) pins successor's list count through retain.
                    unsafe { pin_entry(entry.next.get().read()) }
                };
                cursor = next;
                // entry's last pin is released outside the condition.
            }
        }
    }
}
/// Fixed-width descriptors contain u64 words: size/version/flags followed by
/// call-specific fields. Reserved words are checked by each operation.
fn descriptor<const N: usize>(
    t: &Task,
    address: u64,
    allowed: u64,
    resident: bool,
) -> Result<[u64; N], i64> {
    let mut words = [0u64; N];
    // SAFETY: plain integers have no invalid representation; native ABI is LE.
    let bytes = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), N * 8) };
    if resident {
        t.space
            .resident()
            .map_err(|_| -14)?
            .read(address, bytes)
            .map_err(|_| -14)?;
    } else {
        // SAFETY: current process pinned; helper stabilizes mappings.
        unsafe {
            t.space.copy_user(address, bytes).map_err(|_| -14)?;
        }
    }
    if words[0] != N as u64 * 8 || words[1] != 1 {
        return Err(-22);
    }
    if words[2] & !allowed != 0 {
        return Err(-95);
    }
    Ok(words)
}
pub fn syscall(t: &Task, number: u64, a: u64) -> Result<u64, i64> {
    match number {
        17 => {
            let d = descriptor::<5>(t, a, 1, false)?;
            let e = Endpoint::with_storage(d[3], d[4], 0, d[2] == 1, Authentication::None)?;
            let mut o = Object::ipc(ENDPOINT, Kind::Endpoint(e)).map_err(errno)?;
            o.login = t.space.login.clone();
            threads::install_exact(&t.space, o, 7)
        }
        18 => {
            let d = descriptor::<8>(t, a, 0, false)?;
            if d[7] & !7 != 0 {
                return Err(-22);
            }
            let dir = threads::lookup(&t.space, d[3], DIRECTORY, 2)?;
            let b = name(t, d[4], d[5])?;
            let object = threads::lookup_export(&t.space, d[6], d[7])?;
            if object.login.as_deref().is_some_and(|scope| {
                !dir.login
                    .as_deref()
                    .is_some_and(|dir| core::ptr::eq(scope, dir))
            }) {
                return Err(-13);
            }
            let entry = Shared::new(Entry {
                next: UnsafeCell::new(core::ptr::null_mut()),
                name: b,
                object,
                rights: d[7],
            })
            .map_err(errno)?;
            let storage = threads::HandleStorage::new(&t.space)?;
            loop {
                let (found, revision) = directory(&dir).find(t, &entry.name)?;
                if found.is_some() {
                    return Err(-17);
                }
                let next_revision = revision.checked_add(1).ok_or(-12)?;
                let flags = arch::disable();
                let mut wakes = WakeBatch::new();
                let mut s = directory(&dir).state.lock();
                if s.closed {
                    drop(s);
                    arch::restore(flags);
                    return Err(-125);
                }
                if s.revision != revision {
                    drop(s);
                    arch::restore(flags);
                    continue;
                }
                // SAFETY: private entry becomes linked under the directory lock;
                // its retained count belongs to the list until unlink/teardown.
                unsafe {
                    entry.next.get().write(s.entries);
                }
                s.entries = entry.as_ptr();
                core::mem::forget(entry.clone());
                s.revision = next_revision;
                s.wait.wake_all(&mut wakes);
                drop(s);
                wakes.publish();
                arch::restore(flags);
                let object = entry.object.clone();
                let binding = Binding {
                    directory: match dir.ipc.as_ref().unwrap() {
                        Kind::Directory(d) => d.clone(),
                        _ => unreachable!(),
                    },
                    entry,
                    unlink: true,
                };
                // Backing/identity are prepared before publication. A rightless
                // installation cannot fail or acquire RECEIVE authority.
                return Ok(storage
                    .install_bound(&t.space, object, 0, Some(binding))
                    .expect("prepared rightless publication handle"));
            }
        }
        19 => {
            let d = descriptor::<8>(t, a, 3, false)?;
            if ![1, 3, ENDPOINT as u64].contains(&d[6]) {
                return Err(-9);
            }
            if d[7] & !7 != 0 {
                return Err(-22);
            }
            let unlink = d[2] & 2 != 0;
            let dir = threads::lookup(&t.space, d[3], DIRECTORY, if unlink { 3 } else { 1 })?;
            let b = name(t, d[4], d[5])?;
            let storage = threads::HandleStorage::new(&t.space)?;
            let p = t as *const Task as *mut Task;
            loop {
                let (entry, revision) = directory(&dir).find(t, &b)?;
                if let Some(entry) = entry {
                    if entry.object.kind as u64 != d[6] {
                        return Err(-9);
                    }
                    if entry.rights & d[7] != d[7] {
                        return Err(-13);
                    }
                    let grant = entry.object.clone();
                    #[cfg(feature = "qualification")]
                    tests::checkpoint(t, 5);
                    let binding = Binding {
                        directory: match dir.ipc.as_ref().unwrap() {
                            Kind::Directory(d) => d.clone(),
                            _ => unreachable!(),
                        },
                        entry,
                        unlink,
                    };
                    return storage.install_bound(&t.space, grant, d[7], Some(binding));
                }
                if d[2] & 1 == 0 {
                    return Err(-2);
                }
                #[cfg(feature = "qualification")]
                tests::checkpoint(t, 9);
                let flags = arch::disable();
                let mut s = directory(&dir).state.lock();
                if s.closed || cancelled(t) {
                    drop(s);
                    arch::restore(flags);
                    return Err(-125);
                }
                if s.revision != revision {
                    drop(s);
                    arch::restore(flags);
                    continue;
                }
                task::prepare_park(p);
                s.wait.push(p);
                drop(s);
                #[cfg(feature = "qualification")]
                tests::parking(t);
                task::park_job_boundary(flags);
                directory(&dir).state.lock().wait.remove(p);
            }
        }
        20 => threads::lookup_binding(&t.space, a)?.remove(),
        21 | 22 => {
            let d = descriptor::<6>(t, a, 0, number == 22)?;
            let object =
                threads::lookup(&t.space, d[3], ENDPOINT, if number == 21 { 1 } else { 2 })?;
            if number == 21 {
                if requires_local_reply(&object) {
                    return Err(-13);
                }
                send(t, endpoint(&object), d[4], d[5])
            } else {
                receive(t, endpoint(&object), d[4], d[5])
            }
        }
        23 => {
            let object = threads::lookup(&t.space, a, ENDPOINT, 4)?;
            endpoint(&object).shutdown();
            Ok(0)
        }
        24..=26 => attachments::syscall(t, number, a),
        _ => Err(-38),
    }
}

/// Bootstrap owns the directory lifetime; startup grants convey selected rights,
/// never an ambient global lookup syscall. The boot session lasts until reboot.
static BOOT_SESSION: core::sync::atomic::AtomicPtr<Object> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
static BOOT_SYSTEM: core::sync::atomic::AtomicPtr<Object> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
pub(crate) fn login_directory(
    scope: crate::fs_ref::Strong<crate::login::Session>,
) -> Result<Shared<Object>, i64> {
    let mut object = Object::ipc(DIRECTORY, Kind::Directory(Directory::new()?)).map_err(errno)?;
    object.login = Some(scope);
    Ok(object)
}
/// One local settings request at a time, with one private reply attachment.
pub(crate) fn login_settings(
    scope: crate::fs_ref::Strong<crate::login::Session>,
    credentials: bool,
) -> Result<Shared<Object>, i64> {
    let endpoint = Endpoint::with_storage(
        1,
        if credentials { 292 } else { 33 },
        if credentials { 2 } else { 1 },
        credentials,
        Authentication::Bootstrap,
    )?;
    let mut object = Object::ipc(ENDPOINT, Kind::Endpoint(endpoint)).map_err(errno)?;
    object.login = Some(scope);
    Ok(object)
}

pub(crate) fn runas_endpoint(
    scope: crate::fs_ref::Strong<crate::login::Session>,
) -> Result<Shared<Object>, i64> {
    let endpoint = Endpoint::with_storage(1, 1, 2, false, Authentication::Runas)?;
    let mut object = Object::ipc(ENDPOINT, Kind::Endpoint(endpoint)).map_err(errno)?;
    object.login = Some(scope);
    Ok(object)
}

#[cfg(feature = "qualification")]
pub(crate) fn test_unscoped_endpoint(task: &Task) -> u64 {
    let endpoint = Endpoint::with_storage(1, 8, 1, false, Authentication::None).unwrap();
    let object = Object::ipc(ENDPOINT, Kind::Endpoint(endpoint)).unwrap();
    threads::install_exact(&task.space, object, 7).unwrap()
}
pub fn bootstrap() -> Result<(Shared<Object>, Shared<Object>), Error> {
    let system = Object::ipc(
        DIRECTORY,
        Kind::Directory(Directory::new().map_err(|_| Error::Exhausted)?),
    )?;
    let session = Object::ipc(
        DIRECTORY,
        Kind::Directory(Directory::new().map_err(|_| Error::Exhausted)?),
    )?;
    BOOT_SESSION.store(session.as_ptr(), Ordering::Release);
    core::mem::forget(session.clone());
    BOOT_SYSTEM.store(system.as_ptr(), Ordering::Release);
    core::mem::forget(system.clone());
    Ok((system, session))
}
pub fn startup(
    process: &Process,
    system: &Shared<Object>,
    session: &Shared<Object>,
    publisher: bool,
) -> Result<(u64, u64), Error> {
    let rights = if publisher { 3 } else { 1 };
    let system = threads::install(process, system.clone(), rights)?;
    match threads::install(process, session.clone(), rights) {
        Ok(session) => Ok((system, session)),
        Err(e) => {
            threads::close(process, system).expect("private startup handle");
            Err(e)
        }
    }
}

#[cfg(feature = "qualification")]
#[path = "ipc_tests.rs"]
pub mod tests;

#[path = "attachments.rs"]
pub(crate) mod attachments;

#[cfg(feature = "qualification")]
#[path = "attachment_tests.rs"]
pub(crate) mod attachment_tests;

#[cfg(feature = "qualification")]
#[path = "ipc_storage_tests.rs"]
pub(crate) mod storage_tests;

#[cfg(feature = "qualification")]
pub(crate) fn test_roots() -> (Shared<Object>, Shared<Object>) {
    fn retain(p: *mut Object) -> Shared<Object> {
        // SAFETY: boot permanently retains one reference to each initialized root.
        let owner = unsafe { Shared::from_ptr(p) };
        let copy = owner.clone();
        core::mem::forget(owner);
        copy
    }
    (
        retain(BOOT_SYSTEM.load(Ordering::Acquire)),
        retain(BOOT_SESSION.load(Ordering::Acquire)),
    )
}
