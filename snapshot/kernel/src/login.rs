//! Kernel-owned local login lifetime and process credentials. Origin session
//! membership controls desktop and teardown. Effective credentials control
//! filesystem operations. The admission lock nests outside process
//! publication. Closing drops that lock before terminating any member.
use crate::{
    directory_index::{Index, Node},
    filesystem,
    fs_ref::{Pending, Retire, Strong},
    heap::Segmented,
    shared::Shared,
    sync::{Guard, Lock},
    task::Task,
    threads::{self, Object, Process},
    vfs::{Location, Sleeping},
};
use core::{
    cell::UnsafeCell,
    ptr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use gultall_core::{
    account::{Home, NAME_BYTES},
    acl::{SYSTEM, Uuid},
};

const KIND: u8 = threads::ScopedKind::Login as u8;
const MAINTENANCE: u32 = 2;
const NULL: *const Process = ptr::null();
static IDS: AtomicU64 = AtomicU64::new(1);
static ACTIVE: Sleeping<Option<Local>> = Sleeping::new(None);
#[cfg(not(feature = "qualification"))]
static AUDIT_BOOT: Lock<Option<[u8; 16]>> = Lock::new(None);

#[cfg(not(feature = "qualification"))]
fn audit_boot() -> Result<[u8; 16], i64> {
    let existing = *AUDIT_BOOT.lock();
    Ok(if let Some(boot) = existing {
        boot
    } else {
        use gultall_core::block::BlockError;
        let random = crate::block::gpt::Guid::random().map_err(|error| match error {
            BlockError::Unsupported => -95,
            _ => -5,
        })?;
        *AUDIT_BOOT.lock().get_or_insert(random.bytes())
    })
}

fn transition_id(task: &Task, sequence: u64) -> Result<[u8; 32], i64> {
    #[cfg(feature = "qualification")]
    {
        let _ = (task, sequence);
        Err(-95)
    }
    #[cfg(not(feature = "qualification"))]
    {
        let process = task.space.completion.as_ref().ok_or(-9)?;
        let mut output = [0; 32];
        output[..16].copy_from_slice(&audit_boot()?);
        output[16..24].copy_from_slice(&process.id.to_le_bytes());
        output[24..].copy_from_slice(&sequence.to_le_bytes());
        Ok(output)
    }
}

fn copy_audit(task: &Task, output: u64, bytes: &[u8]) -> Result<u64, i64> {
    let vm = task.space.resident().map_err(|_| -125)?;
    vm.writable(output, bytes.len() as u64).map_err(|_| -14)?;
    vm.write(output, bytes).map_err(|_| -14)?;
    Ok(0)
}

#[cfg(not(feature = "qualification"))]
fn audit_identity(task: &Task, output: u64) -> Result<u64, i64> {
    let completion = task.space.completion.as_ref().ok_or(-9)?;
    let mut bytes = [0; 24];
    bytes[..16].copy_from_slice(&audit_boot()?);
    bytes[16..].copy_from_slice(&completion.id.to_le_bytes());
    copy_audit(task, output, &bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PolicyState {
    Ready,
    Updating,
    Uncertain,
}

struct PolicyGate {
    generation: u64,
    state: PolicyState,
}

// One installed primary policy. Retain an uncertain write across logouts.
// Writers mark intent here before disk I/O. Brokered publication holds this
// lock briefly with the session lock, through insertion on the runnable queue.
static POLICY: Lock<PolicyGate> = Lock::new(PolicyGate {
    generation: 1,
    state: PolicyState::Ready,
});

pub(crate) fn policy_generation() -> Result<u64, i64> {
    let policy = POLICY.lock();
    if policy.state != PolicyState::Ready {
        return Err(-11);
    }
    Ok(policy.generation)
}

fn manage_policy(operation: u64, generation: u64) -> Result<u64, i64> {
    if operation == 0 && generation == 0 {
        return policy_generation();
    }
    let mut policy = POLICY.lock();
    match operation {
        1 if generation == 0 => {
            if policy.state == PolicyState::Updating {
                return Err(-16);
            }
            policy.generation = policy
                .generation
                .checked_add(1)
                .filter(|value| *value <= i64::MAX as u64)
                .ok_or(-75)?;
            policy.state = PolicyState::Updating;
            Ok(policy.generation)
        }
        2 | 3 if generation != 0 => {
            if policy.generation != generation || policy.state != PolicyState::Updating {
                return Err(-116);
            }
            policy.state = if operation == 2 {
                PolicyState::Ready
            } else {
                PolicyState::Uncertain
            };
            Ok(0)
        }
        _ => Err(-22),
    }
}

struct Local {
    session: Strong<Session>,
    directory: Option<Shared<Object>>,
    unlock: Option<Strong<Session>>,
}

// SAFETY: the directory's identity is immutable after publication and IPC
// synchronizes its entries internally. ACTIVE serializes access to its owner.
unsafe impl Send for Local {}

struct Links {
    previous: *const Process,
    next: *const Process,
    linked: bool,
}

pub(crate) struct Membership {
    links: UnsafeCell<Links>,
    admitted: AtomicBool,
}

impl Membership {
    pub(crate) const fn new() -> Self {
        Self {
            links: UnsafeCell::new(Links {
                previous: NULL,
                next: NULL,
                linked: false,
            }),
            admitted: AtomicBool::new(false),
        }
    }

    pub(crate) fn admitted(&self) -> bool {
        self.admitted.load(Ordering::Acquire)
    }
}

struct State {
    head: *const Process,
    stop: *const Process,
    pending: usize,
    power: bool,
    verification: u64,
    verifying_locked: bool,
    credentials_updating: bool,
    tag_generation: u64,
    tags_updating: bool,
    accounts: Accounts,
}

struct Accounts {
    principals: Index<Strong<Principal>>,
    retired: Index<Uuid>,
}

impl Accounts {
    fn new() -> Self {
        Self {
            principals: Index::new(),
            retired: Index::new(),
        }
    }

    fn principal(&self, uuid: &Uuid) -> Option<&Strong<Principal>> {
        self.principals.find(|principal| uuid.cmp(&principal.uuid))
    }

    fn insert(&mut self, principal: crate::heap::Owned<Node<Strong<Principal>>>) {
        self.principals
            .insert(principal, |a, b| a.uuid.cmp(&b.uuid));
    }

    fn is_retired(&self, uuid: &Uuid) -> bool {
        self.retired.find(|retired| uuid.cmp(retired)).is_some()
    }

    fn may_retire(&self, uuid: &Uuid) -> Result<(), i64> {
        if self.is_retired(uuid) {
            return Err(-2);
        }
        // The index owns exactly one reference. Any other reference pins the
        // identity across a reservation, an active process or its retirement.
        if self
            .principal(uuid)
            .is_some_and(|principal| principal.count() > 1)
        {
            return Err(-16);
        }
        Ok(())
    }
}

pub(crate) struct PowerAttempt<'a>(&'a Session);

impl Drop for PowerAttempt<'_> {
    fn drop(&mut self) {
        self.0.state.lock().power = false;
    }
}

// SAFETY: the session lock owns the list and its links. Linked processes are
// pinned by at least one member task until last-task retirement unlinks them.
unsafe impl Send for State {}

struct TagList {
    index: Index<Uuid>,
    count: usize,
}

impl Retire for TagList {
    fn retire(&mut self, _: &mut Pending) {}
}

#[derive(Default)]
struct Tags {
    current: Option<Strong<TagList>>,
    prepared: Option<Strong<TagList>>,
}

pub(crate) struct TagSnapshot(Option<Strong<TagList>>);

impl TagSnapshot {
    pub(crate) fn contains(&self, uuid: Uuid) -> bool {
        self.0
            .as_ref()
            .is_some_and(|tags| tags.index.find(|entry| uuid.cmp(entry)).is_some())
    }
}

/// Immutable account identity and home binding, with replaceable membership.
/// File administration applies to the primary installed data volume.
pub(crate) const ADMINISTER_DATA: u8 = 1;
pub(crate) const ADMINISTER_SYSTEM: u8 = 2;
const RUNAS_VERIFIED_REMOUNT: u64 = 2;

pub(crate) struct Principal {
    pub(crate) account: u32,
    pub(crate) uuid: Uuid,
    name: [u8; NAME_BYTES],
    pub(crate) home: Location,
    pub(crate) grants: u8,
    tags: Lock<Tags>,
}

impl Retire for Principal {
    fn retire(&mut self, pending: &mut Pending) {
        let tags = self.tags.get_mut();
        pending.release(tags.current.take());
        pending.release(tags.prepared.take());
    }
}

/// Pin the effective identity and the session for one filesystem operation.
#[derive(Clone)]
pub(crate) struct Subject {
    pub(crate) session: Strong<Session>,
    pub(crate) principal: Strong<Principal>,
}

impl Subject {
    pub(crate) fn active(&self) -> bool {
        self.session.active()
    }

    /// Success linearizes inside the authorization interval if the immutable
    /// tag snapshot is still current. Publication consumes a new snapshot.
    pub(crate) fn with_tags<T>(
        &self,
        mut apply: impl FnMut(&TagSnapshot) -> crate::vfs::FsResult<T>,
    ) -> crate::vfs::FsResult<T> {
        loop {
            let snapshot = TagSnapshot(self.principal.tags.lock().current.clone());
            let result = apply(&snapshot);
            let unchanged = {
                let tags = self.principal.tags.lock();
                match (tags.current.as_deref(), snapshot.0.as_deref()) {
                    (Some(a), Some(b)) => ptr::eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
            };
            if !self.active() {
                return Err(crate::vfs::FsError::AccessDenied);
            }
            if unchanged {
                return result;
            }
        }
    }
}

pub(crate) struct Session {
    pub(crate) id: u64,
    pub(crate) account: u32,
    pub(crate) principal: Option<Strong<Principal>>,
    unlock_greeter: bool,
    active: AtomicBool,
    state: Lock<State>,
}

impl Retire for Session {
    fn retire(&mut self, pending: &mut Pending) {
        let state = self.state.get_mut();
        debug_assert_eq!(state.pending, 0);
        state.accounts.principals.drain(|entry| {
            pending.release(Some(entry.value.clone()));
        });
        pending.release(self.principal.take());
    }
}

pub(crate) struct Admission<'a> {
    // Drop the inner IRQ guard before restoring the session guard's flags.
    policy: Option<Guard<'static, PolicyGate>>,
    state: Guard<'a, State>,
}

#[derive(Clone, Copy)]
pub(crate) struct LaunchProof {
    pub terminal: u64,
    pub session_epoch: u64,
    pub terminal_epoch: u64,
    pub job_epoch: u64,
    pub deadline: u64,
    pub policy_generation: u64,
    tag_generation: u64,
}

pub(crate) struct BrokerLaunch {
    pub client: Shared<Process>,
    pub session: Strong<Session>,
    pub target: Strong<Principal>,
    pub witness: Shared<crate::executable::Witness>,
    pub proof: LaunchProof,
    pub audit_id: [u8; 32],
    pub remount: bool,
    files: Option<crate::executable::Revalidation>,
    #[cfg(feature = "m37a-broker-tests")]
    rewrite_before_publication: bool,
}

impl BrokerLaunch {
    /// Sample live memberships before checking caller and target access.
    /// Admission compares the sample under the login lock at publication.
    pub(crate) fn revalidate(&mut self) -> Result<(), i64> {
        let generation = self
            .session
            .launch_tag_generation()
            .map_err(|error| if error == -11 { -116 } else { error })?;
        let (caller, executor) = executable_subjects(&self.session, &self.client, &self.target)?;
        let ctx = self.client.fs.as_ref().ok_or(-22)?;
        self.files = Some(
            self.witness
                .revalidate_for_publication(ctx, &caller, &executor)?,
        );
        #[cfg(feature = "m37a-broker-tests")]
        if self.rewrite_before_publication {
            self.witness.qualify_rewrite(ctx)?;
        }
        self.proof.tag_generation = generation;
        Ok(())
    }

    pub(crate) fn pin_files(&self) -> Result<crate::executable::Pins<'_>, i64> {
        self.files
            .as_ref()
            .ok_or(-116)?
            .pin(self.client.fs.as_ref().ok_or(-22)?)
    }
}

