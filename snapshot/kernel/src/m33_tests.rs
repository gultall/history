//! Opt-in controls for the disposable M33 guest. Reads pause outside inode,
//! namespace and membership locks. Faults are one-shot and continuation-local.
use core::sync::atomic::{AtomicU64, Ordering};

use crate::{
    ext4::{RenameSource, RenameTarget, Volume},
    filesystem,
    sync::Lock,
    task::{self, Task},
    vfs::{AccessContext, Creation, FsError, FsResult, Kind},
};
use gultall_core::acl::{self, Policy};

pub(crate) const BEFORE_ADMISSION: u64 = 1;
pub(crate) const AFTER_ADMISSION: u64 = 2;
const ARM_ACCOUNTS: u64 = 4;
const ARM_ACL: u64 = 5;
const CHECK_STICKY: u64 = 6;

struct Gate {
    thread: u64,
    session: u64,
    stage: u64,
    arrived: bool,
}

static READ: Lock<Option<Gate>> = Lock::new(None);
static ACCOUNT_ARMED: AtomicU64 = AtomicU64::new(0);
static ACL_ARMED: AtomicU64 = AtomicU64::new(0);
static ALLOCATION_OWNER: AtomicU64 = AtomicU64::new(0);
static ALLOCATIONS_LEFT: AtomicU64 = AtomicU64::new(0);

fn current() -> Option<(u64, bool)> {
    // SAFETY: the executing continuation pins its task until it returns.
    let task = unsafe { task::current().as_ref()? };
    Some((task.id, task.space.critical.load(Ordering::Relaxed)))
}

pub(crate) fn control(task: &Task, operation: u64, stage: u64) -> Result<u64, i64> {
    let session = task
        .space
        .login
        .as_ref()
        .filter(|session| session.active() && session.signed_in())
        .ok_or(-13)?
        .id;
    match operation {
        1 if matches!(stage, BEFORE_ADMISSION | AFTER_ADMISSION) => {
            let mut read = READ.lock();
            if read.is_some() {
                return Err(-16);
            }
            *read = Some(Gate {
                thread: task.id,
                session,
                stage,
                arrived: false,
            });
        }
        2 => {
            let mut read = READ.lock();
            if !read
                .as_ref()
                .is_some_and(|gate| gate.session == session && gate.arrived)
            {
                return Err(-22);
            }
            *read = None;
        }
        3 if matches!(stage, BEFORE_ADMISSION | AFTER_ADMISSION) => {
            crate::log!(
                "M33 retained and transferred reads passed ordering {}\n",
                stage
            );
        }
        ARM_ACCOUNTS => {
            ACCOUNT_ARMED
                .compare_exchange(0, task.id, Ordering::AcqRel, Ordering::Relaxed)
                .map_err(|_| -16)?;
        }
        ARM_ACL => {
            ACL_ARMED
                .compare_exchange(0, task.id, Ordering::AcqRel, Ordering::Relaxed)
                .map_err(|_| -16)?;
        }
        CHECK_STICKY if filesystem::installed() => {
            check_sticky(task).map_err(filesystem::errno)?;
        }
        _ => return Err(-22),
    }
    Ok(0)
}

fn expect_sticky_denial(operation: &str, result: FsResult<()>) -> FsResult<()> {
    if result == Err(FsError::AccessDenied) {
        return Ok(());
    }
    crate::log!(
        "M33 sticky {}: expected EACCES, got {:?}\n",
        operation,
        result
    );
    Err(FsError::Invalid)
}

