//! Process tables and object-local synchronization. Lock order for shared mutexes:
//! condition -> thread ownership -> park; no process lock nests with a condition.
use crate::{
    arch,
    memory::Space,
    shared::Shared,
    sync::Lock,
    task::{self, Task},
};
use core::{
    cell::UnsafeCell,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};
use gultall_core::{Error, Ids};
#[path = "handle_index.rs"]
mod handle_index;
const NULL: *mut Task = core::ptr::null_mut();
/// ABI discriminants for login control and desktop grants. Keep existing
/// published kind numbers stable.
#[repr(u8)]
pub(crate) enum ScopedKind {
    Login = 17,
    SurfaceRead = 18,
    SurfaceWrite = 19,
    Principal = 20,
    Executable = 21,
}

pub struct Process {
    pub life: crate::fs_ref::Strong<crate::authority::Life>,
    pub io_recovery: AtomicBool,
    pub(crate) recovery_requested: AtomicBool,
    pub(crate) recovery_next: UnsafeCell<*mut Process>,
    pub(crate) finalizing: AtomicBool,
    pub console: crate::vfs::Sleeping<crate::console_session::Bindings>,
    /// Identifier updated with the default console binding under console.
    pub(crate) hosted_terminal: AtomicU64,
    pub(crate) standard: Lock<crate::streams::Standard>,
    pub(crate) job_links: crate::process_members::Membership,
    pub(crate) job: Option<crate::fs_ref::Strong<crate::console_job::Job>>,
    /// Immutable after publication. A delegated child names its existing
    /// client, and ordinary children inherit that link. The client owns one
    /// pin per linked member, and each member pins the client through final
    /// reap so its completion also covers nested delegations.
    pub(crate) delegation_owner: Option<Shared<Process>>,
    pub(crate) delegation_links: crate::process_members::Membership,
    delegations: Lock<Option<crate::process_members::Members<true>>>,
    pub(crate) login: Option<crate::fs_ref::Strong<crate::login::Session>>,
    /// Effective account, installed before publication and inherited on spawn.
    pub(crate) principal: Option<crate::fs_ref::Strong<crate::login::Principal>>,
    /// Last identity transition in the ancestry, or zero for direct login.
    pub(crate) identity_transition: u64,
    pub(crate) audit_transition: [u8; 32],
    pub(crate) remount_grant: AtomicBool,
    /// Immutable input for a registered launcher, never inherited.
    pub(crate) format_input: Option<crate::heap::Owned<crate::executable::Executable>>,
    /// Action bound to a native command launched directly by the recovery shell.
    pub(crate) recovery_power: Option<crate::platform_power::Action>,
    #[cfg(not(feature = "qualification"))]
    pub(crate) recovery_mount: bool,
    pub(crate) login_links: crate::login::Membership,
    pub input_domain: Option<crate::fs_ref::Strong<crate::authority::Token>>,
    pub space: Space,
    pub(crate) futexes: crate::futex::Futexes,
    pub(crate) hosted_startup: Option<crate::heap::Segmented>,
    pub(crate) observation: crate::process_observation::Observation,
    pub fs: Option<crate::filesystem::Context>,
    #[cfg(not(feature = "qualification"))]
    pub(crate) volume_worker: Option<crate::fs_ref::Strong<crate::userfs::Channel>>,
    pub terminating: AtomicBool,
    pub critical: AtomicBool,
    #[cfg(not(feature = "qualification"))]
    // Set after capturing an installer review or funding a fixture lease.
    pub(crate) installation_reserved: AtomicBool,
    /// Assigned before publication to the packaged native live installer.
    #[cfg(not(feature = "qualification"))]
    pub(crate) installer_review: bool,
    /// Crash identity for the mapped executable, including any deferred digest.
    pub(crate) crash_image: Option<crate::crash::Image>,
    pub(crate) crash_consumer: Lock<Option<crate::crash::Consumer>>,
    #[cfg(all(feature = "m38c-storage-fixture", not(feature = "qualification")))]
    pub(crate) storage_fixture: Option<crate::block::admin::StorageFixture>,
    /// Computed from the final direct executable snapshot before publication.
    /// Immutable before publication; only direct children of bootstrap init.
    pub startup_reporter: bool,
    pub completion: Option<Shared<crate::process::Completion>>,
    pub(crate) power_links: crate::power::ProcessLinks,
    terminal: Lock<Option<[u64; 3]>>,
    state: Shared<Lock<State>>,
}
struct State {
    members: *mut Task,
    /// Admitted tasks which have not committed retirement; reaper membership
    /// separately pins stacks, mutex ownership and thread completion.
    executable: usize,
    handles: *mut Handle,
    handle_root: *mut Handle,
    batches: *mut Batch,
    ids: Ids,
}
// SAFETY: links are only accessed under their process lock.
unsafe impl Send for State {}
impl Process {
    /// Processes are always shared allocations, including their deferred I/O
    /// continuation. Do not expose a stack-allocated Process constructor.
    pub fn new(fs: Option<crate::filesystem::Context>) -> Result<Shared<Self>, Error> {
        Shared::new_retiring(
            Self {
                life: crate::fs_ref::Strong::new(crate::authority::Life(
                    AtomicBool::new(true),
                    crate::vfs::Sleeping::new(None),
                ))?,
                io_recovery: AtomicBool::new(false),
                recovery_requested: AtomicBool::new(false),
                recovery_next: UnsafeCell::new(core::ptr::null_mut()),
                finalizing: AtomicBool::new(false),
                console: crate::vfs::Sleeping::new(crate::console_session::Bindings::new()),
                hosted_terminal: AtomicU64::new(0),
                standard: Lock::new(crate::streams::Standard::default()),
                futexes: crate::futex::Futexes::new(),
                hosted_startup: None,
                job: None,
                job_links: Default::default(),
                delegation_owner: None,
                delegation_links: Default::default(),
                delegations: Lock::new(Some(crate::process_members::Members::new())),
                login: None,
                principal: None,
                identity_transition: 0,
                audit_transition: [0; 32],
                remount_grant: AtomicBool::new(false),
                format_input: None,
                recovery_power: None,
                #[cfg(not(feature = "qualification"))]
                recovery_mount: false,
                login_links: crate::login::Membership::new(),
                input_domain: None,
                fs,
                #[cfg(not(feature = "qualification"))]
                volume_worker: None,
                space: Space::empty(),
                observation: crate::process_observation::Observation::new(),
                terminating: AtomicBool::new(false),
                critical: AtomicBool::new(false),
                #[cfg(not(feature = "qualification"))]
                installation_reserved: AtomicBool::new(false),
                #[cfg(not(feature = "qualification"))]
                installer_review: false,
                crash_image: None,
                crash_consumer: Lock::new(None),
                #[cfg(all(feature = "m38c-storage-fixture", not(feature = "qualification")))]
                storage_fixture: None,
                startup_reporter: false,
                completion: None,
                power_links: crate::power::ProcessLinks::new(),
                terminal: Lock::new(None),
                state: Shared::new(Lock::new(State {
                    members: NULL,
                    executable: 0,
                    handles: core::ptr::null_mut(),
                    handle_root: core::ptr::null_mut(),
                    batches: core::ptr::null_mut(),
                    ids: Ids::new(),
                }))?,
            },
            retire_process,
        )
    }
    pub fn add(&self, p: *mut Task) -> bool {
        let mut s = self.state.lock();
        if self.terminating.load(Ordering::Acquire) {
            return false;
        }
        // SAFETY: caller owns unpublished task; membership pins until retirement.
        unsafe {
            (*p).member_next.get().write(s.members);
        }
        s.members = p;
        s.executable += 1;
        self.observation
            .threads
            .store(s.executable as u64, Ordering::Relaxed);
        true
    }
    /// Select the first terminal cause. Only a caller that selected its own
    /// cause may publish a side effect associated with that cause.
    pub fn terminal(&self, value: [u64; 3]) -> bool {
        if self.critical.load(Ordering::Acquire) {
            panic!(
                "INIT_FATAL kind={} status={} detail={}",
                value[0], value[1], value[2]
            );
        }
        let mut terminal = self.terminal.lock();
        if terminal.is_some() {
            return false;
        }
        let selected = self.job.as_ref().and_then(|job| job.terminal_cause());
        *terminal = Some(selected.unwrap_or(value));
        drop(terminal);
        #[cfg(not(feature = "qualification"))]
        if let Some(volume) = &self.volume_worker {
            volume.close();
        }
        selected.is_none()
    }
    pub(crate) fn take_completion(
        &mut self,
    ) -> Option<(Shared<crate::process::Completion>, [u64; 3])> {
        self.completion
            .take()
            .map(|done| (done, self.terminal.get_mut().unwrap_or([4, 0, 2])))
    }
    pub fn terminate(&self) {
        let _ = self.terminate_inner(false);
    }
    pub(crate) fn terminate_live(&self) -> Result<(), i64> {
        self.terminate_inner(true)
    }
    fn terminate_inner(&self, require_live: bool) -> Result<(), i64> {
        if !require_live {
            self.terminal([4, 0, 2]);
        }

        let delegated = {
            let mut delegations = self.delegations.lock();
            let state = self.state.lock();
            if require_live {
                if state.executable == 0 || self.terminating.load(Ordering::Acquire) {
                    return Err(-116);
                }
                self.terminal([4, 0, 2]);
            }
            self.life.0.store(false, Ordering::Release);
            self.terminating.store(true, Ordering::Release);
            delegations.take()
        };
        if let Some(members) = delegated {
            crate::task::cancel_delegations(members);
        }
        if self.io_recovery.load(Ordering::Acquire) || self.input_domain.is_some() {
            crate::task::recover_process(self);
        }
        let mut wakes = task::WakeBatch::new();
        let flags = arch::disable();
        {
            let s = self.state.lock();
            self.terminating.store(true, Ordering::Release);
            let mut p = s.members;
            while !p.is_null() {
                // SAFETY: membership lock pins every live member. Wake only claims
                // a quiescent continuation; interrupted kernel work is preserved.
                unsafe {
                    task::cancel(p);
                    wakes.wake(p);
                    p = (*p).member_next.get().read();
                }
            }
        }
        wakes.publish();
        if let Some(job) = &self.job {
            job.wake_cancelled();
        }
        for i in 0..arch::CPU_COUNT.load(Ordering::Acquire) as usize {
            arch::ipi(arch::by_index(i));
        }
        arch::restore(flags);
        Ok(())
    }
    /// Preemptible reaper work, independent of victim VM/stack quiescence.
    pub(crate) fn recover_io(&self) {
        if let Some(owner) = &self.delegation_owner {
            // Closure has already transferred the links if the domain is absent.
            let retired = {
                let mut gate = owner.delegations.lock();
                // SAFETY: this process names its exact owner for its whole life.
                gate.as_mut()
                    .and_then(|members| unsafe { members.remove(self) })
            };
            drop(retired);
        }
        crate::console_session::cancel_recipient_offers(&self.life);
        self.close_owned_console_controls();
        if let Some(domain) = &self.input_domain {
            domain.end(crate::authority::REVOKED);
        }
        crate::console_job::Job::process_died(self);
        crate::console_session::owner_died(self);
    }
    fn close_owned_console_controls(&self) {
        let mut after = 0;
        loop {
            let next = {
                let state = self.state.lock();
                let mut found: Option<(u64, Shared<Object>)> = None;
                let mut visit = |mut p: *mut Handle| {
                    // SAFETY: state lock pins ordinary and committed-batch entries.
                    unsafe {
                        while !p.is_null() {
                            let h = &*p;
                            if h.id > after
                                && (h.object.kind == crate::console_session::CONTROLLER
                                    || crate::console_session::is_virtual_control(&h.object))
                                && found.as_ref().is_none_or(|(id, _)| h.id < *id)
                            {
                                found = Some((h.id, h.object.clone()));
                            }
                            p = h.next;
                        }
                    }
                };
                visit(state.handles);
                let mut b = state.batches;
                // SAFETY: state lock pins batch links, and only COMMITTED entries
                // are visible. Pending return slots remain transaction-owned.
                unsafe {
                    while !b.is_null() {
                        if (*b).state.load(Ordering::Acquire) == COMMITTED {
                            visit((*(*b).data.get()).head);
                        }
                        b = (*(*b).data.get()).table_next;
                    }
                }
                found
            };
            let Some((id, object)) = next else { break };
            after = id;
            crate::console_session::closed(&object);
        }
    }
    /// Reaper context, after stack/root and VM-copy quiescence. Process/object
    /// ownership keeps this task alive until membership and completion resolve.
    pub fn complete(&self, p: *mut Task) {
        task::close_ownership(p);
        #[cfg(feature = "qualification")]
        shared_tests::admission_closed(p);
        loop {
            // Select and pin under the list lock, then release it before taking
            // a condition lock. Admission is permanently closed before selection.
            // SAFETY: reaper owns p; the ownership reference pins each list entry.
            let object = unsafe {
                let _owned = (*p).ownership.lock();
                let head = (*p).owned.get().read();
                if head.is_null() {
                    None
                } else {
                    let pin = Shared::from_ptr(head);
                    let copy = pin.clone();
                    core::mem::forget(pin);
                    Some(copy)
                }
            };
            let Some(object) = object else { break };
            let flags = arch::disable();
            let mut wakes = task::WakeBatch::new();
            let condition = object.condition.lock();
            // SAFETY: condition protects owner; list operations take ownership.
            unsafe {
                let m = &mut *object.data.get();
                if m.owner == p {
                    unlink_owner(p, object.as_ptr());
                    m.owner = NULL;
                    m.abandoned = true;
                    m.wait.wake_all(&mut wakes);
                }
            }
            drop(condition);
            wakes.publish();
            arch::restore(flags);
        }
        let flags = arch::disable();
        let mut wakes = task::WakeBatch::new();
        let mut s = self.state.lock();
        // SAFETY: reaper owns the still-linked member; condition lock protects
        // completion and waiter links through claiming publication tokens.
        unsafe {
            let mut link = &mut s.members as *mut *mut Task;
            while *link != p {
                assert!(!(*link).is_null());
                link = (*(*link)).member_next.get();
            }
            *link = (*p).member_next.get().read();
            if let Some(done) = &(*p).completion {
                let d = &mut *done.data.get();
                d.done = true;
                d.status = (*p).exit_status.load(Ordering::Relaxed);
                d.wait.wake_all(&mut wakes);
            }
        }
        let last = s.members.is_null();
        drop(s);
        wakes.publish();
        arch::restore(flags);
        if last {
            assert_eq!(self.state.lock().executable, 0);
            if let Some(login) = &self.login {
                login.unlink(self);
            }
            crate::power::retired(self);
        }
    }
    /// Commit one admitted task's exit before enqueueing VM reclamation. The
    /// membership lock serializes creation, concurrent exits and termination.
    /// Called exactly once by the exclusive retiring task owner, with interrupts
    /// disabled; only funded recovery is scheduled here, never sleeping cleanup.
    pub(crate) fn exit_admission(&self, status: u64) {
        let mut delegations = self.delegations.lock();
        let mut s = self.state.lock();
        assert_ne!(s.executable, 0);
        s.executable -= 1;
        self.observation
            .threads
            .store(s.executable as u64, Ordering::Relaxed);
        let last = s.executable == 0;
        let delegated = if last {
            crate::process_observation::retired(self);
            self.terminating.store(true, Ordering::Release);
            self.terminal([1, status, 0]);
            self.life.0.store(false, Ordering::Release);
            delegations.take()
        } else {
            None
        };
        drop(s);
        drop(delegations);
        if last {
            self.crash_consumer.lock().take();
        }
        if let Some(members) = delegated {
            crate::task::cancel_delegations(members);
        }
        if last && (self.io_recovery.load(Ordering::Acquire) || self.input_domain.is_some()) {
            task::recover_process(self);
        }
    }
}
impl Deref for Process {
    type Target = Space;
    fn deref(&self) -> &Space {
        &self.space
    }
}
impl DerefMut for Process {
    fn deref_mut(&mut self) -> &mut Space {
        &mut self.space
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        assert!(
            self.delegations
                .get_mut()
                .as_ref()
                .is_none_or(|members| members.len() == 0)
        );
        #[cfg(not(feature = "qualification"))]
        if *self.installation_reserved.get_mut() {
            crate::block::admin::release_process(&self.life);
        }
        let (mut batches, mut handles) = {
            let mut s = self.state.lock();
            assert!(s.members.is_null());
            let lists = (s.batches, s.handles);
            s.batches = core::ptr::null_mut();
            s.handles = core::ptr::null_mut();
            s.handle_root = core::ptr::null_mut();
            lists
        };
        while !batches.is_null() {
            // SAFETY: detached table membership pins every batch; pending offer
            // continuations retain their own metadata references, never this VM.
            unsafe {
                let b = batches;
                batches = (*(*b).data.get()).table_next;
                drop(Shared::from_ptr(b));
            }
        }
        while !handles.is_null() {
            // SAFETY: detached private handle chain, no consumer can observe it.
            unsafe {
                let p = handles;
                handles = (*p).next;
                free_handle(p);
            }
        }
        drop(self.fs.take());
        drop(core::mem::replace(&mut self.space, Space::empty()));
        drop(self.crash_image.take());
        // Completion is published by the zero-reference reaper continuation,
        // after this body AND all owned fields/allocation backing are destroyed.
        assert!(self.completion.is_none());
    }
}
/// # Safety
/// Shared transfers exclusive zero-reference storage; finalization must run on
/// the reaper and call destroy_retired exactly once, without resurrection.
pub(crate) unsafe fn retire_process(process: *mut Process) {
    // SAFETY: exclusive zero-reference storage is pinned until reaper destruction.
    unsafe {
        (*process).finalizing.store(true, Ordering::Release);
        crate::task::enqueue_process(process);
    }
}
struct Handle {
    storage: Option<crate::heap::Allocation>,
    id: u64,
    rights: u64,
    object: Shared<Object>,
    _grant: Option<crate::ipc::ReceiveGrant>,
    binding: Option<crate::ipc::Binding>,
    next: *mut Handle,
    previous: *mut Handle,
    batch: *mut Batch,
    index: handle_index::Links,
}
// Internal marker on an authenticated runasd reply attachment. Public
// attachment and startup rights masks never accept this bit.
const RUNAS_REPLY: u64 = 1 << 63;
const RUNAS_PAYLOAD: u64 = 1 << 62;
pub struct Object {
    pub(crate) kind: u8,
    pub id: u64,
    condition: crate::ipc::Condition<()>,
    // List links are protected by the owning thread's ownership lock, never
    // by a different object's condition lock during list traversal.
    owner_next: UnsafeCell<*mut Object>,
    data: UnsafeCell<ObjectData>,
    pub ipc: Option<crate::ipc::Kind>,
    pub fs: Option<crate::device::OpenFile>,
    pub pipe: Option<crate::streams::End>,
    pub(crate) hosted_stream: Option<Shared<crate::streams::Binding>>,
    pub surface: Option<crate::surface::Grant>,
    pub process: Option<Shared<crate::process::Completion>>,
    pub(crate) login: Option<crate::fs_ref::Strong<crate::login::Session>>,
    // A bootstrap-only pending account reference, scoped to its origin login.
    pub(crate) principal: Option<crate::fs_ref::Strong<crate::login::Principal>>,
    pub(crate) executable: Option<Shared<crate::executable::Witness>>,
    pub seat: Option<crate::seat::Object>,
    pub console: Option<crate::console_session::Object>,
    pub authority: Option<crate::fs_ref::Strong<crate::authority::Token>>,
    pub authority_watch: Option<crate::authority::Registration>,
    pub loan_controller: u64,
}
struct ObjectData {
    owner: *mut Task,
    abandoned: bool,
    done: bool,
    status: u64,
    count: u64,
    maximum: u64,
    wait: WaitQueue,
    #[cfg(feature = "qualification")]
    last_grant: u64,
}
impl Object {
    pub fn ipc(kind: u8, value: crate::ipc::Kind) -> Result<Shared<Self>, Error> {
        let mut object = Self::new(kind, 0)?;
        object.ipc = Some(value);
        Ok(object)
    }
    pub(crate) fn filesystem() -> Result<Shared<Self>, Error> {
        Self::new(6, 0)
    }
    pub(crate) fn new(kind: u8, id: u64) -> Result<Shared<Self>, Error> {
        let value = Self {
            kind,
            id,
            ipc: None,
            fs: None,
            pipe: None,
            hosted_stream: None,
            surface: None,
            process: None,
            login: None,
            principal: None,
            executable: None,
            seat: None,
            console: None,
            authority: None,
            authority_watch: None,
            loan_controller: 0,
            condition: crate::ipc::Condition::new((), false),
            owner_next: UnsafeCell::new(core::ptr::null_mut()),
            data: UnsafeCell::new(ObjectData {
                owner: NULL,
                abandoned: false,
                done: false,
                status: 0,
                count: 0,
                maximum: 0,
                wait: WaitQueue::new(),
                #[cfg(feature = "qualification")]
                last_grant: 0,
            }),
        };
        Shared::new(value)
    }
}
pub fn completion(id: u64) -> Result<Shared<Object>, Error> {
    Object::new(2, id)
}
pub(crate) fn install(
    process: &Process,
    object: Shared<Object>,
    rights: u64,
) -> Result<u64, Error> {
    install_exact(process, object, rights).map_err(|e| {
        if e == -12 {
            Error::Exhausted
        } else {
            Error::Invalid
        }
    })
}
pub(crate) fn install_exact(
    process: &Process,
    object: Shared<Object>,
    rights: u64,
) -> Result<u64, i64> {
    HandleStorage::new(process)?.install(process, object, rights)
}
/// Backing and identity are reserved before directory/endpoint lookup. No failure
/// is possible after receive-authority acquisition and before table publication.
pub(crate) struct HandleStorage {
    storage: crate::heap::Allocation,
    id: u64,
}
impl HandleStorage {
    pub fn new(process: &Process) -> Result<Self, i64> {
        let storage = crate::heap::Allocation::with_layout(core::alloc::Layout::new::<Handle>())
            .map_err(errno)?;
        let mut s = process.state.lock();
        if process.terminating.load(Ordering::Acquire) {
            return Err(-22);
        }
        let id = s.ids.next_id().map_err(errno)?;
        if id > i64::MAX as u64 {
            return Err(-12);
        }
        drop(s);
        Ok(Self { storage, id })
    }
    pub fn install(
        self,
        process: &Process,
        object: Shared<Object>,
        rights: u64,
    ) -> Result<u64, i64> {
        self.install_bound(process, object, rights, None)
    }
    pub fn install_bound(
        self,
        process: &Process,
        object: Shared<Object>,
        rights: u64,
        binding: Option<crate::ipc::Binding>,
    ) -> Result<u64, i64> {
        let grant = crate::ipc::handle_acquire(&object, rights)?;
        let mut state = process.state.lock();
        Ok(self.publish(&mut state, object, rights, binding, grant))
    }