impl Admission<'_> {
    /// Caller owns the unpublished process and transfers it to the scheduler
    /// before dropping admission. No fallible operations remain.
    pub(crate) fn link(&mut self, process: &Process) {
        let state = &mut *self.state;
        // SAFETY: admission holds the sole lock for these links, including the
        // links of the already admitted head. Process is still private.
        unsafe {
            let links = &mut *process.login_links.links.get();
            debug_assert!(!links.linked);
            links.linked = true;
            links.next = state.head;
            if let Some(head) = state.head.as_ref() {
                (*head.login_links.links.get()).previous = process;
            }
            state.head = process;
        }
        state.pending += 1;
        process.login_links.admitted.store(true, Ordering::Release);
    }
}

impl Session {
    fn new(
        account: u32,
        uuid: Uuid,
        home: Option<(Location, &[u8])>,
        unlock_greeter: bool,
    ) -> Result<Strong<Self>, i64> {
        let id = IDS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
                (last < i64::MAX as u64).then_some(last + 1)
            })
            .map_err(|_| -75)?;
        let principal = home
            .map(|(home, name)| Principal::new(account, uuid, name, home, None))
            .transpose()?;
        let mut accounts = Accounts::new();
        if let Some(principal) = &principal {
            accounts.insert(Node::prepare(principal.clone()).map_err(|_| -12)?);
        }
        debug_assert_eq!(principal.is_some(), uuid != SYSTEM);
        Strong::new(Self {
            id,
            account,
            principal,
            unlock_greeter,
            active: AtomicBool::new(true),
            state: Lock::new(State {
                head: NULL,
                stop: NULL,
                pending: 0,
                power: false,
                verification: 1,
                verifying_locked: false,
                credentials_updating: false,
                tag_generation: 1,
                tags_updating: false,
                accounts,
            }),
        })
        .map_err(|_| -12)
    }
}

impl Principal {
    fn new(
        account: u32,
        uuid: Uuid,
        name: &[u8],
        home: Location,
        current: Option<Strong<TagList>>,
    ) -> Result<Strong<Self>, i64> {
        let grants = if account == gultall_core::account::ADMIN_ID && filesystem::runas_available()
        {
            ADMINISTER_DATA | ADMINISTER_SYSTEM
        } else {
            0
        };
        let mut canonical_name = [0; NAME_BYTES];
        canonical_name[..name.len()].copy_from_slice(name);
        Strong::new(Self {
            account,
            uuid,
            name: canonical_name,
            home,
            grants,
            tags: Lock::new(Tags {
                current,
                prepared: None,
            }),
        })
        .map_err(|_| -12)
    }

