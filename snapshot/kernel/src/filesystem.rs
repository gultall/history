//! Process-facing filesystem ABI. Table/cwd spin locks only pin or replace owners;
//! they never cover VFS work. Native in-memory output takes the VM guard before
//! VFS locks. Host enumeration stages I/O first and retains only the open's
//! stream lock through copyout so failed delivery can discard the cookie.
//! Authorized create takes the family effect gate before VFS create locks.
//! Descriptors and paths are private snapshots. See docs/SYSCALLS.md calls 27–36.
use crate::{
    fs_bytes::{Bytes, View},
    heap::{Allocation, Owned, Segmented},
    ramfs::Instance,
    sync::Lock,
    task::Task,
    threads::{HandleStorage, Object},
    vfs::{AccessContext, AclChange, Creation, FsError, Kind, Location, Namespace},
    vfs_revision::Revision,
};
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use gultall_core::Error;
pub const READ: u64 = 1;
pub const WRITE: u64 = 2;
pub const ENUMERATE: u64 = 4;
pub const METADATA: u64 = 8;
pub const TRUNCATE: u64 = 16;
pub const CONTROL: u64 = 32;
const APPEND: u64 = 8;
const TEMPORARY: u64 = 16;
const REGULAR: u64 = 32;
const PROTECTED_SERVICE: u64 = 64;
const STAGE: u64 = 128;
const QUARANTINE: u64 = 256;
const HOSTED_CURSOR: u64 = 512;
const CREATE_OR_OPEN: u64 = 1024;
const SYNC: u64 = 2048;
static BOOT: AtomicPtr<Namespace> = AtomicPtr::new(core::ptr::null_mut());
// The boot layout has one system root and one data mount.
static SYSTEM_ROOT: AtomicPtr<crate::ext4::Volume> = AtomicPtr::new(core::ptr::null_mut());
#[cfg(feature = "disk-fixtures")]
static FIXTURE_ROOT: AtomicPtr<crate::ext4::Volume> = AtomicPtr::new(core::ptr::null_mut());
static NATIVE_DATA: AtomicPtr<crate::ext4::Volume> = AtomicPtr::new(core::ptr::null_mut());
static PRIMARY_DATA_ID: Lock<Option<[u8; 16]>> = Lock::new(None);
#[cfg(not(feature = "qualification"))]
static LIVE_INSTALLER: AtomicBool = AtomicBool::new(false);
#[cfg(not(feature = "qualification"))]
static LIVE_RUNAS: AtomicBool = AtomicBool::new(false);
#[cfg(not(feature = "qualification"))]
static INSTALLED_RECOVERY: AtomicBool = AtomicBool::new(false);
static BOOT_RECOVERY: AtomicBool = AtomicBool::new(false);

