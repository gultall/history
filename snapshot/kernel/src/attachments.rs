//! Handle-message transactions. GRAPH serializes only retention graph changes;
//! table and endpoint locks never nest. Final releases queue exclusive storage,
//! avoiding recursive destruction and graph-lock recursion even at zero frames.
use super::*;
use crate::threads::{Batch, SleepLock};
pub(super) static GRAPH: SleepLock = SleepLock::new();
struct Retired(*mut Endpoint);
// SAFETY: the list owns zero-reference allocations, protected by RETIRED.
unsafe impl Send for Retired {}
static RETIRED: Lock<Retired> = Lock::new(Retired(core::ptr::null_mut()));
/// # Safety
/// Shared invokes this exactly once with exclusively owned zero-reference storage.
pub(super) unsafe fn retire(e: *mut Endpoint) {
    let mut q = RETIRED.lock();
    // SAFETY: exclusive allocation; list publication transfers retirement ownership.
    unsafe {
        (*e).retire_next.get().write(q.0);
    }
    q.0 = e;
}
/// Called after syscall-local resources and reaped tasks are destroyed, before
/// cancellation can discard the continuation. No allocations or recursive drops.
pub(crate) fn drain() {
    loop {
        let e = {
            let mut q = RETIRED.lock();
            let e = q.0;
            if e.is_null() {
                return;
            }
            // SAFETY: list owns storage through unlink; caller receives ownership.
            unsafe {
                q.0 = (*e).retire_next.get().read();
            }
            e
        };
        {
            let _graph = GRAPH.cleanup();
            // SAFETY: exclusive endpoint; graph membership is non-owning. Entries
            // remain owned by slots until all outgoing graph records are detached.
            unsafe {
                while !(*e).graph.get().read().is_null() {
                    let b = Shared::from_ptr((*e).graph.get().read());
                    graph_unlink(&*e, &b);
                    // Borrowed slot reference; graph membership owns no count.
                    core::mem::forget(b);
                }
            }
        }
        // SAFETY: zero references, all graph links detached. Entry drops can only
        // append newly retired endpoints, which subsequent iterations reclaim.
        unsafe {
            Shared::destroy_retired(e);
        }
    }
}
/// # Safety
/// Caller holds GRAPH and batch is fully private/queued, never COMMITTED.
pub(super) unsafe fn graph_link(e: &Endpoint, b: &Shared<Batch>) {
    // SAFETY: graph guard excludes all list readers/writers.
    unsafe {
        let d = b.data.get();
        (*d).graph_prev = core::ptr::null_mut();
        (*d).graph_next = e.graph.get().read();
        if !(*d).graph_next.is_null() {
            (*(*(*d).graph_next).data.get()).graph_prev = b.as_ptr();
        }
        e.graph.get().write(b.as_ptr());
    }
}
/// # Safety
/// Caller holds GRAPH and b is linked on e, which remains allocated.
pub(super) unsafe fn graph_unlink(e: &Endpoint, b: &Shared<Batch>) {
    // SAFETY: graph guard excludes all list readers/writers.
    unsafe {
        let d = b.data.get();
        if (*d).graph_prev.is_null() {
            e.graph.get().write((*d).graph_next);
        } else {
            (*(*(*d).graph_prev).data.get()).graph_next = (*d).graph_next;
        }
        if !(*d).graph_next.is_null() {
            (*(*(*d).graph_next).data.get()).graph_prev = (*d).graph_prev;
        }
        (*d).graph_prev = core::ptr::null_mut();
        (*d).graph_next = core::ptr::null_mut();
    }
}
#[repr(C)]
struct VisitPage {
    next: *mut VisitPage,
    values: [*const Endpoint; 510],
}
struct Visits {
    head: *mut VisitPage,
    tail: *mut VisitPage,
    len: u64,
}
impl Visits {
    fn new() -> Self {
        Self {
            head: core::ptr::null_mut(),
            tail: core::ptr::null_mut(),
            len: 0,
        }
    }
    fn push(&mut self, e: *const Endpoint) -> Result<(), i64> {
        // SAFETY: private scratch list; all graph targets remain retained under GRAPH.
        unsafe {
            let mut p = self.head;
            let mut left = self.len;
            while !p.is_null() {
                for i in 0..left.min(510) as usize {
                    if (*p).values[i] == e {
                        return Ok(());
                    }
                }
                left = left.saturating_sub(510);
                p = (*p).next;
            }
            let index = (self.len % 510) as usize;
            if index == 0 {
                let f = kernel_va::Page::alloc().map_err(errno)?;
                let p = f.ptr::<VisitPage>();
                (*p).next = core::ptr::null_mut();
                if self.head.is_null() {
                    self.head = p;
                } else {
                    (*self.tail).next = p;
                }
                self.tail = p;
                f.into_raw();
            }
            (*self.tail).values[index] = e;
            self.len += 1;
        }
        Ok(())
    }
}
impl Drop for Visits {
    fn drop(&mut self) {
        while !self.head.is_null() {
            // SAFETY: sole scratch owner, no allocation references leave traversal.
            unsafe {
                let p = self.head;
                self.head = (*p).next;
                drop(kernel_va::Page::from_raw(p as u64));
            }
        }
    }
}
fn check_cycles(t: &Task, destination: &Endpoint, batch: &Batch) -> Result<(), i64> {
    let mut visited = Visits::new();
    // SAFETY: prepared batch and all queued graph entries are stable under GRAPH.
    unsafe {
        batch.endpoints(|e| visited.push(e))?;
        let mut p = visited.head;
        let mut index = 0;
        while index < visited.len {
            if cancelled(t) {
                return Err(-125);
            }
            let e = (*p).values[(index % 510) as usize];
            if core::ptr::eq(e, destination) {
                return Err(-40);
            }
            let mut b = (*e).graph.get().read();
            while !b.is_null() {
                (*b).endpoints(|target| visited.push(target))?;
                b = (*(*b).data.get()).graph_next;
            }
            index += 1;
            if index % 510 == 0 {
                p = (*p).next;
            }
        }
    }
    Ok(())
}
#[derive(Clone, Copy)]
pub(super) struct Output {
    handles: u64,
    pub capacity: u64,
    result: u64,
    include_sender: bool,
    pub nonblocking: bool,
}
impl Output {
    fn ranges(&self, address: u64, capacity: u64) -> Result<[(u64, u64); 3], i64> {
        let bytes = self.capacity.checked_mul(8).ok_or(-22)?;
        let ranges = [
            (address, capacity),
            (self.handles, bytes),
            (
                self.result,
                if self.include_sender {
                    16 + size_of::<crate::login::SenderWire>() as u64
                } else {
                    16
                },
            ),
        ];
        for (i, &(start, len)) in ranges.iter().enumerate() {
            if len == 0 {
                continue;
            }
            gultall_core::user_range(start, len).map_err(|_| -14)?;
            for &(other, size) in &ranges[..i] {
                if size != 0 && start < other.checked_add(size).ok_or(-14)? && other < start + len {
                    return Err(-22);
                }
            }
        }
        Ok(ranges)
    }
    pub fn validate(
        &self,
        vm: &memory::Resident<'_>,
        address: u64,
        capacity: u64,
    ) -> Result<(), i64> {
        for (start, len) in self.ranges(address, capacity)? {
            vm.writable(start, len).map_err(|_| -14)?;
        }
        Ok(())
    }
    pub fn copy(
        &self,
        vm: &memory::Resident<'_>,
        batch: Option<&Shared<Batch>>,
        len: u64,
        sender: crate::login::SenderWire,
    ) -> Result<(), i64> {
        let count = if let Some(b) = batch {
            // SAFETY: receive owns pending entry metadata. Table links can change
            // concurrently, so snapshot these fields without borrowing BatchData.
            let (first, count) = unsafe { ((*b.data.get()).first_id, (*b.data.get()).count) };
            #[cfg(feature = "qualification")]
            {
                // SAFETY: current syscall pins its continuation.
                let t = unsafe { &*task::current() };
                super::attachment_tests::checkpoint(t, 9, first, count);
            }
            for i in 0..count {
                vm.write(self.handles + i * 8, &(first + i).to_ne_bytes())
                    .map_err(|_| -14)?;
            }
            count
        } else {
            0
        };
        let result = [len, count];
        // SAFETY: initialized fixed-width integer array, no padding.
        let bytes = unsafe { core::slice::from_raw_parts(result.as_ptr().cast(), 16) };
        vm.write(self.result, bytes).map_err(|_| -14)?;
        if self.include_sender {
            // SAFETY: initialized fixed-width integer array, no padding.
            let bytes = unsafe {
                core::slice::from_raw_parts(sender.as_ptr().cast(), size_of_val(&sender))
            };
            vm.write(self.result + 16, bytes).map_err(|_| -14)?;
        }
        Ok(())
    }
}
pub(super) fn syscall(t: &Task, number: u64, address: u64) -> Result<u64, i64> {
    match number {
        24 => {
            let d = descriptor::<6>(t, address, 3, false)?;
            let e = match d[2] {
                0 => Endpoint::extended(d[3], d[4], d[5]),
                1 => Endpoint::with_policy(
                    d[3],
                    d[4],
                    d[5],
                    false,
                    Authentication::None,
                    EndpointPolicy::LocalReceive,
                ),
                2 if d[5] == 1 => Endpoint::with_policy(
                    d[3],
                    d[4],
                    d[5],
                    false,
                    Authentication::None,
                    EndpointPolicy::RequireLocalReply,
                ),
                _ => Err(-22),
            }?;
            let mut object = Object::ipc(ENDPOINT, Kind::Endpoint(e)).map_err(errno)?;
            object.login = t.space.login.clone();
            threads::install_exact(&t.space, object, 7)
        }
        25 => {
            let d = descriptor::<8>(t, address, 0, false)?;
            let object = threads::lookup(&t.space, d[3], ENDPOINT, 1)?;
            let e = endpoint(&object);
            if d[5] > e.maximum || d[7] > e.attachments {
                return Err(-90);
            }
            if e.policy == EndpointPolicy::RequireLocalReply && d[7] != 1 {
                return Err(-13);
            }
            let staging = Bytes::source(t, d[4], d[5], e.sensitive)?;
            if d[7] == 0 {
                return send_prepared(t, e, &staging, d[5], None);
            }
            let batch = Batch::new()?;
            let bytes = d[7].checked_mul(16).ok_or(-22)?;
            gultall_core::user_range(d[6], bytes).map_err(|_| -14)?;
            for i in 0..d[7] {
                if cancelled(t) {
                    return Err(-125);
                }
                let mut entry = [0u64; 2];
                // SAFETY: private staging descriptor, current process pinned by syscall.
                unsafe {
                    let out = core::slice::from_raw_parts_mut(entry.as_mut_ptr().cast(), 16);
                    t.space.copy_user(d[6] + i * 16, out).map_err(|_| -14)?;
                }
                if e.authentication == super::Authentication::Runas
                    && entry[1] != if i == 0 { 5 } else { 2 }
                {
                    return Err(-13);
                }
                batch.export(&t.space, entry[0], entry[1], Some(&object))?;
            }
            #[cfg(feature = "qualification")]
            super::attachment_tests::checkpoint(t, 6, 0, 0);
            let graph = GRAPH.lock().map_err(|_| -125)?;
            #[cfg(feature = "qualification")]
            super::attachment_tests::checkpoint(t, 7, 0, 0);
            let result = check_cycles(t, e, &batch)
                .and_then(|()| send_prepared(t, e, &staging, d[5], Some(&batch)));
            drop(graph);
            result
        }
        26 => {
            const INCLUDE_SENDER: u64 = 1;
            const NONBLOCK: u64 = 2;
            let d = descriptor::<9>(t, address, INCLUDE_SENDER | NONBLOCK, true)?;
            let output = Output {
                handles: d[6],
                capacity: d[7],
                result: d[8],
                include_sender: d[2] & INCLUDE_SENDER != 0,
                nonblocking: d[2] & NONBLOCK != 0,
            };
            output.ranges(d[4], d[5])?;
            let object = threads::lookup(&t.space, d[3], ENDPOINT, 2)?;
            let endpoint = endpoint(&object);
            let trusted_receive = match endpoint.authentication {
                Authentication::None => false,
                Authentication::Bootstrap => t.space.critical.load(Ordering::Acquire),
                Authentication::Runas => crate::login::is_runas(&t.space),
            };
            if output.include_sender && !trusted_receive {
                return Err(-13);
            }
            receive_inner(t, endpoint, d[4], d[5], Some(output))
        }
        _ => Err(-38),
    }
}