    fn prepare_tags(&self, task: &Task, address: u64, bytes: u64) -> Result<(), i64> {
        let len = filesystem::interval(address, bytes)?;
        if !len.is_multiple_of(16) {
            return Err(-22);
        }
        let mut copy = Segmented::new(len).map_err(|error| filesystem::errno(error.into()))?;
        let mut offset = 0;
        for part in copy.segments_mut() {
            // SAFETY: current continuation pins the caller and owns the staging slice.
            unsafe { task.space.copy_user(address + offset, part) }
                .map_err(filesystem::copy_error)?;
            offset += part.len() as u64;
        }
        let mut tags = Index::new();
        let mut last = SYSTEM;
        let mut input = copy.segments().flatten().copied();
        for _ in 0..len / 16 {
            let uuid = core::array::from_fn(|_| input.next().expect("counted tag bytes"));
            if uuid <= last {
                return Err(-22);
            }
            tags.insert(Node::prepare(uuid).map_err(|_| -12)?, Uuid::cmp);
            last = uuid;
        }
        let prepared = Strong::new(TagList {
            index: tags,
            count: len / 16,
        })
        .map_err(|_| -12)?;
        let mut tags = self.tags.lock();
        if tags.prepared.is_some() {
            return Err(-16);
        }
        tags.prepared = Some(prepared);
        Ok(())
    }

    fn finish_tags(&self, publish: bool) -> Result<(), i64> {
        let old = {
            let mut tags = self.tags.lock();
            let prepared = tags.prepared.take().ok_or(-22)?;
            if publish {
                tags.current.replace(prepared)
            } else {
                Some(prepared)
            }
        };
        drop(old);
        Ok(())
    }
}

impl Session {
    pub(crate) fn greeter(&self) -> bool {
        self.account == 0
    }

    pub(crate) fn sign_in_greeter(&self) -> bool {
        self.greeter() && !self.unlock_greeter
    }

    pub(crate) fn signed_in(&self) -> bool {
        self.principal.is_some()
    }

    pub(crate) fn maintenance(&self) -> bool {
        self.account == MAINTENANCE
    }

    pub(crate) fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub(crate) fn admit(&self) -> Result<Admission<'_>, i64> {
        let state = self.state.lock();
        if !self.active() {
            return Err(-125);
        }
        state.pending.checked_add(1).ok_or(-75)?;
        Ok(Admission {
            state,
            policy: None,
        })
    }

    /// The existing session gate orders the final check against lock, unlock,
    /// and teardown. The caller retains it through runnable publication.
    pub(crate) fn admit_verified(&self, proof: &LaunchProof) -> Result<Admission<'_>, i64> {
        let mut admission = self.admit()?;
        if admission.state.verifying_locked
            || admission.state.credentials_updating
            || admission.state.verification != proof.session_epoch
        {
            return Err(-125);
        }
        if admission.state.tags_updating || admission.state.tag_generation != proof.tag_generation {
            return Err(-116);
        }
        let policy = POLICY.lock();
        if policy.state != PolicyState::Ready || policy.generation != proof.policy_generation {
            return Err(-116);
        }
        admission.policy = Some(policy);
        Ok(admission)
    }

    /// Revalidate queued service work against the origin session and a live
    /// sender. A linked process is pinned by its last task through unlink.
    fn pin_sender(&self, generation: u64, sender: u64) -> Result<Shared<Process>, i64> {
        if generation != self.id {
            return Err(-116);
        }
        let state = self.state.lock();
        if !self.active() {
            return Err(-125);
        }
        let mut next = state.head;
        // SAFETY: the session lock protects every link and keeps each linked
        // process alive until its last task can unlink it.
        unsafe {
            while let Some(process) = next.as_ref() {
                if process
                    .completion
                    .as_ref()
                    .is_some_and(|done| done.id == sender)
                {
                    return if process.life.0.load(Ordering::Acquire)
                        && !process.terminating.load(Ordering::Acquire)
                        && !process
                            .job
                            .as_ref()
                            .is_some_and(|job| job.terminal_cause().is_some())
                    {
                        Ok(Shared::retain(process))
                    } else {
                        Err(-125)
                    };
                }
                next = (*process.login_links.links.get()).next;
            }
        }
        Err(-125)
    }

    fn check_sender(&self, generation: u64, sender: u64) -> Result<(), i64> {
        self.pin_sender(generation, sender).map(|_| ())
    }

    fn verification_epoch(&self) -> Result<u64, i64> {
        let state = self.state.lock();
        if !self.active() || state.verifying_locked || state.credentials_updating {
            return Err(-125);
        }
        Ok(state.verification)
    }

    /// Invalidates verification before handing the seat to the lock screen.
    /// Unlock permits new admissions while retaining the advanced epoch.
    fn suspend_verification(&self, suspend: bool) -> Result<(), i64> {
        if !self.signed_in() {
            return Err(-13);
        }
        let mut state = self.state.lock();
        if !self.active() {
            return Err(-125);
        }
        if suspend {
            state.verification = state.verification.checked_add(1).ok_or(-75)?;
        }
        state.verifying_locked = suspend;
        Ok(())
    }

    /// The account writer brackets credential replacement without holding the
    /// login gate across disk I/O. A lock handoff uses an independent fence.
    fn update_credentials(&self, begin: bool) -> Result<u64, i64> {
        let mut state = self.state.lock();
        if !self.active() {
            return Err(-125);
        }
        if !self.signed_in() {
            return Err(-13);
        }
        if state.credentials_updating == begin {
            return Err(-16);
        }
        if begin {
            state.verification = state.verification.checked_add(1).ok_or(-75)?;
        }
        state.credentials_updating = begin;
        Ok(0)
    }
    fn launch_context(
        &self,
        sender: u64,
        generation: u64,
        terminal: u64,
        forget: bool,
    ) -> Result<[u64; 3], i64> {
        let verification = self.verification_epoch()?;
        let process = self.pin_sender(generation, sender)?;
        let job = process
            .job
            .as_ref()
            .map_or(Ok(0), |job| job.launch_generation())?;
        let tty = crate::console_session::terminal_verification(&process, terminal, forget)?;
        if !process.life.0.load(Ordering::Acquire)
            || process.terminating.load(Ordering::Acquire)
            || self.verification_epoch()? != verification
        {
            return Err(-125);
        }
        Ok([verification, tty, job])
    }

    /// Pin the canonical effective identity while a trusted launch is
    /// pending. Retirement and reservation linearize under the same lock.
    /// The protected home binding has already been checked outside the lock.
    fn reserve_principal(
        &self,
        account: u32,
        uuid: Uuid,
        name: &[u8],
        home: Location,
        initial: Option<(u64, Strong<TagList>)>,
    ) -> Result<Strong<Principal>, i64> {
        if !self.signed_in() {
            return Err(-13);
        }
        let find = |state: &State| {
            if !self.active() {
                return Err(-125);
            }
            if state.accounts.is_retired(&uuid) {
                return Err(-2);
            }
            if initial.as_ref().is_some_and(|(generation, _)| {
                state.tags_updating || state.tag_generation != *generation
            }) {
                return Err(-11);
            }
            match state.accounts.principal(&uuid) {
                Some(principal) if principal.account == account => Ok(Some(principal.clone())),
                Some(_) => Err(-116),
                None => Ok(None),
            }
        };
        if let Some(principal) = find(&self.state.lock())? {
            return Ok(principal);
        }
        let principal = Principal::new(
            account,
            uuid,
            name,
            home,
            initial.as_ref().map(|(_, tags)| tags.clone()),
        )?;
        let node = Node::prepare(principal.clone()).map_err(|_| -12)?;
        let mut state = self.state.lock();
        if let Some(existing) = find(&state)? {
            return Ok(existing);
        }
        state.accounts.insert(node);
        Ok(principal)
    }

    fn launch_tag_generation(&self) -> Result<u64, i64> {
        let state = self.state.lock();
        if !self.active() {
            return Err(-125);
        }
        if state.tags_updating {
            return Err(-11);
        }
        Ok(state.tag_generation)
    }

    /// The account writer brackets tag staging and publication without
    /// holding the session lock across storage writes. New target reservations
    /// either enter before the writer's affected set or sample the new store.
    /// Launch commit shares this gate so it cannot overtake a tag revocation.
    fn manage_tag_update(&self, action: u64, generation: u64) -> Result<u64, i64> {
        if !self.signed_in() {
            return Err(-13);
        }
        let mut state = self.state.lock();
        match action {
            1 if generation == 0 => {
                if !self.active() {
                    return Err(-125);
                }
                if state.tags_updating {
                    return Err(-16);
                }
                state.tag_generation = state
                    .tag_generation
                    .checked_add(1)
                    .filter(|value| *value <= i64::MAX as u64)
                    .ok_or(-75)?;
                state.tags_updating = true;
                Ok(state.tag_generation)
            }
            2 if generation != 0 => {
                if !state.tags_updating || state.tag_generation != generation {
                    return Err(-116);
                }
                state.tags_updating = false;
                Ok(0)
            }
            _ => Err(-22),
        }
    }

    fn tag_principal(&self, uuid: Uuid, unscoped: i64) -> Result<Strong<Principal>, i64> {
        if uuid == SYSTEM {
            return self.principal.clone().ok_or(unscoped);
        }
        let state = self.state.lock();
        state.accounts.principal(&uuid).cloned().ok_or(-2)
    }

    /// Fence new reservations for one UUID before init writes the durable
    /// tombstone. Both checks share the session admission lock. No allocation
    /// or filesystem work runs under that lock.
    fn begin_account_retirement(&self, uuid: Uuid) -> Result<(), i64> {
        if !self.signed_in() {
            return Err(-13);
        }
        {
            let state = self.state.lock();
            if !self.active() {
                return Err(-125);
            }
            state.accounts.may_retire(&uuid)?;
        }
        let tombstone = Node::prepare(uuid).map_err(|_| -12)?;
        let mut state = self.state.lock();
        if !self.active() {
            return Err(-125);
        }
        state.accounts.may_retire(&uuid)?;
        state.accounts.retired.insert(tombstone, Uuid::cmp);
        Ok(())
    }

    /// Use only when init knows the durable tombstone was not committed.
    /// Failed rollback during shutdown leaves the whole session closed.
    fn abort_account_retirement(&self, uuid: Uuid) -> Result<(), i64> {
        let tombstone = {
            let mut state = self.state.lock();
            if !self.active() {
                return Err(-125);
            }
            if state
                .accounts
                .retired
                .find(|retired| uuid.cmp(retired))
                .is_none()
            {
                return Err(-2);
            }
            state.accounts.retired.remove(|retired| uuid.cmp(retired))
        };
        drop(tombstone);
        Ok(())
    }

    /// Sample the credential fence before a power check that reads the account
    /// store. Locked sessions keep their existing authenticated members.
    pub(crate) fn power_credentials(&self) -> Result<u64, i64> {
        let state = self.state.lock();
        if !self.active() || state.credentials_updating {
            return Err(-125);
        }
        Ok(state.verification)
    }

    /// Acceptance and closure linearize under the same lock. The optional
    /// epoch guards a completed account-store read without holding the lock
    /// across I/O. A failed preflight releases the attempt.
    pub(crate) fn accept_power(
        &self,
        credentials: Option<u64>,
        verify: impl FnOnce() -> Result<(), i64>,
    ) -> Result<PowerAttempt<'_>, i64> {
        let mut state = self.state.lock();
        if !self.active()
            || credentials
                .is_some_and(|epoch| state.credentials_updating || state.verification != epoch)
        {
            return Err(-125);
        }
        if state.power {
            return Err(-16);
        }
        verify()?;
        state.power = true;
        Ok(PowerAttempt(self))
    }

    pub(crate) fn close(&self) -> Result<(), i64> {
        {
            let mut state = self.state.lock();
            if state.power {
                return Err(-16);
            }
            if self.active.swap(false, Ordering::AcqRel) {
                state.stop = state.head;
            }
        }
        loop {
            let process = {
                let mut state = self.state.lock();
                // SAFETY: the locked cursor points at a member pinned by its
                // last task. Retain an independent reference before unlocking.
                unsafe {
                    state.stop.as_ref().map(|process| {
                        state.stop = (*process.login_links.links.get()).next;
                        Shared::retain(process)
                    })
                }
            };
            let Some(process) = process else { break };
            if !process.terminating.load(Ordering::Acquire) {
                process.terminate();
            }
        }
        Ok(())
    }

    fn status(&self) -> u64 {
        let state = self.state.lock();
        if self.active() {
            0
        } else if state.pending != 0 {
            1
        } else {
            2
        }
    }

    /// Called by the last task while it still pins its process allocation.
    pub(crate) fn unlink(&self, process: &Process) {
        let mut state = self.state.lock();
        // SAFETY: the lock covers links and pins any neighboring member.
        unsafe {
            let links = &mut *process.login_links.links.get();
            if !links.linked {
                return;
            }
            if let Some(previous) = links.previous.as_ref() {
                (*previous.login_links.links.get()).next = links.next;
            } else {
                state.head = links.next;
            }
            if let Some(next) = links.next.as_ref() {
                (*next.login_links.links.get()).previous = links.previous;
            }
            if ptr::eq(state.stop, process) {
                state.stop = links.next;
            }
            links.linked = false;
        }
    }

    /// After the entire process, including handles and VM, is destroyed.
    pub(crate) fn finish(&self) {
        let mut state = self.state.lock();
        state.pending -= 1;
    }
}