pub(crate) fn boot_recovery() -> bool {
    BOOT_RECOVERY.load(Ordering::Acquire)
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn live_installer() -> bool {
    LIVE_INSTALLER.load(Ordering::Acquire)
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn installed_recovery() -> bool {
    INSTALLED_RECOVERY.load(Ordering::Acquire)
}

pub(crate) fn installed() -> bool {
    #[cfg(not(feature = "qualification"))]
    {
        boot_volume(&SYSTEM_ROOT).is_some() && !live_installer() && !installed_recovery()
    }
    #[cfg(feature = "qualification")]
    false
}

/// Live delegation uses only the data partition paired with the boot image.
pub(crate) fn runas_available() -> bool {
    #[cfg(not(feature = "qualification"))]
    {
        installed() || LIVE_RUNAS.load(Ordering::Acquire)
    }
    #[cfg(feature = "qualification")]
    false
}

#[cfg(not(feature = "qualification"))]
fn register_boot_volume(slot: &AtomicPtr<crate::ext4::Volume>, volume: &crate::ext4::Volume) {
    assert!(
        slot.swap(core::ptr::from_ref(volume).cast_mut(), Ordering::Release)
            .is_null()
    );
}

fn boot_volume(slot: &AtomicPtr<crate::ext4::Volume>) -> Option<&'static crate::ext4::Volume> {
    // SAFETY: publication follows mount installation. The boot namespace owns
    // the instance until reboot, and no runtime unmount can remove it.
    unsafe { slot.load(Ordering::Acquire).as_ref() }
}

pub(crate) fn reclaim_system_cache(target: u64) {
    if let Some(root) = boot_volume(&SYSTEM_ROOT) {
        root.reclaim_cache(target);
    }
}

pub(crate) fn production_storage() -> bool {
    boot_volume(&SYSTEM_ROOT).is_some()
}

pub(crate) fn is_primary_data(volume: &crate::ext4::Volume) -> bool {
    boot_volume(&SYSTEM_ROOT).is_some()
        && boot_volume(&NATIVE_DATA).is_some_and(|data| core::ptr::eq(data, volume))
}

pub(crate) fn is_system_root(volume: &crate::ext4::Volume) -> bool {
    boot_volume(&SYSTEM_ROOT).is_some_and(|root| core::ptr::eq(root, volume))
}

#[cfg(feature = "disk-fixtures")]
pub(crate) fn is_fixture_root(volume: &crate::ext4::Volume) -> bool {
    boot_volume(&FIXTURE_ROOT).is_some_and(|root| core::ptr::eq(root, volume))
}

#[cfg(feature = "qualification")]
pub(crate) fn fixture_cache_stats() -> (u64, u64) {
    boot_volume(&FIXTURE_ROOT).map_or((0, 0), crate::ext4::Volume::cache_stats)
}

pub(crate) fn access(t: &Task) -> AccessContext {
    if t.space.critical.load(Ordering::Acquire) {
        AccessContext::Kernel
    } else if let Some(session) = &t.space.login {
        if session.greeter() {
            AccessContext::Greeter
        } else if let Some(principal) = &t.space.principal {
            AccessContext::Authenticated(crate::login::Subject {
                session: session.clone(),
                principal: principal.clone(),
            })
        } else {
            AccessContext::User(
                (!session.signed_in() && session.active()).then_some(session.account),
            )
        }
    } else {
        AccessContext::User(None)
    }
}

pub(crate) fn login_home(
    task: &Task,
    account: u32,
    uuid: gultall_core::acl::Uuid,
    name: &[u8],
    partition: [u8; 16],
    binding: &gultall_core::account::Home,
) -> Result<Location, i64> {
    if *PRIMARY_DATA_ID.lock() != Some(partition) {
        return Err(-116);
    }
    let ctx = task.space.fs.as_ref().ok_or(-22)?;
    const PREFIX: &[u8] = b"/data/home/";
    let mut path = [0; PREFIX.len() + gultall_core::account::NAME_BYTES];
    path[..PREFIX.len()].copy_from_slice(PREFIX);
    path[PREFIX.len()..PREFIX.len() + name.len()].copy_from_slice(name);
    let home = ctx
        .namespace
        .resolve_follow(
            &AccessContext::Kernel,
            &ctx.snapshot(),
            &path[..PREFIX.len() + name.len()],
            false,
        )
        .map_err(errno)?;
    if !home.is_login_home(account, uuid, binding).map_err(errno)? {
        return Err(-116);
    }
    Ok(home)
}

/// Read the durable pending witness on the attached primary data volume.
#[cfg(not(feature = "qualification"))]
pub(crate) fn pending_administrator(
    task: &Task,
    partition: [u8; 16],
) -> Result<[u8; gultall_core::account::RECORD_BYTES], i64> {
    use gultall_core::account::{self, Header, Provisioning};
    if !installed() {
        return Err(-13);
    }
    if *PRIMARY_DATA_ID.lock() != Some(partition) {
        return Err(-116);
    }
    let file = primary_state_entry(task, b"accounts")?;
    let size = file.protected_state_file().map_err(errno)?;
    let read = |offset, bytes: &mut [u8]| -> Result<(), i64> {
        if file
            .read(&AccessContext::Kernel, offset, bytes)
            .map_err(errno)?
            != bytes.len()
        {
            return Err(-74);
        }
        Ok(())
    };
    let mut bytes = [0; account::HEADER_BYTES];
    read(0, &mut bytes)?;
    let header = Header::decode(&bytes, size).map_err(|error| match error {
        account::Error::Corrupt => -74,
        account::Error::Unsupported => -95,
    })?;
    if header.partition != partition {
        return Err(-116);
    }
    if header.provisioning != Provisioning::PendingV1 {
        return Err(-13);
    }
    // Administrator sorts ahead of every valid ordinary login name.
    let mut record = [0; account::RECORD_BYTES];
    read(header.byte_len() as u64, &mut record)?;
    Ok(record)
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn primary_state_entry(task: &Task, name: &[u8]) -> Result<Location, i64> {
    let ctx = task.space.fs.as_ref().ok_or(-22)?;
    let state = ctx
        .namespace
        .resolve_follow(
            &AccessContext::Kernel,
            &ctx.snapshot(),
            b"/data/state",
            false,
        )
        .map_err(errno)?;
    if !state
        .storage_instance()
        .volume()
        .is_some_and(is_primary_data)
    {
        return Err(-116);
    }
    let binding = state.install_binding().map_err(errno)?;
    if binding.file_type != 2 || binding.owner != 0 || binding.permissions != 0o700 {
        return Err(-13);
    }
    let entry = ctx
        .namespace
        .resolve_follow(&AccessContext::Kernel, &state, name, false)
        .map_err(errno)?;
    if !entry
        .storage_instance()
        .volume()
        .is_some_and(is_primary_data)
    {
        return Err(-116);
    }
    Ok(entry)
}

#[cfg(not(feature = "qualification"))]
fn protected_state_snapshot(task: &Task, name: &[u8]) -> Result<(Location, u64), i64> {
    let file = primary_state_entry(task, name)?;
    if !file.install_binding().map_err(errno)?.has_single_link() {
        return Err(-13);
    }
    let size = file.protected_state_file().map_err(errno)?;
    Ok((file, size))
}

#[cfg(not(feature = "qualification"))]
fn read_protected(task: &Task, file: &Location, offset: u64, data: &mut [u8]) -> Result<(), i64> {
    live(task)?;
    if file
        .read(&AccessContext::Kernel, offset, data)
        .map_err(errno)?
        != data.len()
    {
        return Err(-74);
    }
    Ok(())
}

#[cfg(not(feature = "qualification"))]
fn account_format_error(error: gultall_core::account::Error) -> i64 {
    match error {
        gultall_core::account::Error::Corrupt => -74,
        gultall_core::account::Error::Unsupported => -95,
    }
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn service_administrator(task: &Task) -> Result<([u8; 16], bool), i64> {
    use gultall_core::account::{self, Account, Header, Provisioning};
    let (file, size) = protected_state_snapshot(task, b"accounts")?;
    let mut bytes = [0; account::HEADER_BYTES];
    read_protected(task, &file, 0, &mut bytes)?;
    let header = Header::decode(&bytes, size).map_err(account_format_error)?;
    if header.provisioning != Provisioning::ReadyV1 {
        return Err(-13);
    }
    let mut record = [0; account::RECORD_BYTES];
    read_protected(task, &file, header.byte_len() as u64, &mut record)?;
    let administrator = Account::decode(&record).map_err(account_format_error)?;
    if administrator.id != account::ADMIN_ID {
        return Err(-13);
    }
    Ok((administrator.uuid, administrator.enabled))
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn runas_machine_owner(task: &Task) -> Result<u32, i64> {
    runas_account_snapshot(task).map(|(_, header)| header.owner)
}

#[cfg(not(feature = "qualification"))]
fn runas_account_snapshot(task: &Task) -> Result<(Location, gultall_core::account::Header), i64> {
    use gultall_core::account::{HEADER_BYTES, Header, Provisioning};
    let (file, size) = protected_state_snapshot(task, b"accounts")?;
    let mut bytes = [0; HEADER_BYTES];
    read_protected(task, &file, 0, &mut bytes)?;
    let header = Header::decode(&bytes, size).map_err(account_format_error)?;
    if header.provisioning != Provisioning::ReadyV1 {
        return Err(-13);
    }
    Ok((file, header))
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn runas_machine_owner_uuid(task: &Task) -> Result<[u8; 16], i64> {
    use gultall_core::account::{Account, RECORD_BYTES};
    let (file, header) = runas_account_snapshot(task)?;
    let mut record = [0; RECORD_BYTES];
    for index in 0..u64::from(header.count) {
        let offset = header.byte_len() as u64 + index * RECORD_BYTES as u64;
        read_protected(task, &file, offset, &mut record)?;
        let entry = Account::decode(&record).map_err(account_format_error)?;
        if entry.id == header.owner && entry.enabled {
            return Ok(entry.uuid);
        }
    }
    Err(-74)
}

/// Resolve one target from a private account snapshot. The
/// reservation fence checks its UUID before the caller publishes a reference.
#[cfg(not(feature = "qualification"))]
pub(crate) fn runas_target(task: &Task, name: &[u8]) -> Result<(u32, [u8; 16], Location), i64> {
    use gultall_core::account::{self, Account};
    match primary_state_entry(task, b"account-intent") {
        Ok(_) => return Err(-11),
        Err(-2) => (),
        Err(error) => return Err(error),
    }
    let (file, header) = runas_account_snapshot(task)?;
    let mut record = [0; account::RECORD_BYTES];
    // Init validates the protected store and writes records in name order.
    let mut range = 0..u64::from(header.count);
    while range.start < range.end {
        let index = range.start + (range.end - range.start) / 2;
        let offset = header.byte_len() as u64 + index * account::RECORD_BYTES as u64;
        read_protected(task, &file, offset, &mut record)?;
        let entry = Account::decode(&record).map_err(account_format_error)?;
        match entry.name.cmp(name) {
            core::cmp::Ordering::Less => range.start = index + 1,
            core::cmp::Ordering::Greater => range.end = index,
            core::cmp::Ordering::Equal => {
                if !entry.enabled && entry.id != account::ADMIN_ID {
                    return Err(-13);
                }
                let binding = entry.home.as_ref().ok_or(-74)?;
                let home = login_home(
                    task,
                    entry.id,
                    entry.uuid,
                    entry.name,
                    header.partition,
                    binding,
                )?;
                return Ok((entry.id, entry.uuid, home));
            }
        }
    }
    Err(-2)
}

/// Read the active tags for one UUID without allocating the complete registry.
/// The session's tag generation guards this private snapshot through insertion.
#[cfg(not(feature = "qualification"))]
pub(crate) fn runas_target_tags(
    task: &Task,
    uuid: [u8; 16],
    mut add: impl FnMut([u8; 16]) -> Result<(), i64>,
) -> Result<(), i64> {
    use gultall_core::tags::{HEADER_BYTES, Header, MEMBER_BYTES, Member, TAG_BYTES, Tag};
    let (file, size) = match protected_state_snapshot(task, b"tags") {
        Ok(file) => file,
        Err(-2) => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut head = [0; HEADER_BYTES];
    read_protected(task, &file, 0, &mut head)?;
    let header = Header::decode(&head, size).map_err(account_format_error)?;
    let member_base = HEADER_BYTES as u64 + u64::from(header.tags) * TAG_BYTES as u64;
    let read_member = |index| {
        let mut data = [0; MEMBER_BYTES];
        read_protected(
            task,
            &file,
            member_base + index * MEMBER_BYTES as u64,
            &mut data,
        )?;
        Member::decode(&data).map_err(account_format_error)
    };
    let mut range = 0..u64::from(header.memberships);
    while range.start < range.end {
        let index = range.start + (range.end - range.start) / 2;
        if read_member(index)?.user < uuid {
            range.start = index + 1;
        } else {
            range.end = index;
        }
    }
    let mut previous = [0; 16];
    for index in range.start..u64::from(header.memberships) {
        let member = read_member(index)?;
        if member.user != uuid {
            break;
        }
        if member.tag <= previous {
            return Err(-74);
        }
        previous = member.tag;
        let mut tags = 0..u64::from(header.tags);
        let active = loop {
            if tags.start == tags.end {
                return Err(-74);
            }
            let index = tags.start + (tags.end - tags.start) / 2;
            let mut data = [0; TAG_BYTES];
            read_protected(
                task,
                &file,
                HEADER_BYTES as u64 + index * TAG_BYTES as u64,
                &mut data,
            )?;
            let tag = Tag::decode(&data).map_err(account_format_error)?;
            match tag.uuid.cmp(&member.tag) {
                core::cmp::Ordering::Less => tags.start = index + 1,
                core::cmp::Ordering::Greater => tags.end = index,
                core::cmp::Ordering::Equal => break tag.active,
            }
        };
        if active {
            add(member.tag)?;
        }
    }
    Ok(())
}

/// Copy a private policy snapshot from the protected primary data volume. The
/// account service replaces policy by rename, so the opened inode remains the
/// same generation throughout the read. Admission still has to revalidate it.
#[cfg(not(feature = "qualification"))]
pub(crate) fn runas_policy_snapshot(
    task: &Task,
    address: u64,
    capacity: u64,
    binding: u64,
) -> Result<u64, i64> {
    let generation = crate::login::policy_generation()?;
    let file = primary_state_entry(task, b"runas.jsonc")?;
    if !file.install_binding().map_err(errno)?.has_single_link() {
        return Err(-13);
    }
    let bytes = file.protected_state_file().map_err(errno)?;
    if capacity == 0 {
        if [address, binding] != [0; 2] {
            return Err(-22);
        }
        return if crate::login::policy_generation()? == generation {
            Ok(bytes)
        } else {
            Err(-11)
        };
    }
    if bytes > capacity {
        return Err(-34);
    }
    let count = interval(address, bytes)?;
    interval(binding, 24)?;
    if bytes != 0 && address < binding + 24 && binding < address + bytes {
        return Err(-22);
    }
    let [mount, entry] = file.binding_id().map_err(errno)?.words();
    let mut snapshot = Segmented::new(count).map_err(allocation)?;
    let mut offset = 0;
    for segment in snapshot.segments_mut() {
        live(task)?;
        let got = file
            .read(&AccessContext::Kernel, offset, segment)
            .map_err(errno)?;
        if got != segment.len() {
            return Err(-74);
        }
        offset += got as u64;
    }
    let vm = task.space.resident().map_err(|_| -125)?;
    vm.writable(binding, 24).map_err(|_| -14)?;
    if crate::login::policy_generation()? != generation {
        return Err(-11);
    }
    if bytes != 0 {
        vm.writable(address, bytes).map_err(|_| -14)?;
        output(&vm, address, &snapshot, count);
    }
    vm.write(binding, words_bytes(&[mount, entry, generation]))
        .expect("pinned policy binding output");
    Ok(bytes)
}

/// The crash daemon can read and replace one fixed journaled slot at a time.
/// No directory or arbitrary file authority leaves this boundary.
#[cfg(not(feature = "qualification"))]
pub(crate) fn crash_slot(task: &Task, write: bool, slot: u64, address: u64) -> Result<u64, i64> {
    const BYTES: usize = 2048;
    const SLOTS: u64 = 64;
    const NAME: &[u8] = b"crashes.jsonl";
    if slot >= SLOTS {
        return Err(-22);
    }
    let mut data = [0; BYTES];
    if write {
        // SAFETY: the syscall continuation pins its current process and owns data.
        unsafe { task.space.copy_user(address, &mut data) }.map_err(copy_error)?;
    }
    let ctx = task.space.fs.as_ref().ok_or(-22)?;
    let access = AccessContext::Kernel;
    let resolve =
        |parent: &Location, name: &[u8]| ctx.namespace.resolve_follow(&access, parent, name, false);
    let log = resolve(&ctx.snapshot(), b"/data/log").map_err(errno)?;
    if !log.is_primary_log_root() || log.kind() != Kind::Directory {
        return Err(-13);
    }
    let file = match resolve(&log, NAME) {
        Err(FsError::NotFound) if !write => return Ok(0),
        Err(FsError::NotFound) => {
            let policy = gultall_core::acl::Policy::basic(
                gultall_core::acl::READ | gultall_core::acl::WRITE | gultall_core::acl::METADATA,
                0,
            )
            .map_err(|_| -22)?;
            ctx.namespace.create_with_acl(
                &access,
                &log,
                NAME,
                Kind::File,
                Creation {
                    policy: Some(policy),
                    open_rights: READ | WRITE,
                    ..Creation::default()
                },
            )
        }
        result => result,
    }
    .map_err(errno)?;
    if !file.is_primary_crash_file()
        || file.mount_id() != log.mount_id()
        || !file.install_binding().map_err(errno)?.has_single_link()
        || file
            .disk_block_bytes()
            .is_none_or(|block| !block.is_multiple_of(BYTES))
    {
        return Err(-13);
    }
    let size = file.protected_state_file().map_err(errno)?;
    let offset = slot * BYTES as u64;
    if size > SLOTS * BYTES as u64 || !size.is_multiple_of(BYTES as u64) || (write && offset > size)
    {
        return Err(-74);
    }
    live(task)?;
    if write {
        // Aligned slot replacement fits in one ext4 journal transaction.
        if file.write(&access, offset, &data).map_err(errno)? != BYTES {
            return Err(-5);
        }
    } else {
        if offset >= size {
            return Ok(0);
        }
        if file.read(&access, offset, &mut data).map_err(errno)? != BYTES {
            return Err(-5);
        }
        let vm = task.space.resident().map_err(|_| -125)?;
        vm.writable(address, BYTES as u64).map_err(|_| -14)?;
        vm.write(address, &data)
            .expect("validated crash slot destination");
    }
    Ok(BYTES as u64)
}

#[cfg(not(feature = "qualification"))]
const AUDIT_SLOT_BYTES: usize = 512;
#[cfg(not(feature = "qualification"))]
pub(crate) enum RunasAudit {
    Launch,
    Denial,
}

#[cfg(not(feature = "qualification"))]
impl RunasAudit {
    fn layout(&self) -> (&'static [u8], u64) {
        // Keep 4 MiB of the 16 MiB total for configuration, repair and reserves.
        match self {
            Self::Launch => (b"launches", 8 * 1024 * 1024),
            Self::Denial => (b"denials", 4 * 1024 * 1024),
        }
    }
}

// Only protected slot writes can modify the certified file during this boot.
// Future repair operations must also revoke the certification before mutation.
#[cfg(not(feature = "qualification"))]
static FUNDED_LAUNCH_AUDIT: Lock<Option<crate::vfs::BindingId>> = Lock::new(None);

#[cfg(not(feature = "qualification"))]
fn runas_audit_file(
    task: &Task,
    allocation: &RunasAudit,
    create: bool,
) -> Result<Option<Location>, i64> {
    let (name, limit) = allocation.layout();
    let ctx = task.space.fs.as_ref().ok_or(-22)?;
    let access = AccessContext::Kernel;
    let lookup =
        |parent: &Location, name: &[u8]| ctx.namespace.resolve_follow(&access, parent, name, false);
    let log = lookup(&ctx.snapshot(), b"/data/log").map_err(errno)?;
    if !log.is_primary_log_root() || log.kind() != Kind::Directory {
        return Err(-13);
    }
    let audit = match lookup(&log, b"runas") {
        Err(FsError::NotFound) if create => {
            match ctx
                .namespace
                .create(&access, &log, b"runas", Kind::Directory)
            {
                Err(FsError::Exists) => lookup(&log, b"runas"),
                result => result,
            }
        }
        result => result,
    };
    let audit = match audit {
        Err(FsError::NotFound) if !create => return Ok(None),
        result => result.map_err(errno)?,
    };
    if !audit.is_primary_audit_root() || audit.kind() != Kind::Directory {
        return Err(-13);
    }
    let file = match lookup(&audit, name) {
        Err(FsError::NotFound) if create => {
            use gultall_core::acl;
            let policy =
                acl::Policy::basic(acl::READ | acl::WRITE | acl::METADATA, 0).map_err(|_| -22)?;
            match ctx.namespace.create_with_acl(
                &access,
                &audit,
                name,
                Kind::File,
                Creation {
                    policy: Some(policy),
                    open_rights: READ | WRITE,
                    ..Creation::default()
                },
            ) {
                Err(FsError::Exists) => lookup(&audit, name),
                result => result,
            }
        }
        result => result,
    };
    let file = match file {
        Err(FsError::NotFound) if !create => return Ok(None),
        result => result.map_err(errno)?,
    };
    if file.mount_id() != audit.mount_id()
        || !file.install_binding().map_err(errno)?.has_single_link()
        || file
            .disk_block_bytes()
            .is_none_or(|block| !block.is_multiple_of(AUDIT_SLOT_BYTES))
    {
        return Err(-13);
    }
    let existing = file.protected_state_file().map_err(errno)?;
    if existing > limit || !existing.is_multiple_of(AUDIT_SLOT_BYTES as u64) {
        return Err(-74);
    }
    Ok(Some(file))
}

/// Fund every block in the launch allocation before enabling denial writes.
/// Each committed block survives interruption so a later call can resume.
#[cfg(not(feature = "qualification"))]
pub(crate) fn reserve_runas_audit(task: &Task) -> Result<u64, i64> {
    live(task)?;
    let file = runas_audit_file(task, &RunasAudit::Launch, true)?.ok_or(-2)?;
    let binding = file.binding_id().map_err(errno)?;
    if *FUNDED_LAUNCH_AUDIT.lock() != Some(binding) {
        file.reserve_audit_prefix(RunasAudit::Launch.layout().1)
            .map_err(errno)?;
        *FUNDED_LAUNCH_AUDIT.lock() = Some(binding);
    }
    Ok(0)
}

/// The live broker grant can access fixed protected audit allocations on
/// primary ext4. Denial writes require an independently funded launch file.
#[cfg(not(feature = "qualification"))]
pub(crate) fn runas_audit_slot(
    task: &Task,
    allocation: RunasAudit,
    write: bool,
    buffered: bool,
    slot: u64,
    address: u64,
    bytes: u64,
) -> Result<u64, i64> {
    let size = AUDIT_SLOT_BYTES as u64;
    if bytes != size {
        return Err(-22);
    }
    if slot >= allocation.layout().1 / size {
        return Err(-28);
    }
    let mut data = [0; AUDIT_SLOT_BYTES];
    if write {
        // SAFETY: bounded private destination and pinned current process.
        unsafe { task.space.copy_user(address, &mut data) }.map_err(copy_error)?;
    }
    if write && matches!(allocation, RunasAudit::Denial) {
        let funded = FUNDED_LAUNCH_AUDIT.lock().ok_or(-11)?;
        let launch = runas_audit_file(task, &RunasAudit::Launch, false)?.ok_or(-11)?;
        if launch.binding_id().map_err(errno)? != funded {
            return Err(-11);
        }
    }
    let Some(file) = runas_audit_file(task, &allocation, write)? else {
        return Ok(0);
    };
    let access = AccessContext::Kernel;
    live(task)?;
    if write {
        // The ext4 cache commits pending slots as an ordered journal batch.
        // Durable writes also drain all earlier staged slots on this volume.
        let count = file
            .write_disk(&access, Some(slot * size), &[&data], buffered)
            .map_err(errno)?;
        return if count == data.len() {
            Ok(size)
        } else {
            Err(-5)
        };
    }
    let count = file.read(&access, slot * size, &mut data).map_err(errno)?;
    if count == 0 {
        return Ok(0);
    }
    if count != data.len() {
        return Err(-74);
    }
    let vm = task.space.resident().map_err(|_| -125)?;
    vm.writable(address, size).map_err(|_| -14)?;
    vm.write(address, &data).expect("pinned audit slot output");
    Ok(size)
}

/// Idempotent init-only recovery of a durable enrollment intent. Only
/// the protected primary-data home directory is eligible.
pub(crate) fn provision_home(
    task: &Task,
    account: u32,
    uuid: gultall_core::acl::Uuid,
    name: &[u8],
    result: u64,
) -> Result<u64, i64> {
    #[cfg(not(feature = "qualification"))]
    {
        {
            let vm = task.space.resident().map_err(|_| -125)?;
            vm.writable(result, 16).map_err(|_| -14)?;
        }
        let ctx = task.space.fs.as_ref().ok_or(-22)?;
        let parent = ctx
            .namespace
            .resolve(&AccessContext::Kernel, &ctx.snapshot(), b"/data/home")
            .map_err(errno)?;
        let home = ctx
            .namespace
            .provision_home(&parent, name, account, uuid)
            .map_err(errno)?;
        let binding = home.install_binding().map_err(errno)?;
        let vm = task.space.resident().map_err(|_| -125)?;
        vm.writable(result, 16).map_err(|_| -14)?;
        vm.write(
            result,
            words_bytes(&[u64::from(binding.number), u64::from(binding.generation)]),
        )
        .expect("pinned binding output");
        Ok(0)
    }
    #[cfg(feature = "qualification")]
    {
        let _ = (task, account, uuid, name, result);
        Err(-95)
    }
}

/// Called with the machine action interlock held.
pub(crate) fn remount_root() -> crate::vfs::FsResult<()> {
    boot_volume(&SYSTEM_ROOT)
        .ok_or(FsError::Unsupported)?
        .remount_root()
}

/// A legacy bootstrap remount request remains confined to live media.
pub(crate) fn bootstrap_remount_allowed() -> bool {
    #[cfg(not(feature = "qualification"))]
    {
        live_installer()
    }
    #[cfg(feature = "qualification")]
    true
}

pub(crate) struct PowerFlush {
    data: Option<crate::ext4::PowerFlush<'static>>,
    root: Option<crate::ext4::PowerFlush<'static>>,
    #[cfg(not(feature = "qualification"))]
    extra: crate::block::admin::PowerFlush,
}

impl PowerFlush {
    pub(crate) fn finish_mapped(&self) -> crate::vfs::FsResult<()> {
        let mut result = Ok(());
        for checkpoint in [self.root.as_ref(), self.data.as_ref()]
            .into_iter()
            .flatten()
        {
            result = result.and(checkpoint.finish_mapped());
        }
        #[cfg(not(feature = "qualification"))]
        {
            result = result.and(self.extra.finish_mapped());
        }
        result
    }
}

/// While the machine action interlock excludes remount, fence and flush the
/// writable native volumes in root, data order. Keep both gates until firmware
/// takes control. Forced power can retain a fence despite a storage I/O error.
/// Other errors return to the session.
/// Ramfs and uncached host mounts have no dirty guest writeback to flush.
pub(crate) fn power_flush(force: bool) -> crate::vfs::FsResult<PowerFlush> {
    #[cfg(not(feature = "qualification"))]
    let mut extra = crate::block::admin::fence_for_power()?;
    let flush = |slot, path| {
        boot_volume(slot)
            .filter(|volume| volume.writable_data())
            .map(|volume| {
                let checkpoint = volume.power_flush(force);
                if let Some(error) = match &checkpoint {
                    Err(error) => Some(*error),
                    Ok(fence) if fence.lost => Some(FsError::Io),
                    Ok(_) => None,
                } {
                    crate::klog::public!("power: {} checkpoint or flush failed: {:?}", path, error);
                }
                checkpoint
            })
            .transpose()
    };
    let root = flush(&SYSTEM_ROOT, "/")?;
    let data = flush(&NATIVE_DATA, "native data")?;
    #[cfg(not(feature = "qualification"))]
    extra.flush_mounts(force)?;
    Ok(PowerFlush {
        data,
        root,
        #[cfg(not(feature = "qualification"))]
        extra,
    })
}

pub struct Context {
    pub(crate) namespace: &'static Namespace,
    cwd: Lock<Location>,
    script: Option<Location>,
    pub(crate) cwd_revision: Revision,
}
/// Ordinary file opens resolve this name in the interpreter only. The
/// captured source is not inserted into the shared filesystem namespace.
pub(crate) const SCRIPT_SOURCE_PATH: &[u8] = b"/dev/fd/runas-script";
impl Context {
    pub(crate) fn snapshot(&self) -> Location {
        self.cwd.lock().clone()
    }
    pub(crate) fn fork(&self) -> Self {
        Self {
            namespace: self.namespace,
            cwd: Lock::new(self.snapshot()),
            script: None,
            cwd_revision: Revision::new(),
        }
    }
    pub(crate) fn install_script(
        &mut self,
        bytes: crate::fs_ref::Strong<Segmented>,
    ) -> Result<(), i64> {
        self.script = Some(self.namespace.script_source(bytes).map_err(errno)?);
        Ok(())
    }
    pub(crate) fn replace(&self, loc: Location) {
        let revision = self.cwd_revision.change();
        let old = core::mem::replace(&mut *self.cwd.lock(), loc);
        drop(revision);
        drop(old); // graph destruction is preemptible, outside the process lock
    }
}
#[cfg(feature = "disk-fixtures")]
pub(crate) fn mount_fixture() -> crate::vfs::FsResult<()> {
    let span = crate::block::boot_disk::fixture_root()?;
    let instance = Instance::ext4(crate::ext4::Volume::probe_fixture(span)?)?;
    let namespace = prepare_namespace(&instance)?;
    #[cfg(feature = "qualification")]
    {
        // Fund the disk directory indices before the test workers sample
        // exact free-frame and slab baselines. Launch still reads ELF from disk.
        let root = namespace.root()?;
        for path in [b"/bin/shell".as_slice(), b"/tests/user_progress"] {
            namespace.resolve(&AccessContext::Kernel, &root, path)?;
        }
    }
    let mount = namespace.resolve(&AccessContext::Kernel, &namespace.root()?, b"/mount")?;
    // Keep the separate RAM filesystem exercised by the mount and allocation
    // tests. Executables, configuration and the namespace root come from ext4.
    namespace.mount(&AccessContext::Kernel, &mount, &Instance::new()?)?;
    let worker = instance.volume().unwrap().prepare_orphan_worker()?;
    FIXTURE_ROOT.store(
        core::ptr::from_ref(instance.volume().unwrap()).cast_mut(),
        Ordering::Release,
    );
    publish_namespace(namespace);
    if let Some(worker) = worker {
        // SAFETY: the published fixture namespace pins the volume until reboot.
        unsafe { crate::task::publish_worker(worker) };
    }
    crate::klog::public!("ext4: mounted qualification root");
    Ok(())
}

fn prepare_namespace(
    root: &crate::fs_ref::Strong<Instance>,
) -> crate::vfs::FsResult<Owned<Namespace>> {
    let namespace = Owned::new(Namespace::new(root)?)?;
    let location = namespace.root()?;
    let mount = namespace.resolve(&AccessContext::Kernel, &location, b"/tmp")?;
    namespace.mount(&AccessContext::Kernel, &mount, &Instance::new()?)?;
    let devices = namespace.resolve(&AccessContext::Kernel, &location, b"/dev")?;
    namespace.mount(&AccessContext::Kernel, &devices, &Instance::devices()?)?;
    let devices = namespace.resolve(&AccessContext::Kernel, &location, b"/dev")?;
    namespace.register(&devices, b"klog", crate::device::Device::klog(false)?)?;
    namespace.register(&devices, b"klog-follow", crate::device::Device::klog(true)?)?;
    crate::system_reports::mount(&namespace, &location)?;
    Ok(namespace)
}

fn publish_namespace(namespace: Owned<Namespace>) {
    crate::klog::event(format_args!("VFS devices mounted"));
    // Bootstrap owns the namespace until reboot. Processes explicitly receive a
    // context at construction; no userspace mount administration exists yet.
    let pointer = &*namespace as *const Namespace as *mut Namespace;
    assert!(
        BOOT.compare_exchange(
            core::ptr::null_mut(),
            pointer,
            Ordering::AcqRel,
            Ordering::Acquire
        )
        .is_ok()
    );
    core::mem::forget(namespace);
}

/// Mount the checked system root and prepare the permanent namespace before
/// device registration or init launch. A data failure selects console recovery.
#[cfg(not(feature = "qualification"))]
pub(crate) fn mount_system() -> crate::vfs::FsResult<bool> {
    use crate::{block::boot_disk, boot::SystemDevice};
    let volumes = crate::block::boot_disk::take_volumes();
    let root = match volumes.device {
        SystemDevice::Auto => {
            crate::virtio_blk::wait_initial()?;
            let usb = crate::usb::root().map(|(_, disk)| disk);
            boot_disk::find_partition(
                usb.into_iter().chain(fixed_boot_disks()),
                volumes.disk,
                volumes.root,
            )
            .map_err(DataMountError::Partition)
        }
        SystemDevice::Nvme => boot_disk::find_partition(
            crate::nvme::disks().map(|disk| disk as &'static dyn crate::block::Device),
            volumes.disk,
            volumes.root,
        )
        .map_err(DataMountError::Partition),
        SystemDevice::Virtio => {
            crate::virtio_blk::wait_initial()?;
            boot_disk::find_partition(
                crate::virtio_blk::disks().map(|(_, disk)| disk),
                volumes.disk,
                volumes.root,
            )
            .map_err(DataMountError::Partition)
        }
        SystemDevice::Fixed => {
            boot_disk::wait()
                .map_err(DataMountError::Device)
                .and_then(|(disk, _)| {
                    crate::block::gpt::partition(disk, Some(volumes.disk), volumes.root)
                        .map(|span| (disk, span))
                        .map_err(DataMountError::Partition)
                })
        }
    };
    let (disk, span) = root.map_err(|error| {
        crate::klog::public!(
            "ext4: system GPT {} PARTUUID {}: {:?}",
            volumes.disk,
            volumes.root,
            error
        );
        FsError::Io
    })?;
    let instance = Instance::ext4(crate::ext4::Volume::probe_partition(span, false)?)?;
    let namespace = prepare_namespace(&instance)?;
    // The installed archive omits the installer. Derive boot policy from
    // the mounted, read-only system image before making it accessible.
    let live = namespace
        .resolve_follow(
            &AccessContext::Kernel,
            &namespace.root()?,
            b"/gultall.install",
            false,
        )
        .and_then(|entry| entry.metadata(&AccessContext::Kernel))
        .is_ok_and(|entry| entry.kind == Kind::File);
    LIVE_INSTALLER.store(live, Ordering::Release);
    // Read the pairing before any data volume is visible. Packaged root
    // inodes can carry the image builder's numeric UID.
    let expected_live_data = live
        .then(|| {
            let file = namespace
                .resolve_follow(
                    &AccessContext::Kernel,
                    &namespace.root().ok()?,
                    b"/etc/live-runas-data",
                    false,
                )
                .ok()?;
            let mut expected = [0; 16];
            let metadata = file.metadata(&AccessContext::Kernel).ok()?;
            if metadata.kind != Kind::File || metadata.size != expected.len() as u64 {
                return None;
            }
            (file.read(&AccessContext::Kernel, 0, &mut expected).ok()? == expected.len())
                .then_some(expected)
        })
        .flatten();
    crate::klog::public!("ext4: mounted system root read-only");
    let data = match volumes.data {
        Ok((identity, device)) => match mount_data(&namespace, disk, identity, &device) {
            Ok(mount) => Some(mount),
            Err(error) => {
                if let crate::boot::DataDevice::Gpt(disk)
                | crate::boot::DataDevice::Nvme(disk)
                | crate::boot::DataDevice::Virtio(disk) = device
                {
                    crate::klog::public!(
                        "Recovery: /data GPT {} PARTUUID {}: {:?}",
                        disk,
                        identity,
                        error
                    );
                } else {
                    crate::klog::public!("Recovery: /data PARTUUID {}: {:?}", identity, error);
                }
                None
            }
        },
        Err(_) => {
            crate::klog::public!("Recovery: /data requires a valid data-disk and data-partuuid");
            None
        }
    };
    let root = crate::block::admin::BootMount {
        disk,
        partition: Some(volumes.root),
        path: b"/",
    };
    let recovery = data.is_none();
    BOOT_RECOVERY.store(recovery, Ordering::Release);
    LIVE_RUNAS.store(
        !recovery && expected_live_data.is_some() && expected_live_data == *PRIMARY_DATA_ID.lock(),
        Ordering::Release,
    );
    INSTALLED_RECOVERY.store(recovery && !live, Ordering::Release);
    let manual_mounts = match crate::block::admin::register(&namespace, [Some(root), data]) {
        Ok(available) => available,
        Err(error) => {
            crate::klog::public!("disk: inventory registration failed: {error:?}");
            false
        }
    };
    let mount_directory = if manual_mounts || crate::usb::hotplug_available() {
        let mounts = namespace.resolve(&AccessContext::Kernel, &namespace.root()?, b"/mnt")?;
        namespace.mount(&AccessContext::Kernel, &mounts, &Instance::new()?)?;
        Some(namespace.resolve(&AccessContext::Kernel, &namespace.root()?, b"/mnt")?)
    } else {
        None
    };
    let share_mounted = match mount_host_share(&namespace, mount_directory.as_ref()) {
        Ok(mounted) => mounted,
        Err(error) => {
            crate::klog::public!("virtio-fs: share unavailable {:?}", error);
            false
        }
    };
    if !share_mounted && let Some(mounts) = &mount_directory {
        // Reserve the name in the writable overlay before publishing the namespace.
        namespace.mount_child(mounts, b"host", &Instance::empty_directory()?)?;
    }
    publish_namespace(namespace);
    register_boot_volume(&SYSTEM_ROOT, instance.volume().unwrap());
    Ok(recovery)
}

/// Fixed devices that can be presented as install targets at boot.
#[cfg(not(feature = "qualification"))]
fn fixed_boot_disks() -> impl Iterator<Item = &'static dyn crate::block::Device> {
    crate::nvme::disks()
        .map(|disk| disk as &'static dyn crate::block::Device)
        .chain(crate::virtio_blk::disks().map(|(_, disk)| disk))
}

#[cfg(not(feature = "qualification"))]
enum DataMountError {
    Device(crate::block::boot_disk::BootError),
    Partition(crate::block::gpt::SelectionError),
    Filesystem(FsError),
}

#[cfg(not(feature = "qualification"))]
impl core::fmt::Debug for DataMountError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Device(error) => write!(f, "device: {error:?}"),
            Self::Partition(error) => error.fmt(f),
            Self::Filesystem(error) => write!(f, "mount failed: {error:?}"),
        }
    }
}

#[cfg(not(feature = "qualification"))]
fn mount_data(
    namespace: &Namespace,
    root_disk: &'static dyn crate::block::Device,
    identity: crate::block::gpt::Guid,
    device: &crate::boot::DataDevice,
) -> Result<crate::block::admin::BootMount, DataMountError> {
    use crate::boot::DataDevice;
    let (disk, span) = match *device {
        DataDevice::Gpt(disk_id) => {
            crate::block::boot_disk::find_partition(fixed_boot_disks(), disk_id, identity)
                .map_err(DataMountError::Partition)?
        }
        DataDevice::Nvme(disk_id) => crate::block::boot_disk::find_partition(
            crate::nvme::disks().map(|disk| disk as &'static dyn crate::block::Device),
            disk_id,
            identity,
        )
        .map_err(DataMountError::Partition)?,
        DataDevice::Virtio(disk_id) => crate::block::boot_disk::find_partition(
            crate::virtio_blk::disks().map(|(_, disk)| disk),
            disk_id,
            identity,
        )
        .map_err(DataMountError::Partition)?,
        DataDevice::Pci(function) => {
            let disk =
                crate::block::boot_disk::wait_data(function).map_err(DataMountError::Device)?;
            let span = crate::block::gpt::partition(disk, None, identity)
                .map_err(DataMountError::Partition)?;
            (disk, span)
        }
        DataDevice::Same => {
            let span = crate::block::gpt::partition(root_disk, None, identity)
                .map_err(DataMountError::Partition)?;
            (root_disk, span)
        }
    };
    let mount = || {
        let root = namespace.root()?;
        let covered = namespace.resolve(&AccessContext::Kernel, &root, b"/data")?;
        let instance = Instance::ext4(crate::ext4::Volume::probe_partition(span, true)?)?;
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::boot_case() == 60 {
            instance.volume().unwrap().qualify_acl_storage()?;
        }
        let worker = instance.volume().unwrap().prepare_orphan_worker()?;
        let mounted = namespace.mount(&AccessContext::Kernel, &covered, &instance);
        if mounted.is_ok() {
            register_boot_volume(&NATIVE_DATA, instance.volume().unwrap());
            *PRIMARY_DATA_ID.lock() = Some(identity.bytes());
        }
        if let Some(worker) = worker {
            // SAFETY: successful mount pins the volume before the worker runs.
            // On failure the task remains private and is discarded here.
            unsafe {
                if mounted.is_ok() {
                    crate::task::publish_worker(worker);
                } else {
                    crate::task::discard_thread(worker);
                }
            }
        }
        mounted
    };
    mount().map_err(DataMountError::Filesystem)?;
    crate::klog::public!("ext4: mounted /data PARTUUID {} read-write", identity);
    Ok(crate::block::admin::BootMount {
        disk,
        partition: Some(identity),
        path: b"/data",
    })
}

#[cfg(not(feature = "qualification"))]
fn mount_host_share(
    namespace: &Namespace,
    mount_directory: Option<&Location>,
) -> crate::vfs::FsResult<bool> {
    let Some(session) = crate::fuse::Session::connect()? else {
        return Ok(false);
    };
    let instance = Instance::host(&session)?;
    let worker = crate::fuse::Session::prepare_worker(&session)?;
    if let Some(mounts) = mount_directory {
        namespace.mount_child(mounts, b"host", &instance)?;
    } else {
        let root = namespace.root()?;
        let covered = namespace.resolve(&AccessContext::Kernel, &root, b"/mnt/host")?;
        namespace.mount(&AccessContext::Kernel, &covered, &instance)?;
    }
    worker.publish();
    crate::klog::public!("virtio-fs: mounted /mnt/host");
    Ok(true)
}

#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
pub(crate) fn mount_boot_disk(
    disk: &'static dyn crate::block::Device,
    profile: crate::ext4::Profile,
) -> crate::vfs::FsResult<()> {
    let volume = crate::ext4::Volume::probe(disk, profile)?;
    let instance = Instance::ext4(volume)?;
    let context = context()?;
    let parent =
        context
            .namespace
            .resolve(&AccessContext::Kernel, &context.snapshot(), b"/mount")?;
    let worker = instance.volume().unwrap().prepare_orphan_worker()?;
    let mounted = context.namespace.mount_child(&parent, b"disk", &instance);
    if mounted.is_ok()
        && let Some(worker_volume) = instance.volume().filter(|volume| volume.writable_data())
    {
        register_boot_volume(&NATIVE_DATA, worker_volume);
    }
    if let Some(worker) = worker {
        // SAFETY: this function owns the unpublished worker. Successful
        // publication pins its volume in the permanent boot namespace.
        unsafe {
            if mounted.is_ok() {
                crate::task::publish_worker(worker);
            } else {
                crate::task::discard_thread(worker);
            }
        }
    }
    mounted
}

fn construction(e: FsError) -> Error {
    if e == FsError::NoMemory {
        Error::Exhausted
    } else {
        Error::Invalid
    }
}
pub fn context() -> Result<Context, Error> {
    let pointer = BOOT.load(Ordering::Acquire);
    assert!(!pointer.is_null());
    // SAFETY: bootstrap release-publishes immutable namespace, owned until reboot.
    let namespace = unsafe { &*pointer };
    Ok(Context {
        namespace,
        cwd: Lock::new(namespace.root().map_err(construction)?),
        script: None,
        cwd_revision: Revision::new(),
    })
}
#[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
pub(crate) fn register_fixture_block_devices(
    mount: Option<crate::block::admin::BootMount>,
) -> crate::vfs::FsResult<()> {
    let context = context()?;
    let root = crate::block::boot_disk::fixture_boot_mount()?;
    if crate::block::admin::register_online(context.namespace, [Some(root), mount])? {
        context.namespace.create(
            &AccessContext::Kernel,
            &context.namespace.root()?,
            b"mnt",
            Kind::Directory,
        )?;
    }
    Ok(())
}

pub(crate) fn errno(e: FsError) -> i64 {
    match e {
        FsError::NotFound => -2,
        FsError::AccessDenied => -13,
        FsError::FileTooLarge => -27,
        FsError::Invalid => -22,
        FsError::NotDirectory => -20,
        FsError::IsDirectory => -21,
        FsError::Exists => -17,
        FsError::NotEmpty => -39,
        FsError::Busy => -16,
        FsError::TextBusy => -26,
        FsError::Range => -34,
        FsError::NoMemory => -12,
        FsError::NoSpace => -28,
        FsError::TransactionTooLarge => -7,
        FsError::NameTooLong => -36,
        FsError::LinkLimit => -31,
        FsError::SymlinkLoop => -40,
        FsError::CrossDevice => -18,
        FsError::Overflow => -75,
        FsError::Cancelled => -125,
        FsError::Unsupported => -95,
        FsError::ReadOnly => -30,
        FsError::Stale => -116,
        FsError::Io => -5,
    }
}
fn allocation(e: Error) -> i64 {
    if e == Error::Exhausted { -12 } else { -22 }
}
pub(crate) fn copy_error(e: Error) -> i64 {
    if e == Error::Exhausted { -12 } else { -14 }
}
/// Snapshot a fixed version-1 descriptor and validate its size and flags.
pub(crate) fn descriptor<const N: usize>(
    t: &Task,
    address: u64,
    flags: u64,
) -> Result<[u64; N], i64> {
    let d = read_descriptor(t, address)?;
    if d[1] != 1 || d[2] & !flags != 0 {
        return Err(-95);
    }
    Ok(d)
}

pub(crate) fn read_descriptor<const N: usize>(t: &Task, address: u64) -> Result<[u64; N], i64> {
    let mut d = [0; N];
    // SAFETY: all bit patterns are valid integers. Current continuation pins process.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), N * 8) };
    // SAFETY: current continuation pins the process; VM helper stabilizes mappings.
    unsafe {
        t.space.copy_user(address, bytes).map_err(copy_error)?;
    }
    if d[0] != (N * 8) as u64 {
        return Err(-22);
    }
    Ok(d)
}
fn open_descriptor(t: &Task, address: u64) -> Result<[u64; 9], i64> {
    let mut d = [0u64; 9];
    // SAFETY: private integer buffer, caller pinned throughout the snapshot.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), 72) };
    // SAFETY: private header; no caller pointer is retained.
    unsafe {
        t.space
            .copy_user(address, &mut bytes[..16])
            .map_err(copy_error)?;
    }
    let version = d[1];
    let length = match version {
        1 => 48,
        2 | 4 | 5 | 6 => 56,
        3 => 72,
        _ => return Err(-95),
    };
    if d[0] != length as u64 {
        return Err(-22);
    }
    // SAFETY: header selects only a supported fixed private buffer extent.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), length) };
    // SAFETY: pinned caller and bounded private snapshot.
    unsafe {
        t.space.copy_user(address, bytes).map_err(copy_error)?;
    }
    if (d[0], d[1]) != (length as u64, version) {
        return Err(-22);
    }
    if d[2]
        & !(7
            | APPEND
            | TEMPORARY
            | REGULAR
            | PROTECTED_SERVICE
            | STAGE
            | QUARANTINE
            | HOSTED_CURSOR
            | CREATE_OR_OPEN
            | SYNC)
        != 0
    {
        return Err(-95);
    }
    Ok(d)
}
fn remove_descriptor(t: &Task, address: u64) -> Result<[u64; 7], i64> {
    let mut d = [0u64; 7];
    // SAFETY: private integer buffer, caller pinned throughout the snapshot.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), 56) };
    // SAFETY: private header; no caller pointer is retained.
    unsafe {
        t.space
            .copy_user(address, &mut bytes[..16])
            .map_err(copy_error)?;
    }
    let version = d[1];
    let length = match version {
        1 => 40,
        2 => 56,
        3 => 48,
        _ => return Err(-95),
    };
    if d[0] != length as u64 {
        return Err(-22);
    }
    // SAFETY: header selects only a supported fixed private buffer extent.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), length) };
    // SAFETY: pinned caller and bounded private snapshot.
    unsafe {
        t.space.copy_user(address, bytes).map_err(copy_error)?;
    }
    if (d[0], d[1]) != (length as u64, version) {
        return Err(-22);
    }
    if d[2] & !1 != 0 {
        return Err(-95);
    }
    Ok(d)
}
fn rename_descriptor(t: &Task, address: u64) -> Result<[u64; 11], i64> {
    const SOURCE_DIRECTORY: u64 = 1;
    const NO_REPLACE: u64 = 2;
    const MATCH_SOURCE: u64 = 4;
    const MATCH_DEST: u64 = 8;
    const PRESERVE_DEST_ACL: u64 = 16;
    let mut d = [0u64; 11];
    // SAFETY: private integer buffer, caller pinned throughout the snapshot.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), 88) };
    // SAFETY: private header; no caller pointer is retained.
    unsafe {
        t.space
            .copy_user(address, &mut bytes[..16])
            .map_err(copy_error)?;
    }
    let version = d[1];
    let length = match version {
        1 => 56,
        2 => 88,
        _ => return Err(-95),
    };
    if d[0] != length as u64 {
        return Err(-22);
    }
    // SAFETY: header selects only a supported fixed private buffer extent.
    let bytes = unsafe { core::slice::from_raw_parts_mut(d.as_mut_ptr().cast(), length) };
    // SAFETY: pinned caller and bounded private snapshot.
    unsafe {
        t.space.copy_user(address, bytes).map_err(copy_error)?;
    }
    if (d[0], d[1]) != (length as u64, version) {
        return Err(-22);
    }
    if d[2] & !(SOURCE_DIRECTORY | NO_REPLACE | MATCH_SOURCE | MATCH_DEST | PRESERVE_DEST_ACL) != 0
    {
        return Err(-95);
    }
    if version == 1 && d[2] & (MATCH_SOURCE | MATCH_DEST | PRESERVE_DEST_ACL) != 0 {
        return Err(-22);
    }
    if d[2] & NO_REPLACE != 0 && d[2] & (MATCH_DEST | PRESERVE_DEST_ACL) != 0 {
        return Err(-22);
    }
    if version == 2 {
        if d[2] & MATCH_SOURCE == 0 && (d[7] != 0 || d[8] != 0) {
            return Err(-22);
        }
        if d[2] & MATCH_DEST == 0 && (d[9] != 0 || d[10] != 0) {
            return Err(-22);
        }
    }
    Ok(d)
}
pub(crate) fn interval(address: u64, count: u64) -> Result<usize, i64> {
    if count > isize::MAX as u64 {
        return Err(-75);
    }
    if count != 0 {
        gultall_core::user_range(address, count).map_err(|_| -14)?;
    }
    Ok(count as usize)
}
pub(crate) fn path(t: &Task, address: u64, count: u64) -> Result<Segmented, i64> {
    let len = interval(address, count)?;
    if len == 0 {
        return Err(-2);
    }
    let mut result = Segmented::new(len).map_err(allocation)?;
    let mut at = 0;
    for segment in result.segments_mut() {
        // SAFETY: private staging segment; continuation pins process and the VM
        // copy helper stabilizes the input mapping. Failure drops all staging.
        unsafe {
            t.space
                .copy_user(address + at as u64, segment)
                .map_err(copy_error)?;
        }
        if segment.contains(&0) {
            return Err(-22);
        }
        at += segment.len();
    }
    Ok(result)
}
pub(crate) fn parent<'a, B: Bytes + ?Sized>(
    ctx: &Context,
    access: &AccessContext,
    start: &Location,
    path: &'a B,
) -> Result<(Location, View<'a, B>), i64> {
    // Final separators preserve directory-required semantics. File creation and
    // unlink reject trailing separators; mkdir/rmdir handle them before this call.
    let end = path.len();
    let mut split = end;
    while split > 0 && path.byte(split - 1) != b'/' {
        split -= 1;
    }
    let at = if split == 0 {
        start.clone()
    } else {
        ctx.namespace
            .resolve(
                access,
                start,
                &View {
                    source: path,
                    at: 0,
                    len: split,
                },
            )
            .map_err(errno)?
    };
    Ok((
        at,
        View {
            source: path,
            at: split,
            len: end - split,
        },
    ))
}
fn kind_word(kind: Kind) -> u64 {
    match kind {
        Kind::File => 1,
        Kind::Directory => 2,
        Kind::Device => 3,
        Kind::Symlink => 4,
    }
}
pub(crate) fn words_bytes(words: &[u64]) -> &[u8] {
    // SAFETY: immutable initialized integers, native little endian ABI.
    unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 8) }
}
pub(crate) fn output(
    vm: &crate::memory::Resident<'_>,
    address: u64,
    bytes: &Segmented,
    len: usize,
) {
    let mut at = 0;
    for segment in bytes.segments() {
        let n = segment.len().min(len - at);
        if n == 0 {
            break;
        }
        vm.write(address + at as u64, &segment[..n])
            .expect("validated output pinned by VM guard");
        at += n;
    }
}
/// Positional transfer after handle rights and interval validation. Native
/// standard file bindings serialize their own sequential cursor around this.
pub(crate) fn file_io(
    t: &Task,
    write: bool,
    loc: &crate::device::OpenFile,
    buffer: u64,
    len: usize,
    offset: u64,
) -> Result<u64, i64> {
    #[cfg(feature = "m44c-io-trace")]
    let _trace = {
        use crate::idle_io_trace::Operation;
        crate::idle_io_trace::location(
            t,
            if write {
                Operation::Write
            } else {
                Operation::Read
            },
            loc,
        )
    };
    offset.checked_add(len as u64).ok_or(-75)?;
    let access = access(t);
    if len == 0 {
        loc.authorize_io(&access, write).map_err(errno)?;
        return Ok(0);
    }
    if write
        && len > FILE_IO_CHUNK
        && let Some(block_bytes) = loc.disk_block_bytes()
    {
        let mut buffers = [const { None }; crate::ext4::WRITE_BATCH_BLOCKS];
        let wanted = len.div_ceil(block_bytes).min(buffers.len());
        let mut funded = 0;
        for buffer in &mut buffers[..wanted] {
            let Ok(allocation) = Allocation::new(block_bytes, 1) else {
                break;
            };
            *buffer = Some(allocation);
            funded += 1;
        }
        if funded != 0 {
            return write_disk_from_user(
                t,
                loc,
                buffer,
                len,
                offset,
                &mut buffers[..funded],
                block_bytes,
            );
        }
    }
    #[cfg(not(feature = "qualification"))]
    if len > FILE_IO_CHUNK
        && let Some(chunk) = loc.local_transfer_bytes()
        && let Ok(mut staging) = crate::heap::Segmented::new(chunk.min(len))
    {
        return io_local_volume(t, loc, buffer, len, offset, write, &mut staging);
    }
    // Rights were checked at open, so directory handles cannot get here.
    let mut scratch = [0; FILE_IO_CHUNK];
    let mut disk = if !write && len > FILE_IO_CHUNK {
        loc.disk_block_bytes().map(DiskRead::new).transpose()?
    } else {
        None
    };
    let ram_file = loc.location.is_ram_file();
    let mut at = 0;
    while at < len {
        let n = scratch.len().min(len - at);
        let result = (|| {
            if ram_file {
                live(t)?;
                let vm = t.space.resident().map_err(|_| -125)?;
                if let Some(pinned) = vm.io_range(buffer + at as u64, n, !write) {
                    if write {
                        #[cfg(feature = "qualification")]
                        crate::threads::tests::copy_step();
                        let position = (!loc.append).then_some(offset + at as u64);
                        return loc
                            .location
                            .write_ram(&access, position, &pinned)
                            .map_err(errno);
                    }
                    return loc
                        .location
                        .read_ram(&access, offset + at as u64, &pinned)
                        .map_err(errno);
                }
            }
            if write {
                return write_from_user(
                    t,
                    loc,
                    buffer + at as u64,
                    offset + at as u64,
                    &mut scratch[..n],
                );
            }
            live(t)?;
            if let Some(disk) = &mut disk {
                let data = disk.chunk(&access, loc, offset, len, at, n)?;
                deliver_external_read(t, buffer + at as u64, n, data)
            } else if loc.external_io() {
                let count = loc
                    .read(&access, offset + at as u64, &mut scratch[..n])
                    .map_err(errno)?;
                deliver_external_read(t, buffer + at as u64, n, &scratch[..count])
            } else {
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(buffer + at as u64, n as u64).map_err(|_| -14)?;
                let count = loc
                    .read(&access, offset + at as u64, &mut scratch[..n])
                    .map_err(errno)?;
                if count != 0 {
                    vm.write(buffer + at as u64, &scratch[..count])
                        .expect("pinned output");
                }
                Ok(count)
            }
        })();
        match result {
            Ok(count) => {
                at += count;
                #[cfg(feature = "qualification")]
                crate::filesystem_tests::checkpoint(12);
                if count < n {
                    break;
                }
            }
            Err(e) => return if at != 0 { Ok(at as u64) } else { Err(e) },
        }
    }
    Ok(at as u64)
}

#[cfg(not(feature = "qualification"))]
fn io_local_volume(
    t: &Task,
    loc: &crate::device::OpenFile,
    buffer: u64,
    len: usize,
    offset: u64,
    write: bool,
    staging: &mut crate::heap::Segmented,
) -> Result<u64, i64> {
    let access = access(t);
    let mut at = 0;
    while at < len {
        let n = staging.len().min(len - at);
        let result = if write {
            (|| -> Result<usize, i64> {
                let mut copied = 0;
                for segment in staging.segments_mut() {
                    let want = segment.len().min(n - copied);
                    if want == 0 {
                        break;
                    }
                    let got = match copy_write_units(
                        t,
                        buffer + (at + copied) as u64,
                        &mut segment[..want],
                    ) {
                        Err(-14 | -12) if copied != 0 => break,
                        res => res?,
                    };
                    copied += got;
                    if got < want {
                        break;
                    }
                }
                let position = (!loc.append).then_some(offset + at as u64);
                loc.write_local(&access, position, staging, copied)
                    .map_err(errno)
            })()
        } else {
            live(t).and_then(|()| {
                let count = loc
                    .read_local(&access, offset + at as u64, staging, n)
                    .map_err(errno)?;
                let mut delivered = 0;
                for segment in staging.segments() {
                    if delivered >= n {
                        break;
                    }
                    let seg_limit = segment.len().min(n - delivered);
                    let mut seg_at = 0;
                    while seg_at < seg_limit {
                        let step = FILE_IO_CHUNK.min(seg_limit - seg_at);
                        let avail = count.saturating_sub(delivered).min(step);
                        match deliver_external_read(
                            t,
                            buffer + (at + delivered) as u64,
                            step,
                            &segment[seg_at..seg_at + avail],
                        ) {
                            Ok(written) => {
                                delivered += written;
                                seg_at += step;
                                if written < step {
                                    return Ok(delivered);
                                }
                            }
                            Err(_) if delivered != 0 => return Ok(delivered),
                            Err(e) => return Err(e),
                        }
                    }
                }
                Ok(delivered)
            })
        };
        match result {
            Ok(count) => {
                at += count;
                if count < n {
                    break;
                }
            }
            Err(e) => return if at != 0 { Ok(at as u64) } else { Err(e) },
        }
    }
    Ok(at as u64)
}

fn write_disk_from_user(
    t: &Task,
    loc: &crate::device::OpenFile,
    address: u64,
    length: usize,
    offset: u64,
    buffers: &mut [Option<Allocation>],
    block_bytes: usize,
) -> Result<u64, i64> {
    let mut done = 0;
    while done < length {
        let result = (|| {
            let mut slices = [&[][..]; crate::ext4::WRITE_BATCH_BLOCKS];
            let mut copied = 0;
            let mut count = 0;
            let remaining = length - done;
            for (buffer, slice) in buffers.iter_mut().zip(&mut slices) {
                let bytes = buffer.as_mut().unwrap().as_mut_slice();
                let requested = (remaining - copied).min(block_bytes);
                let n = match copy_write_units(
                    t,
                    address + (done + copied) as u64,
                    &mut bytes[..requested],
                ) {
                    Err(-14 | -12) if copied != 0 => break,
                    result => result?,
                };
                *slice = &bytes[..n];
                count += 1;
                copied += n;
                if copied == remaining || n != requested {
                    break;
                }
            }
            let position = (!loc.append).then_some(offset + done as u64);
            let written = loc
                .write_disk(&access(t), position, &slices[..count], !loc.synchronous)
                .map_err(errno)?;
            Ok((
                written,
                written != copied || copied < remaining.min(buffers.len() * block_bytes),
            ))
        })();
        match result {
            Ok((written, stop)) => {
                done += written;
                if stop || written == 0 {
                    break;
                }
            }
            Err(error) if done == 0 => return Err(error),
            Err(_) => break,
        }
    }
    Ok(done as u64)
}

fn copy_write_units(t: &Task, address: u64, staging: &mut [u8]) -> Result<usize, i64> {
    let mut copied = 0;
    for unit in staging.chunks_mut(FILE_IO_CHUNK) {
        live(t)?;
        // SAFETY: the syscall pins the process and owns the staging buffer.
        // copy_user releases its VM guard before any filesystem write.
        let result = unsafe { t.space.copy_user(address + copied as u64, unit) };
        if let Err(error) = result {
            if copied == 0 {
                return Err(copy_error(error));
            }
            break;
        }
        copied += unit.len();
    }
    Ok(copied)
}

fn write_from_user(
    t: &Task,
    loc: &crate::device::OpenFile,
    address: u64,
    offset: u64,
    staging: &mut [u8],
) -> Result<usize, i64> {
    let copied = copy_write_units(t, address, staging)?;
    let input = &staging[..copied];
    if loc.disk_backed() {
        loc.write_disk(
            &access(t),
            (!loc.append).then_some(offset),
            &[input],
            !loc.synchronous,
        )
    } else if loc.append {
        loc.append(&access(t), input)
    } else {
        loc.write(&access(t), offset, input)
    }
    .map_err(errno)
}

/// Reject new work for a terminating process.
pub(crate) fn live(t: &Task) -> Result<(), i64> {
    if t.space.terminating.load(Ordering::Acquire) {
        Err(-125)
    } else {
        Ok(())
    }
}

#[cfg(not(feature = "qualification"))]
fn storage_info(t: &Task, ctx: &Context, access: &AccessContext, address: u64) -> Result<u64, i64> {
    use crate::block::Device;
    let d = descriptor::<7>(t, address, 3)?;
    let object = opened(t, d[3], METADATA)?;
    let loc = &object.fs.as_ref().unwrap().location;
    loc.authorize_metadata(access).map_err(errno)?;
    let instance = loc.storage_instance();
    if d[2] == 2 {
        if d[5] != 0 || d[6] != 0 {
            return Err(-22);
        }
        let media = instance
            .volume()
            .map_or(crate::block::Media::Unknown, |volume| {
                volume.backing().media()
            });
        let value = (media as u64).to_le_bytes();
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.writable(d[4], value.len() as u64).map_err(|_| -14)?;
        vm.write(d[4], &value).expect("validated media output");
        return Ok(0);
    }
    if d[2] == 3 {
        return Err(-22);
    }
    let kind = match &instance.backend {
        crate::node::Backend::Ext4(_) => 1,
        crate::node::Backend::Ramfs => 2,
        crate::node::Backend::Devices => 3,
        crate::node::Backend::Reports => 6,
        crate::node::Backend::Host(_) => 4,
        crate::node::Backend::EmptyDirectory => 5,
        crate::node::Backend::Snapshot => 2,
    };
    let mut record = [0; 112];
    let mut total = 0;
    let mut free = 0;
    let mut mount = None;
    let mut size = 0;
    let mut allocated = 0;
    if d[2] == 1 {
        let cap = interval(d[5], d[6])?;
        interval(d[4], record.len() as u64)?;
        if d[6] != 0 && d[5] < d[4] + record.len() as u64 && d[4] < d[5] + d[6] {
            return Err(-22);
        }
        let mut bytes = Segmented::new(cap).map_err(allocation)?;
        size = ctx
            .namespace
            .location_mount_path(loc, &mut bytes)
            .map_err(errno)?;
        mount = Some(bytes);
        if let Some(volume) = instance.volume() {
            (total, free) = volume.space().map_err(errno)?;
            if let Some((partition, disk)) =
                crate::block::admin::span_names(volume.backing()).map_err(errno)?
            {
                record[48..48 + partition.bytes().len()].copy_from_slice(partition.bytes());
                record[80..80 + disk.bytes().len()].copy_from_slice(disk.bytes());
            }
        }
    } else {
        if d[5] != 0 || d[6] != 0 {
            return Err(-22);
        }
        allocated = loc.allocated_bytes().map_err(errno)?.unwrap_or(u64::MAX);
    }
    record[..48].copy_from_slice(words_bytes(&[
        loc.mount_id(),
        kind,
        allocated,
        total,
        free,
        size as u64,
    ]));
    let vm = t.space.resident().map_err(|_| -125)?;
    vm.writable(d[4], record.len() as u64).map_err(|_| -14)?;
    if let Some(mount) = mount {
        vm.writable(d[5], size as u64).map_err(|_| -14)?;
        output(&vm, d[5], &mount, size);
    }
    vm.write(d[4], &record).expect("validated storage output");
    Ok(0)
}
fn opened(t: &Task, handle: u64, rights: u64) -> Result<crate::shared::Shared<Object>, i64> {
    crate::threads::lookup(&t.space, handle, 6, rights)
}

fn opened_or_hosted_file(
    t: &Task,
    handle: u64,
    rights: u64,
) -> Result<crate::shared::Shared<Object>, i64> {
    match opened(t, handle, rights) {
        Ok(object) => Ok(object),
        Err(-9) => {
            let (stream, handle_rights) = crate::threads::lookup_with_rights(
                &t.space,
                handle,
                crate::streams::HOSTED_STREAM,
                0,
            )?;
            match &**stream.hosted_stream.as_ref().unwrap() {
                crate::streams::Binding::File(file, _)
                | crate::streams::Binding::HostedFile(file) => {
                    if handle_rights & rights != rights {
                        return Err(-13);
                    }
                    Ok(file.clone())
                }
                _ => Err(-95),
            }
        }
        Err(e) => Err(e),
    }
}

/// Retain an opened directory independently of the handle's table lifetime.
pub(crate) fn opened_directory(t: &Task, handle: u64) -> Result<Location, i64> {
    let object = opened(t, handle, METADATA)?;
    let location = &object.fs.as_ref().unwrap().location;
    let access = access(t);
    location.enter(&access).map_err(errno)?;
    location.authorize_metadata(&access).map_err(errno)?;
    Ok(location.clone())
}

#[cfg(not(feature = "qualification"))]
pub(crate) fn ramfs_ioctl(t: &Task, directory: u64, op: u64, arg: u64) -> Result<u64, i64> {
    live(t)?;
    if installed_recovery() {
        return Err(-13);
    }
    let ctx = t.space.fs.as_ref().ok_or(-22)?;
    let base = opened_directory(t, directory)?;
    let [_, _, _, address, length] = descriptor(t, arg, 0)?;
    let path = path(t, address, length)?;
    let access = access(t);
    let target = ctx
        .namespace
        .resolve(&access, &base, &path)
        .map_err(errno)?;
    drop(base);
    if op == crate::device::RAMFS_MOUNT {
        ctx.namespace.mount_ramfs(&access, &target)
    } else {
        ctx.namespace.unmount_ramfs(&access, target)
    }
    .map_err(errno)?;
    Ok(0)
}

/// Name a cwd for a hosted launch or relative hosted open. The capability
/// selects the directory, with current traversal checked as in chdir.
pub(crate) fn hosted_directory(t: &Task, handle: u64) -> Result<Location, i64> {
    let object = opened(t, handle, 0)?;
    let opened = object.fs.as_ref().unwrap();
    if opened.hosted_cursor.is_none() {
        return Err(-95);
    }
    opened.location.enter(&access(t)).map_err(errno)?;
    Ok(opened.location.clone())
}

pub(crate) fn direct_child<B: Bytes + ?Sized>(path: &B) -> bool {
    path.len() != 0
        && !path.equals(b".")
        && !path.equals(b"..")
        && (0..path.len()).all(|i| !matches!(path.byte(i), 0 | b'/'))
}

fn open_effect(
    authority: Option<&crate::authority::Token>,
) -> Result<Option<crate::vfs::Guard<'_, ()>>, i64> {
    #[cfg(feature = "console-tests")]
    crate::console_tests::checkpoint(30);
    let effect = authority
        .map(|a| a.gate.0.lock())
        .transpose()
        .map_err(errno)?;
    if authority.is_some_and(|a| !a.active()) {
        return Err(-13);
    }
    Ok(effect)
}

const FILE_IO_CHUNK: usize = 512;

/// Keep whole user-copy units together. A straddling unit takes its own window.
fn disk_window(block_bytes: usize, offset: u64) -> usize {
    let block_left = block_bytes - (offset % block_bytes as u64) as usize;
    (block_left / FILE_IO_CHUNK).max(1) * FILE_IO_CHUNK
}

/// One native ext4 block of private staging for this read syscall. Keep the
/// usual 512-byte delivery units so an output fault preserves the same prefix.
/// Stage a unit that straddles two blocks on its own. A failure reading
/// either block prevents delivery of that unit.
/// The normal backend read settles disk I/O and releases its checkpoint gate
/// before any of these bytes are exposed under the process VM guard.
struct DiskRead {
    buffer: Allocation,
    start: usize,
    requested_end: usize,
    data_end: usize,
}

impl DiskRead {
    fn new(block_bytes: usize) -> Result<Self, i64> {
        Ok(Self {
            buffer: Allocation::new(block_bytes, 1).map_err(allocation)?,
            start: 0,
            requested_end: 0,
            data_end: 0,
        })
    }

    fn chunk(
        &mut self,
        access: &AccessContext,
        loc: &Location,
        offset: u64,
        len: usize,
        at: usize,
        requested: usize,
    ) -> Result<&[u8], i64> {
        if at == self.requested_end {
            let block_bytes = self.buffer.as_slice().len();
            let offset = offset + at as u64;
            let window = disk_window(block_bytes, offset).min(len - at);
            let count = loc
                .read(access, offset, &mut self.buffer.as_mut_slice()[..window])
                .map_err(errno)?;
            self.start = at;
            self.requested_end = at + window;
            self.data_end = at + count;
        }
        let count = self.data_end.saturating_sub(at).min(requested);
        let base = at - self.start;
        Ok(&self.buffer.as_slice()[base..base + count])
    }
}

fn deliver_external_read(
    t: &Task,
    address: u64,
    requested: usize,
    data: &[u8],
) -> Result<usize, i64> {
    let vm = t.space.resident().map_err(|_| -125)?;
    vm.writable(address, requested as u64).map_err(|_| -14)?;
    if !data.is_empty() {
        vm.write(address, data)
            .expect("pinned external read output");
    }
    Ok(data.len())
}

fn policy_input(t: &Task, pointer: u64, size: u64) -> Result<Allocation, i64> {
    let count = interval(pointer, size)?;
    if count > crate::ext4::Volume::MAX_ACL_BYTES {
        return Err(-28);
    }
    let mut bytes = Allocation::new(count, 1).map_err(allocation)?;
    // SAFETY: caller is pinned and the buffer is exclusively owned staging.
    unsafe { t.space.copy_user(pointer, bytes.as_mut_slice()) }.map_err(copy_error)?;
    Ok(bytes)
}

fn acl_control(t: &Task, ctx: &Context, access: &AccessContext, address: u64) -> Result<u64, i64> {
    const NOFOLLOW: u64 = 1;
    const HANDLE: u64 = 2;
    const TYPED: u64 = 4;
    let [_, _, flags, operation, target, target_bytes, buffer, bytes] =
        descriptor(t, address, NOFOLLOW | HANDLE | TYPED)?;
    let typed = flags & TYPED != 0;
    let flags = flags & !TYPED;
    if !matches!(operation, 1..=6)
        || flags == (NOFOLLOW | HANDLE)
        || operation == 6 && (flags != HANDLE || typed)
    {
        return Err(-22);
    }
    let (selected, handle_metadata) = if flags == HANDLE {
        if target_bytes != 0 {
            return Err(-22);
        }
        let (object, rights) = crate::threads::lookup_with_rights(&t.space, target, 6, 0)?;
        (
            object.fs.as_ref().unwrap().location.clone(),
            Some(rights & METADATA != 0),
        )
    } else {
        let path = path(t, target, target_bytes)?;
        (
            ctx.namespace
                .resolve_follow(access, &ctx.snapshot(), &path.cursor(), flags == 0)
                .map_err(errno)?,
            None,
        )
    };
    if operation == 1 {
        let cap = interval(buffer, bytes)?;
        let mut staged =
            Allocation::new(cap.min(crate::ext4::Volume::MAX_ACL_BYTES), 1).map_err(allocation)?;
        let written = selected
            .inspect_acl(access, handle_metadata, typed, staged.as_mut_slice())
            .map_err(errno)?;
        let vm = t.space.resident().map_err(|_| -125)?;
        vm.writable(buffer, written as u64).map_err(|_| -14)?;
        vm.write(buffer, &staged.as_slice()[..written])
            .expect("pinned ACL output");
        return Ok(written as u64);
    }
    if operation == 6 {
        #[cfg(feature = "qualification")]
        return Err(-95);
        #[cfg(not(feature = "qualification"))]
        {
            use gultall_core::account::{NAME_BYTES, ordinary_name};

            let AccessContext::Authenticated(subject) = access else {
                return Err(-13);
            };
            let mut input = [0; 16 + NAME_BYTES];
            let bytes = usize::try_from(bytes).map_err(|_| -22)?;
            let input = input
                .get_mut(..bytes)
                .filter(|input| input.len() > 16)
                .ok_or(-22)?;
            // SAFETY: the private staging buffer is bounded and exclusively owned.
            unsafe { t.space.copy_user(buffer, input) }.map_err(copy_error)?;
            let (expected, name) = input.split_at(16);
            if !ordinary_name(name) {
                return Err(-22);
            }
            let target = crate::login::pin_account_target(t, &subject.session, name)?;
            live(t)?;
            selected
                .edit_acl(
                    access,
                    AclChange::TransferOwner {
                        expected: expected.try_into().unwrap(),
                        owner: target.uuid,
                    },
                )
                .map_err(errno)?;
            return Ok(0);
        }
    }
    let input = policy_input(t, buffer, bytes)?;
    let change = if operation == 5 {
        let patch = gultall_core::acl::Patch::decode(input.as_slice()).map_err(|_| -22)?;
        if !typed && patch.has_users() {
            return Err(-22);
        }
        AclChange::Merge(patch)
    } else {
        let policy = gultall_core::acl::Policy::decode(input.as_slice()).map_err(|_| -22)?;
        if !typed && policy.has_users() {
            return Err(-22);
        }
        AclChange::Replace(operation, policy, typed)
    };
    live(t)?;
    selected.edit_acl(access, change).map_err(errno)?;
    Ok(0)
}

fn quarantine_control(
    t: &Task,
    ctx: &Context,
    access: &AccessContext,
    address: u64,
) -> Result<u64, i64> {
    const NOFOLLOW: u64 = 1;
    const HANDLE: u64 = 2;
    const QUERY: u64 = 1;
    const SET: u64 = 2;
    const CLEAR: u64 = 3;
    let [_, _, flags, operation, target, target_bytes] = descriptor(t, address, NOFOLLOW | HANDLE)?;
    if !matches!(operation, QUERY | SET | CLEAR) || flags == (NOFOLLOW | HANDLE) {
        return Err(-22);
    }
    let selected = if flags == HANDLE {
        if target_bytes != 0 {
            return Err(-22);
        }
        let required = if operation == QUERY { METADATA } else { 0 };
        let object = opened(t, target, required)?;
        object.fs.as_ref().unwrap().location.clone()
    } else {
        let path = path(t, target, target_bytes)?;
        ctx.namespace
            .resolve_follow(access, &ctx.snapshot(), &path.cursor(), flags == 0)
            .map_err(errno)?
    };
    if operation == QUERY {
        return Ok(u64::from(selected.quarantined(access).map_err(errno)?));
    }
    live(t)?;
    selected
        .set_quarantine(access, operation == SET)
        .map_err(errno)?;
    Ok(0)
}

/// Check the live caller's native access to an ordinary resolved pathname.
pub fn check_access(t: &Task, address: u64, bytes: u64, mask: u64) -> Result<u64, i64> {
    if mask & !7 != 0 {
        return Err(-22);
    }
    live(t)?;
    let ctx = t.space.fs.as_ref().ok_or(-22)?;
    let access = access(t);
    let name = path(t, address, bytes)?;
    let loc = ctx
        .namespace
        .resolve(&access, &ctx.snapshot(), &name.cursor())
        .map_err(errno)?;
    loc.check_path_access(&access, mask as u8).map_err(errno)?;
    Ok(0)
}

pub fn syscall(t: &Task, number: u64, address: u64) -> Result<u64, i64> {
    let ctx = t.space.fs.as_ref().ok_or(-22)?;
    let access = access(t);
    live(t)?;
    match number {
        68 => {
            let object = match opened_or_hosted_file(t, address, WRITE) {
                Ok(open) => {
                    open.fs
                        .as_ref()
                        .unwrap()
                        .authorize_io(&access, true)
                        .map_err(errno)?;
                    open
                }
                Err(-13) => {
                    let open = opened_or_hosted_file(t, address, METADATA)?;
                    open.fs
                        .as_ref()
                        .unwrap()
                        .authorize_metadata(&access)
                        .map_err(errno)?;
                    open
                }
                Err(error) => return Err(error),
            };
            object.fs.as_ref().unwrap().fsync().map_err(errno)?;
            Ok(0)
        }
        #[cfg(not(feature = "qualification"))]
        50 => storage_info(t, ctx, &access, address),
        55 => acl_control(t, ctx, &access, address),
        62 => quarantine_control(t, ctx, &access, address),
        27 => {
            let d = open_descriptor(t, address)?;
            if d[1] == 5 {
                #[cfg(feature = "qualification")]
                return Err(-95);
                #[cfg(not(feature = "qualification"))]
                {
                    if d[2] > 1 || d[3] != 0 || d[4] != 0 || d[5] != ENUMERATE | METADATA {
                        return Err(-22);
                    }
                    let source = opened(t, d[6], METADATA)?;
                    let loc = &source.fs.as_ref().unwrap().location;
                    loc.authorize_metadata(&access).map_err(errno)?;
                    let storage = HandleStorage::new(&t.space)?;
                    let mut object = Object::filesystem().map_err(allocation)?;
                    let trash = ctx
                        .namespace
                        .trash_directory(&access, loc, d[2] == 1)
                        .map_err(errno)?;
                    trash.authorize_open(&access, d[5]).map_err(errno)?;
                    object.fs = Some(crate::device::OpenFile::plain(trash));
                    return storage.install(&t.space, object, d[5]);
                }
            }
            let relative_directory = if d[1] == 4 {
                if d[2] != REGULAR | 4 || d[5] & !(READ | METADATA) != 0 {
                    return Err(-22);
                }
                Some(opened_directory(t, d[6])?)
            } else {
                None
            };
            if d[1] == 3 && (d[2] & 1 == 0 || d[8] == 0) {
                return Err(-22);
            }
            let explicit = if d[1] == 3 {
                Some(policy_input(t, d[7], d[8])?)
            } else {
                None
            };
            let explicit = explicit
                .as_ref()
                .map(|bytes| gultall_core::acl::Policy::decode(bytes.as_slice()).map_err(|_| -22))
                .transpose()?;
            let authority = if d[6] == 0 || relative_directory.is_some() || d[1] == 6 {
                None
            } else {
                let o = crate::threads::lookup(&t.space, d[6], 8, 16)?;
                let a = o.authority.as_ref().ok_or(-13)?;
                if !a.active() {
                    return Err(-13);
                }
                Some(a.clone())
            };
            let directory = d[2] & 2 != 0;
            let nofollow = d[2] & 4 != 0;
            let append = d[2] & APPEND != 0;
            let temporary = d[2] & TEMPORARY != 0;
            let regular = d[2] & REGULAR != 0;
            let protected = d[2] & PROTECTED_SERVICE != 0;
            let stage = d[2] & STAGE != 0;
            let quarantine = d[2] & QUARANTINE != 0;
            let hosted = d[2] & HOSTED_CURSOR != 0;
            let create_or_open = d[2] & CREATE_OR_OPEN != 0;
            let sync = d[2] & SYNC != 0;
            if sync && (d[1] != 1 || d[5] & WRITE == 0 || directory || d[5] & CONTROL != 0) {
                return Err(-22);
            }
            if create_or_open
                && (!matches!(d[1], 1 | 6)
                    || d[2] & !(CREATE_OR_OPEN | HOSTED_CURSOR | APPEND | SYNC) != 0
                    || d[5] & CONTROL != 0)
            {
                return Err(-22);
            }
            if (d[1] == 6 && !hosted)
                || (hosted
                    && (!matches!(d[1], 1 | 3 | 6)
                        || d[2] & !(HOSTED_CURSOR | CREATE_OR_OPEN | REGULAR | SYNC | 3) != 0
                        || d[5] & CONTROL != 0))
            {
                return Err(-22);
            }
            if protected {
                if d[2] != PROTECTED_SERVICE || d[5] & !(READ | METADATA) != 0 || d[6] != 0 {
                    return Err(-22);
                }
                if !t.space.critical.load(Ordering::Acquire) {
                    return Err(-13);
                }
            }
            if stage
                && (d[2] & 1 == 0 || directory || nofollow || temporary || regular || protected)
            {
                return Err(-22);
            }
            if quarantine && (d[2] & 1 == 0 || nofollow || temporary || regular || protected) {
                return Err(-22);
            }
            if (regular && (directory || temporary || d[2] & 1 != 0))
                || (append && (directory || nofollow || d[5] & WRITE == 0 || d[6] != 0))
                || (temporary
                    && (d[2] != TEMPORARY || d[5] & WRITE == 0 || d[5] & CONTROL != 0 || d[6] != 0))
            {
                return Err(-22);
            }
            if nofollow && !regular && (d[2] & 1 != 0 || d[5] & !(METADATA | ENUMERATE) != 0) {
                return Err(-22);
            }
            let allowed = if directory {
                ENUMERATE | METADATA
            } else {
                READ | WRITE | METADATA | TRUNCATE | CONTROL
            };
            if d[5] & !allowed != 0 {
                return Err(-22);
            }
            if d[2] & 1 != 0 && d[5] & CONTROL != 0 {
                return Err(-22);
            }
            let storage = path(t, d[3], d[4])?;
            let path = storage.cursor();
            #[cfg(feature = "m44c-io-trace")]
            let _trace = crate::idle_io_trace::open(t, &path);
            if relative_directory.is_some() && !direct_child(&path) {
                return Err(-22);
            }
            let script = if path.equals(SCRIPT_SOURCE_PATH) {
                let loc = ctx.script.as_ref().ok_or(-2)?;
                if d[2] & 1 != 0 || temporary || d[5] & (WRITE | TRUNCATE) != 0 {
                    return Err(-30);
                }
                if authority.is_some() || d[5] & CONTROL != 0 {
                    return Err(-22);
                }
                Some(loc)
            } else {
                None
            };
            let start = if d[1] == 6 && d[6] != 0 && path.byte(0) != b'/' {
                hosted_directory(t, d[6])?
            } else {
                relative_directory.unwrap_or_else(|| ctx.snapshot())
            };
            #[cfg(feature = "qualification")]
            crate::filesystem_tests::checkpoint(14);
            // Both backing and nonreused identity precede any create publication.
            let storage = HandleStorage::new(&t.space)?;
            let mut object = Object::filesystem().map_err(allocation)?;
            let mut created = false;
            let selected = if create_or_open && script.is_none() {
                Some(loop {
                    live(t)?;
                    let result =
                        ctx.namespace
                            .resolve_or_create(&access, &start, &path, |parent, name| {
                                if append && !parent.supports_append() {
                                    return Err(FsError::Unsupported);
                                }
                                if sync && parent.external_io() && !parent.disk_backed() {
                                    return Err(FsError::Unsupported);
                                }
                                live(t).map_err(|_| FsError::Cancelled)?;
                                let loc = ctx.namespace.create_with_acl(
                                    &access,
                                    parent,
                                    name,
                                    Kind::File,
                                    Creation {
                                        open_rights: d[5],
                                        ..Creation::default()
                                    },
                                )?;
                                created = true;
                                Ok(loc)
                            });
                    // A competing publication won. Resolve again from the
                    // same cwd snapshot, including any link at the new name.
                    match result {
                        Err(FsError::Exists) => continue,
                        result => break result.map_err(errno)?,
                    }
                })
            } else {
                None
            };
            let effect;
            let mut file = if temporary {
                let directory = ctx
                    .namespace
                    .resolve(&access, &start, &path)
                    .map_err(errno)?;
                effect = None;
                crate::device::OpenFile::plain(
                    ctx.namespace
                        .temporary_file(&access, &directory)
                        .map_err(errno)?,
                )
            } else if d[2] & 1 != 0 {
                let (parent, name) = parent(ctx, &access, &start, &path)?;
                if append && !parent.supports_append() {
                    return Err(-95);
                }
                if sync && parent.external_io() && !parent.disk_backed() {
                    return Err(-95);
                }
                live(t)?;
                // Check authority before a name can become visible. Hold the
                // family gate through the prepared handle installation.
                effect = open_effect(authority.as_deref())?;
                let location = ctx
                    .namespace
                    .create_with_acl(
                        &access,
                        &parent,
                        &name,
                        if directory {
                            Kind::Directory
                        } else {
                            Kind::File
                        },
                        Creation {
                            policy: explicit,
                            open_rights: d[5],
                            stage,
                            quarantined: quarantine,
                            ..Creation::default()
                        },
                    )
                    .map_err(errno)?;
                crate::device::OpenFile::plain(location)
            } else if created {
                effect = None;
                crate::device::OpenFile::plain(selected.unwrap())
            } else {
                let loc = if protected {
                    crate::executable::service_location(t, ctx, &path).map_err(errno)?
                } else if let Some(script) = script {
                    script.clone()
                } else if let Some(selected) = selected {
                    selected
                } else {
                    ctx.namespace
                        .resolve_follow(&access, &start, &path, !nofollow)
                        .map_err(errno)?
                };
                let loc = crate::vfs::Place::acquire_file(&access, loc).map_err(errno)?;
                let kind = loc.kind();
                if hosted && !matches!(kind, Kind::File | Kind::Directory) {
                    return Err(-95);
                }
                if nofollow && regular && kind == Kind::Symlink {
                    return Err(-22);
                }
                loc.authorize_open(&access, d[5]).map_err(errno)?;
                if directory && kind != Kind::Directory {
                    return Err(-20);
                }
                if !directory && kind == Kind::Directory {
                    return Err(-21);
                }
                if (regular || protected || create_or_open) && kind != Kind::File {
                    return Err(-22);
                }
                if d[5] & (WRITE | TRUNCATE) != 0 && !loc.writable_data() {
                    return Err(errno(FsError::ReadOnly));
                }
                if append && (kind != Kind::File || !loc.supports_append()) {
                    return Err(-95);
                }
                if sync && (kind != Kind::File || loc.external_io() && !loc.disk_backed()) {
                    return Err(-95);
                }
                let device = loc.device().map_err(errno)?;
                if let Some(device) = device.as_ref() {
                    let unprivileged_input = device.input.is_some() && authority.is_none();
                    let protected_graphics = device.is_graphics()
                        && !cfg!(feature = "legacy-graphics-diagnostics")
                        && !cfg!(feature = "m44b-panel-tests")
                        && !t.space.critical.load(Ordering::Acquire);
                    if unprivileged_input || protected_graphics {
                        if d[5] != METADATA || authority.is_some() {
                            return Err(-13);
                        }
                        // Pin the location without opening a device stream.
                        let metadata = crate::device::OpenFile::plain(loc);
                        object.fs = Some(metadata);
                        return storage.install(&t.space, object, METADATA);
                    }
                }
                let file = crate::device::OpenFile::new_authorized(loc, d[5], authority.clone())?;
                file.authorize_report(t)?;
                effect = open_effect(authority.as_deref())?;
                file
            };
            file.append = append;
            // Staging handles can be retained by publication protocols. Keep
            // their data durable, as well as explicitly synchronous opens.
            file.synchronous = sync || stage || temporary;
            if hosted {
                file.hosted_cursor = Some(crate::vfs::Sleeping::new(0));
            }
            object.fs = Some(file);
            // Startup grants derive a fresh queue only for input-domain opens.
            // A graphics grant must retain this open and its lease identity.
            if object
                .fs
                .as_ref()
                .is_some_and(crate::device::OpenFile::is_raw_input)
            {
                object.authority = authority.clone();
            }
            // No IPC RECEIVE grant exists on filesystem objects; this prepared
            // install cannot allocate or fail after namespace publication.
            let result = storage
                .install(&t.space, object, d[5])
                .expect("prepared filesystem installation");
            drop(effect);
            #[cfg(feature = "console-tests")]
            crate::console_tests::checkpoint(31);
            Ok(result)
        }
        28 | 35 => {
            let d = descriptor::<5>(t, address, 0)?;
            let storage = path(t, d[3], d[4])?;
            let reader = storage.cursor();
            let mut path = View {
                source: &reader,
                at: 0,
                len: storage.len(),
            };
            let start = ctx.snapshot();
            if number == 35 {
                let loc = ctx
                    .namespace
                    .resolve(&access, &start, &path)
                    .map_err(errno)?;
                loc.enter(&access).map_err(errno)?;
                live(t)?;
                ctx.replace(loc);
            } else {
                // Strip trailing slashes for directory mutation, retaining the
                // requirement that only directories can use this spelling.
                let mut end = path.len();
                while end > 1 && path.byte(end - 1) == b'/' {
                    end -= 1;
                }
                if end != path.len() {
                    path.len = end;
                }
                let (parent, name) = parent(ctx, &access, &start, &path)?;
                live(t)?;
                ctx.namespace
                    .create(&access, &parent, &name, Kind::Directory)
                    .map_err(errno)?;
            }
            Ok(0)
        }
        34 => {
            let d = remove_descriptor(t, address)?;
            if d[1] == 3 && d[4] == 0 {
                if d[3] != 0 {
                    return Err(-22);
                }
                let pinned = opened(t, d[5], 0)?;
                let loc = &pinned.fs.as_ref().unwrap().location;
                live(t)?;
                ctx.namespace
                    .remove_pinned(&access, loc, d[2] == 1)
                    .map_err(errno)?;
                return Ok(0);
            }
            let pinned = if d[1] == 3 {
                Some(opened(t, d[5], 0)?)
            } else {
                None
            };
            let expected = match d[1] {
                2 => Some((d[5], d[6])),
                3 => Some(
                    pinned
                        .as_ref()
                        .unwrap()
                        .fs
                        .as_ref()
                        .unwrap()
                        .location
                        .identity(),
                ),
                _ => None,
            };
            let storage = path(t, d[3], d[4])?;
            let reader = storage.cursor();
            let mut path = View {
                source: &reader,
                at: 0,
                len: storage.len(),
            };
            let start = ctx.snapshot();
            // Strip trailing slashes for directory mutation, retaining the
            // requirement that only directories can use this spelling.
            if d[2] == 1 {
                let mut end = path.len();
                while end > 1 && path.byte(end - 1) == b'/' {
                    end -= 1;
                }
                if end != path.len() {
                    path.len = end;
                }
            } else if path.byte(path.len() - 1) == b'/' {
                return Err(-20);
            }
            let (parent, name) = parent(ctx, &access, &start, &path)?;
            live(t)?;
            if let Some(expected) = expected {
                ctx.namespace
                    .remove_expected(&access, &parent, &name, d[2] == 1, expected)
                    .map_err(errno)?;
            } else {
                ctx.namespace
                    .remove(&access, &parent, &name, d[2] == 1)
                    .map_err(errno)?;
            }
            Ok(0)
        }
        29 | 30 => {
            let d = descriptor::<7>(t, address, if number == 29 { 7 } else { 4 })?;
            if !matches!(d[2], 0 | 1 | 2 | 4) {
                return Err(-95);
            }
            if d[2] == 1 || d[2] == 2 {
                if d[6] != 0 {
                    return Err(-22);
                }
                let capacity = interval(d[4], d[5])?;
                let object = opened(t, d[3], METADATA)?;
                let link = object
                    .fs
                    .as_ref()
                    .unwrap()
                    .location
                    .read_link(&access)
                    .map_err(errno)?;
                let bytes = link.as_slice();
                if d[2] == 1 && bytes.len() > capacity {
                    return Err(-34);
                }
                let count = bytes.len().min(capacity);
                return deliver_external_read(t, d[4], count, &bytes[..count])
                    .map(|count| count as u64);
            }
            if d[2] == 4 {
                if d[6] != 0 {
                    return Err(-22);
                }
                let right = if number == 29 { READ } else { WRITE };
                let len = interval(d[4], d[5])?;
                match crate::threads::lookup(&t.space, d[3], crate::streams::HOSTED_STREAM, right) {
                    Ok(stream) => {
                        let binding = stream.hosted_stream.as_ref().unwrap();
                        if number == 29
                            && matches!(&**binding, crate::streams::Binding::Console(..))
                        {
                            return Err(-95);
                        }
                        return binding.transfer(t, number == 30, d[4], len);
                    }
                    Err(-9) => (),
                    Err(e) => return Err(e),
                }
                let object = opened(t, d[3], right)?;
                let file = object.fs.as_ref().unwrap();
                let cursor = file.hosted_cursor.as_ref().ok_or(-95)?;
                return crate::streams::cursor_io(t, &object, cursor, number == 30, d[4], len);
            }
            let kind = crate::threads::describe(&t.space, d[3])?.kind as u8;
            if matches!(kind, crate::streams::PIPE_READ | crate::streams::PIPE_WRITE) {
                if d[6] != 0 {
                    return Err(-29);
                }
                let (kind, right) = if number == 29 {
                    (crate::streams::PIPE_READ, READ)
                } else {
                    (crate::streams::PIPE_WRITE, WRITE)
                };
                let pipe = crate::threads::lookup(&t.space, d[3], kind, right)?;
                return pipe
                    .pipe
                    .as_ref()
                    .unwrap()
                    .transfer(t, d[4], interval(d[4], d[5])?);
            }
            if kind == crate::console_session::ENDPOINT {
                if d[6] != 0 {
                    return Err(-29);
                }
                let len = interval(d[4], d[5])?;
                return if number == 29 {
                    crate::console_session::read(t, d[3], d[4], len)
                } else {
                    crate::console_session::write(t, d[3], d[4], len)
                };
            }
            if number == 29 && crate::threads::describe(&t.space, d[3])?.kind == 10 {
                let object = crate::threads::lookup(&t.space, d[3], 10, 4)?;
                if d[6] != 0 {
                    return Err(-22);
                }
                let len = interval(d[4], d[5])?;
                let Some(crate::seat::Object::Subscription(reader)) = &object.seat else {
                    unreachable!()
                };
                return reader.read(t, d[4], len);
            }
            let object = opened(t, d[3], if number == 29 { READ } else { WRITE })?;
            #[cfg(feature = "qualification")]
            crate::filesystem_tests::checkpoint(13);
            let len = interval(d[4], d[5])?;
            let loc = object.fs.as_ref().unwrap();
            if number == 30 && loc.append && d[6] != 0 {
                return Err(-22);
            }
            if let Some(stream) = &loc.stream {
                if d[6] != 0 {
                    return Err(-29);
                }
                if number == 30 {
                    return Err(-95);
                }
                return stream.read(t, d[4], len);
            }
            file_io(t, number == 30, loc, d[4], len, d[6])
        }
        31 => {
            let mut prefix = [0; 16];
            // SAFETY: the current syscall pins the process and owns the header buffer.
            unsafe {
                t.space
                    .copy_user(address, &mut prefix)
                    .map_err(copy_error)?
            };
            if u64::from_le_bytes(prefix[8..].try_into().unwrap()) == 4 {
                let d = read_descriptor::<6>(t, address)?;
                if d[1] != 4 || d[2] > 1 {
                    return Err(-95);
                }
                let object = opened(t, d[3], ENUMERATE)?;
                let open = object.fs.as_ref().unwrap();
                let observer = &open.directory_observer;
                if d[2] == 1 {
                    if d[4] != 0 || d[5] != 0 {
                        return Err(-22);
                    }
                    open.cancel_directory_watch(observer).map_err(errno)?;
                    return Ok(0);
                }
                t.space
                    .resident()
                    .map_err(|_| -125)?
                    .writable(d[4], 8)
                    .map_err(|_| -14)?;
                let generation = open
                    .watch_directory(&access, t, observer, d[5])
                    .map_err(errno)?;
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(d[4], 8).map_err(|_| -14)?;
                vm.write(d[4], &generation.to_le_bytes())
                    .expect("pinned watch output");
                return Ok(0);
            }
            let d = read_descriptor::<5>(t, address)?;
            if (d[1], d[2]) == (6, 0) {
                let object = opened_or_hosted_file(t, d[3], METADATA)?;
                let loc = object.fs.as_ref().unwrap();
                #[cfg(feature = "m44c-io-trace")]
                let _trace =
                    crate::idle_io_trace::location(t, crate::idle_io_trace::Operation::Stat, loc);
                let revision = loc.location.content_revision(&access).map_err(errno)?;
                let vm = t.space.resident().map_err(|_| -125)?;
                vm.writable(d[4], 24).map_err(|_| -14)?;
                vm.write(d[4], words_bytes(&revision))
                    .expect("pinned content revision");
                return Ok(0);
            }
            let words = match (d[1], d[2]) {
                (1, 0) => 4,
                (2, 0) => 5,
                (3, 0) => 8,
                (5, 0) => 12,
                _ => return Err(-95),
            };
            let object = opened_or_hosted_file(t, d[3], METADATA)?;
            let loc = object.fs.as_ref().unwrap();
            #[cfg(feature = "m44c-io-trace")]
            let _trace =
                crate::idle_io_trace::location(t, crate::idle_io_trace::Operation::Stat, loc);
            let permissions = if d[1] == 5 {
                loc.location.advisory_permissions(&access).map_err(errno)?
            } else {
                0
            };
            let staged = if loc.external_io() {
                Some(loc.metadata(&access).map_err(errno)?)
            } else {
                None
            };
            let vm = t.space.resident().map_err(|_| -125)?;
            vm.writable(d[4], (words * 8) as u64).map_err(|_| -14)?;
            let m = match staged {
                Some(m) => m,
                None => loc.metadata(&access).map_err(errno)?,
            };
            let record = [
                m.instance,
                m.inode,
                kind_word(m.kind),
                m.size,
                u64::from(m.executable_hint),
                m.times[0].seconds as u64,
                m.times[1].seconds as u64,
                m.times[2].seconds as u64,
                permissions,
                u64::from(m.times[0].nanos),
                u64::from(m.times[1].nanos),
                u64::from(m.times[2].nanos),
            ];
            vm.write(d[4], words_bytes(&record[..words]))
                .expect("pinned metadata");
            Ok(0)
        }
        32 => {
            let d = read_descriptor::<8>(t, address)?;
            let words = match (d[1], d[2]) {
                (1, 0) => 4,
                (2 | 3, 0) => 5,
                _ => return Err(-95),
            };
            let record_bytes = (words * 8) as u64;
            let object = opened(t, d[3], ENUMERATE)?;
            let cap = interval(d[5], d[6])?;
            interval(d[7], record_bytes)?;
            if d[6] != 0 && d[5] < d[7] + record_bytes && d[7] < d[5] + d[6] {
                return Err(-22);
            }
            let mut bytes = Segmented::new(cap).map_err(allocation)?;
            let loc = object.fs.as_ref().unwrap();
            let mut cursor = if d[1] == 3 {
                if d[4] != 0 {
                    return Err(-22);
                }
                Some(
                    loc.hosted_cursor
                        .as_ref()
                        .ok_or(-95)?
                        .lock()
                        .map_err(errno)?,
                )
            } else {
                None
            };
            let cookie = cursor.as_deref().copied().unwrap_or(d[4]);
            let staged = if loc.external_io() {
                Some(
                    ctx.namespace
                        .stage_enumerate_open(&access, loc, cookie, &mut bytes.writer())
                        .map_err(errno)?,
                )
            } else {
                None
            };
            let vm = t.space.resident().map_err(|_| -125)?;
            vm.writable(d[5], d[6]).map_err(|_| -14)?;
            vm.writable(d[7], record_bytes).map_err(|_| -14)?;
            let entry = match &staged {
                Some(staged) => staged.entry,
                None => ctx
                    .namespace
                    .enumerate(&access, loc, cookie, &mut bytes.writer())
                    .map_err(errno)?,
            };
            if let Some(e) = entry {
                output(&vm, d[5], &bytes, e.name_len);
                let record = [
                    e.inode,
                    kind_word(e.kind),
                    e.name_len as u64,
                    e.next_cookie,
                    u64::from(e.executable_hint),
                ];
                vm.write(d[7], words_bytes(&record[..words]))
                    .expect("pinned enumeration");
                if let Some(staged) = staged {
                    staged.commit();
                }
                if let Some(cursor) = cursor.as_deref_mut() {
                    *cursor = e.next_cookie;
                }
                Ok(1)
            } else {
                Ok(0)
            }
        }
        33 => {
            let d = descriptor::<5>(t, address, 0)?;
            let object = opened(t, d[3], TRUNCATE)?;
            object
                .fs
                .as_ref()
                .unwrap()
                .truncate(&access, d[4])
                .map_err(errno)?;
            Ok(0)
        }
        36 => {
            let mut prefix = [0; 16];
            {
                // SAFETY: the current syscall pins the process and the header
                // occupies an exclusive fixed-size kernel buffer.
                unsafe {
                    t.space
                        .copy_user(address, &mut prefix)
                        .map_err(copy_error)?
                };
            }
            let version = u64::from_le_bytes(prefix[8..].try_into().unwrap());
            let (buffer, bytes, location) = if version == 3 {
                let d = read_descriptor::<7>(t, address)?;
                if d[1] != 3 || d[2] != 0 {
                    return Err(-95);
                }
                let storage = path(t, d[5], d[6])?;
                let location = ctx
                    .namespace
                    .resolve(&access, &ctx.snapshot(), &storage.cursor())
                    .map_err(errno)?;
                (d[3], d[4], location)
            } else if version == 2 {
                let d = read_descriptor::<6>(t, address)?;
                if d[1] != 2 || d[2] != 0 {
                    return Err(-95);
                }
                (d[3], d[4], opened_directory(t, d[5])?)
            } else {
                let d = descriptor::<5>(t, address, 0)?;
                (d[3], d[4], ctx.snapshot())
            };
            let cap = interval(buffer, bytes)?;
            let mut staged_bytes = Segmented::new(cap).map_err(allocation)?;
            let mut path = || {
                ctx.namespace
                    .location_path(&access, &location, &mut staged_bytes.writer(), version != 1)
                    .map_err(errno)
            };
            let staged = if location.external_io() {
                Some(path()?)
            } else {
                None
            };
            let vm = t.space.resident().map_err(|_| -125)?;
            vm.writable(buffer, bytes).map_err(|_| -14)?;
            let count = match staged {
                Some(count) => count,
                None => path()?,
            };
            output(&vm, buffer, &staged_bytes, count);
            Ok(count as u64)
        }
        46 => {
            const SOURCE_DIRECTORY: u64 = 1;
            const NO_REPLACE: u64 = 2;
            const MATCH_SOURCE: u64 = 4;
            const MATCH_DEST: u64 = 8;
            const PRESERVE_DEST_ACL: u64 = 16;
            let d = rename_descriptor(t, address)?;
            let old = path(t, d[3], d[4])?;
            let new = path(t, d[5], d[6])?;
            let old = old.cursor();
            let new = new.cursor();
            let start = ctx.snapshot();
            let (from, old_name) = parent(ctx, &access, &start, &old)?;
            let (to, new_name) = parent(ctx, &access, &start, &new)?;
            live(t)?;
            let options = crate::vfs::RenameOptions {
                v2: d[1] == 2,
                source_directory: d[2] & SOURCE_DIRECTORY != 0,
                no_replace: d[2] & NO_REPLACE != 0,
                expected_source: (d[2] & MATCH_SOURCE != 0).then_some((d[7], d[8])),
                expected_dest: (d[2] & MATCH_DEST != 0).then_some((d[9], d[10])),
                preserve_dest_acl: d[2] & PRESERVE_DEST_ACL != 0,
            };
            ctx.namespace
                .rename_with_options(&access, &from, &old_name, &to, &new_name, options)
                .map_err(errno)?;
            Ok(0)
        }
        48 => {
            let d = descriptor::<7>(t, address, 0)?;
            let target_len = interval(d[3], d[4])?;
            if target_len == 0 {
                return Err(-22);
            }
            if target_len > crate::ext4::Volume::MAX_LINK_TARGET {
                return Err(-36);
            }
            let mut target = Allocation::new(target_len, 1).map_err(allocation)?;
            // SAFETY: The continuation pins the process and the copy helper
            // stabilizes the user mapping. The destination is private storage.
            unsafe {
                t.space
                    .copy_user(d[3], target.as_mut_slice())
                    .map_err(copy_error)?;
            }
            if target.as_slice().contains(&0) {
                return Err(-22);
            }
            let storage = path(t, d[5], d[6])?;
            let path = storage.cursor();
            if path.byte(path.len() - 1) == b'/' {
                return Err(-22);
            }
            let (parent, name) = parent(ctx, &access, &ctx.snapshot(), &path)?;
            live(t)?;
            ctx.namespace
                .symlink(&access, &parent, &name, target.as_slice())
                .map_err(errno)?;
            Ok(0)
        }
        66 => {
            const NOFOLLOW: u64 = 1;
            const HANDLE: u64 = 2;
            const NOW: u64 = u64::MAX;
            const OMIT: u64 = u64::MAX - 1;
            let d = descriptor::<10>(t, address, NOFOLLOW | HANDLE)?;
            let time = |seconds: u64, nanos: u64| {
                if nanos == NOW || nanos == OMIT {
                    if seconds != 0 {
                        return Err(-22);
                    }
                } else if nanos >= 1_000_000_000 || seconds as i64 == i64::MIN {
                    return Err(-22);
                }
                Ok(())
            };
            time(d[6], d[7])?;
            time(d[8], d[9])?;
            let location = if d[2] & HANDLE != 0 {
                if d[2] != HANDLE || d[4] != 0 || d[5] != 0 {
                    return Err(-22);
                }
                opened_or_hosted_file(t, d[3], METADATA)?
                    .fs
                    .as_ref()
                    .unwrap()
                    .location
                    .clone()
            } else {
                let storage = path(t, d[4], d[5])?;
                let path = storage.cursor();
                let start = if d[3] == 0 || path.byte(0) == b'/' {
                    ctx.snapshot()
                } else {
                    opened_directory(t, d[3])?
                };
                ctx.namespace
                    .resolve_follow(&access, &start, &path, d[2] == 0)
                    .map_err(errno)?
            };
            let now = if d[7] == NOW || d[9] == NOW {
                Some(crate::wall_clock::now()? as i64)
            } else {
                None
            };
            let timestamp = |seconds, nanos| match nanos {
                NOW => now.map(crate::vfs::FileTime::from_seconds),
                OMIT => None,
                _ => Some(crate::vfs::FileTime {
                    seconds: seconds as i64,
                    nanos: nanos as u32,
                }),
            };
            live(t)?;
            location
                .set_times(
                    &access,
                    timestamp(d[6], d[7]),
                    timestamp(d[8], d[9]),
                    d[7] == NOW && d[9] == NOW,
                )
                .map_err(errno)?;
            Ok(0)
        }
        _ => Err(-38),
    }
}