    /// Prepared anonymous pipe ends cannot acquire IPC receive authority.
    /// Both entries become visible within one table critical section.
    pub fn install_pipe_pair(
        process: &Process,
        reader: (Self, Shared<Object>),
        writer: (Self, Shared<Object>),
    ) -> [u64; 2] {
        let mut state = process.state.lock();
        [
            reader
                .0
                .publish(&mut state, reader.1, crate::filesystem::READ, None, None),
            writer
                .0
                .publish(&mut state, writer.1, crate::filesystem::WRITE, None, None),
        ]
    }

    fn publish(
        self,
        state: &mut State,
        object: Shared<Object>,
        rights: u64,
        binding: Option<crate::ipc::Binding>,
        grant: Option<crate::ipc::ReceiveGrant>,
    ) -> u64 {
        let Self { mut storage, id } = self;
        let p = storage.as_mut_ptr().cast::<Handle>();
        // SAFETY: private aligned storage, published under table lock after full initialization.
        unsafe {
            p.write(Handle {
                storage: Some(storage),
                id,
                rights,
                object,
                _grant: grant,
                binding,
                next: core::ptr::null_mut(),
                previous: core::ptr::null_mut(),
                batch: core::ptr::null_mut(),
                index: handle_index::Links::new(),
            });
            state.insert_handle(p);
        }
        id
    }
}
/// Every handle consumer uses this lookup while holding the process table lock.
/// PENDING batches are invisible, including to export, close and binding lookup.
impl State {
    /// A funded ordinary entry becomes visible under the same lock as its
    /// ownership-list insertion. No allocation occurs under the table lock.
    unsafe fn insert_handle(&mut self, p: *mut Handle) {
        // SAFETY: p is private, initialized and transfers to this locked table.
        unsafe {
            (*p).next = self.handles;
            if !self.handles.is_null() {
                (*self.handles).previous = p;
            }
            self.handles = p;
            self.handle_root = handle_index::insert(self.handle_root, p);
        }
    }
    fn find(&self, id: u64) -> *mut Handle {
        // SAFETY: caller holds the table lock, pinning both index and batch.
        unsafe {
            let p = handle_index::find(self.handle_root, id);
            if !p.is_null()
                && !(*p).batch.is_null()
                && (*(*p).batch).state.load(Ordering::Acquire) != COMMITTED
            {
                return core::ptr::null_mut();
            }
            p
        }
    }
}
fn checked_handle(s: &State, id: u64, kind: Option<u8>, rights: u64) -> Result<&Handle, i64> {
    let p = s.find(id);
    if p.is_null() {
        return Err(-9);
    }
    // SAFETY: state borrow is bounded by caller's table guard.
    let h = unsafe { &*p };
    if kind.is_some_and(|k| h.object.kind != k) {
        return Err(-9);
    }
    if h.rights & rights != rights {
        return Err(-13);
    }
    Ok(h)
}