pub(crate) fn for_spawn(task: &Task, handle: u64) -> Result<Strong<Session>, i64> {
    if !task.space.critical.load(Ordering::Acquire) {
        return Err(-13);
    }
    let object = threads::lookup(&task.space, handle, KIND, 1)?;
    let session = object.login.as_ref().ok_or(-9)?;
    if !session.active() {
        return Err(-125);
    }
    Ok(session.clone())
}

pub(crate) fn permits(process: &Process, scope: Option<&Session>) -> bool {
    scope.is_none_or(|scope| {
        process.critical.load(Ordering::Acquire)
            || (scope.active()
                && process
                    .login
                    .as_deref()
                    .is_some_and(|member| ptr::eq(scope, member)))
    })
}

pub(crate) fn is_runas(process: &Process) -> bool {
    process.login.is_none()
        && process.observation.system_service
            == Some(crate::process_observation::SystemService::Runas)
}

pub(crate) fn permits_runas(process: &Process, object: &Object) -> bool {
    is_runas(process)
        && crate::ipc::is_runas_endpoint(object)
        && object
            .login
            .as_ref()
            .is_some_and(|session| session.active())
}

fn runas_request_endpoint(task: &Task, handle: u64) -> Result<Shared<Object>, i64> {
    if !is_runas(&task.space) {
        return Err(-13);
    }
    let endpoint = threads::lookup(&task.space, handle, crate::ipc::ENDPOINT, 2)?;
    if !permits_runas(&task.space, &endpoint) {
        return Err(-13);
    }
    Ok(endpoint)
}

/// Send-time metadata. No reference to the process or its address space
/// escapes with the snapshot, and the process identity conveys no authority.
pub(crate) type SenderWire = [u64; 9];

pub(crate) fn message_sender(task: &Task) -> SenderWire {
    let mut sender = SenderWire::default();
    let Some(session) = &task.space.login else {
        return sender;
    };
    let Some(completion) = &task.space.completion else {
        return sender;
    };
    sender[0] = u64::from(
        task.space
            .principal
            .as_deref()
            .map_or(session.account, |p| p.account),
    );
    sender[1] = session.id;
    for (offset, principal) in [(2, &task.space.principal), (4, &session.principal)] {
        if let Some(principal) = principal {
            for (index, part) in principal.uuid.as_chunks::<8>().0.iter().enumerate() {
                sender[offset + index] = u64::from_le_bytes(*part);
            }
        }
    }
    sender[6] = completion.id;
    sender[7] = task.space.identity_transition;
    sender[8] = task.space.hosted_terminal.load(Ordering::Acquire);
    sender
}