fn check_sticky(task: &Task) -> FsResult<()> {
    let fs = task.space.fs.as_ref().ok_or(FsError::Invalid)?;
    let namespace = fs.namespace;
    let signed_in = filesystem::access(task);
    let unscoped = AccessContext::User(None);
    let shared = namespace.resolve(&unscoped, &fs.snapshot(), b"/data/shared")?;
    let drop_name: &[u8] = b"m33-sticky-drop";
    let owned_name: &[u8] = b"m33-sticky-owned";
    let world_name: &[u8] = b"m33-sticky-world";
    let absent_name: &[u8] = b"m33-sticky-absent";
    let drop_dir = namespace.create_with_acl(
        &signed_in,
        &shared,
        drop_name,
        Kind::Directory,
        Creation {
            policy: Some(
                Policy::basic(acl::ALL, acl::WRITE | acl::EXECUTE).map_err(|_| FsError::Invalid)?,
            ),
            ..Creation::default()
        },
    )?;
    namespace.create(&signed_in, &shared, owned_name, Kind::File)?;
    namespace.create(&unscoped, &drop_dir, world_name, Kind::File)?;
    expect_sticky_denial(
        "unscoped unlink",
        namespace.remove(&unscoped, &shared, owned_name, false),
    )?;
    expect_sticky_denial(
        "unscoped rename source",
        namespace.rename(
            &unscoped,
            &shared,
            owned_name,
            &drop_dir,
            absent_name,
            false,
        ),
    )?;
    expect_sticky_denial(
        "unscoped rename replacement",
        namespace.rename(&unscoped, &drop_dir, world_name, &shared, owned_name, false),
    )?;
    namespace.rename(
        &unscoped,
        &drop_dir,
        world_name,
        &shared,
        absent_name,
        false,
    )?;
    expect_sticky_denial(
        "unscoped unlink of a system-owned entry",
        namespace.remove(&unscoped, &shared, absent_name, false),
    )?;
    expect_sticky_denial(
        "authenticated unlink of a system-owned entry",
        namespace.remove(&signed_in, &shared, absent_name, false),
    )?;
    namespace.remove(&AccessContext::Kernel, &shared, absent_name, false)?;
    namespace.create(&signed_in, &drop_dir, world_name, Kind::File)?;
    namespace.rename(
        &signed_in, &drop_dir, world_name, &shared, owned_name, false,
    )?;
    namespace.rename(
        &signed_in, &shared, owned_name, &drop_dir, world_name, false,
    )?;
    namespace.remove(&signed_in, &drop_dir, world_name, false)?;
    namespace.remove(&signed_in, &shared, drop_name, true)?;
    crate::log!("M33 production sticky ownership passed\n");
    Ok(())
}

pub(crate) fn read_checkpoint(stage: u64) {
    let Some((thread, _)) = current() else { return };
    {
        let mut read = READ.lock();
        let Some(gate) = read
            .as_mut()
            .filter(|gate| gate.thread == thread && gate.stage == stage)
        else {
            return;
        };
        gate.arrived = true;
    }
    crate::log!("M33 read paused at admission ordering {}\n", stage);
    let deadline = crate::clock::monotonic_ns().unwrap() + 30_000_000_000;
    while READ
        .lock()
        .as_ref()
        .is_some_and(|gate| gate.thread == thread)
    {
        assert!(
            crate::clock::monotonic_ns().unwrap() < deadline,
            "M33 read barrier timed out"
        );
        core::hint::spin_loop();
    }
}

pub(crate) struct Fault;

impl Drop for Fault {
    fn drop(&mut self) {
        ALLOCATION_OWNER.store(0, Ordering::Release);
    }
}

fn begin(thread: u64) -> Fault {
    assert_eq!(ALLOCATION_OWNER.load(Ordering::Relaxed), 0);
    // Let the first extent-sized scratch allocation succeed to exercise cleanup
    // of an incomplete transaction constructor.
    ALLOCATIONS_LEFT.store(1, Ordering::Relaxed);
    ALLOCATION_OWNER.store(thread, Ordering::Release);
    Fault
}

pub(crate) fn account_replacement(
    volume: &Volume,
    source: &RenameSource<'_>,
    target: &RenameTarget<'_>,
) -> Option<Fault> {
    let (thread, init) = current()?;
    if !init
        || !crate::filesystem::is_primary_data(volume)
        || source.parent != target.parent
        || !source.name.starts_with(b".gultall-settings-")
        || target.name != b"accounts"
        || target.inode.is_none()
        || ACCOUNT_ARMED.swap(0, Ordering::AcqRel) == 0
    {
        return None;
    }
    crate::log!("M33 account replacement transaction selected\n");
    Some(begin(thread))
}

pub(crate) fn acl_replacement(volume: &Volume) -> Option<Fault> {
    let (thread, _) = current()?;
    if !crate::filesystem::is_primary_data(volume)
        || ACL_ARMED
            .compare_exchange(thread, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
    {
        return None;
    }
    crate::log!("M33 ACL replacement transaction selected\n");
    Some(begin(thread))
}

pub(crate) fn allocation() -> Result<(), gultall_core::Error> {
    let owner = ALLOCATION_OWNER.load(Ordering::Acquire);
    if owner == 0 || current().is_none_or(|(thread, _)| thread != owner) {
        return Ok(());
    }
    if ALLOCATIONS_LEFT.fetch_sub(1, Ordering::Relaxed) == 0 {
        crate::log!("M33 replacement transaction allocation exhausted\n");
        return Err(gultall_core::Error::Exhausted);
    }
    Ok(())
}