#[cfg(feature = "qualification")]
pub(crate) fn check_handle_index(process: &Process) -> u8 {
    let s = process.state.lock();
    // SAFETY: the process table lock pins the full index for validation.
    unsafe { handle_index::checked_height(s.handle_root) }
}

#[cfg(feature = "console-tests")]
pub(crate) fn fixture_handle_count(process: &Process) -> u64 {
    let state = process.state.lock();
    let mut handle = state.handles;
    let mut count = 0;
    while !handle.is_null() {
        // SAFETY: the process lock pins the handle list and all its links.
        handle = unsafe { (*handle).next };
        count += 1;
    }
    count
}
pub(crate) fn lookup_export(
    process: &Process,
    id: u64,
    rights: u64,
) -> Result<Shared<Object>, i64> {
    let s = process.state.lock();
    let h = checked_handle(&s, id, None, rights)?;
    if ![1, 3, 4].contains(&h.object.kind) {
        return Err(-9);
    }
    if rights & 2 != 0 && crate::ipc::local_receive(&h.object) {
        return Err(-13);
    }
    if !crate::login::permits(process, h.object.login.as_deref()) {
        return Err(-13);
    }
    Ok(h.object.clone())
}
pub(crate) fn lookup(
    process: &Process,
    id: u64,
    kind: u8,
    rights: u64,
) -> Result<Shared<Object>, i64> {
    lookup_rights_with_handle(process, id, kind, |_| Ok(rights)).map(|(object, _)| object)
}

pub(crate) fn lookup_with_rights(
    process: &Process,
    id: u64,
    kind: u8,
    rights: u64,
) -> Result<(Shared<Object>, u64), i64> {
    lookup_rights_with_handle(process, id, kind, |_| Ok(rights))
}

pub(crate) fn mapping_file(process: &Process, id: u64, write: bool) -> Result<Shared<Object>, i64> {
    lookup_rights_with_handle(process, id, 6, |object| {
        if object.fs.as_ref().unwrap().location.kind() == crate::vfs::Kind::Directory {
            return Err(-21);
        }
        Ok(crate::filesystem::READ | if write { crate::filesystem::WRITE } else { 0 })
    })
    .map(|(object, _)| object)
}

fn lookup_rights_with_handle(
    process: &Process,
    id: u64,
    kind: u8,
    required: impl FnOnce(&Object) -> Result<u64, i64>,
) -> Result<(Shared<Object>, u64), i64> {
    let s = process.state.lock();
    let handle = checked_handle(&s, id, Some(kind), 0)?;
    let object = &handle.object;
    let rights = required(object)?;
    if handle.rights & rights != rights {
        return Err(-13);
    }
    let broker_attachment = (handle.rights & RUNAS_REPLY != 0 && matches!(rights, 1 | 4)
        || handle.rights & RUNAS_PAYLOAD != 0 && rights == 2)
        && crate::login::is_runas(process)
        && object
            .login
            .as_ref()
            .is_some_and(|session| session.active());
    if !(crate::login::permits(process, object.login.as_deref())
        || rights == 2 && crate::login::permits_runas(process, object)
        || broker_attachment)
    {
        return Err(-13);
    }
    Ok((object.clone(), handle.rights))
}