/// Snapshot the effective principal and tag publication. A signed-in task
/// may read its own identity. Tags stay pinned while writing to userspace,
/// and the tag lock is released before entering the VM guard.
fn self_identity(task: &Task, address: u64, capacity: u64) -> Result<u64, i64> {
    const HEADER_BYTES: usize = 8 + NAME_BYTES;
    let session = task.space.login.as_ref().ok_or(-13)?;
    let principal = task.space.principal.as_ref().ok_or(-13)?;
    let tags = principal.tags.lock().current.clone();
    if !session.active() {
        return Err(-13);
    }
    let count = tags.as_ref().map_or(0, |list| list.count);
    let bytes = count
        .checked_mul(16)
        .and_then(|size| size.checked_add(HEADER_BYTES))
        .and_then(|size| i64::try_from(size).ok())
        .ok_or(-75)? as u64;
    if address == 0 && capacity == 0 {
        return Ok(bytes);
    }
    if capacity < bytes {
        return Err(-34);
    }
    let vm = task.space.resident().map_err(|_| -125)?;
    vm.writable(address, bytes).map_err(|_| -14)?;
    let name_bytes = principal
        .name
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(NAME_BYTES);
    let mut header = [0; HEADER_BYTES];
    header[..4].copy_from_slice(&principal.account.to_le_bytes());
    header[4..8].copy_from_slice(&(name_bytes as u32).to_le_bytes());
    header[8..].copy_from_slice(&principal.name);
    vm.write(address, &header).map_err(|_| -14)?;
    if let Some(tags) = tags {
        let mut previous = SYSTEM;
        let mut offset = address + HEADER_BYTES as u64;
        while let Some(tag) = tags.index.successor(|tag| previous.cmp(tag)) {
            vm.write(offset, tag).map_err(|_| -14)?;
            offset += 16;
            previous = *tag;
        }
    }
    Ok(bytes)
}

