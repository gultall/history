//! The terminal-cause winner publishes a value with no process references.
//! The producer attempts the queue lock once and never waits for the consumer.
//! Lazy executable digests run on a dedicated bounded worker so full-image
//! reads never serialize process reclamation or completion.
use crate::{
    arch,
    memory::ImageBacking,
    sync::Lock,
    task::{self, Task, WakeBatch},
};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

pub(crate) const PATH_BYTES: usize = 192;
const CAPACITY: usize = 64; // 24 KiB of boot-resident notifications.
const DIGEST_CAPACITY: usize = 8; // Bounded in-flight lazy image snapshots.
const EMPTY: Option<Queued> = None;
const EMPTY_DIGEST: Option<PendingDigest> = None;
static QUEUE: Lock<Queue> = Lock::new(Queue {
    events: [EMPTY; CAPACITY],
    head: 0,
    len: 0,
    last: 0,
    boot: 0,
    digests: [EMPTY_DIGEST; DIGEST_CAPACITY],
    digest_head: 0,
    digest_len: 0,
    worker: core::ptr::null_mut(),
});
// The public report must not contend with fault publication.
static QUEUED: AtomicUsize = AtomicUsize::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static STORAGE_FAILURES: AtomicU64 = AtomicU64::new(0);
static CONSUMER: AtomicBool = AtomicBool::new(false);

/// Exclusive queue consumer. Unpublished launch failure and final process
/// retirement both release the grant through the same ownership path.
pub(crate) struct Consumer(());

impl Consumer {
    pub(crate) fn reserve() -> Result<Self, i64> {
        CONSUMER
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self(()))
            .map_err(|_| -16)
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        CONSUMER.store(false, Ordering::Release);
    }
}

pub(crate) struct Image {
    pub(crate) load_bias: u64,
    path: Path,
    identity: Identity,
}

enum Identity {
    Digest([u8; 32]),
    Snapshot(crate::vfs::ExecutableSnapshot),
}

impl Image {
    pub(crate) fn new(path: Path, source: crate::executable::Source<'_>) -> Self {
        let identity = match source {
            crate::executable::Source::Staged(bytes) => {
                Identity::Digest(gultall_core::sha256::digest(bytes.segments()))
            }
            crate::executable::Source::Snapshot(bytes) => Identity::Snapshot(bytes.clone()),
        };
        Self {
            path,
            identity,
            load_bias: 0,
        }
    }
}

struct PendingDigest {
    id: u64,
    snapshot: Option<crate::vfs::ExecutableSnapshot>,
    module: Option<ImageBacking>,
}

/// Start the permanent diagnostic worker that computes exact SHA-256 digests
/// for crashing lazy executables off the global process reclamation path.
pub(crate) fn bootstrap() -> Result<(), gultall_core::Error> {
    #[cfg(feature = "m39d-paging-tests")]
    verify_digest_fallback();
    let worker = task::construct_worker(digest_worker as *const () as u64)?;
    QUEUE.lock().worker = worker;
    // SAFETY: permanent diagnostic worker initialized before publication.
    unsafe { task::publish_worker(worker) };
    Ok(())
}