pub(crate) fn lookup_runas_payload(process: &Process, id: u64) -> Result<Shared<Object>, i64> {
    let state = process.state.lock();
    let handle = checked_handle(&state, id, Some(crate::ipc::ENDPOINT), 2)?;
    if handle.rights & RUNAS_PAYLOAD == 0
        || !crate::login::is_runas(process)
        || !handle
            .object
            .login
            .as_ref()
            .is_some_and(|session| session.active())
    {
        return Err(-13);
    }
    Ok(handle.object.clone())
}

/// Recover an existing wait handle in its original recipient's table.
/// The broker has authenticated that recipient and the audit boot and PID.
pub(crate) fn existing_completion(process: &Process, child: u64) -> Result<u64, i64> {
    let state = process.state.lock();
    let mut next = state.handles;
    // SAFETY: the table lock pins every entry and its completion reference.
    while let Some(handle) = unsafe { next.as_ref() } {
        if handle.object.kind == crate::process::COMPLETION
            && handle.rights & 1 != 0
            && handle.object.id == child
        {
            return Ok(handle.id);
        }
        next = handle.next;
    }
    Err(-2)
}

/// Private launch objects never cross startup or IPC. The broker is outside
/// the login and can only use these objects through its launch operations.
pub(crate) fn lookup_launch_object(
    process: &Process,
    id: u64,
    kind: ScopedKind,
) -> Result<Shared<Object>, i64> {
    if !matches!(kind, ScopedKind::Principal | ScopedKind::Executable) {
        return Err(-9);
    }
    if process.critical.load(Ordering::Acquire) {
        return lookup(process, id, kind as u8, 1);
    }
    if !crate::login::is_runas(process) {
        return Err(-13);
    }
    let state = process.state.lock();
    let object = &checked_handle(&state, id, Some(kind as u8), 1)?.object;
    if !object
        .login
        .as_ref()
        .is_some_and(|session| session.active())
    {
        return Err(-125);
    }
    Ok(object.clone())
}
pub(crate) fn lookup_binding(process: &Process, id: u64) -> Result<crate::ipc::Binding, i64> {
    let s = process.state.lock();
    let h = checked_handle(&s, id, None, 0)?;
    if ![1, 3, 4].contains(&h.object.kind) {
        return Err(-9);
    }
    if !crate::login::permits(process, h.object.login.as_deref()) {
        return Err(-13);
    }
    let b = h.binding.as_ref().ok_or(-22)?;
    if !b.can_unlink() {
        return Err(-13);
    }
    Ok(b.clone())
}
pub fn close(process: &Process, id: u64) -> Result<u64, i64> {
    let mut last_batch = None;
    let p = {
        let mut s = process.state.lock();
        let p = s.find(id);
        if p.is_null() {
            return Err(-9);
        }
        // SAFETY: table guard serializes list mutation and receive-grant detach.
        unsafe {
            if let Some(grant) = &mut (*p)._grant {
                grant.detach();
            }
            s.handle_root = handle_index::remove(s.handle_root, id);
            let b = (*p).batch;
            let previous = (*p).previous;
            let next = (*p).next;
            if !next.is_null() {
                (*next).previous = previous;
            }
            if !previous.is_null() {
                (*previous).next = next;
            } else if b.is_null() {
                s.handles = next;
            } else {
                (*(*b).data.get()).head = next;
            }
            if !b.is_null() {
                let d = (*b).data.get();
                (*d).count -= 1;
                if (*d).count == 0 {
                    detach_batch(&mut s, b);
                    last_batch = Some(Shared::from_ptr(b));
                }
            }
        }
        p
    };
    // SAFETY: detached entry and optional last table reference are uniquely owned.
    unsafe {
        crate::console_session::closed(&(*p).object);
        #[cfg(not(feature = "qualification"))]
        {
            let entry = &*p;
            if let Some(install) = entry
                .object
                .fs
                .as_ref()
                .and_then(|open| open.install.as_ref())
            {
                install.close(process);
            }
        }
        free_handle(p);
    }
    drop(last_batch);
    Ok(0)
}
unsafe fn free_handle(p: *mut Handle) {
    // SAFETY: caller transfers sole ownership of this detached entry. Take the token
    // before dropping fields, which can retire other objects using this slab.
    unsafe {
        let storage = (*p).storage.take().expect("live handle backing");
        core::ptr::drop_in_place(p);
        drop(storage);
    }
}