pub(crate) fn control(task: &Task, address: u64) -> Result<u64, i64> {
    filesystem::live(task)?;
    let mut header = [0; 16];
    // SAFETY: the pinned caller supplies a counted header copied into private storage.
    unsafe { task.space.copy_user(address, &mut header) }.map_err(filesystem::copy_error)?;
    let version = u64::from_le_bytes(header[8..].try_into().unwrap());
    if matches!(version, 3 | 4) {
        return broker_launch(task, address, version);
    }
    if version == 2 {
        return uuid_control(task, address);
    }
    let [
        _,
        _,
        _,
        operation,
        handle,
        account,
        name,
        length,
        lo,
        hi,
        inode,
        generation,
    ] = filesystem::descriptor(task, address, 0)?;
    let empty = [account, name, length, lo, hi, inode, generation] == [0; 7];
    if operation == 54 {
        if [handle, account, lo, hi, inode, generation] != [0; 6] {
            return Err(-22);
        }
        return self_identity(task, name, length);
    }
    if matches!(operation, 4 | 5 | 7) {
        if handle != 0 || !empty {
            return Err(-22);
        }
        let session = task.space.login.as_ref().filter(|session| session.active());
        if operation == 7 {
            return open_directory(task, session.ok_or(-13)?, 1);
        }
        return Ok(session.map_or(0, |session| {
            if operation == 4 {
                u64::from(
                    task.space
                        .principal
                        .as_deref()
                        .map_or(session.account, |p| p.account),
                )
            } else {
                session.id
            }
        }));
    }
    if matches!(operation, 21 | 25 | 26) {
        let bootstrap = task.space.critical.load(Ordering::Acquire);
        if !(bootstrap || is_runas(&task.space) && operation != 26) {
            return Err(-13);
        }
        const CONTEXT_BYTES: u64 = 24;
        let expected_length = if operation == 25 { CONTEXT_BYTES } else { 0 };
        if account == 0
            || generation == 0
            || hi != 0
            || inode != 0
            || length != expected_length
            || (expected_length == 0 && name != 0)
            || (operation == 21 && lo != 0)
        {
            return Err(-22);
        }
        let authority = if bootstrap {
            threads::lookup(&task.space, handle, KIND, 1)?
        } else {
            runas_request_endpoint(task, handle)?
        };
        let session = authority.login.as_ref().ok_or(-9)?;
        if operation == 21 {
            session.check_sender(generation, account)?;
            return Ok(0);
        }
        if !session.active() {
            return Err(-125);
        }
        if !session.signed_in() {
            return Err(-13);
        }
        let result = session.launch_context(account, generation, lo, operation == 26)?;
        if operation == 25 {
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(name, CONTEXT_BYTES).map_err(|_| -14)?;
            vm.write(name, filesystem::words_bytes(&result))
                .map_err(|_| -14)?;
        }
        return Ok(0);
    }
    if operation == 34 {
        if account == 0 || generation == 0 || lo == 0 || [name, length, hi, inode] != [0; 4] {
            return Err(-22);
        }
        let endpoint = runas_request_endpoint(task, handle)?;
        endpoint
            .login
            .as_ref()
            .ok_or(-9)?
            .launch_context(account, generation, lo, true)?;
        return Ok(0);
    }
    #[cfg(not(feature = "qualification"))]
    if operation == 36 {
        if account > 6 || [lo, hi, generation] != [0; 3] {
            return Err(-22);
        }
        if task.space.critical.load(Ordering::Acquire) {
            let control = threads::lookup(&task.space, handle, KIND, 1)?;
            let session = control.login.as_ref().ok_or(-9)?;
            if !matches!(account, 0 | 2 | 4)
                || !session.signed_in()
                || !session.active()
                || !filesystem::installed()
            {
                return Err(-13);
            }
        } else {
            let _endpoint = runas_request_endpoint(task, handle)?;
        }
        if account == 4 {
            if [name, length, inode] != [0; 3] {
                return Err(-22);
            }
            return filesystem::reserve_runas_audit(task);
        }
        let allocation = if matches!(account, 2 | 3 | 6) {
            filesystem::RunasAudit::Denial
        } else {
            filesystem::RunasAudit::Launch
        };
        return filesystem::runas_audit_slot(
            task,
            allocation,
            matches!(account, 1 | 3 | 5 | 6),
            matches!(account, 5 | 6),
            inode,
            name,
            length,
        );
    }
    #[cfg(not(feature = "qualification"))]
    if operation == 37 {
        if [account, lo, hi, generation] != [0; 4] {
            return Err(-22);
        }
        let _endpoint = runas_request_endpoint(task, handle)?;
        return filesystem::runas_policy_snapshot(task, name, length, inode);
    }
    #[cfg(not(feature = "qualification"))]
    if operation == 39 {
        if [account, lo, hi, generation] != [0; 4] {
            return Err(-22);
        }
        let endpoint = runas_request_endpoint(task, handle)?;
        return reserve_runas_target(
            task,
            endpoint.login.as_ref().ok_or(-9)?,
            name,
            length,
            inode,
        );
    }
    #[cfg(not(feature = "qualification"))]
    if operation == 41 {
        if length != 24 || [account, lo, hi, inode, generation] != [0; 5] {
            return Err(-22);
        }
        let _endpoint = runas_request_endpoint(task, handle)?;
        return audit_identity(task, name);
    }
    if operation == 42 {
        if !empty {
            return Err(-22);
        }
        return crate::ipc::runas_payload_size(task, handle);
    }
    if operation == 47 && empty {
        let _endpoint = runas_request_endpoint(task, handle)?;
        return policy_generation();
    }
    if operation == 48 {
        if length != 32 || [lo, hi, inode] != [0; 3] {
            return Err(-22);
        }
        let endpoint = runas_request_endpoint(task, handle)?;
        let client = endpoint
            .login
            .as_ref()
            .ok_or(-9)?
            .pin_sender(generation, account)?;
        return copy_audit(task, name, &client.audit_transition);
    }
    if operation == 49 {
        if inode == 0 || [name, length, lo, hi] != [0; 4] {
            return Err(-22);
        }
        let endpoint = runas_request_endpoint(task, handle)?;
        let client = endpoint
            .login
            .as_ref()
            .ok_or(-9)?
            .pin_sender(generation, account)?;
        return threads::existing_completion(&client, inode);
    }
    if operation == 51 && [account, lo, hi, inode, generation] == [0; 5] {
        if (name, length) != (0, 0) && (name == 0 || length != 16) {
            return Err(-22);
        }
        let object =
            threads::lookup_launch_object(&task.space, handle, threads::ScopedKind::Executable)?;
        check_owner_remount(task, &object)?;
        #[cfg(not(feature = "qualification"))]
        if length != 0 {
            let owner = filesystem::runas_machine_owner_uuid(task)?;
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(name, length).map_err(|_| -14)?;
            vm.write(name, &owner).map_err(|_| -14)?;
        }
        return Ok(0);
    }
    let bootstrap = task.space.critical.load(Ordering::Acquire);
    if !(bootstrap || matches!(operation, 29 | 30 | 52) && is_runas(&task.space)) {
        return Err(-13);
    }
    match operation {
        #[cfg(not(feature = "qualification"))]
        53 if bootstrap && [name, length, hi, inode] == [0; 4] && account != 0 => {
            if !filesystem::installed() {
                return Err(-13);
            }
            let session = for_spawn(task, handle)?;
            let owner = filesystem::runas_machine_owner(task)?;
            let caller = session.pin_sender(generation, account)?;
            let principal = caller.principal.as_ref().ok_or(-13)?;
            let owner = principal.account == owner
                && caller.identity_transition == 0
                && session
                    .principal
                    .as_ref()
                    .is_some_and(|origin| origin.uuid == principal.uuid);
            let administrator = principal.account == gultall_core::account::ADMIN_ID;
            if !session.signed_in() || !(owner || administrator) {
                return Err(-13);
            }
            crate::wall_clock::set(lo)?;
            Ok(0)
        }
        #[cfg(feature = "qualification")]
        53 => Err(-95),
        #[cfg(not(feature = "qualification"))]
        53 => Err(-22),
        45 | 46 if empty => {
            let control = threads::lookup(&task.space, handle, KIND, 1)?;
            control
                .login
                .as_ref()
                .ok_or(-9)?
                .update_credentials(operation == 45)
        }
        40 if [name, length, lo, hi, inode] == [0; 5] => {
            let control = threads::lookup(&task.space, handle, KIND, 1)?;
            control
                .login
                .as_ref()
                .ok_or(-9)?
                .manage_tag_update(account, generation)
        }
        38 if [handle, name, length, lo, hi, inode] == [0; 6]
            && (filesystem::installed()
                || account == 0 && generation == 0 && filesystem::runas_available()) =>
        {
            manage_policy(account, generation)
        }
        1 => Err(-95),
        2 | 3 if empty => {
            let object = threads::lookup(&task.space, handle, KIND, 1)?;
            let session = object.login.as_ref().ok_or(-9)?;
            if operation == 2 {
                session.close()?;
            }
            if !session.signed_in() {
                return Ok(session.status());
            }
            let (status, unlock) = {
                let slot = ACTIVE.lock().map_err(filesystem::errno)?;
                let unlock = slot
                    .as_ref()
                    .filter(|local| ptr::eq(&*local.session, &**session))
                    .and_then(|local| local.unlock.clone());
                (session.status(), unlock)
            };
            if let Some(unlock) = unlock {
                if operation == 2 {
                    unlock.close()?;
                }
                if status == 2 && unlock.status() != 2 {
                    return Ok(1);
                }
            }
            Ok(status)
        }
        6 if empty => {
            let session = for_spawn(task, handle)?;
            open_directory(task, &session, 3)
        }
        8 if handle == 0 && empty => install(task, 0, SYSTEM, None),
        9 | 12 if empty => {
            let session = for_spawn(task, handle)?;
            if !(session.signed_in() || operation == 9 && session.maintenance()) {
                return Err(-13);
            }
            let endpoint = crate::ipc::login_settings(session, operation == 12)?;
            threads::install_exact(&task.space, endpoint, 7)
        }
        33 if empty && filesystem::runas_available() => {
            let session = for_spawn(task, handle)?;
            if !session.signed_in() {
                return Err(-13);
            }
            let endpoint = crate::ipc::runas_endpoint(session)?;
            threads::install_exact(&task.space, endpoint, 7)
        }
        33 if empty => Err(-13),
        35 if empty => {
            let endpoint = threads::lookup(&task.space, handle, crate::ipc::ENDPOINT, 7)?;
            if !crate::ipc::is_runas_endpoint(&endpoint) {
                return Err(-9);
            }
            threads::install_exact(&task.space, endpoint, 5)
        }
        13 if [account, inode, generation] == [0; 3] => {
            let session = for_spawn(task, handle)?;
            session
                .tag_principal(uuid_words(lo, hi), -13)?
                .prepare_tags(task, name, length)?;
            Ok(0)
        }
        14 | 15 if [account, name, length, inode, generation] == [0; 5] => {
            let object = threads::lookup(&task.space, handle, KIND, 1)?;
            let session = object.login.as_ref().ok_or(-9)?;
            session
                .tag_principal(uuid_words(lo, hi), -22)?
                .finish_tags(operation == 14)?;
            Ok(0)
        }
        10 if handle == 0 && empty && filesystem::installed() => {
            install(task, MAINTENANCE, SYSTEM, None)
        }
        10 if handle == 0 && empty => Err(-13),
        16 if empty => install_unlock(task, handle),
        #[cfg(not(feature = "qualification"))]
        19 if empty && handle == 0 && filesystem::runas_available() => {
            filesystem::primary_state_entry(task, b"runas.jsonc")?
                .protected_state_file()
                .map_err(filesystem::errno)?;
            Ok(0)
        }
        19 if empty && handle == 0 => Err(-95),
        20 if empty && handle == 0 && filesystem::installed() => {
            let direct_administrator = {
                let active = ACTIVE.lock().map_err(filesystem::errno)?;
                active.as_ref().and_then(|local| {
                    (local.session.account == gultall_core::account::ADMIN_ID)
                        .then(|| local.session.clone())
                })
            };
            if let Some(session) = direct_administrator {
                session.close()?;
            }
            Ok(0)
        }
        20 if empty && handle == 0 => Err(-95),
        22 | 23 if [account, name, length, inode, generation] == [0; 5] && (lo != 0 || hi != 0) => {
            let session = for_spawn(task, handle)?;
            let uuid = uuid_words(lo, hi);
            if operation == 22 {
                session.begin_account_retirement(uuid)?;
            } else {
                session.abort_account_retirement(uuid)?;
            }
            Ok(0)
        }
        27 | 28 if empty => {
            let session = for_spawn(task, handle)?;
            session.suspend_verification(operation == 27)?;
            Ok(0)
        }
        29 if account != 0 && generation != 0 && lo != 0 && hi <= 1 && inode == 0 => {
            let session = if bootstrap {
                for_spawn(task, handle)?
            } else {
                runas_request_endpoint(task, handle)?
                    .login
                    .as_ref()
                    .ok_or(-9)?
                    .clone()
            };
            let reserved =
                threads::lookup_launch_object(&task.space, lo, threads::ScopedKind::Principal)?;
            if !reserved
                .login
                .as_ref()
                .is_some_and(|origin| ptr::eq(&**origin, &*session))
            {
                return Err(-116);
            }
            let target = reserved.principal.as_ref().ok_or(-9)?;
            let path = crate::process::input(task, name, length)?;
            let process = session.pin_sender(generation, account)?;
            let (caller, executor) = executable_subjects(&session, &process, target)?;
            let ctx = process.fs.as_ref().ok_or(-22)?.fork();
            drop(process);
            let witness =
                crate::executable::Witness::capture(&ctx, &caller, &executor, path, hi == 1)
                    .map_err(crate::process::load_errno)?;
            let witness = Shared::new(witness).map_err(|_| -12)?;
            session.check_sender(generation, account)?;
            let mut object =
                Object::new(threads::ScopedKind::Executable as u8, account).map_err(|_| -12)?;
            object.login = Some(session);
            object.principal = Some(target.clone());
            object.executable = Some(witness);
            threads::install_exact(&task.space, object, 1)
        }
        30 if empty => {
            let object = threads::lookup_launch_object(
                &task.space,
                handle,
                threads::ScopedKind::Executable,
            )?;
            let session = object.login.as_ref().ok_or(-9)?;
            let target = object.principal.as_ref().ok_or(-9)?;
            let process = session.pin_sender(session.id, object.id)?;
            let (caller, executor) = executable_subjects(session, &process, target)?;
            let ctx = process.fs.as_ref().ok_or(-22)?.fork();
            drop(process);
            object
                .executable
                .as_ref()
                .ok_or(-9)?
                .revalidate(&ctx, &caller, &executor)?;
            session.check_sender(session.id, object.id)?;
            Ok(0)
        }
        52 if [account, lo, hi, inode, generation] == [0; 5] => {
            let object = threads::lookup_launch_object(
                &task.space,
                handle,
                threads::ScopedKind::Executable,
            )?;
            let path = object.executable.as_ref().ok_or(-9)?.location();
            let count = path.len() as u64;
            if [name, length] == [0; 2] {
                return Ok(count);
            }
            if length < count {
                return Err(-34);
            }
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(name, count).map_err(|_| -14)?;
            filesystem::output(&vm, name, path, path.len());
            Ok(count)
        }
        _ => Err(-22),
    }
}