extern "C" fn digest_worker() -> ! {
    let p = task::current();
    loop {
        let flags = arch::disable();
        let work = {
            let mut queue = QUEUE.lock();
            if queue.digest_len != 0 {
                let head = queue.digest_head;
                let item = queue.digests[head].take().unwrap();
                queue.digest_head = (head + 1) % DIGEST_CAPACITY;
                queue.digest_len -= 1;
                Some(item)
            } else {
                task::prepare_park(p);
                None
            }
        };
        let Some(work) = work else {
            task::park(flags);
            continue;
        };
        arch::restore(flags);
        #[cfg(feature = "m39d-paging-tests")]
        if let Some(snapshot) = &work.snapshot {
            crate::paging_tests::crash_digest_delay(work.id, snapshot.disk_backed());
        }
        let digest = work.snapshot.as_ref().map(|s| s.digest()).transpose();
        drop(work.snapshot);
        let module = match work.module {
            Some(ImageBacking::Snapshot(snapshot)) => snapshot.digest(),
            Some(ImageBacking::Staged(bytes)) => Ok(gultall_core::sha256::digest(bytes.segments())),
            None => Ok([0; 32]),
        };
        // Both pins have been released before taking the queue lock.
        let mut queue = QUEUE.lock();
        let queued = queue
            .events
            .iter_mut()
            .flatten()
            .find(|queued| queued.event.id == work.id)
            .expect("pending crash cannot be acknowledged");
        if queued.finish_digest(digest, module) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Path {
    pub(crate) bytes: [u8; PATH_BYTES],
    pub(crate) len: usize,
    pub(crate) truncated: bool,
}

impl Path {
    pub(crate) fn suffix(path: &impl crate::fs_bytes::Bytes) -> Self {
        let mut result = Self::EMPTY;
        result.len = path.len().min(PATH_BYTES);
        result.truncated = path.len() > PATH_BYTES;
        path.read(path.len() - result.len, &mut result.bytes[..result.len]);
        result
    }

    pub(crate) const EMPTY: Self = Self {
        bytes: [0; PATH_BYTES],
        len: 0,
        truncated: false,
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Event {
    id: u64,
    boot: u64,
    monotonic_ns: u64,
    utc_seconds: u64,
    process: u64,
    thread: u64,
    vector: u64,
    instruction: u64,
    reason: u64,
    dropped: u64,
    storage_failures: u64,
    path_len: u64,
    path_truncated: u64,
    sha256: [u8; 32],
    path: [u8; PATH_BYTES],
    load_bias: u64,
    module_bias: u64,
    module_sha256: [u8; 32],
}

impl Event {
    fn peek_size(size: u64) -> bool {
        matches!(size, 328 | 336) || size == size_of::<Self>() as u64
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: Event has no padding and every field is initialized.
        unsafe { core::slice::from_raw_parts((self as *const Self).cast(), size_of::<Self>()) }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Reason {
    Exception = 1,
    DemandExhaustion = 2,
    InvalidReturn = 3,
}

impl RecordState {
    fn admit(main_pending: bool, module_present: bool, worker_available: bool) -> Option<Self> {
        if worker_available && (main_pending || module_present) {
            Some(Self::Pending)
        } else if !main_pending {
            Some(Self::Ready)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct Queued {
    registers: CrashRegisters,
    owner: Option<Owner>,
    module_path: Path,
    event: Event,
    state: RecordState,
}

// Keep only value identities. Session IDs are monotonic for this boot, and
// the effective UUID distinguishes runas jobs inside the same login.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Owner(u64, gultall_core::acl::Uuid);

fn owner(task: &Task) -> Option<Owner> {
    let session = task.space.login.as_ref()?;
    let principal = task.space.principal.as_ref()?;
    (session.signed_in() && session.active()).then_some(Owner(session.id, principal.uuid))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CrashRegisters {
    rax: u64,
    rbx: u64,
    rcx: u64,
    rdx: u64,
    rsi: u64,
    rdi: u64,
    rbp: u64,
    rsp: u64,
    r8: u64,
    r9: u64,
    r10: u64,
    r11: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    flags: u64,
    cs: u64,
    ss: u64,
    error: u64,
    address: u64,
}

// Mirror at most one history ring of acknowledged faults, in memory only.
// Readers never contend on the producer's try-lock or consume anyone's event.
#[repr(C)]
#[derive(Clone, Copy)]
struct Personal {
    event: Event,
    module_len: u64,
    module_truncated: u64,
    module_path: [u8; PATH_BYTES],
    registers: CrashRegisters,
}
const _: () =
    assert!(core::mem::offset_of!(Personal, registers) == 584 && size_of::<Personal>() == 752);

struct Recent {
    records: [Option<(Owner, Personal)>; CAPACITY],
    next: usize,
}
static RECENT: Lock<Recent> = Lock::new(Recent {
    records: [None; CAPACITY],
    next: 0,
});

fn personal(task: &Task, after: u64, address: u64, extended: bool) -> Result<u64, i64> {
    let caller = owner(task).ok_or(-13)?;
    crate::filesystem::live(task)?;
    let event = {
        let recent = RECENT.lock();
        recent
            .records
            .iter()
            .flatten()
            .filter(|(who, e)| *who == caller && e.event.id > after)
            .min_by_key(|(_, e)| e.event.id)
            .map(|(_, e)| *e)
    };
    let Some(event) = event else { return Ok(0) };
    let vm = task.space.resident().map_err(|_| -125)?;
    let size = if extended {
        size_of::<Personal>()
    } else {
        core::mem::offset_of!(Personal, registers)
    };
    vm.writable(address, size as u64).map_err(|_| -14)?;
    // SAFETY: All fields are initialized, padding-free integers or arrays.
    // Both ABI sizes are checked above. The value stays live during copyout.
    let bytes = unsafe { core::slice::from_raw_parts((&raw const event).cast::<u8>(), size) };
    vm.write(address, bytes).map_err(|_| -14)?;
    Ok(1)
}

impl Queued {
    /// Return whether delivery lost the entire record.
    fn finish_digest(
        &mut self,
        main: crate::vfs::FsResult<Option<[u8; 32]>>,
        module: crate::vfs::FsResult<[u8; 32]>,
    ) -> bool {
        let Ok(main) = main else {
            self.state = RecordState::Discarded;
            return true;
        };
        if let Some(digest) = main {
            self.event.sha256 = digest;
        }
        if let Ok(digest) = module {
            self.event.module_sha256 = digest;
        } else {
            self.event.module_bias = 0;
            self.event.module_sha256 = [0; 32];
        }
        self.state = RecordState::Ready;
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordState {
    Pending,
    Ready,
    Discarded,
}

struct Queue {
    events: [Option<Queued>; CAPACITY],
    head: usize,
    len: usize,
    last: u64,
    // The data-volume sequence proposed by crashd stays fixed across respawns.
    boot: u64,
    digests: [Option<PendingDigest>; DIGEST_CAPACITY],
    digest_head: usize,
    digest_len: usize,
    worker: *mut Task,
}
// SAFETY: `worker` is the permanent boot-resident digest worker task pointer,
// installed once during bootstrap and only accessed under `QUEUE`.
unsafe impl Send for Queue {}

pub(crate) fn publish(
    task: &Task,
    trap: &crate::task::Trap,
    saved_flags: u64,
    address: u64,
    reason: Reason,
) {
    let instruction = trap.rip;
    let vector = trap.vector;
    let Some(image) = &task.space.crash_image else {
        return;
    };
    let Ok((monotonic_ns, utc_since_epoch)) = crate::wall_clock::sample_time() else {
        // Diagnostic clock failure must never stop process retirement.
        DROPPED.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let utc_seconds = utc_since_epoch.unwrap_or(0);
    let module = task.space.crash_module(instruction);
    let mut module_bias = 0;
    let flags = arch::disable();
    let mut wakes = WakeBatch::new();
    let published = if let Some(mut queue) = QUEUE.try_lock()
        && queue.len < CAPACITY
        && let Some(id) = queue.last.checked_add(1)
    {
        let (sha256, snapshot) = match &image.identity {
            Identity::Digest(digest) => (*digest, None),
            Identity::Snapshot(bytes) => ([0; 32], Some(bytes)),
        };
        let state = RecordState::admit(
            snapshot.is_some(),
            module.is_some(),
            queue.digest_len < DIGEST_CAPACITY && !queue.worker.is_null(),
        );
        if state == Some(RecordState::Pending) {
            let digest_slot = (queue.digest_head + queue.digest_len) % DIGEST_CAPACITY;
            let backing = module.as_ref().map(|(bias, bytes, _)| {
                module_bias = *bias;
                bytes.clone()
            });
            queue.digests[digest_slot] = Some(PendingDigest {
                id,
                snapshot: snapshot.cloned(),
                module: backing,
            });
            queue.digest_len += 1;
            wakes.wake(queue.worker);
        }
        if let Some(state) = state {
            let slot = (queue.head + queue.len) % CAPACITY;
            queue.events[slot] = Some(Queued {
                owner: owner(task),
                registers: CrashRegisters {
                    rax: trap.rax,
                    rbx: trap.rbx,
                    rcx: trap.rcx,
                    rdx: trap.rdx,
                    rsi: trap.rsi,
                    rdi: trap.rdi,
                    rbp: trap.rbp,
                    rsp: trap.rsp,
                    r8: trap.r8,
                    r9: trap.r9,
                    r10: trap.r10,
                    r11: trap.r11,
                    r12: trap.r12,
                    r13: trap.r13,
                    r14: trap.r14,
                    r15: trap.r15,
                    cs: trap.cs,
                    ss: trap.ss,
                    error: trap.error,
                    flags: saved_flags,
                    address,
                },
                module_path: module.as_ref().map_or(Path::EMPTY, |(_, _, path)| *path),
                event: Event {
                    id,
                    boot: 0,
                    monotonic_ns,
                    utc_seconds,
                    process: task.space.observation.pid,
                    thread: task.id,
                    vector,
                    instruction,
                    reason: reason as u64,
                    dropped: 0,
                    storage_failures: 0,
                    path_len: image.path.len as u64,
                    path_truncated: u64::from(image.path.truncated),
                    sha256,
                    path: image.path.bytes,
                    load_bias: image.load_bias,
                    module_bias,
                    module_sha256: [0; 32],
                },
                state,
            });
            queue.last = id;
            queue.len += 1;
            QUEUED.store(queue.len, Ordering::Release);
            true
        } else {
            false
        }
    } else {
        false
    };
    wakes.publish();
    arch::restore(flags);
    if !published {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

/// Cumulative drop and failed storage attempt counts for this boot.
pub(crate) fn status() -> (usize, u64, u64) {
    (
        QUEUED.load(Ordering::Acquire),
        DROPPED.load(Ordering::Relaxed),
        STORAGE_FAILURES.load(Ordering::Relaxed),
    )
}

impl Queue {
    fn pop(&mut self) {
        self.events[self.head] = None;
        self.head = (self.head + 1) % CAPACITY;
        self.len -= 1;
        QUEUED.store(self.len, Ordering::Release);
    }
}

pub(crate) fn control(task: &Task, op: u64, a: u64, b: u64) -> Result<u64, i64> {
    if matches!(op, 6 | 7) {
        return personal(task, a, b, op == 7);
    }
    if task.space.crash_consumer.lock().is_none() {
        return Err(-13);
    }
    crate::filesystem::live(task)?;
    match (op, a, b) {
        (0, address, size) if Event::peek_size(size) => {
            if QUEUED.load(Ordering::Acquire) == 0 {
                return Ok(0);
            }
            let event = {
                let mut queue = QUEUE.lock();
                while queue.events[queue.head]
                    .is_some_and(|item| item.state == RecordState::Discarded)
                {
                    queue.pop();
                }
                queue.events[queue.head]
                    .filter(|queued| queued.state == RecordState::Ready)
                    .map(|queued| {
                        let mut event = queued.event;
                        event.boot = queue.boot;
                        event
                    })
            };
            let Some(mut event) = event else {
                return Ok(0);
            };
            event.dropped = DROPPED.load(Ordering::Relaxed);
            event.storage_failures = STORAGE_FAILURES.load(Ordering::Relaxed);
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(address, size).map_err(|_| -14)?;
            vm.write(address, &event.bytes()[..size as usize])
                .expect("validated crash event destination");
            Ok(1)
        }
        (1, id, 0) => {
            let mut queue = QUEUE.lock();
            let head = queue.head;
            if queue.boot == 0
                || queue.events[head].is_none_or(|queued| {
                    queued.state != RecordState::Ready || queued.event.id != id
                })
            {
                return Err(-116);
            }
            let item = queue.events[head].ok_or(-116)?;
            let boot = queue.boot;
            queue.pop();
            drop(queue);
            if let Some(who) = item.owner {
                let mut event = item.event;
                event.boot = boot;
                let mut recent = RECENT.lock();
                let slot = recent.next;
                let path = if event.module_sha256 == [0; 32] {
                    Path::EMPTY
                } else {
                    item.module_path
                };
                recent.records[slot] = Some((
                    who,
                    Personal {
                        event,
                        module_len: path.len as u64,
                        module_truncated: u64::from(path.truncated),
                        module_path: path.bytes,
                        registers: item.registers,
                    },
                ));
                recent.next = (slot + 1) % CAPACITY;
            }
            Ok(0)
        }
        (2, proposed, 0) if (1..=i64::MAX as u64).contains(&proposed) => {
            let mut queue = QUEUE.lock();
            if queue.boot == 0 {
                queue.boot = proposed;
            }
            Ok(queue.boot)
        }
        #[cfg(not(feature = "qualification"))]
        (3 | 4, slot, address) => crate::filesystem::crash_slot(task, op == 4, slot, address),
        #[cfg(feature = "qualification")]
        (3 | 4, _, _) => Err(-95),
        (5, 0, 0) => {
            STORAGE_FAILURES.fetch_add(1, Ordering::Relaxed);
            Ok(0)
        }
        _ => Err(-22),
    }
}

const _: () = assert!(size_of::<Event>() == 15 * 8 + 64 + PATH_BYTES);

#[cfg(feature = "m39d-paging-tests")]
fn verify_digest_fallback() {
    use crate::vfs::FsError;

    assert!(RecordState::admit(true, true, true) == Some(RecordState::Pending));
    assert!(RecordState::admit(true, false, false).is_none());
    let ready_main = RecordState::admit(false, true, false).unwrap();
    assert!(ready_main == RecordState::Ready);
    // SAFETY: All Event fields are integers or byte arrays. Zero is valid.
    let mut event: Event = unsafe { core::mem::zeroed() };
    event.sha256 = [0x51; 32];
    event.load_bias = 0x1000;
    let mut queued = Queued {
        owner: None,
        registers: CrashRegisters::default(),
        module_path: Path::EMPTY,
        event,
        state: ready_main,
    };
    assert_eq!(queued.event.module_bias, 0);
    assert_eq!(queued.event.module_sha256, [0; 32]);
    queued.event.module_bias = 0x2000;
    queued.state = RecordState::Pending;
    assert!(!queued.finish_digest(Ok(None), Err(FsError::Invalid)));
    assert!(queued.state == RecordState::Ready);
    assert_eq!(queued.event.sha256, [0x51; 32]);
    assert_eq!(queued.event.load_bias, 0x1000);
    assert_eq!(queued.event.module_bias, 0);
    assert_eq!(queued.event.module_sha256, [0; 32]);
    assert!(queued.finish_digest(Err(FsError::Invalid), Ok([0xa7; 32])));
    assert!(queued.state == RecordState::Discarded);
    crate::log!("M39D CRASH_DIGEST_FALLBACK verified\n");
}