pub(crate) const QUEUED: u8 = 0;
pub(crate) const PENDING: u8 = 1;
pub(crate) const COMMITTED: u8 = 2;
/// Send-funded control block. Slot, receive continuation and table independently
/// retain it. Its reference count never duplicates entry references or grants.
pub(crate) struct Batch {
    pub state: AtomicU8,
    pub data: UnsafeCell<BatchData>,
}
// Once linked, table_prev/next belong to the process table lock; graph_prev/next
// belong to GRAPH. Entry fields belong to the receive continuation until COMMITTED,
// then to the table lock. Shared phases use raw field projections: borrowing the
// whole struct would alias independently synchronized neighboring fields.
pub(crate) struct BatchData {
    head: *mut Handle,
    tail: *mut Handle,
    pub count: u64,
    pub first_id: u64,
    table_prev: *mut Batch,
    table_next: *mut Batch,
    pub graph_prev: *mut Batch,
    pub graph_next: *mut Batch,
}
impl Batch {
    pub fn new() -> Result<Shared<Self>, i64> {
        Shared::new(Self {
            state: AtomicU8::new(QUEUED),
            data: UnsafeCell::new(BatchData {
                head: core::ptr::null_mut(),
                tail: core::ptr::null_mut(),
                count: 0,
                first_id: 0,
                table_prev: core::ptr::null_mut(),
                table_next: core::ptr::null_mut(),
                graph_prev: core::ptr::null_mut(),
                graph_next: core::ptr::null_mut(),
            }),
        })
        .map_err(errno)
    }
    /// Private preparation only. Grant acquisition and source pinning share the
    /// sender table critical section, so concurrent last-RECEIVE close cannot win
    /// between source authorization and the additional grant. Bindings never cross.
    pub fn export(
        &self,
        process: &Process,
        id: u64,
        rights: u64,
        destination: Option<&Object>,
    ) -> Result<(), i64> {
        if rights & !7 != 0 {
            return Err(-22);
        }
        let mut storage =
            crate::heap::Allocation::with_layout(core::alloc::Layout::new::<Handle>())
                .map_err(errno)?;
        let broker = destination.is_some_and(crate::ipc::is_runas_endpoint);
        let local_reply = destination.is_some_and(crate::ipc::requires_local_reply);
        let receiver_scope = destination.and_then(|endpoint| endpoint.login.as_deref());
        let (object, grant) = {
            let s = process.state.lock();
            let h = checked_handle(&s, id, None, rights)?;
            if local_reply
                && (rights != 1 || h.rights & 2 == 0 || !crate::ipc::local_receive(&h.object))
            {
                return Err(-13);
            }
            if rights & 2 != 0 && crate::ipc::local_receive(&h.object) {
                return Err(-13);
            }
            if rights & 2 != 0 && crate::ipc::is_runas_endpoint(&h.object) {
                return Err(-13);
            }
            if broker
                && (h.object.kind != crate::ipc::ENDPOINT
                    || !matches!(rights, 2 | 5)
                    || (rights == 2 && !crate::ipc::is_runas_payload(&h.object))
                    || !h
                        .object
                        .login
                        .as_deref()
                        .zip(receiver_scope)
                        .is_some_and(|(sender, receiver)| core::ptr::eq(sender, receiver)))
            {
                return Err(-13);
            }
            if h.object.kind == crate::surface::READ_KIND {
                if rights != crate::surface::READ {
                    return Err(-22);
                }
            } else if ![1, 3, 4].contains(&h.object.kind) {
                return Err(-95);
            }
            if let Some(scope) = h.object.login.as_deref()
                && (!crate::login::permits(process, Some(scope))
                    || !receiver_scope.is_some_and(|recipient| core::ptr::eq(scope, recipient)))
            {
                return Err(-13);
            }
            let grant = crate::ipc::handle_acquire(&h.object, rights)?;
            (h.object.clone(), grant)
        };
        #[cfg(feature = "qualification")]
        {
            // SAFETY: qualification always executes in a pinned guest continuation.
            let t = unsafe { &*task::current() };
            crate::ipc::attachment_tests::checkpoint(t, 5, id, rights);
        }
        // SAFETY: unshared batch and private backing; no table/endpoint lock held.
        unsafe {
            let d = &mut *self.data.get();
            let p = storage.as_mut_ptr().cast::<Handle>();
            p.write(Handle {
                storage: Some(storage),
                id: 0,
                rights: rights
                    | match (broker, rights) {
                        (true, 2) => RUNAS_PAYLOAD,
                        (true, 5) => RUNAS_REPLY,
                        _ => 0,
                    },
                object,
                _grant: grant,
                binding: None,
                next: core::ptr::null_mut(),
                previous: d.tail,
                batch: core::ptr::null_mut(),
                index: handle_index::Links::new(),
            });
            if d.head.is_null() {
                d.head = p;
            } else {
                (*d.tail).next = p;
            }
            d.tail = p;
            d.count += 1;
        }
        Ok(())
    }
    /// Caller owns queued batch under the graph guard or private preparation.
    /// No entry pointer may be used after COMMITTED publication.
    pub unsafe fn endpoints(
        &self,
        mut visit: impl FnMut(&crate::ipc::Endpoint) -> Result<(), i64>,
    ) -> Result<(), i64> {
        // SAFETY: ownership/graph guard excludes entry mutation or destruction.
        unsafe {
            let mut p = (*self.data.get()).head;
            while !p.is_null() {
                let object = &(*p).object;
                if let Some(crate::ipc::Kind::Endpoint(e)) = &object.ipc {
                    visit(e)?;
                }
                p = (*p).next;
            }
        }
        Ok(())
    }
    pub fn prepare_ids(&self, process: &Process) -> Result<(), i64> {
        // SAFETY: sole receive continuation owns a queued batch under graph guard.
        let count = unsafe { (*self.data.get()).count };
        let first = {
            let mut s = process.state.lock();
            s.ids
                .reserve_through(count, i64::MAX as u64)
                .map_err(errno)?
        };
        // SAFETY: still private, IDs initialized preemptibly before table linkage.
        unsafe {
            let d = &mut *self.data.get();
            d.first_id = first;
            let mut p = d.head;
            let mut id = first;
            while !p.is_null() {
                (*p).id = id;
                id += 1;
                p = (*p).next;
            }
        }
        Ok(())
    }
    pub fn link(batch: &Shared<Self>, process: &Process) {
        // SAFETY: fully initialized batch links as one invisible record. Retained
        // table reference survives publication, concurrent close and syscall return.
        unsafe {
            let d = batch.data.get();
            {
                let mut s = process.state.lock();
                (*d).table_prev = core::ptr::null_mut();
                (*d).table_next = s.batches;
                if !s.batches.is_null() {
                    (*(*s.batches).data.get()).table_prev = batch.as_ptr();
                }
                s.batches = batch.as_ptr();
                batch.state.store(PENDING, Ordering::Release);
                core::mem::forget(batch.clone());
            }
            // Pending entries are invisible to consumers. Lock one insertion at
            // a time so an unbounded batch cannot keep interrupts masked.
            let mut p = (*d).head;
            while !p.is_null() {
                (*p).batch = batch.as_ptr();
                (*p).index = handle_index::Links::new();
                let mut s = process.state.lock();
                s.handle_root = handle_index::insert(s.handle_root, p);
                p = (*p).next;
            }
        }
    }
    pub fn rollback(batch: &Shared<Self>, process: &Process) {
        // SAFETY: this continuation owns the pending entries and pins the process.
        unsafe {
            let mut p = (*batch.data.get()).head;
            while !p.is_null() {
                let mut s = process.state.lock();
                s.handle_root = handle_index::remove(s.handle_root, (*p).id);
                p = (*p).next;
            }
        }
        {
            let mut s = process.state.lock();
            // SAFETY: sole receive writer; no consumer can observe pending entries.
            unsafe {
                detach_batch(&mut s, batch.as_ptr());
            }
        }
        batch.state.store(QUEUED, Ordering::Release);
        // SAFETY: transfer the detached membership reference after unlocking.
        unsafe {
            drop(Shared::from_ptr(batch.as_ptr()));
        }
    }
}
unsafe fn detach_batch(s: &mut State, b: *mut Batch) {
    // SAFETY: caller holds table lock and b is a linked membership record.
    unsafe {
        let d = (*b).data.get();
        if (*d).table_prev.is_null() {
            s.batches = (*d).table_next;
        } else {
            (*(*(*d).table_prev).data.get()).table_next = (*d).table_next;
        }
        if !(*d).table_next.is_null() {
            (*(*(*d).table_next).data.get()).table_prev = (*d).table_prev;
        }
        (*d).table_next = core::ptr::null_mut();
        (*d).table_prev = core::ptr::null_mut();
    }
}
impl Drop for Batch {
    fn drop(&mut self) {
        let d = self.data.get_mut();
        assert!(d.graph_next.is_null() && d.graph_prev.is_null());
        while !d.head.is_null() {
            // SAFETY: final reference owns all remaining entries, outside locks.
            unsafe {
                let p = d.head;
                d.head = (*p).next;
                free_handle(p);
            }
        }
    }
}
/// Intrinsic thread links permit allocation-free registration, cancellation and
/// wakeup. Condition lock must cover all queue operations. The default lane is
/// protocol admission (including retained endpoint FIFO membership). INTERNAL is
/// reserved for SleepLock: a continuation may retain protocol admission while
/// acquiring an internal lock, but cannot wait for two internal locks at once.
/// Each lane permits one membership per thread, with allocation-free O(1) removal.
pub struct WaitQueue<const INTERNAL: bool = false> {
    head: *mut Task,
    tail: *mut Task,
    len: usize,
}
// SAFETY: enclosing condition lock serializes links and membership.
unsafe impl<const INTERNAL: bool> Send for WaitQueue<INTERNAL> {}
impl<const INTERNAL: bool> WaitQueue<INTERNAL> {
    pub const fn new() -> Self {
        Self {
            head: NULL,
            tail: NULL,
            len: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn push(&mut self, p: *mut Task) {
        // SAFETY: current continuation registers once, under its condition lock.
        unsafe {
            assert!(!(*p).wait_links::<INTERNAL>().linked.get().read());
            (*p).wait_links::<INTERNAL>().linked.get().write(true);
            (*p).wait_links::<INTERNAL>().prev.get().write(self.tail);
            (*p).wait_links::<INTERNAL>().next.get().write(NULL);
            if self.tail.is_null() {
                self.head = p;
            } else {
                (*self.tail).wait_links::<INTERNAL>().next.get().write(p);
            }
        }
        self.tail = p;
        self.len += 1;
    }
    /// Caller uses the same queue/condition as registration. A notification may
    /// already have detached this continuation; repeated removal is a no-op.
    pub fn remove(&mut self, p: *mut Task) {
        // SAFETY: condition and suspended continuation pin p and linked peers.
        unsafe {
            if !(*p).wait_links::<INTERNAL>().linked.get().read() {
                return;
            }
            let prev = (*p).wait_links::<INTERNAL>().prev.get().read();
            let next = (*p).wait_links::<INTERNAL>().next.get().read();
            if prev.is_null() {
                self.head = next;
            } else {
                (*prev).wait_links::<INTERNAL>().next.get().write(next);
            }
            if next.is_null() {
                self.tail = prev;
            } else {
                (*next).wait_links::<INTERNAL>().prev.get().write(prev);
            }
            (*p).wait_links::<INTERNAL>().linked.get().write(false);
            (*p).wait_links::<INTERNAL>().next.get().write(NULL);
            (*p).wait_links::<INTERNAL>().prev.get().write(NULL);
            self.len -= 1;
        }
    }
    pub fn wake_each(&self, wakes: &mut task::WakeBatch) {
        let mut p = self.head;
        while !p.is_null() {
            wakes.wake(p);
            // SAFETY: condition lock pins every registered continuation.
            unsafe {
                p = (*p).wait_links::<INTERNAL>().next.get().read();
            }
        }
    }
    pub fn front(&self) -> *mut Task {
        self.head
    }
    pub(crate) fn wake_matching(
        &mut self,
        wakes: &mut task::WakeBatch,
        limit: u32,
        matches: impl Fn(&Task) -> bool,
    ) -> u32 {
        let mut count = 0;
        let mut p = self.head;
        while !p.is_null() && count < limit {
            // SAFETY: the condition lock pins the current and next tasks.
            let (next, matched) = unsafe {
                (
                    (*p).wait_links::<INTERNAL>().next.get().read(),
                    matches(&*p),
                )
            };
            if matched {
                self.remove(p);
                wakes.wake(p);
                count += 1;
            }
            p = next;
        }
        count
    }
    pub fn pop(&mut self) -> *mut Task {
        let p = self.head;
        if !p.is_null() {
            self.remove(p);
        }
        p
    }
    pub fn wake_all(&mut self, wakes: &mut task::WakeBatch) {
        loop {
            let p = self.pop();
            if p.is_null() {
                break;
            }
            wakes.wake(p);
        }
    }
}
/// Sleeping, preemptible internal lock. Cancellation wakes a waiter but cannot
/// discard its continuation or release another thread's ownership.
pub struct SleepLock(Lock<SleepState>);
struct SleepState {
    owner: u64,
    wait: WaitQueue<true>,
}
pub struct SleepGuard<'a>(&'a SleepLock, *mut Task);
impl SleepLock {
    #[cfg(any(
        feature = "console-tests",
        feature = "m38c-install-close-test",
        feature = "m39e-mapping-tests"
    ))]
    pub(crate) fn waiter_count(&self) -> usize {
        self.0.lock().wait.len()
    }
    pub const fn new() -> Self {
        Self(Lock::new(SleepState {
            owner: 0,
            wait: WaitQueue::new(),
        }))
    }
    /// Returns Invalid when cancellation wins before ownership; callers must
    /// unwind their ordinary local resources before the syscall safe point.
    pub fn lock(&self) -> Result<SleepGuard<'_>, Error> {
        self.acquire(false)
    }
    /// Acquire without parking or reentering a lock owned by this continuation.
    /// Used by frame reclaim, which can be called with other VM locks held.
    pub(crate) fn try_lock(&self) -> Option<SleepGuard<'_>> {
        crate::ipc::assert_vm_order();
        let p = task::current();
        if p.is_null() {
            return None;
        }
        let mut state = self.0.try_lock()?;
        if state.owner != 0 {
            return None;
        }
        // SAFETY: the current continuation pins its task until this call returns.
        state.owner = unsafe { (*p).id };
        drop(state);
        Some(SleepGuard::new(self))
    }
    /// Mandatory destruction must finish even when the current caller is cancelled.
    pub fn cleanup(&self) -> SleepGuard<'_> {
        self.acquire(true).expect("uncancellable cleanup lock")
    }
    fn acquire(&self, cleanup: bool) -> Result<SleepGuard<'_>, Error> {
        crate::ipc::assert_vm_order();
        let p = task::current();
        // Before START, callers exclusively own private construction state.
        if p.is_null() {
            return Ok(SleepGuard::new(self));
        }
        // SAFETY: current execution ownership pins p and its immutable identity.
        let id = unsafe { (*p).id };
        loop {
            let flags = arch::disable();
            let mut s = self.0.lock();
            // SAFETY: current execution pins its task/process while acquiring.
            let caller = unsafe { &*p };
            let cancelled = caller.space.terminating.load(Ordering::Acquire);
            if cancelled && !cleanup {
                #[cfg(feature = "qualification")]
                tests::INTERNAL_CANCEL_RETURNS.fetch_add(1, Ordering::Release);
                drop(s);
                arch::restore(flags);
                return Err(Error::Invalid);
            }
            if s.owner == 0 {
                s.owner = id;
                drop(s);
                arch::restore(flags);
                return Ok(SleepGuard::new(self));
            }
            assert_ne!(s.owner, id, "recursive internal lock");
            #[cfg(feature = "qualification")]
            tests::VM_WAITS.fetch_add(1, Ordering::Relaxed);
            if cleanup && caller.storage_commit_active() {
                task::prepare_io_park(p);
            } else {
                task::prepare_park(p);
            }
            s.wait.push(p);
            #[cfg(feature = "qualification")]
            crate::ipc::tests::sleep_registered(p);
            drop(s);
            task::park(flags);
            let mut s = self.0.lock();
            s.wait.remove(p);
            // A grant that won before cancellation retains ordinary ownership;
            // a cancelled ungranted call returns through its caller’s cleanup.
            if s.owner == id {
                return Ok(SleepGuard::new(self));
            }
        }
    }
}
impl<'a> SleepGuard<'a> {
    fn new(lock: &'a SleepLock) -> Self {
        let p = task::current();
        if !p.is_null() {
            // SAFETY: execution ownership pins the continuation across migration.
            unsafe {
                (*p).vm_owned.fetch_add(1, Ordering::Relaxed);
            }
        }
        Self(lock, p)
    }
}
impl Drop for SleepGuard<'_> {
    fn drop(&mut self) {
        assert_eq!(
            task::current(),
            self.1,
            "VM guard transferred across continuations"
        );
        if self.1.is_null() {
            return;
        }
        crate::ipc::assert_vm_order();
        // SAFETY: this continuation owns the guard even after migration.
        unsafe {
            assert!((*task::current()).vm_owned.fetch_sub(1, Ordering::Relaxed) > 0);
        }
        let flags = arch::disable();
        let mut wakes = task::WakeBatch::new();
        let mut s = self.0.0.lock();
        s.owner = 0;
        loop {
            let p = s.wait.pop();
            if p.is_null() {
                break;
            }
            // SAFETY: condition queue and suspended call pin the waiter/process.
            let task = unsafe { &*p };
            wakes.wake(p);
            if !task.space.terminating.load(Ordering::Acquire) || task.storage_commit_active() {
                s.owner = task.id;
                break;
            }
        }
        drop(s);
        wakes.publish();
        arch::restore(flags);
    }
}
fn errno(error: Error) -> i64 {
    if error == Error::Exhausted { -12 } else { -22 }
}
pub fn syscall(task: &Task, number: u64, a: u64) -> Result<u64, i64> {
    let process = &task.space;
    match number {
        6 => {
            let mut desc = [0u8; 48];
            // SAFETY: current thread pins its process; copy acquires the VM lock.
            unsafe {
                process.copy_user(a, &mut desc).map_err(|_| -14)?;
            }
            let mut words = [0u64; 6];
            for (i, word) in words.iter_mut().enumerate() {
                *word = u64::from_le_bytes(desc[i * 8..i * 8 + 8].try_into().unwrap());
            }
            if words[0] != 48 || words[1] != 1 || words[2] != 0 {
                return Err(-22);
            }
            let p = task::construct_thread(task, words[3], words[4], words[5]).map_err(errno)?;
            // SAFETY: exclusive unpublished thread; handle is acquired before publication.
            unsafe {
                let result = install(process, (*p).completion.as_ref().unwrap().clone(), 1);
                match result {
                    Ok(handle) => {
                        if !process.add(p) {
                            let _ = close(process, handle);
                            task::discard_thread(p);
                            return Err(-22);
                        }
                        task::publish(
                            p,
                            ((*p).id % arch::CPU_COUNT.load(Ordering::Acquire)) as usize,
                        );
                        Ok(handle)
                    }
                    Err(e) => {
                        task::discard_thread(p);
                        Err(errno(e))
                    }
                }
            }
        }
        8 => {
            let object = lookup(process, a, 2, 1)?;
            if object.id == task.id {
                return Err(-35);
            }
            loop {
                let flags = arch::disable();
                let s = process.state.lock();
                // SAFETY: process lock exclusively protects completion state.
                let d = unsafe { &mut *object.data.get() };
                if d.done {
                    let status = d.status;
                    drop(s);
                    arch::restore(flags);
                    return Ok(status);
                }
                if process.terminating.load(Ordering::Acquire) {
                    drop(s);
                    arch::restore(flags);
                    return Err(-125);
                }
                task::prepare_park(task as *const Task as *mut Task);
                d.wait.push(task as *const Task as *mut Task);
                drop(s);
                task::park_job_boundary(flags);
                let _s = process.state.lock();
                // SAFETY: waiter pins object and condition lock protects queue removal.
                unsafe {
                    (*object.data.get())
                        .wait
                        .remove(task as *const Task as *mut Task);
                }
            }
        }
        9 => {
            let mut desc = [0u8; 32];
            // SAFETY: current thread pins its process; copy acquires the VM lock.
            unsafe {
                process.copy_user(a, &mut desc).map_err(|_| -14)?;
            }
            let word = |i: usize| u64::from_le_bytes(desc[i * 8..i * 8 + 8].try_into().unwrap());
            if word(0) != 32 || word(1) != 1 || word(3) != 0 {
                return Err(-22);
            }
            if word(2) != 0 {
                return Err(-95);
            }
            install(process, Object::new(1, 0).map_err(errno)?, 7).map_err(errno)
        }
        10..=12 => mutex(task, number, a),
        13 => close(process, a),
        14 => {
            let mut desc = [0u8; 40];
            // SAFETY: current thread pins process; copy serializes with VM changes.
            unsafe {
                process.copy_user(a, &mut desc).map_err(|_| -14)?;
            }
            let word = |i: usize| u64::from_le_bytes(desc[i * 8..i * 8 + 8].try_into().unwrap());
            if word(0) != 40 || word(1) != 1 || word(4) == 0 || word(3) > word(4) {
                return Err(-22);
            }
            if word(2) != 0 {
                return Err(-95);
            }
            let object = Object::new(3, 0).map_err(errno)?;
            // SAFETY: exclusive unpublished object; no lookup can yet observe it.
            unsafe {
                (*object.data.get()).count = word(3);
                (*object.data.get()).maximum = word(4);
            }
            install(process, object, 7).map_err(errno)
        }
        15..=16 => semaphore(task, number, a),
        _ => Err(-38),
    }
}
/// Counting semaphore with FIFO direct grants. An acquisition pins its object
/// across close and sleep. The object lock serializes count, queue and grants;
/// its release/acquire fences publish producer data to the consuming thread.
fn semaphore(task: &Task, number: u64, handle: u64) -> Result<u64, i64> {
    let process = &task.space;
    let object = lookup(process, handle, 3, if number == 16 { 4 } else { 2 })?;
    let p = task as *const Task as *mut Task;
    loop {
        let flags = arch::disable();
        let mut wakes = task::WakeBatch::new();
        let s = object.condition.lock();
        // SAFETY: object reference pins state; condition lock protects all fields.
        let d = unsafe { &mut *object.data.get() };
        if number == 16 {
            loop {
                let waiter = d.wait.pop();
                if waiter.is_null() {
                    break;
                }
                let granted = task::grant(waiter, || {
                    // SAFETY: condition lock protects this waiter's grant bit.
                    unsafe {
                        (*waiter).semaphore_granted.get().write(true);
                    }
                    #[cfg(feature = "qualification")]
                    tests::semaphore_handoff(waiter, &mut d.last_grant);
                });
                wakes.wake(waiter);
                if granted {
                    drop(s);
                    wakes.publish();
                    arch::restore(flags);
                    return Ok(0);
                }
            }
            let result = if d.count == d.maximum {
                Err(-75)
            } else {
                d.count += 1;
                Ok(0)
            };
            drop(s);
            wakes.publish();
            arch::restore(flags);
            return result;
        }
        if process.terminating.load(Ordering::Acquire) {
            drop(s);
            arch::restore(flags);
            return Err(-125);
        }
        if d.count != 0 {
            let granted = task::grant(p, || d.count -= 1);
            drop(s);
            arch::restore(flags);
            return if granted { Ok(0) } else { Err(-125) };
        }
        // SAFETY: one outstanding wait per thread, condition lock held.
        unsafe {
            task.semaphore_granted.get().write(false);
        }
        #[cfg(feature = "qualification")]
        tests::semaphore_wait(task);
        task::prepare_park(p);
        d.wait.push(p);
        #[cfg(feature = "qualification")]
        shared_tests::registered(task);
        drop(s);
        task::park_job_boundary(flags);
        let s = object.condition.lock();
        // SAFETY: call pins object/task, condition lock protects removal and grant.
        unsafe {
            (*object.data.get()).wait.remove(p);
            if task.semaphore_granted.get().read() {
                task.semaphore_granted.get().write(false);
                drop(s);
                #[cfg(feature = "qualification")]
                tests::semaphore_grant_return();
                return Ok(0);
            }
        }
        drop(s);
    }
}
fn mutex(task: &Task, number: u64, handle: u64) -> Result<u64, i64> {
    let process = &task.space;
    let object = lookup(process, handle, 1, if number == 12 { 4 } else { 2 })?;
    let p = task as *const Task as *mut Task;
    loop {
        let mut wakes = task::WakeBatch::new();
        let flags = arch::disable();
        let s = object.condition.lock();
        // SAFETY: object condition protects state; ownership links use their own lock.
        let m = unsafe { &mut *object.data.get() };
        let result = if number == 12 {
            if m.owner != p {
                Err(-1)
            } else {
                // SAFETY: condition proves p owns object; helper locks its list.
                unsafe {
                    unlink_owner(p, object.as_ptr());
                }
                m.owner = NULL;
                loop {
                    let waiter = m.wait.pop();
                    if waiter.is_null() {
                        break;
                    }
                    // The old owner is detached before taking the new list lock.
                    // Commit owner and list link together under the park interlock.
                    #[cfg(feature = "qualification")]
                    shared_tests::handoff_window(waiter, false);
                    // SAFETY: queue pins waiter; the object condition is held.
                    let granted = unsafe { attach_owner(waiter, &object, m) };
                    if granted {
                        #[cfg(feature = "qualification")]
                        shared_tests::handoff_window(waiter, true);
                        #[cfg(feature = "qualification")]
                        {
                            // SAFETY: selected waiter is pinned by this condition.
                            let ticket = unsafe { (*waiter).wait_ticket.load(Ordering::Relaxed) };
                            assert!(ticket > m.last_grant, "mutex granted out of FIFO order");
                            m.last_grant = ticket;
                            tests::handoff();
                        }
                    }
                    wakes.wake(waiter);
                    if granted {
                        break;
                    }
                }
                Ok(0)
            }
        } else if m.abandoned {
            Err(-130)
        } else if m.owner == p {
            Err(-35)
        } else if process.terminating.load(Ordering::Acquire) {
            Err(-125)
        } else if m.owner.is_null() {
            // SAFETY: current execution pins p; condition lock held.
            if unsafe { attach_owner(p, &object, m) } {
                Ok(0)
            } else {
                Err(-125)
            }
        } else if number == 11 {
            Err(-16)
        } else {
            #[cfg(feature = "qualification")]
            {
                let ticket = tests::CONTENTIONS.fetch_add(1, Ordering::AcqRel) + 1;
                task.wait_ticket.store(ticket, Ordering::Relaxed);
            }
            task::prepare_park(p);
            m.wait.push(p);
            #[cfg(feature = "qualification")]
            shared_tests::registered(task);
            drop(s);
            task::park_job_boundary(flags);
            let s = object.condition.lock();
            // SAFETY: waiter pins object and holds its condition lock.
            let m = unsafe { &mut *object.data.get() };
            m.wait.remove(p);
            if m.owner == p {
                return Ok(0);
            }
            drop(s);
            continue;
        };
        drop(s);
        wakes.publish();
        arch::restore(flags);
        return result;
    }
}
/// Caller holds object's condition and pins the candidate. The list reference
/// pins the object until unlock/abandonment, independently of all handles.
unsafe fn attach_owner(p: *mut Task, object: &Shared<Object>, m: &mut ObjectData) -> bool {
    // SAFETY: pinned thread; order condition -> ownership -> park.
    unsafe {
        let _owned = (*p).ownership.lock();
        task::grant(p, || {
            object.owner_next.get().write((*p).owned.get().read());
            (*p).owned.get().write(object.as_ptr());
            core::mem::forget(object.clone());
            m.owner = p;
        })
    }
}
unsafe fn unlink_owner(p: *mut Task, object: *mut Object) {
    // SAFETY: condition lock proves ownership and pins p until detachment. All
    // links traversed here use only the one owner's list lock.
    unsafe {
        let _owned = (*p).ownership.lock();
        let mut link = (*p).owned.get();
        while *link != object {
            assert!(!(*link).is_null());
            link = (*(*link)).owner_next.get();
        }
        *link = (*object).owner_next.get().read();
        (*object).owner_next.get().write(core::ptr::null_mut());
        drop(Shared::from_ptr(object));
    }
}

