//! Allocation is funded during private construction. Index membership pins the
//! finalized process from publication until its last thread commits retirement.
use crate::{
    directory_index::{Index, Node},
    fs_bytes::Bytes,
    heap::Owned,
    shared::Shared,
    sync::Lock,
    task::Task,
    threads::Process,
};
use core::sync::atomic::{AtomicU64, Ordering};
use gultall_core::{Error, account::ADMIN_ID, acl::Uuid};

#[derive(Clone, Copy)]
pub(crate) struct Name {
    bytes: [u8; 64],
    len: u8,
    pub(crate) truncated: bool,
}
impl Name {
    const EMPTY: Self = Self {
        bytes: [0; 64],
        len: 0,
        truncated: false,
    };
    pub(crate) fn from_path(path: &(impl Bytes + ?Sized)) -> Self {
        let end = path.len();
        let start = (0..end)
            .rev()
            .find(|&i| path.byte(i) == b'/')
            .map_or(0, |i| i + 1);
        let len = end - start;
        let mut name = Self::EMPTY;
        name.len = len.min(name.bytes.len()) as u8;
        name.truncated = len > name.bytes.len();
        path.read(start, &mut name.bytes[..usize::from(name.len)]);
        name
    }
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// Trusted service roles assigned by bootstrap init before publication.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SystemService {
    #[cfg(not(feature = "qualification"))]
    Init,
    Compositor,
    RecoveryShell,
    Greeter,
    Runas,
    Crash,
    #[cfg(all(feature = "m38c-storage-fixture", not(feature = "qualification")))]
    StorageFixture,
}

impl SystemService {
    pub(crate) fn from_launch(role: u64) -> Result<Self, i64> {
        match role {
            1 => Ok(Self::Crash),
            2 => Ok(Self::Runas),
            3 => Ok(Self::Greeter),
            4 => Ok(Self::Compositor),
            #[cfg(all(feature = "m38c-storage-fixture", not(feature = "qualification")))]
            5 => Ok(Self::StorageFixture),
            _ => Err(-22),
        }
    }

    fn name(self) -> Name {
        let label: &[u8] = match self {
            #[cfg(not(feature = "qualification"))]
            Self::Init => b"init",
            Self::Compositor => b"compositor",
            Self::RecoveryShell => b"recovery-shell",
            Self::Greeter => b"greeter",
            Self::Runas => b"runasd",
            Self::Crash => b"crashd",
            #[cfg(all(feature = "m38c-storage-fixture", not(feature = "qualification")))]
            Self::StorageFixture => b"storage-fixture",
        };
        Name::from_path(label)
    }
}

// Native IDs are boot-local u64 values. Hosted IDs must fit positive pid_t
// and stay reserved across retirement while a completion can still be waited on.
pub(crate) struct HostedPid(pub(crate) u32);
static HOSTED: Lock<(u32, Index<u32>)> = Lock::new((1, Index::new()));

impl HostedPid {
    pub(crate) fn reserve() -> Result<Shared<Self>, Error> {
        let mut node = Node::prepare(0)?;
        let mut state = HOSTED.lock();
        let (next, live) = &mut *state;
        let start = *next;
        loop {
            let pid = *next;
            *next = if pid == i32::MAX as u32 { 1 } else { pid + 1 };
            if live.find(|key| pid.cmp(key)).is_none() {
                node.value = pid;
                live.insert(node, u32::cmp);
                drop(state);
                // Shared::new drops the reservation on allocation failure.
                return Shared::new(Self(pid));
            }
            if *next == start {
                return Err(Error::Exhausted);
            }
        }
    }
}

impl Drop for HostedPid {
    fn drop(&mut self) {
        let node = HOSTED.lock().1.remove(|key| self.0.cmp(key));
        drop(node);
    }
}

pub(crate) struct Observation {
    pub(crate) hosted: Option<Shared<HostedPid>>,
    pub(crate) pid: u64,
    samples: AtomicU64,
    #[cfg(feature = "m42b-profile")]
    pub(crate) block_park_ns: AtomicU64,
    pub(crate) threads: AtomicU64,
    pub(crate) name: Name,
    pub(crate) system_service: Option<SystemService>,
}
impl Observation {
    pub(crate) const fn new() -> Self {
        Self {
            pid: 0,
            hosted: None,
            samples: AtomicU64::new(0),
            #[cfg(feature = "m42b-profile")]
            block_park_ns: AtomicU64::new(0),
            threads: AtomicU64::new(0),
            name: Name::EMPTY,
            system_service: None,
        }
    }
    pub(crate) fn set_name(&mut self, path: &(impl Bytes + ?Sized)) {
        self.name = Name::from_path(path);
    }
    #[cfg(feature = "m42b-profile")]
    pub(crate) fn cpu_samples(&self) -> u64 {
        self.samples.load(Ordering::Relaxed)
    }
    pub(crate) fn tick(&self) {
        let _ = self
            .samples
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1));
    }
}

pub(crate) struct Link {
    pid: u64,
    process: Option<Shared<Process>>,
}
// SAFETY: the registry lock serializes access to links. Published processes
// expose immutable or synchronized state, and the retiring thread pins its
// owner through removal, so dropping a link cannot finalize the process here.
unsafe impl Send for Link {}
pub(crate) type Entry = Owned<Node<Link>>;
static PROCESSES: Lock<Index<Link>> = Lock::new(Index::new());
static LAST_PUBLISHED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn prepare(pid: u64) -> Result<Entry, Error> {
    Node::prepare(Link { pid, process: None })
}