#[cfg(not(feature = "qualification"))]
fn reserve_runas_target(
    task: &Task,
    session: &Strong<Session>,
    address: u64,
    length: u64,
    output: u64,
) -> Result<u64, i64> {
    use gultall_core::account::{self, NAME_BYTES};
    let mut name = [0; NAME_BYTES];
    let length = usize::try_from(length).map_err(|_| -22)?;
    let name = name.get_mut(..length).ok_or(-22)?;
    // SAFETY: pinned task and private bounded input staging.
    unsafe { task.space.copy_user(address, name) }.map_err(filesystem::copy_error)?;
    if !account::ordinary_name(name) && name != account::ADMIN_NAME {
        return Err(-22);
    }
    let principal = pin_account_target(task, session, name)?;
    let storage = threads::HandleStorage::new(&task.space)?;
    let mut object = Object::new(threads::ScopedKind::Principal as u8, 0).map_err(|_| -12)?;
    {
        let vm = task.space.resident().map_err(|_| -125)?;
        vm.writable(output, principal.uuid.len() as u64)
            .map_err(|_| -14)?;
        vm.write(output, &principal.uuid).map_err(|_| -14)?;
    }
    object.login = Some(session.clone());
    object.principal = Some(principal);
    storage.install(&task.space, object, 1)
}

/// Keep the resolved UUID eligible until the caller finishes its operation.
/// Retirement shares the reservation fence and the caller owns the pin.
#[cfg(not(feature = "qualification"))]
pub(crate) fn pin_account_target(
    task: &Task,
    session: &Session,
    name: &[u8],
) -> Result<Strong<Principal>, i64> {
    let generation = session.launch_tag_generation()?;
    let (account, uuid, home) = filesystem::runas_target(task, name)?;
    let mut tags = Index::new();
    let mut count = 0;
    filesystem::runas_target_tags(task, uuid, |tag| {
        tags.insert(Node::prepare(tag).map_err(|_| -12)?, Uuid::cmp);
        count += 1;
        Ok(())
    })?;
    let tags = Strong::new(TagList { index: tags, count }).map_err(|_| -12)?;
    session.reserve_principal(account, uuid, name, home, Some((generation, tags)))
}

fn check_owner_remount(task: &Task, object: &Object) -> Result<(), i64> {
    #[cfg(feature = "qualification")]
    {
        let _ = (task, object);
        Err(-13)
    }
    #[cfg(not(feature = "qualification"))]
    {
        let target = object.principal.as_ref().ok_or(-9)?;
        let session = object.login.as_ref().ok_or(-9)?;
        let client = session.pin_sender(session.id, object.id)?;
        let caller = client.principal.as_ref().ok_or(-13)?;
        if !is_runas(&task.space)
            || target.account != gultall_core::account::ADMIN_ID
            || !object
                .executable
                .as_ref()
                .is_some_and(|image| image.remount_image())
        {
            return Err(-13);
        }
        if caller.account == gultall_core::account::ADMIN_ID && filesystem::installed() {
            return Ok(());
        }
        if client.identity_transition == 0
            && session
                .principal
                .as_ref()
                .is_some_and(|origin| origin.uuid == caller.uuid)
            && caller.account == filesystem::runas_machine_owner(task)?
        {
            Ok(())
        } else {
            Err(-13)
        }
    }
}

fn broker_launch(task: &Task, address: u64, descriptor_version: u64) -> Result<u64, i64> {
    let (fields, sequence) = if descriptor_version == 4 {
        let [fields @ .., sequence]: [u64; 16] = filesystem::read_descriptor(task, address)?;
        (fields, sequence)
    } else {
        (filesystem::read_descriptor(task, address)?, 0)
    };
    let [
        size,
        version,
        flags,
        op,
        handle,
        terminal,
        session_epoch,
        terminal_epoch,
        job_epoch,
        deadline,
        arguments,
        count,
        environment,
        entries,
        policy_generation,
    ] = fields;
    if version != descriptor_version || size != if version == 4 { 128 } else { 120 } {
        return Err(-22);
    }
    let runas = is_runas(&task.space);
    let (inspect, rewrite) = match op {
        43 | 44 if runas => {
            if (op == 43 && (version != 4 || sequence == 0)) || (op == 44 && version != 3) {
                return Err(-22);
            }
            (op == 44, false)
        }
        #[cfg(feature = "m37a-broker-tests")]
        31 | 32 if version == 3 && (runas || task.space.critical.load(Ordering::Acquire)) => {
            (op == 32, flags == 1 && op == 31 && !runas)
        }
        31 | 32 | 43 | 44 => return Err(-13),
        _ => return Err(-22),
    };
    let remount = op == 43 && flags == RUNAS_VERIFIED_REMOUNT;
    if flags != 0 && !rewrite && !remount {
        return Err(-22);
    }
    let object =
        threads::lookup_launch_object(&task.space, handle, threads::ScopedKind::Executable)?;
    let witness = object.executable.as_ref().ok_or(-9)?.clone();
    if remount {
        check_owner_remount(task, &object)?;
    }
    if inspect {
        if [
            terminal,
            session_epoch,
            terminal_epoch,
            job_epoch,
            deadline,
            arguments,
            count,
            environment,
            entries,
            policy_generation,
        ] != [0; 10]
        {
            return Err(-22);
        }
        return witness.published_process();
    }
    let session = object.login.as_ref().ok_or(-9)?.clone();
    let target = object.principal.as_ref().ok_or(-9)?.clone();
    let audit_id = if version == 4 {
        transition_id(task, sequence)?
    } else {
        [0; 32]
    };
    witness.claim()?;
    let client = session.pin_sender(session.id, object.id)?;
    let proof = LaunchProof {
        terminal,
        session_epoch,
        terminal_epoch,
        job_epoch,
        deadline,
        policy_generation,
        tag_generation: 0,
    };
    crate::process::spawn_brokered(
        task,
        [arguments, count],
        [environment, entries],
        BrokerLaunch {
            client,
            session,
            target,
            witness,
            proof,
            audit_id,
            remount,
            files: None,
            #[cfg(feature = "m37a-broker-tests")]
            rewrite_before_publication: rewrite,
        },
    )
}