#[cfg(feature = "qualification")]
#[path = "thread_tests.rs"]
pub mod tests;

#[cfg(feature = "qualification")]
#[path = "shared_sync_tests.rs"]
pub mod shared_tests;

#[cfg(feature = "qualification")]
pub(crate) fn exhaust_handle_ids(process: &Process) {
    process.state.lock().ids.reserve(i64::MAX as u64).unwrap();
}

#[cfg(feature = "qualification")]
pub(crate) fn storage_layouts() {
    let layout = core::alloc::Layout::new::<Handle>();
    crate::log!(
        "M9D_LAYOUT handle size={} align={}\n",
        layout.size(),
        layout.align()
    );
    for (name, layout) in [
        ("object", Shared::<Object>::layout()),
        ("batch", Shared::<Batch>::layout()),
        ("process", Shared::<Process>::layout()),
    ] {
        crate::log!(
            "M9D_LAYOUT {} size={} align={}\n",
            name,
            layout.size(),
            layout.align()
        );
    }
}

/// Numeric observation only; caller retains the handle during qualification.
#[cfg(feature = "qualification")]
pub(crate) fn storage_address(process: &Process, id: u64) -> usize {
    let state = process.state.lock();
    let p = state.find(id);
    assert!(!p.is_null());
    assert_eq!(p as usize % core::mem::align_of::<Handle>(), 0);
    p as usize
}