/// Bind the funded node after private initialization while the destination
/// queue is still locked. All further process access is shared.
pub(crate) fn publish(mut entry: Entry, process: &Shared<Process>) {
    assert_eq!(entry.value.pid, process.observation.pid);
    entry.value.process = Some(process.clone());
    let mut index = PROCESSES.lock();
    LAST_PUBLISHED.fetch_max(entry.value.pid, Ordering::Relaxed);
    index.insert(entry, |left, right| left.pid.cmp(&right.pid));
}

pub(crate) fn retired(process: &Process) {
    let pid = process.observation.pid;
    if pid == 0 {
        return;
    }
    let removed = {
        let mut index = PROCESSES.lock();
        index
            .find(|link| pid.cmp(&link.pid))
            .is_some()
            .then(|| index.remove(|link| pid.cmp(&link.pid)))
    };
    drop(removed);
}

pub(crate) fn ceiling() -> u64 {
    let _index = PROCESSES.lock();
    LAST_PUBLISHED.load(Ordering::Relaxed)
}

/// Pin the next public process without holding the registry during VM work.
pub(crate) fn reclaim_candidate(after: u64, ceiling: u64) -> Option<Shared<Process>> {
    let index = PROCESSES.lock();
    let entry = index.successor(|link| after.cmp(&link.pid))?;
    (entry.pid <= ceiling).then(|| entry.process.as_ref().unwrap().clone())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Account {
    login: u64,
    uuid: Uuid,
}

fn account(process: &Process) -> Option<Account> {
    let session = process.login.as_ref()?;
    let principal = process.principal.as_ref()?;
    session.active().then_some(Account {
        login: session.id,
        uuid: principal.uuid,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Viewer {
    pid: u64,
    account: Option<Account>,
    administrator: bool,
}
impl Viewer {
    pub(crate) fn new(caller: &Task) -> Self {
        Self {
            pid: caller.space.observation.pid,
            account: account(&caller.space),
            administrator: is_administrator(&caller.space),
        }
    }
}

pub(crate) struct Row {
    pub(crate) pid: u64,
    pub(crate) samples: Option<u64>,
    pub(crate) resident: u64,
    pub(crate) name: Option<Name>,
    pub(crate) threads: u64,
    pub(crate) owner: &'static str,
    pub(crate) can_terminate: bool,
    pub(crate) termination_context: &'static str,
}

fn signed_in_compositor(process: &Process) -> bool {
    process.observation.system_service == Some(SystemService::Compositor)
        && process
            .login
            .as_ref()
            .is_some_and(|session| session.signed_in())
}

pub(crate) fn next(viewer: Viewer, after: u64, ceiling: u64) -> Option<Row> {
    let index = PROCESSES.lock();
    let entry = index.successor(|link| after.cmp(&link.pid))?;
    if entry.pid > ceiling {
        return None;
    }
    let process = entry.process.as_deref().expect("published process");
    let own_scope =
        entry.pid == viewer.pid || viewer.account.is_some_and(|v| account(process) == Some(v));
    let role = process.observation.system_service;
    let name = role
        .filter(|_| process.principal.is_none())
        .map(SystemService::name)
        .or_else(|| own_scope.then_some(process.observation.name));
    let samples = process.observation.samples.load(Ordering::Relaxed);
    Some(Row {
        pid: entry.pid,
        samples: (samples != u64::MAX).then_some(samples),
        resident: process.space.resident_bytes(),
        name,
        threads: process.observation.threads.load(Ordering::Relaxed),
        owner: if own_scope {
            "self"
        } else if process.principal.is_none() {
            "system"
        } else {
            "other"
        },
        can_terminate: viewer
            .account
            .is_some_and(|source| permits(source, viewer.administrator, process))
            && !process.terminating.load(Ordering::Acquire),
        termination_context: if signed_in_compositor(process) {
            "compositor"
        } else if process.critical.load(Ordering::Acquire) {
            "init"
        } else {
            "ordinary"
        },
    })
}

fn is_administrator(process: &Process) -> bool {
    process
        .principal
        .as_ref()
        .is_some_and(|p| p.account == ADMIN_ID)
}

fn permits(source: Account, administrator: bool, target: &Process) -> bool {
    !target.critical.load(Ordering::Acquire)
        && (signed_in_compositor(target)
            || !target.startup_reporter && target.input_domain.is_none())
        && account(target).is_some_and(|target| administrator || target == source)
}

pub(crate) fn terminate(caller: &Task, pid: u64, reserved: u64, flags: u64) -> Result<u64, i64> {
    if pid == 0 || reserved != 0 || flags > 1 {
        return Err(-22);
    }
    let completion = if flags == 1 {
        if !caller.space.critical.load(Ordering::Acquire) {
            return Err(-13);
        }
        let object = crate::threads::lookup(&caller.space, pid, crate::process::COMPLETION, 1)?;
        Some(object.process.as_ref().unwrap().clone())
    } else {
        None
    };
    let source = if completion.is_none() {
        Some(account(&caller.space).ok_or(-13)?)
    } else {
        None
    };
    // Completion IDs are boot-local process IDs and never recycled.
    let pid = completion.as_ref().map_or(pid, |completion| completion.id);
    let target = {
        let index = PROCESSES.lock();
        let entry = index.find(|link| pid.cmp(&link.pid)).ok_or(-116)?;
        entry.process.as_ref().expect("published process").clone()
    };
    if source.is_some_and(|source| !permits(source, is_administrator(&caller.space), &target)) {
        return Err(-13);
    }
    if caller.cancellation_requested() {
        return Err(-125);
    }
    if source.is_some_and(|source| account(&caller.space) != Some(source)) {
        return Err(-13);
    }
    target.terminate_live()?;
    Ok(0)
}