fn executable_subjects(
    session: &Strong<Session>,
    process: &Process,
    target: &Strong<Principal>,
) -> Result<(crate::vfs::AccessContext, crate::vfs::AccessContext), i64> {
    use crate::vfs::AccessContext::Authenticated;
    let caller = process.principal.as_ref().ok_or(-13)?;
    let subject = |principal: &Strong<Principal>| {
        Authenticated(Subject {
            session: session.clone(),
            principal: principal.clone(),
        })
    };
    Ok((subject(caller), subject(target)))
}

fn open_directory(task: &Task, session: &Session, rights: u64) -> Result<u64, i64> {
    if session.greeter() {
        return Err(-13);
    }
    let directory = {
        let active = ACTIVE.lock().map_err(filesystem::errno)?;
        let login = active.as_ref().ok_or(-125)?;
        if !session.active() || !ptr::eq(session, &*login.session) {
            return Err(-125);
        }
        login.directory.clone().ok_or(-13)?
    };
    threads::install_exact(&task.space, directory, rights)
}

fn uuid_words(lo: u64, hi: u64) -> Uuid {
    let mut uuid = [0; 16];
    uuid[..8].copy_from_slice(&lo.to_le_bytes());
    uuid[8..].copy_from_slice(&hi.to_le_bytes());
    uuid
}

fn uuid_control(task: &Task, address: u64) -> Result<u64, i64> {
    if !task.space.critical.load(Ordering::Acquire) {
        return Err(-13);
    }
    let [
        _,
        version,
        flags,
        operation,
        handle,
        account,
        name,
        length,
        lo,
        hi,
        inode,
        generation,
        uuid_lo,
        uuid_hi,
    ] = filesystem::read_descriptor(task, address)?;
    if version != 2 || flags != 0 || !matches!(operation, 1 | 11 | 17 | 18 | 24) {
        return Err(-95);
    }
    if uuid_lo == 0 && uuid_hi == 0 || matches!(operation, 1 | 18) && handle != 0 {
        return Err(-22);
    }
    let mut partition = [0; 16];
    partition[..8].copy_from_slice(&lo.to_le_bytes());
    partition[8..].copy_from_slice(&hi.to_le_bytes());
    let uuid = uuid_words(uuid_lo, uuid_hi);
    let binding = Home {
        inode: u32::try_from(inode).map_err(|_| -22)?,
        generation: u32::try_from(generation).map_err(|_| -22)?,
    };
    let account = u32::try_from(account).map_err(|_| -22)?;
    let length = usize::try_from(length).map_err(|_| -22)?;
    let mut login = [0; gultall_core::account::NAME_BYTES];
    let login = login.get_mut(..length).ok_or(-22)?;
    // SAFETY: this continuation pins the caller and exclusively owns the destination.
    unsafe { task.space.copy_user(name, login) }.map_err(filesystem::copy_error)?;
    if !(account >= gultall_core::account::FIRST_ORDINARY_ID
        && gultall_core::account::ordinary_name(login)
        || account == gultall_core::account::ADMIN_ID && login == gultall_core::account::ADMIN_NAME)
    {
        return Err(-22);
    }
    if operation == 11 {
        if lo != 0
            || hi != 0
            || inode != 0
            || generation != 0
            || account < gultall_core::account::FIRST_ORDINARY_ID
        {
            return Err(-22);
        }
        return filesystem::provision_home(task, account, uuid, login, handle);
    }
    if operation == 17 {
        if account != gultall_core::account::ADMIN_ID || inode != 0 || generation != 0 {
            return Err(-22);
        }
        #[cfg(not(feature = "qualification"))]
        {
            use gultall_core::account::{Account, Error};
            let record = filesystem::pending_administrator(task, partition)?;
            let administrator = Account::decode(&record).map_err(|error| match error {
                Error::Corrupt => -74,
                Error::Unsupported => -95,
            })?;
            if administrator.id != account || administrator.uuid != uuid {
                return Err(-116);
            }
            if administrator.home.is_some() {
                return Err(-16);
            }
            return filesystem::provision_home(task, account, uuid, login, handle);
        }
        #[cfg(feature = "qualification")]
        return Err(-95);
    }
    let home = filesystem::login_home(task, account, uuid, login, partition, &binding)?;
    if operation == 18 {
        return Ok(0);
    }
    if operation == 24 {
        if !filesystem::installed() {
            return Err(-13);
        }
        let origin = for_spawn(task, handle)?;
        let principal = origin.reserve_principal(account, uuid, login, home, None)?;
        let mut object = Object::new(threads::ScopedKind::Principal as u8, 0).map_err(|_| -12)?;
        object.login = Some(origin);
        object.principal = Some(principal);
        return threads::install_exact(&task.space, object, 1);
    }
    install(task, account, uuid, Some((home, login)))
}

#[cfg(feature = "qualification")]
pub(crate) fn test_surface_scope(process: &mut Process) {
    process.login = Some(Session::new(1000, SYSTEM, None, false).unwrap());
}

#[cfg(feature = "qualification")]
pub(crate) fn test_image_subject(home: Location) -> Subject {
    let session = Session::new(1000, [0x46; 16], Some((home, b"vm-probe")), false).unwrap();
    let principal = session.principal.as_ref().unwrap().clone();
    Subject { session, principal }
}

#[cfg(feature = "qualification")]
pub(crate) fn test_control_handle(process: &Process) -> u64 {
    let session = process.login.as_ref().unwrap();
    let mut object = Object::new(KIND, session.id).unwrap();
    object.login = Some(session.clone());
    threads::install_exact(process, object, 1).unwrap()
}

fn install(
    task: &Task,
    account: u32,
    uuid: Uuid,
    home: Option<(Location, &[u8])>,
) -> Result<u64, i64> {
    let session = Session::new(account, uuid, home, false)?;
    let mut object = Object::new(KIND, session.id).map_err(|_| -12)?;
    object.login = Some(session.clone());
    let directory = (account != 0)
        .then(|| crate::ipc::login_directory(session.clone()))
        .transpose()?;
    let mut slot = ACTIVE.lock().map_err(filesystem::errno)?;
    if slot.as_ref().is_some_and(|previous| {
        previous.session.status() != 2
            || previous
                .unlock
                .as_ref()
                .is_some_and(|unlock| unlock.status() != 2)
    }) {
        return Err(-16);
    }
    let handle = threads::install_exact(&task.space, object, 1)?;
    let previous = slot.replace(Local {
        session,
        directory,
        unlock: None,
    });
    drop(slot);
    drop(previous);
    Ok(handle)
}

fn install_unlock(task: &Task, handle: u64) -> Result<u64, i64> {
    let owner = for_spawn(task, handle)?;
    if !owner.signed_in() {
        return Err(-13);
    }
    let session = Session::new(0, SYSTEM, None, true)?;
    let mut object = Object::new(KIND, session.id).map_err(|_| -12)?;
    object.login = Some(session.clone());
    let mut slot = ACTIVE.lock().map_err(filesystem::errno)?;
    let local = slot
        .as_mut()
        .filter(|local| ptr::eq(&*local.session, &*owner) && owner.active())
        .ok_or(-125)?;
    if local
        .unlock
        .as_ref()
        .is_some_and(|unlock| unlock.status() != 2)
    {
        return Err(-16);
    }
    let handle = threads::install_exact(&task.space, object, 1)?;
    let previous = local.unlock.replace(session);
    drop(slot);
    drop(previous);
    Ok(handle)
}