/// Grant pin and RECEIVE acquisition share the parent table critical section.
/// Table entries retain object identity; directory publication bindings stay local.
pub(crate) fn startup_grant(
    parent: &Process,
    child: &Process,
    id: u64,
    rights: u64,
) -> Result<crate::process::Grant, i64> {
    let storage = HandleStorage::new(child)?;
    #[cfg(feature = "qualification")]
    crate::process_tests::checkpoint(1);
    let (mut object, grant, kind) = {
        let s = parent.state.lock();
        let h = checked_handle(&s, id, None, rights)?;
        if rights & 2 != 0 && crate::ipc::local_receive(&h.object) {
            return Err(-13);
        }
        let child_permitted = if crate::ipc::is_runas_endpoint(&h.object) {
            rights == 2
                && parent.critical.load(Ordering::Acquire)
                && crate::login::permits_runas(child, &h.object)
        } else {
            crate::login::permits(child, h.object.login.as_deref())
        };
        if !crate::login::permits(parent, h.object.login.as_deref()) || !child_permitted {
            return Err(-13);
        }
        let mask = match h.object.kind {
            1 | 3 | 4 => 7,
            5 => 3,
            6 => 63,
            8 => 25,
            9 => 27,
            10 => 28,
            11 => 65,
            12 => 127,
            crate::streams::PIPE_READ => crate::filesystem::READ,
            crate::streams::PIPE_WRITE => crate::filesystem::WRITE,
            _ => return Err(-95),
        };
        if rights & !mask != 0 {
            return Err(-22);
        }
        // Only bootstrap init can fund a new owner of a graphics open.
        // Its grantee may use the shared description but cannot redelegate it.
        if !cfg!(feature = "legacy-graphics-diagnostics")
            && h.object
                .fs
                .as_ref()
                .is_some_and(crate::device::OpenFile::is_graphics)
            && !parent.critical.load(Ordering::Acquire)
        {
            return Err(-13);
        }
        if (8..=10).contains(&h.object.kind) && h.rights & 8 == 0 {
            return Err(-13);
        }
        if (11..=12).contains(&h.object.kind) {
            if h.rights & crate::console_session::DELEGATE == 0 {
                return Err(-13);
            }
            crate::console_session::validate_grant(&h.object, rights)?;
        }
        let grant = crate::ipc::handle_acquire(&h.object, rights)?;
        (h.object.clone(), grant, h.object.kind as u64)
    };
    if let Some(source) = &object.authority {
        if !source.active() {
            return Err(-13);
        }
        let scope = child.input_domain.as_ref().ok_or(-13)?;
        if !scope
            .parent
            .as_ref()
            .is_some_and(|p| core::ptr::eq(&**p, &**source))
        {
            return Err(-13);
        }
        let mut scoped = Object::new(object.kind, object.id).map_err(errno)?;
        scoped.authority = Some(scope.clone());
        scoped.seat = match &object.seat {
            Some(crate::seat::Object::Subscription(reader)) => Some(
                crate::seat::Object::Subscription(reader.derived(scope.clone())?),
            ),
            other => other.clone(),
        };
        if let Some(crate::seat::Object::Control(owner)) = &scoped.seat {
            scoped.authority_watch = Some(crate::authority::Token::register(
                scope,
                crate::authority::Queue::SeatOwner(owner.clone(), scope.clone()),
            )?);
        }
        if let Some(open) = &object.fs {
            // Filesystem open binds the domain only for raw input queues.
            debug_assert!(open.is_raw_input());
            scoped.fs = Some(crate::device::OpenFile::new_authorized(
                open.location.clone(),
                rights,
                Some(scope.clone()),
            )?);
        }
        object = scoped;
    }
    #[cfg(feature = "qualification")]
    crate::process_tests::checkpoint(2);
    let HandleStorage { mut storage, id } = storage;
    let p = storage.as_mut_ptr().cast::<Handle>();
    let mut s = child.state.lock();
    // SAFETY: private child and table-locked insertion own initialized backing.
    unsafe {
        p.write(Handle {
            storage: Some(storage),
            id,
            rights,
            object,
            _grant: grant,
            binding: None,
            next: core::ptr::null_mut(),
            previous: core::ptr::null_mut(),
            batch: core::ptr::null_mut(),
            index: handle_index::Links::new(),
        });
        s.insert_handle(p);
    }
    Ok(crate::process::Grant {
        handle: id,
        kind,
        rights,
    })
}
pub(crate) fn describe(process: &Process, id: u64) -> Result<crate::process::Grant, i64> {
    if id == 0 {
        return Ok(crate::process::Grant {
            handle: 0,
            kind: 0,
            rights: 0,
        });
    }
    let s = process.state.lock();
    let h = checked_handle(&s, id, None, 0)?;
    Ok(crate::process::Grant {
        handle: id,
        kind: h.object.kind as u64,
        rights: h.rights,
    })
}
/// # Safety
/// Takes the sole unpublished child owner on success. On error the caller must
/// discard it after this function releases all commit locks.
pub(crate) struct Publication {
    completion: PreparedHandle,
    controller: Option<PreparedHandle>,
}

/// Pin a descriptor eligible for hosted spawn and read its rights under the
/// same lock. Only opt-in files/directories, pipes and captured streams cross.
pub(crate) fn hosted_descriptor(process: &Process, id: u64) -> Result<(Shared<Object>, u64), i64> {
    let table = process.state.lock();
    let handle = checked_handle(&table, id, None, 0)?;
    let object = &handle.object;
    match object.kind {
        6 if object
            .fs
            .as_ref()
            .is_some_and(|file| file.hosted_cursor.is_some()) => {}
        crate::streams::PIPE_READ | crate::streams::PIPE_WRITE | crate::streams::HOSTED_STREAM => {}
        _ => return Err(-95),
    }
    Ok((object.clone(), handle.rights))
}
pub(crate) struct PreparedHandle {
    pointer: *mut Handle,
    pub id: u64,
}
impl PreparedHandle {
    pub(crate) fn new(process: &Process, object: Shared<Object>, rights: u64) -> Result<Self, i64> {
        let HandleStorage { mut storage, id } = HandleStorage::new(process)?;
        let pointer = storage.as_mut_ptr().cast::<Handle>();
        // SAFETY: exclusive allocated handle backing, not visible until commit.
        unsafe {
            pointer.write(Handle {
                storage: Some(storage),
                id,
                rights,
                object,
                _grant: None,
                binding: None,
                next: core::ptr::null_mut(),
                previous: core::ptr::null_mut(),
                batch: core::ptr::null_mut(),
                index: handle_index::Links::new(),
            });
        }
        Ok(Self { pointer, id })
    }
    pub(crate) fn commit(self, t: &Task, effect: impl FnOnce()) -> Result<u64, i64> {
        self.commit_checked(t, || Ok(()), effect)
    }
    pub(crate) fn commit_checked(
        mut self,
        t: &Task,
        admit: impl FnOnce() -> Result<(), i64>,
        effect: impl FnOnce(),
    ) -> Result<u64, i64> {
        let mut state = t.space.state.lock();
        if t.space.terminating.load(Ordering::Acquire) {
            return Err(-125);
        }
        let mut error = None;
        if !task::grant(task::current(), || {
            if let Err(e) = admit() {
                error = Some(e);
                return;
            }
            self.link(&mut state);
            effect();
        }) {
            return Err(-125);
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(self.id)
    }
    fn link(&mut self, state: &mut State) {
        // SAFETY: parent table is locked; publication transfers the private node.
        unsafe {
            state.insert_handle(self.pointer);
        }
        self.pointer = core::ptr::null_mut();
    }
}
impl Drop for PreparedHandle {
    fn drop(&mut self) {
        if !self.pointer.is_null() {
            // SAFETY: node was never linked, or publication would have cleared it.
            unsafe {
                free_handle(self.pointer);
            }
        }
    }
}
impl Publication {
    pub(crate) fn new(
        parent: &Task,
        child: &Task,
        controller: Option<Shared<Object>>,
    ) -> Result<Self, i64> {
        Self::new_for(&parent.space, child, controller)
    }

    pub(crate) fn new_for(
        recipient: &Process,
        child: &Task,
        controller: Option<Shared<Object>>,
    ) -> Result<Self, i64> {
        let controller = controller
            .map(|o| PreparedHandle::new(recipient, o, 1))
            .transpose()?;
        let done = child.space.completion.as_ref().unwrap().clone();
        let mut object = Object::new(crate::process::COMPLETION, done.id).map_err(errno)?;
        object.process = Some(done);
        object.loan_controller = controller.as_ref().map_or(0, |h| h.id);
        object.authority = child.space.input_domain.clone();
        Ok(Self {
            completion: PreparedHandle::new(recipient, object, 1)?,
            controller,
        })
    }
    /// # Safety
    /// Caller exclusively owns child and transfers it only on success. All
    /// resource acquisition precedes this allocation-free publication boundary.
    pub(crate) unsafe fn commit(
        self,
        parent: &Task,
        child: *mut Task,
        job_generation: Option<u64>,
    ) -> Result<u64, i64> {
        // SAFETY: conventional spawn publishes to the current parent.
        unsafe { self.commit_for(parent, &parent.space, child, job_generation, None) }
    }

    /// # Safety
    /// Sole child ownership as in commit. Recipient is the exact process
    /// used to reserve the completion handle in new_for. For brokered
    /// publication it is also the child's client lifetime owner.
    pub(crate) unsafe fn commit_for(
        mut self,
        parent: &Task,
        recipient: &Process,
        child: *mut Task,
        job_generation: Option<u64>,
        broker: Option<&crate::login::BrokerLaunch>,
    ) -> Result<u64, i64> {
        #[cfg(feature = "qualification")]
        crate::process_tests::checkpoint(3);
        // SAFETY: unpublished child is pinned by the caller through commit.
        let domain = unsafe { &*child }.space.input_domain.clone();
        #[cfg(feature = "console-tests")]
        crate::console_tests::checkpoint(32);
        let effects = domain
            .as_ref()
            .map(|a| a.gate.0.lock())
            .transpose()
            .map_err(crate::filesystem::errno)?;
        if domain.as_ref().is_some_and(|a| !a.active()) {
            return Err(-13);
        }
        // SAFETY: still privately owned; clone survives runnable publication.
        let job = unsafe { &*child }.space.job.clone();
        // SAFETY: still privately owned; clone pins login state across publication.
        let login = unsafe { &*child }.space.login.clone();
        let mut login_admission = match (login.as_ref(), broker.map(|broker| &broker.proof)) {
            (Some(session), Some(proof)) => Some(session.admit_verified(proof)?),
            (Some(session), None) => Some(session.admit()?),
            (None, Some(_)) => return Err(-13),
            (None, None) => None,
        };
        let mut admission = match (job.as_ref(), job_generation) {
            (Some(job), Some(expected)) => Some(job.admit_launch(expected)?),
            (Some(job), None) => Some(job.admit()?),
            (None, Some(1..)) => return Err(-116),
            (None, _) => None,
        };
        // SAFETY: the child's private immutable owner is pinned through commit.
        let owner = unsafe { &*child }.space.delegation_owner.clone();
        let mut delegation = owner.as_ref().map(|owner| owner.delegations.lock());
        if delegation.as_ref().is_some_and(|gate| gate.is_none()) {
            return Err(-125);
        }
        let mut state = recipient.state.lock();
        let result = task::commit_process(parent, child, broker, || {
            if let Some(login) = &mut login_admission {
                // SAFETY: first publication of the child still owned by caller.
                login.link(unsafe { &(*child).space });
            }
            if let Some(job) = &mut admission {
                // SAFETY: first admission of this private child under its job
                // lock, before the scheduler can expose the task to a CPU.
                unsafe { job.link(&(*child).space) };
            }
            if let Some(members) = delegation.as_mut().and_then(|gate| gate.as_mut()) {
                // SAFETY: first admission under the exact waiting client's gate.
                let process = unsafe { &(*child).space };
                process.io_recovery.store(true, Ordering::Release);
                // SAFETY: the task is still unpublished and its links are unused.
                unsafe { members.link(process) };
            }
            if let Some(controller) = &mut self.controller {
                controller.link(&mut state);
            }
            self.completion.link(&mut state);
        });
        drop(state);
        drop(delegation);
        drop(admission);
        drop(login_admission);
        result?;
        drop(effects);
        #[cfg(feature = "console-tests")]
        crate::console_tests::checkpoint(33);
        Ok(self.completion.id)
    }
}
pub(crate) unsafe fn publish_process(parent: &Task, child: *mut Task) -> Result<u64, i64> {
    // SAFETY: forwarded sole unpublished child ownership from caller.
    unsafe { Publication::new(parent, &*child, None)?.commit(parent, child, None) }
}

/// A funded, invisible return handle in another live process. Batch publication
/// reuses attachment-table visibility, but transports no IPC attachment. The
/// retained table metadata contains no address space or process reference.
pub(crate) struct ReturnSlot {
    batch: Shared<Batch>,
    table: Shared<Lock<State>>,
    pub id: u64,
    published: bool,
}
// SAFETY: the sole transaction owner moves this record. Private batch entries
// are owner-exclusive until release publication; committed entries and table
// membership use the table lock. Both retained metadata allocations stay pinned.
unsafe impl Send for ReturnSlot {}
impl ReturnSlot {
    pub(crate) fn new(process: &Process, object: Shared<Object>, rights: u64) -> Result<Self, i64> {
        let mut handle = PreparedHandle::new(process, object, rights)?;
        let batch = Batch::new()?;
        // SAFETY: private batch and entry, with immutable reserved identity.
        unsafe {
            let d = &mut *batch.data.get();
            d.head = handle.pointer;
            d.tail = handle.pointer;
            d.count = 1;
            d.first_id = handle.id;
        }
        handle.pointer = core::ptr::null_mut();
        Batch::link(&batch, process);
        Ok(Self {
            batch,
            table: process.state.clone(),
            id: handle.id,
            published: false,
        })
    }
    pub(crate) fn publish(&mut self) {
        self.batch.state.store(COMMITTED, Ordering::Release);
        self.published = true;
    }
}
impl Drop for ReturnSlot {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        let detached = {
            let mut state = self.table.lock();
            let b = self.batch.as_ptr();
            // SAFETY: table lock pins membership. Teardown clears the table root
            // and index together. The one private entry remains pinned by self.
            unsafe {
                if handle_index::find(state.handle_root, self.id).is_null() {
                    None
                } else {
                    state.handle_root = handle_index::remove(state.handle_root, self.id);
                    detach_batch(&mut state, b);
                    Some(Shared::from_ptr(b))
                }
            }
        };
        drop(detached);
    }
}
