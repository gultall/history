//! Kernel namespace API. Callers retain exact locations, supply stable kernel
//! buffers and explicit access contexts. No process state or user pointer enters
//! this layer. See docs/M9b-IMPLEMENTATION.md for locking/lifetime contracts.
#![allow(dead_code)] // Kernel API also retains interfaces for backend tests and future consumers.
use crate::fs_bytes::{Bytes, Output, View};
use crate::memory::{Frame, ReadTarget};
use crate::{
    directory_index::{Index, Node},
    fs_ref::{Pending, Retire, Strong},
    fuse::{DirectoryContinuation, DirectoryStream, RemoteNode, Session},
    heap::{Allocation, Owned, Segmented},
    node::{Backend, DirectoryGuard, DirectoryObserver, Inode, Instance, NodeOps},
    ramfs,
    threads::{SleepGuard, SleepLock},
};
use core::{
    cell::UnsafeCell,
    cmp::Ordering as Cmp,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsError {
    NotFound,
    AccessDenied,
    FileTooLarge,
    Invalid,
    NotDirectory,
    IsDirectory,
    Exists,
    NotEmpty,
    Busy,
    TextBusy,
    Range,
    NoMemory,
    NoSpace,
    TransactionTooLarge,
    NameTooLong,
    LinkLimit,
    SymlinkLoop,
    CrossDevice,
    Overflow,
    Cancelled,
    Unsupported,
    ReadOnly,
    Stale,
    Io,
}
pub type FsResult<T> = Result<T, FsError>;
/// An independently owned, immutable version of an execute-authorized file.
/// The supported backend pins the complete byte range without reading it.
#[derive(Clone)]
pub(crate) enum ExecutableSnapshot {
    Ramfs(ramfs::Pages),
    Ext4(Strong<crate::node::DiskExecutable>),
}

impl ExecutableSnapshot {
    pub(crate) fn ramfs(pages: ramfs::Pages) -> FsResult<Self> {
        if pages.size > isize::MAX as u64 {
            return Err(FsError::Overflow);
        }
        Ok(Self::Ramfs(pages))
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Ramfs(pages) => pages.size as usize,
            Self::Ext4(image) => image.len(),
        }
    }

    pub(crate) fn disk_backed(&self) -> bool {
        matches!(self, Self::Ext4(_))
    }

    /// Read a validated range. Ext4 can wait for I/O and fail.
    pub(crate) fn read(&self, offset: usize, dst: &mut [u8]) -> FsResult<()> {
        self.read_into(offset, ReadTarget::Slice(dst))
    }

    pub(crate) fn read_into(&self, offset: usize, dst: ReadTarget<'_>) -> FsResult<()> {
        match self {
            Self::Ramfs(pages) => {
                let length = dst.len();
                assert_eq!(pages.read_into(offset as u64, dst), length);
                Ok(())
            }
            Self::Ext4(image) => image.read(offset, dst),
        }
    }

    pub(crate) fn digest(&self) -> FsResult<[u8; 32]> {
        match self {
            Self::Ramfs(pages) => Ok(pages.digest()),
            Self::Ext4(image) => {
                let mut scratch = Allocation::new(4096, 1)?;
                gultall_core::sha256::digest_read(
                    image.len(),
                    scratch.as_mut_slice(),
                    |offset, dst| image.read(offset, ReadTarget::Slice(dst)),
                )
            }
        }
    }
}

impl From<gultall_core::Error> for FsError {
    fn from(e: gultall_core::Error) -> Self {
        match e {
            gultall_core::Error::Exhausted => Self::NoMemory,
            _ => Self::Cancelled,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Device,
    Symlink,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileTime {
    pub(crate) seconds: i64,
    pub(crate) nanos: u32,
}

impl FileTime {
    pub(crate) const fn from_seconds(seconds: i64) -> Self {
        Self { seconds, nanos: 0 }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub instance: u64,
    pub inode: u64,
    pub kind: Kind,
    pub size: u64,
    pub(crate) times: [FileTime; 3],
    pub executable_hint: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenameOptions {
    pub v2: bool,
    pub source_directory: bool,
    pub no_replace: bool,
    pub expected_source: Option<(u64, u64)>,
    pub expected_dest: Option<(u64, u64)>,
    pub preserve_dest_acl: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub inode: u64,
    pub kind: Kind,
    pub name_len: usize,
    pub next_cookie: u64,
    pub executable_hint: bool,
}
/// A staged directory result. Host continuations own the open's stream lock
/// through delivery. Dropping an undelivered result releases the reservation.
pub(crate) struct StagedEnumeration<'a> {
    pub(crate) entry: Option<DirEntry>,
    continuation: Option<(Guard<'a, Option<DirectoryStream>>, DirectoryContinuation)>,
}

impl StagedEnumeration<'_> {
    pub(crate) fn commit(self) {
        if let Some((mut stream, continuation)) = self.continuation {
            stream.as_mut().unwrap().commit(continuation);
        }
    }
}

use gultall_core::acl::{self, Acl, Defaults, Policy, Uuid};

pub(crate) enum AclChange<'a> {
    Replace(u64, Policy<'a>, bool),
    Merge(acl::Patch<'a>),
    #[cfg(not(feature = "qualification"))]
    TransferOwner {
        expected: Uuid,
        owner: Uuid,
    },
}

/// An optional explicit access policy and the rights needed by a create-open.
#[derive(Clone, Copy, Default)]
pub(crate) struct Creation<'a> {
    pub(crate) policy: Option<Policy<'a>>,
    pub(crate) open_rights: u64,
    pub(crate) stage: bool,
    pub(crate) quarantined: bool,
    pub(crate) system_owner: bool,
}

impl<'a> Creation<'a> {
    fn child(self, parent: Acl<'a>, ctx: &AccessContext, directory: bool) -> FsResult<Acl<'a>> {
        let owner = if self.system_owner {
            acl::SYSTEM
        } else {
            ctx.owner()
        };
        let acl = parent.child(owner, directory, self.policy);
        if ctx.uses_acl()
            && !acl.access.permits(
                ctx.owner() != acl::SYSTEM,
                None,
                |_| false,
                file_rights(self.open_rights),
            )
        {
            return Err(FsError::AccessDenied);
        }
        Ok(acl)
    }
}

/// Native owner/world rights projected into Unix mode. Named grants cannot
/// be represented by group bits and remain enforced by the native ACL.
fn advisory_mode(policy: Policy<'_>) -> u16 {
    let rwx = |mask: u8| u16::from((mask & 7).reverse_bits() >> 5);
    (rwx(policy.owner()) << 6) | rwx(policy.world())
}

fn file_rights(handle_rights: u64) -> u8 {
    use crate::filesystem;
    let mut rights = 0;
    if handle_rights & (filesystem::READ | filesystem::ENUMERATE) != 0 {
        rights |= acl::READ;
    }
    if handle_rights & (filesystem::WRITE | filesystem::TRUNCATE) != 0 {
        rights |= acl::WRITE;
    }
    if handle_rights & filesystem::METADATA != 0 {
        rights |= acl::METADATA;
    }
    rights
}

/// Authority carried through lookup, mutation and operations on pinned files.
/// Kernel callers may inspect boot state. Userspace callers must carry their
/// own access class even when the handle originated in a different process.
pub enum AccessContext {
    Kernel,
    User(Option<u32>),
    Authenticated(crate::login::Subject),
    Greeter,
}
#[derive(Clone, Copy)]
enum Access {
    Lookup,
    Traverse,
    Mutate,
    Read,
    Write,
    Metadata,
    Execute,
}
impl AccessContext {
    fn check(&self, place: &Place, operation: Access) -> FsResult<()> {
        self.check_namespace(place, operation)?;
        let rights = match operation {
            Access::Lookup => 0,
            Access::Traverse => acl::EXECUTE,
            Access::Mutate => acl::WRITE | acl::EXECUTE,
            Access::Read => acl::READ,
            Access::Write => acl::WRITE,
            Access::Metadata => acl::METADATA,
            Access::Execute => acl::READ | acl::EXECUTE,
        };
        self.check_rights(place, rights)
    }

    fn administers_data(&self, place: &Place) -> bool {
        matches!(self, Self::Authenticated(subject) if subject.active()
            && subject.principal.grants & crate::login::ADMINISTER_DATA != 0)
            && place.is_primary_data()
    }

    fn administers_files(&self, place: &Place) -> bool {
        self.administers_data(place)
            || (matches!(self, Self::Authenticated(subject) if subject.active()
                && subject.principal.grants & crate::login::ADMINISTER_SYSTEM != 0)
                && place.writable_data()
                && place
                    .inode()
                    .instance()
                    .volume()
                    .is_some_and(crate::filesystem::is_system_root))
    }

    fn check_rights(&self, place: &Place, mut rights: u8) -> FsResult<()> {
        if self.administers_files(place) {
            // Execution of regular files still requires an execute ACL.
            rights &= if place.kind() == Kind::File {
                acl::EXECUTE
            } else {
                0
            };
        }
        if rights == 0 || !place.has_native_acl() {
            return Ok(());
        }
        let permitted = |decision| {
            if decision {
                Ok(())
            } else {
                Err(FsError::AccessDenied)
            }
        };
        match self {
            Self::Authenticated(subject) => subject.with_tags(|tags| {
                place.with_acl_for(Some(subject), |policy| {
                    permitted(policy.access.permits(
                        policy.owner == subject.principal.uuid,
                        Some(subject.principal.uuid),
                        |uuid| tags.contains(uuid),
                        rights,
                    ))
                })
            }),
            Self::Greeter | Self::User(_) if self.uses_acl() => place.with_acl(|policy| {
                permitted(policy.access.permits(false, None, |_| false, rights))
            }),
            Self::Kernel | Self::User(_) | Self::Greeter => Ok(()),
        }
    }

    fn uses_acl(&self) -> bool {
        match self {
            Self::Authenticated(_) | Self::Greeter => true,
            Self::User(_) => crate::filesystem::production_storage(),
            Self::Kernel => false,
        }
    }

    pub(crate) fn owner(&self) -> Uuid {
        match self {
            Self::Authenticated(subject) => subject.principal.uuid,
            _ => acl::SYSTEM,
        }
    }

    fn check_namespace(&self, place: &Place, operation: Access) -> FsResult<()> {
        if let Some(session) = &place.mount().session
            && !matches!(self, Self::Kernel)
            && !matches!(self, Self::Authenticated(subject)
                if subject.active() && core::ptr::eq(&*subject.session, &**session))
        {
            return Err(FsError::AccessDenied);
        }
        let account = match self {
            Self::Kernel => return Ok(()),
            Self::User(account) => *account,
            Self::Authenticated(subject) if subject.active() => Some(subject.principal.account),
            Self::Authenticated(_) => return Err(FsError::AccessDenied),
            Self::Greeter => {
                if matches!(operation, Access::Mutate | Access::Write) {
                    return Err(FsError::AccessDenied);
                }
                None
            }
        };
        if matches!(self, Self::Authenticated(_))
            && matches!(operation, Access::Mutate | Access::Write)
            && place.is_primary_data_root()
            && !self.administers_data(place)
        {
            return Err(FsError::AccessDenied);
        }
        if matches!(operation, Access::Mutate) && place.is_primary_home_root() {
            return Err(FsError::AccessDenied);
        }
        if let FileHome::Acquired(owner) = place.file_home {
            self.check_home_owner(place, owner)?;
        }
        let mut at = Some(place);
        while let Some(node) = at {
            if matches!(place.file_home, FileHome::Historical)
                && node
                    .home_binding_owner()
                    .is_some_and(|owner| account != Some(owner))
                && !self.administers_data(place)
            {
                return Err(FsError::AccessDenied);
            }
            if node.is_primary_crash_file()
                && (matches!(operation, Access::Mutate | Access::Write)
                    || !self.administers_data(place))
            {
                return Err(FsError::AccessDenied);
            }
            if node.is_primary_audit_root() {
                return Err(FsError::AccessDenied);
            }
            if let Some(parent) = node.parent.as_deref()
                && parent.is_primary_data_root()
            {
                let name = node.name();
                if name.compare(b"state") == Cmp::Equal
                    || (name.compare(b"etc") == Cmp::Equal
                        && matches!(operation, Access::Mutate | Access::Write)
                        && !self.administers_data(place))
                {
                    return Err(FsError::AccessDenied);
                }
            }
            at = node.parent.as_deref();
        }
        Ok(())
    }

    /// A retained directory location can predate one or more ancestor moves.
    /// Its historical path does not confer authority over the directory's
    /// current contents. Open file I/O uses check() and keeps its old binding.
    fn check_path(&self, place: &Place, operation: Access) -> FsResult<()> {
        self.check(place, operation)?;
        if !matches!(self, Self::Kernel)
            && let FileHome::Acquired(owner) = place.detached_file_home()?
        {
            self.check_home_owner(place, owner)?;
        }
        Ok(())
    }

    fn check_home_owner(&self, place: &Place, owner: Option<u32>) -> FsResult<()> {
        if self.administers_data(place) {
            return Ok(());
        }
        match (self, owner) {
            (_, None) | (Self::Kernel, _) => Ok(()),
            (Self::User(Some(account)), Some(owner)) if *account == owner => Ok(()),
            (Self::Authenticated(subject), Some(owner))
                if subject.active() && subject.principal.account == owner =>
            {
                Ok(())
            }
            _ => Err(FsError::AccessDenied),
        }
    }

    fn check_name<B: Bytes + ?Sized>(&self, parent: &Place, name: &B) -> FsResult<()> {
        if matches!(self, Self::Kernel) {
            return Ok(());
        }
        if parent.is_volume_trash()
            && (!matches!(self, Self::Authenticated(subject) if subject.active())
                || !name.equals(&trash_account_name(self.owner())))
        {
            return Err(FsError::AccessDenied);
        }
        if parent.root && parent.disk_backed() && name.equals(b".trash") {
            return Err(FsError::AccessDenied);
        }
        if (parent.is_primary_data_root()
            && [b"state".as_slice(), b"home", b"etc", b"shared", b"log"]
                .iter()
                .any(|entry| name.equals(entry)))
            || (parent.is_primary_log_root()
                && (name.equals(b"runas") || name.equals(b"crashes.jsonl")))
        {
            return Err(FsError::AccessDenied);
        }
        Ok(())
    }
}

fn trash_account_name(uuid: Uuid) -> [u8; 36] {
    let mut name = [b'-'; 36];
    let mut destination = name
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 8 | 13 | 18 | 23));
    for byte in uuid {
        for digit in [byte >> 4, byte & 15] {
            *destination.next().unwrap().1 = b"0123456789abcdef"[digit as usize];
        }
    }
    name
}

/// SleepLock protects this cell; guards cannot move across continuations.
pub(crate) struct Sleeping<T> {
    lock: SleepLock,
    value: UnsafeCell<T>,
}
// SAFETY: all shared access uses the sleeping lock. Exclusive owner gets &mut T.
unsafe impl<T: Send> Sync for Sleeping<T> {}
impl<T> Sleeping<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self {
            lock: SleepLock::new(),
            value: UnsafeCell::new(value),
        }
    }
    pub(crate) fn lock(&self) -> FsResult<Guard<'_, T>> {
        Ok(Guard {
            _lock: self.lock.lock()?,
            cell: self,
        })
    }
    pub(crate) fn cleanup(&self) -> Guard<'_, T> {
        Guard {
            _lock: self.lock.cleanup(),
            cell: self,
        }
    }
    #[cfg(feature = "m38c-install-close-test")]
    pub(crate) fn has_waiters(&self) -> bool {
        self.lock.waiter_count() != 0
    }
    pub(crate) fn get_mut(&mut self) -> &mut T {
        self.value.get_mut()
    }
}
pub(crate) struct Guard<'a, T> {
    _lock: SleepGuard<'a>,
    cell: &'a Sleeping<T>,
}
impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard holds exclusive access for its entire borrow.
        unsafe { &*self.cell.value.get() }
    }
}
impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: exclusively borrowed guard owns the sleeping lock.
        unsafe { &mut *self.cell.value.get() }
    }
}

enum Name {
    Small(Allocation),
    Large(Segmented),
}
impl Name {
    fn new<B: Bytes + ?Sized>(bytes: &B) -> FsResult<Self> {
        if bytes.len() <= 4096 {
            let mut a = Allocation::new(bytes.len(), 1)?;
            bytes.read(0, a.as_mut_slice());
            Ok(Self::Small(a))
        } else {
            let mut a = Segmented::new(bytes.len())?;
            let mut at = 0;
            for segment in a.segments_mut() {
                bytes.read(at, segment);
                at += segment.len();
            }
            Ok(Self::Large(a))
        }
    }
    fn len(&self) -> usize {
        match self {
            Self::Small(a) => a.as_slice().len(),
            Self::Large(a) => a.len(),
        }
    }
    fn compare<B: Bytes + ?Sized>(&self, bytes: &B) -> Cmp {
        let common = self.len().min(bytes.len());
        let cursor = match self {
            Self::Large(a) => Some(a.cursor()),
            _ => None,
        };
        let mut left = [0; 256];
        let mut right = [0; 256];
        let mut at = 0;
        while at < common {
            let n = left.len().min(common - at);
            if let Some(c) = &cursor {
                c.read(at, &mut left[..n]);
            } else {
                self.read(at, &mut left[..n]);
            }
            bytes.read(at, &mut right[..n]);
            let order = left[..n].cmp(&right[..n]);
            if order != Cmp::Equal {
                return order;
            }
            at += n;
        }
        self.len().cmp(&bytes.len())
    }
    fn compare_name(&self, other: &Self) -> Cmp {
        match other {
            Self::Small(a) => self.compare(a.as_slice()),
            Self::Large(a) => self.compare(&a.cursor()),
        }
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        match self {
            Self::Small(a) => dst.copy_from_slice(&a.as_slice()[at..at + dst.len()]),
            Self::Large(a) => a.read(at, dst).unwrap(),
        }
    }
    fn copy<O: Output + ?Sized>(&self, dst: &mut O, offset: usize) {
        let cursor = match self {
            Self::Large(a) => Some(a.cursor()),
            _ => None,
        };
        let mut scratch = [0; 256];
        let mut at = 0;
        while at < self.len() {
            let n = scratch.len().min(self.len() - at);
            if let Some(c) = &cursor {
                c.read(at, &mut scratch[..n]);
            } else {
                self.read(at, &mut scratch[..n]);
            }
            dst.put(offset + at, &scratch[..n]);
            at += n;
        }
    }
}
pub(crate) fn name_valid<B: Bytes + ?Sized>(name: &B) -> FsResult<()> {
    if name.len() == 0
        || name.equals(b".")
        || name.equals(b"..")
        || (0..name.len()).any(|i| [0, b'/'].contains(&name.byte(i)))
    {
        Err(FsError::Invalid)
    } else {
        Ok(())
    }
}
pub(crate) struct Membership {
    id: u64,
    name: Name,
    inode: Option<Strong<Inode>>,
    attached: AtomicBool,
    cookie: AtomicU64,
}
impl Membership {
    fn inode(&self) -> &Strong<Inode> {
        self.inode.as_ref().unwrap()
    }
}
impl Retire for Membership {
    fn retire(&mut self, p: &mut Pending) {
        p.release(self.inode.take());
    }
}
enum NameEntry {
    Visible(Option<Strong<Membership>>),
    Unsupported(Name),
}

impl NameEntry {
    fn name(&self) -> &Name {
        match self {
            Self::Visible(entry) => &membership(entry).name,
            Self::Unsupported(name) => name,
        }
    }
}

struct PreparedEntry {
    name: Owned<Node<NameEntry>>,
    cookie: Owned<Node<Option<Strong<Membership>>>>,
}

impl PreparedEntry {
    fn new(entry: Strong<Membership>) -> FsResult<Self> {
        let name = Node::prepare(NameEntry::Visible(Some(entry.clone())))?;
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::cookie_link()?;
        let cookie = Node::prepare(Some(entry))?;
        Ok(Self { name, cookie })
    }
}

#[cfg(not(feature = "qualification"))]
pub(crate) struct DeviceUpdate {
    head: Option<Owned<DeviceChange>>,
    count: u64,
}

#[cfg(not(feature = "qualification"))]
struct DeviceChange {
    entry: Option<PreparedEntry>,
    next: Option<Owned<Self>>,
}

#[cfg(not(feature = "qualification"))]
impl DeviceUpdate {
    pub(crate) fn new() -> Self {
        Self {
            head: None,
            count: 0,
        }
    }

    pub(crate) fn stage(
        &mut self,
        parent: &Location,
        name: &[u8],
        device: Strong<crate::device::Device>,
    ) -> FsResult<()> {
        let inode = Inode::device(parent.inode().instance(), device)?;
        let entry = PreparedEntry::new(new_membership(name, inode)?)?;
        let count = self.count.checked_add(1).ok_or(FsError::Overflow)?;
        let mut node = Owned::new(DeviceChange {
            entry: Some(entry),
            next: None,
        })?;
        node.next = self.head.take();
        self.head = Some(node);
        self.count = count;
        Ok(())
    }
}

#[cfg(not(feature = "qualification"))]
impl Drop for DeviceUpdate {
    fn drop(&mut self) {
        while let Some(mut node) = self.head.take() {
            self.head = node.next.take();
        }
    }
}

fn membership(entry: &Option<Strong<Membership>>) -> &Membership {
    entry.as_ref().unwrap()
}

pub(crate) struct Directory {
    names: Index<NameEntry>,
    cookies: Index<Option<Strong<Membership>>>,
    next_cookie: u64,
}

impl Directory {
    pub(crate) fn new() -> Self {
        Self {
            names: Index::new(),
            cookies: Index::new(),
            next_cookie: 3,
        }
    }

    fn name<B: Bytes + ?Sized>(&self, name: &B) -> Option<&NameEntry> {
        self.names.find(|entry| {
            #[cfg(feature = "m23-tests")]
            crate::m23_tests::visit(crate::m23_tests::Work::Name);
            entry.name().compare(name).reverse()
        })
    }

    fn find<B: Bytes + ?Sized>(&self, name: &B) -> FsResult<Strong<Membership>> {
        match self.name(name) {
            Some(NameEntry::Visible(entry)) => Ok(entry.as_ref().unwrap().clone()),
            Some(NameEntry::Unsupported(_)) => Err(FsError::Unsupported),
            None => Err(FsError::NotFound),
        }
    }

    fn successor(&self, cookie: u64) -> Option<Strong<Membership>> {
        self.cookies
            .successor(|entry| {
                #[cfg(feature = "m23-tests")]
                crate::m23_tests::visit(crate::m23_tests::Work::Cookie);
                cookie.cmp(&membership(entry).cookie.load(Ordering::Relaxed))
            })
            .map(|entry| entry.as_ref().unwrap().clone())
    }

    fn next_cookie(&self) -> FsResult<u64> {
        self.next_cookie.checked_add(1).ok_or(FsError::Overflow)
    }

    fn insert_name(&mut self, name: Owned<Node<NameEntry>>) {
        self.names.insert(name, |a, b| {
            #[cfg(feature = "m23-tests")]
            crate::m23_tests::visit(crate::m23_tests::Work::Insert);
            a.name().compare_name(b.name())
        });
    }

    fn commit(&mut self, prepared: PreparedEntry, next: u64) {
        membership(&prepared.cookie.value)
            .cookie
            .store(self.next_cookie, Ordering::Relaxed);
        self.next_cookie = next;
        self.insert_name(prepared.name);
        self.cookies.insert(prepared.cookie, |a, b| {
            #[cfg(feature = "m23-tests")]
            crate::m23_tests::visit(crate::m23_tests::Work::Insert);
            membership(a)
                .cookie
                .load(Ordering::Relaxed)
                .cmp(&membership(b).cookie.load(Ordering::Relaxed))
        });
    }

    /// Import one entry into a private, unpublished index.
    pub(crate) fn stage_disk(&mut self, name: &[u8], inode: Option<Strong<Inode>>) -> FsResult<()> {
        if self.name(name).is_some() {
            return Err(FsError::Io);
        }
        if let Some(inode) = inode {
            let next = self.next_cookie()?;
            let entry = new_membership(name, inode)?;
            self.commit(PreparedEntry::new(entry)?, next);
        } else {
            self.insert_name(Node::prepare(NameEntry::Unsupported(Name::new(name)?))?);
        }
        Ok(())
    }

    fn unlink(&mut self, entry: &Membership) -> PreparedEntry {
        let cookie = entry.cookie.load(Ordering::Relaxed);
        PreparedEntry {
            name: self
                .names
                .remove(|candidate| entry.name.compare_name(candidate.name())),
            cookie: self.cookies.remove(|candidate| {
                cookie.cmp(&membership(candidate).cookie.load(Ordering::Relaxed))
            }),
        }
    }

    pub(crate) fn retire(&mut self, pending: &mut Pending) {
        self.names.drain(|mut link| {
            if let NameEntry::Visible(entry) = &mut link.value {
                pending.release(entry.take());
            }
        });
        self.cookies
            .drain(|mut link| pending.release(link.value.take()));
    }
}

fn new_membership<B: Bytes + ?Sized>(
    name: &B,
    inode: Strong<Inode>,
) -> FsResult<Strong<Membership>> {
    Ok(Strong::new(Membership {
        id: ramfs::identity()?,
        name: Name::new(name)?,
        inode: Some(inode),
        attached: AtomicBool::new(true),
        cookie: AtomicU64::new(0),
    })?)
}
/// An attached path already records its acquisition-time home. A detached
/// path needs the current owner explicitly, including when it is now public.
#[derive(Clone, Copy)]
enum FileHome {
    Historical,
    Acquired(Option<u32>),
}

pub type Location = Strong<Place>;

/// Coherent frame shared by the backend, outstanding fills and resident leaves.
pub(crate) struct MappedPage(pub(crate) Frame);

impl Retire for MappedPage {
    fn retire(&mut self, _: &mut Pending) {}
}

impl MappedPage {
    pub(crate) fn physical(&self) -> u64 {
        self.0.physical().value()
    }

    pub(crate) fn read(&self, offset: usize, dst: &mut [u8]) {
        // SAFETY: the cache owns ordinary data frames shared with userspace.
        unsafe { self.0.read_shared(offset, dst) };
    }

    pub(crate) fn write(&self, offset: usize, src: &[u8]) {
        // SAFETY: this admitted file page supports coherent raw stores.
        unsafe { self.0.write_shared(offset, src) };
    }
}

/// A pinned inode and mount with permanent admission for one mapping.
pub(crate) struct FilePages {
    location: Location,
    shared: bool,
}

impl FilePages {
    #[cfg(feature = "m39e-mapping-tests")]
    pub(crate) fn identity(&self) -> (u64, u64) {
        self.location.identity()
    }

    pub(crate) fn admit(location: &Location, ctx: &AccessContext, shared: bool) -> FsResult<Self> {
        if shared {
            location.authorize_open(ctx, crate::filesystem::READ | crate::filesystem::WRITE)?;
        } else {
            location.authorize_io(ctx, false)?;
        }
        if !location.inode().supports_file_pages() {
            return Err(FsError::Unsupported);
        }
        if shared {
            location.inode().pin_writable_mapping()?;
        }
        Ok(Self {
            location: location.clone(),
            shared,
        })
    }

    pub(crate) fn shared(&self) -> bool {
        self.shared
    }

    /// The backend can sleep. The caller must release the VM lock first.
    pub(crate) fn mapped_page(&self, offset: u64) -> FsResult<Option<Strong<MappedPage>>> {
        self.location.inode().mapped_page(offset)
    }

    pub(crate) fn sync(&self, start: u64, end: u64) -> FsResult<()> {
        self.location.inode().sync_mapping(start, end)
    }

    /// One positioned read observes the current size and bytes together.
    /// The backend can sleep. The caller must release the VM lock first.
    pub(crate) fn read_frame(&self, offset: u64, destination: &mut Frame) -> FsResult<usize> {
        self.location.inode().read_frame(offset, destination)
    }
}

impl Drop for FilePages {
    fn drop(&mut self) {
        if self.shared {
            self.location.inode().unpin_writable_mapping();
        }
    }
}
/// Path binding identity is kernel-local and never reused. It distinguishes
/// replacing a name with an identical file from continued use of the binding.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct BindingId(u64, u64);

#[cfg(not(feature = "qualification"))]
impl BindingId {
    pub(crate) fn words(self) -> [u64; 2] {
        [self.0, self.1]
    }
}

pub struct Place {
    mount: Option<Strong<Mount>>,
    entry: Option<Strong<Membership>>,
    parent: Option<Location>,
    root: bool,
    file_home: FileHome,
}
impl Place {
    fn is_primary_data(&self) -> bool {
        self.inode()
            .instance()
            .volume()
            .is_some_and(crate::filesystem::is_primary_data)
    }

    fn is_primary_data_root(&self) -> bool {
        self.root && self.is_primary_data()
    }

    pub(crate) fn is_primary_log_root(&self) -> bool {
        self.name().compare(b"log") == Cmp::Equal
            && self
                .parent
                .as_deref()
                .is_some_and(Self::is_primary_data_root)
    }

    pub(crate) fn is_primary_crash_file(&self) -> bool {
        self.name().compare(b"crashes.jsonl") == Cmp::Equal
            && self.is_primary_data()
            && self
                .parent
                .as_deref()
                .is_some_and(Self::is_primary_log_root)
    }

    /// Copy the suffix of the resolved executable's immutable membership chain.
    /// A later rename does not change the path bound to the acquired snapshot.
    pub(crate) fn crash_path(&self) -> crate::crash::Path {
        let mut path = crate::crash::Path::EMPTY;
        let mut start = path.bytes.len();
        let mut at = self;
        while let Some(parent) = at.parent.as_deref() {
            let name = at.name();
            let len = name.len();
            let count = start.min(len);
            start -= count;
            name.read(len - count, &mut path.bytes[start..start + count]);
            if start == 0 {
                path.truncated = true;
                break;
            }
            start -= 1;
            path.bytes[start] = b'/';
            at = parent;
        }
        path.len = path.bytes.len() - start;
        path.bytes.copy_within(start.., 0);
        path.bytes[path.len..].fill(0);
        path
    }

    pub(crate) fn is_primary_audit_root(&self) -> bool {
        self.name().compare(b"runas") == Cmp::Equal
            && self
                .parent
                .as_deref()
                .is_some_and(Self::is_primary_log_root)
    }

    fn is_primary_home_root(&self) -> bool {
        self.name().compare(b"home") == Cmp::Equal
            && self
                .parent
                .as_deref()
                .is_some_and(Self::is_primary_data_root)
    }

    fn home_binding_owner(&self) -> Option<u32> {
        #[cfg(not(feature = "qualification"))]
        if self
            .parent
            .as_deref()
            .is_some_and(Self::is_primary_home_root)
        {
            return self
                .inode()
                .ext4_binding()
                .ok()
                .map(|binding| binding.owner)
                .filter(|&owner| owner != 0);
        }
        None
    }

    /// Check ext4 ancestry if a retained directory has moved on the primary
    /// data mount. A caller capturing this result for a file holds the volume
    /// namespace writer so the inode's parent and authority agree.
    fn detached_file_home(&self) -> FsResult<FileHome> {
        #[cfg(not(feature = "qualification"))]
        {
            let directory = if self.inode().kind() == Kind::Directory {
                self
            } else if let Some(parent) = self.parent.as_deref() {
                parent
            } else {
                return Ok(FileHome::Historical);
            };
            let mut at = Some(directory);
            let mut detached = false;
            while let Some(node) = at {
                if node.mount().id != directory.mount().id {
                    break;
                }
                if node.is_primary_data_root() {
                    if detached {
                        let home = {
                            let index = node.inode().directory()?;
                            match index.find(b"home") {
                                Ok(entry) => entry.inode().ext4_number()?,
                                Err(FsError::NotFound) => return Ok(FileHome::Acquired(None)),
                                Err(error) => return Err(error),
                            }
                        };
                        let volume = node.inode().instance().volume().unwrap();
                        let owner =
                            volume.current_home_owner(directory.inode().ext4_number()?, home)?;
                        return Ok(FileHome::Acquired(owner));
                    }
                    break;
                }
                detached |= !node.attached();
                at = node.parent.as_deref();
            }
        }
        Ok(FileHome::Historical)
    }

    /// Finish acquisition before exposing the open file description. Rename
    /// replaces the leaf membership, so a leaf detached before this point
    /// cannot be acquired through this lookup. An ancestor move retains the
    /// leaf and requires capturing its current home instead.
    pub(crate) fn acquire_file(ctx: &AccessContext, loc: Location) -> FsResult<Location> {
        let Some(volume) = loc.inode().instance().volume().filter(|v| {
            loc.inode().kind() != Kind::Directory && crate::filesystem::is_primary_data(v)
        }) else {
            return Ok(loc);
        };
        let writer = volume.namespace_lock()?;
        if !loc.attached() {
            return Err(FsError::NotFound);
        }
        if let FileHome::Acquired(owner) = loc.detached_file_home()? {
            ctx.check_home_owner(&loc, owner)?;
            return Ok(Strong::new(Self {
                mount: loc.mount.clone(),
                entry: loc.entry.clone(),
                parent: loc.parent.clone(),
                root: loc.root,
                file_home: FileHome::Acquired(owner),
            })?);
        }
        drop(writer);
        Ok(loc)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn native_acl_owner(&self) -> FsResult<Option<gultall_core::acl::Uuid>> {
        let inode = self.inode();
        let volume = inode.instance().volume().ok_or(FsError::Unsupported)?;
        volume
            .native_acl(inode.ext4_number()?)?
            .map(|bytes| {
                gultall_core::acl::Acl::decode(bytes.as_slice(), inode.kind() == Kind::Directory)
                    .map(|acl| acl.owner)
                    .map_err(|_| FsError::Io)
            })
            .transpose()
    }

    pub(crate) fn is_login_home(
        &self,
        account: u32,
        uuid: gultall_core::acl::Uuid,
        expected: &gultall_core::account::Home,
    ) -> FsResult<bool> {
        #[cfg(not(feature = "qualification"))]
        if self.home_binding_owner() == Some(account) {
            return Ok(self.inode().kind() == Kind::Directory
                && self.inode().ext4_binding().is_ok_and(|binding| {
                    binding.permissions == 0o700
                        && binding.number == expected.inode
                        && binding.generation == expected.generation
                })
                && self.native_acl_owner()? == Some(uuid));
        }
        let _ = (account, uuid, expected);
        Ok(false)
    }

    fn mount(&self) -> &Strong<Mount> {
        self.mount.as_ref().unwrap()
    }
    fn entry(&self) -> &Strong<Membership> {
        self.entry.as_ref().unwrap()
    }
    fn inode(&self) -> &Strong<Inode> {
        self.entry().inode()
    }
    pub(crate) fn identity(&self) -> (u64, u64) {
        let inode = self.inode();
        (inode.instance().id, inode.identity())
    }
    pub(crate) fn witness_instance(&self) -> FsResult<&Strong<Instance>> {
        let instance = self.inode().instance();
        if instance.host_session().is_some() {
            return Err(FsError::Unsupported);
        }
        Ok(instance)
    }
    pub(crate) fn device(&self) -> FsResult<Option<Strong<crate::device::Device>>> {
        self.inode().device_ref()
    }
    /// I/O through this location can park on disk completion. The caller
    /// must stage it without a process VM guard, independent of write policy.
    pub(crate) fn disk_backed(&self) -> bool {
        self.disk_block_bytes().is_some()
    }
    /// Native ext4 block geometry for private file I/O staging.
    pub(crate) fn disk_block_bytes(&self) -> Option<usize> {
        self.inode()
            .instance()
            .volume()
            .map(|volume| volume.block_bytes)
    }
    /// Maximum single-request transfer size for confined local volume servers.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn local_transfer_bytes(&self) -> Option<usize> {
        self.host()
            .and_then(|(session, _)| session.local().map(|_| crate::fuse::LOCAL_TRANSFER))
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn read_local(
        &self,
        ctx: &AccessContext,
        offset: u64,
        dst: &mut crate::heap::Segmented,
        len: usize,
    ) -> FsResult<usize> {
        self.admit_read(ctx)?;
        let Some((session, node)) = self.host() else {
            return Err(FsError::Unsupported);
        };
        session.read_segmented(node.id(), offset, dst, len)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn write_local(
        &self,
        ctx: &AccessContext,
        offset: Option<u64>,
        src: &crate::heap::Segmented,
        len: usize,
    ) -> FsResult<usize> {
        ctx.check(self, Access::Write)?;
        let Some((session, node)) = self.host() else {
            return Err(FsError::Unsupported);
        };
        let _revision = self.inode().instance().revision.change();
        session.local_write_segmented(node.id(), offset, src, len)
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn storage_instance(&self) -> &Instance {
        self.inode().instance()
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn install_binding(&self) -> FsResult<&crate::ext4::Inode> {
        self.inode().ext4_binding()
    }

    /// Verify the protected regular-file layout used for account and runas state.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn protected_state_file(&self) -> FsResult<u64> {
        let inode = self.install_binding()?;
        if inode.file_type != 1
            || inode.owner != 0
            || inode.permissions != 0o600
            || self.native_acl_owner()? != Some(acl::SYSTEM)
        {
            return Err(FsError::AccessDenied);
        }
        self.with_acl(|policy| {
            if policy.access.world() != 0 || policy.access.rules().len() != 0 {
                return Err(FsError::AccessDenied);
            }
            Ok(())
        })?;
        Ok(self.inode().metadata()?.size)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn install_link_target(&self) -> FsResult<Allocation> {
        self.inode().link_target()
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn mount_id(&self) -> u64 {
        self.mount().id
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn allocated_bytes(&self) -> FsResult<Option<u64>> {
        self.inode().allocated_bytes()
    }

    /// The scoped audit service calls this after validating the protected
    /// file and its geometry. No general reserve authority is exported.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn reserve_audit_prefix(&self, size: u64) -> FsResult<()> {
        let instance = self.inode().instance();
        let volume = instance.volume().ok_or(FsError::Unsupported)?;
        let _revision = instance.revision.change();
        volume.reserve_prefix(self.install_binding()?, size)
    }

    /// These operations may wait for host completion outside the VM guard.
    pub(crate) fn external_io(&self) -> bool {
        self.disk_backed() || self.host().is_some()
    }
    fn host(&self) -> Option<(&Strong<Session>, &RemoteNode)> {
        self.inode().remote_node()
    }
    pub(crate) fn read_only(&self) -> bool {
        self.inode().instance().read_only()
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn on_read_only_system(&self) -> bool {
        let instance = self.inode().instance();
        !instance.writable_data()
            && instance
                .volume()
                .is_some_and(crate::filesystem::is_system_root)
    }
    pub(crate) fn writable_data(&self) -> bool {
        self.inode().instance().writable_data()
    }
    pub(crate) fn supports_append(&self) -> bool {
        #[cfg(not(feature = "qualification"))]
        if let Some((session, _)) = self.host() {
            return session.local().is_some();
        }
        matches!(
            self.inode().instance().backend,
            Backend::Ramfs | Backend::Ext4(_)
        )
    }
    pub fn attached(&self) -> bool {
        self.entry().attached.load(Ordering::Acquire)
    }
    pub fn same(&self, other: &Self) -> bool {
        self.mount().id == other.mount().id && self.entry().id == other.entry().id
    }

    pub(crate) fn binding_id(&self) -> FsResult<BindingId> {
        if self.host().is_some() {
            // Foreign servers can change names independently of our VFS
            // locks. Locally synthesized remote memberships are not stable.
            return Err(FsError::Unsupported);
        }
        Ok(BindingId(self.mount().id, self.entry().id))
    }

    /// Whether this caller can change the bytes or make them writable by
    /// changing the native ACL. A backend error is not a protection decision.
    pub(crate) fn protect_executable(&self, caller: &AccessContext) -> FsResult<()> {
        if !self.writable_data() {
            return Ok(());
        }
        // An existing descriptor can retain a home binding from before an
        // ancestor move. Deny current byte rights even if this path would deny
        // a fresh writable open.
        match caller.check_rights(self, acl::WRITE) {
            Ok(()) => Err(FsError::AccessDenied),
            Err(FsError::AccessDenied) if self.may_change(caller, Access::Write)? => {
                Err(FsError::AccessDenied)
            }
            Err(FsError::AccessDenied) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Check a service route against all ordinary principals rather than the
    /// rights of bootstrap init, which intentionally bypasses native ACLs.
    pub(crate) fn protect_service_place(
        &self,
        authorized_owner: impl FnOnce(Uuid) -> bool,
    ) -> FsResult<()> {
        let volume = self
            .inode()
            .instance()
            .volume()
            .ok_or(FsError::AccessDenied)?;
        let system = crate::filesystem::is_system_root(volume);
        #[cfg(feature = "disk-fixtures")]
        if crate::filesystem::is_fixture_root(volume) {
            return Ok(());
        }
        if system && !self.writable_data() {
            return Ok(());
        }
        if !(system || crate::filesystem::is_primary_data(volume)) {
            return Err(FsError::AccessDenied);
        }
        let owner = self.with_acl(|policy| {
            if policy.access.world() & acl::WRITE == 0
                && policy
                    .access
                    .rules()
                    .all(|rule| rule.allow & acl::WRITE == 0)
            {
                Ok(policy.owner)
            } else {
                Err(FsError::AccessDenied)
            }
        })?;
        if owner == acl::SYSTEM || authorized_owner(owner) {
            Ok(())
        } else {
            Err(FsError::AccessDenied)
        }
    }

    /// Test the source entry of a remove or rename. Authorization to change an
    /// ancestor is checked independently, including ancestors of symlinks.
    pub(crate) fn protect_binding(&self, caller: &AccessContext, entry: &Place) -> FsResult<()> {
        if !self.may_change(caller, Access::Mutate)? {
            return Ok(());
        }
        let name = entry.name();
        let name_check = match name {
            Name::Small(bytes) => caller.check_name(self, bytes.as_slice()),
            Name::Large(bytes) => caller.check_name(self, &bytes.cursor()),
        };
        match name_check.and_then(|()| self.check_sticky(caller, entry.inode())) {
            Ok(()) => Err(FsError::AccessDenied),
            Err(FsError::AccessDenied) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn may_change(&self, caller: &AccessContext, operation: Access) -> FsResult<bool> {
        if !self.writable_data() {
            return Ok(false);
        }
        match caller.check_path(self, operation) {
            Ok(()) => return Ok(true),
            Err(FsError::AccessDenied) => (),
            Err(error) => return Err(error),
        }
        if !self.has_native_acl() {
            return Ok(false);
        }
        // ACL editing requires the same namespace and current home checks as
        // edit_acl, and is independent of the file's current byte rights.
        let edit = caller.check_namespace(self, Access::Write).and_then(|()| {
            if let FileHome::Acquired(owner) = self.detached_file_home()? {
                caller.check_home_owner(self, owner)?;
            }
            Ok(())
        });
        match edit {
            Ok(()) => self.with_acl(|acl| Ok(acl.owner == caller.owner())),
            Err(FsError::AccessDenied) => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub(crate) fn root_child_named(&self, name: &[u8]) -> bool {
        self.parent
            .as_ref()
            .is_some_and(|parent| parent.is_namespace_root())
            && self.name().compare(name) == Cmp::Equal
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn is_mnt_child(&self) -> bool {
        self.parent
            .as_ref()
            .is_some_and(|parent| parent.root_child_named(b"mnt"))
    }

    pub(crate) fn is_namespace_root(&self) -> bool {
        self.parent.is_none()
    }

    pub(crate) fn reserved_storage_cover(&self) -> bool {
        self.root_child_named(b"bin")
            || self.sticky()
            || self.is_primary_home_root()
            || self
                .parent
                .as_deref()
                .is_some_and(Self::is_primary_home_root)
            || self.parent.as_deref().is_some_and(Self::is_volume_trash)
            || (self.name().compare(b"host") == Cmp::Equal
                && self
                    .parent
                    .as_ref()
                    .is_some_and(|parent| parent.root_child_named(b"mnt")))
    }
    fn name(&self) -> &Name {
        if self.root
            && let Some(covered) = &self.mount().covered
        {
            &covered.entry().name
        } else {
            &self.entry().name
        }
    }
}
impl Place {
    #[cfg(feature = "m44c-io-trace")]
    pub(crate) fn trace_name_is(&self, expected: &[u8]) -> bool {
        self.name().compare(expected) == Cmp::Equal
    }

    pub(crate) fn kind(&self) -> Kind {
        self.inode().kind()
    }

    pub(crate) fn enter(&self, ctx: &AccessContext) -> FsResult<()> {
        if self.kind() != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        ctx.check_path(self, Access::Traverse)
    }

    pub(crate) fn authorize_io(&self, ctx: &AccessContext, write: bool) -> FsResult<()> {
        ctx.check(self, if write { Access::Write } else { Access::Read })
    }

    pub(crate) fn read_link(&self, ctx: &AccessContext) -> FsResult<Allocation> {
        if self.kind() != Kind::Symlink {
            return Err(FsError::Invalid);
        }
        ctx.check_path(self, Access::Read)?;
        self.inode().link_target()
    }

    pub(crate) fn authorize_open(&self, ctx: &AccessContext, handle_rights: u64) -> FsResult<()> {
        let rights = file_rights(handle_rights);
        // The acquisition has already checked the pathname and durable home.
        ctx.check_namespace(
            self,
            if rights & acl::WRITE == 0 {
                Access::Lookup
            } else {
                Access::Write
            },
        )?;
        ctx.check_rights(self, rights)
    }

    /// Check current VFS policy without opening the entry or pinning a grant.
    pub(crate) fn check_path_access(&self, ctx: &AccessContext, mask: u8) -> FsResult<()> {
        let namespace_access = if mask & acl::WRITE != 0 {
            Access::Write
        } else {
            Access::Lookup
        };
        ctx.check_namespace(self, namespace_access)?;
        ctx.check_rights(self, mask)?;
        if mask & acl::WRITE != 0 && !self.writable_data() {
            return Err(FsError::ReadOnly);
        }
        Ok(())
    }

    fn has_native_acl(&self) -> bool {
        matches!(
            self.inode().instance().backend,
            Backend::Ramfs | Backend::Ext4(_)
        )
    }

    fn linux_mode(&self) -> Option<u16> {
        self.inode().linux_identity().map(|(_, mode)| mode)
    }

    fn linux_owner(&self, subject: Option<&crate::login::Subject>) -> Option<Uuid> {
        let subject = subject.filter(|subject| {
            subject.active()
                && subject.principal.account >= gultall_core::account::FIRST_ORDINARY_ID
        })?;
        let (owner, _) = self.inode().linux_identity()?;
        (owner == subject.principal.account).then_some(subject.principal.uuid)
    }

    fn sticky(&self) -> bool {
        (self.root_child_named(b"tmp") || self.root_child_named(b"mnt"))
            || (self.name().compare(b"shared") == Cmp::Equal
                && self
                    .parent
                    .as_deref()
                    .is_some_and(Self::is_primary_data_root))
            || self.is_volume_trash()
            || self.linux_mode().is_some_and(|mode| mode & 0o1000 != 0)
    }

    fn is_volume_trash(&self) -> bool {
        #[cfg(not(feature = "qualification"))]
        if self.kind() == Kind::Directory
            && self.name().compare(b".trash") == Cmp::Equal
            && self.parent.as_deref().is_some_and(|parent| parent.root)
        {
            return self
                .inode()
                .ext4_binding()
                .is_ok_and(|inode| inode.permissions & 0o1000 != 0);
        }
        false
    }

    fn with_acl<T>(&self, apply: impl FnOnce(Acl<'_>) -> FsResult<T>) -> FsResult<T> {
        self.with_acl_for(None, apply)
    }

    fn with_acl_for<T>(
        &self,
        subject: Option<&crate::login::Subject>,
        apply: impl FnOnce(Acl<'_>) -> FsResult<T>,
    ) -> FsResult<T> {
        self.inode().with_acl(|acl| {
            if let Some(acl) = acl {
                return apply(acl);
            }
            let directory = self.kind() == Kind::Directory;
            let access = if let Some(mode) = self.linux_mode() {
                // A matching signed-in account may use the Linux owner bits.
                let rights = |bits: u16| {
                    let bits = bits as u8;
                    acl::METADATA | ((bits & 4) >> 2) | (bits & 2) | ((bits & 1) << 2)
                };
                Policy::basic(rights(mode >> 6), rights(mode)).unwrap()
            } else if self.sticky() && !self.is_volume_trash() {
                Policy::basic(acl::ALL, acl::ALL).unwrap()
            } else if directory {
                Policy::basic(acl::ALL, acl::READ | acl::EXECUTE | acl::METADATA).unwrap()
            } else {
                Policy::DEFAULT_FILE
            };
            apply(Acl {
                owner: self.linux_owner(subject).unwrap_or(acl::SYSTEM),
                access,
                defaults: directory.then_some(Defaults::BUILTIN),
            })
        })
    }

    pub(crate) fn inspect_acl(
        &self,
        ctx: &AccessContext,
        handle_metadata: Option<bool>,
        typed: bool,
        output: &mut [u8],
    ) -> FsResult<usize> {
        let encode = |acl: Acl<'_>, output: &mut [u8]| {
            if !typed && acl.has_users() {
                return Err(FsError::Overflow);
            }
            acl.encode(output).map_err(|_| FsError::Range)
        };
        ctx.check_path(self, Access::Lookup)?;
        if let AccessContext::Authenticated(subject) = ctx {
            if ctx.administers_files(self) {
                return self.with_acl(|acl| {
                    if acl.owner != subject.principal.uuid && handle_metadata == Some(false) {
                        Err(FsError::AccessDenied)
                    } else {
                        encode(acl, output)
                    }
                });
            }
            return subject.with_tags(|tags| {
                self.with_acl(|acl| {
                    if acl.owner != subject.principal.uuid
                        && (handle_metadata == Some(false)
                            || !acl.access.permits(
                                false,
                                Some(subject.principal.uuid),
                                |uuid| tags.contains(uuid),
                                acl::METADATA,
                            ))
                    {
                        Err(FsError::AccessDenied)
                    } else {
                        encode(acl, output)
                    }
                })
            });
        }
        if handle_metadata == Some(false) {
            return Err(FsError::AccessDenied);
        }
        ctx.check_rights(self, acl::METADATA)?;
        self.with_acl(|acl| encode(acl, output))
    }

    pub(crate) fn edit_acl(&self, ctx: &AccessContext, change: AclChange<'_>) -> FsResult<()> {
        if !self.has_native_acl() {
            return Err(FsError::Unsupported);
        }
        if !self.writable_data() {
            return Err(FsError::ReadOnly);
        }
        #[cfg(not(feature = "qualification"))]
        let transfer_owner = matches!(change, AclChange::TransferOwner { .. });
        #[cfg(not(feature = "qualification"))]
        if self.root && transfer_owner {
            return Err(FsError::AccessDenied);
        }
        let _writer = match self.inode().instance().volume() {
            Some(volume) => volume.namespace_lock()?,
            None => None,
        };
        #[cfg(not(feature = "qualification"))]
        let _parent = if transfer_owner && !self.disk_backed() {
            self.parent
                .as_ref()
                .map(|parent| parent.inode().directory())
                .transpose()?
        } else {
            None
        };
        let _directory = if self.kind() == Kind::Directory && !self.disk_backed() {
            Some(self.inode().directory()?)
        } else {
            None
        };
        // Published ramfs files serialize the entire read/modify/write.
        // Directories use their existing mutation lock and ext4 uses the volume writer.
        let _file = if self.kind() != Kind::Directory && !self.disk_backed() {
            Some(self.inode().data.lock()?)
        } else {
            None
        };
        if !self.attached() {
            return Err(FsError::NotFound);
        }
        #[cfg(not(feature = "qualification"))]
        if transfer_owner {
            // The displayed path may have moved with a directory while its
            // own membership stayed attached. Require the retained route
            // so the writer checks authority on the current namespace.
            let mut parent = self.parent.as_deref();
            while let Some(directory) = parent {
                if !directory.attached() {
                    return Err(FsError::NotFound);
                }
                parent = directory.parent.as_deref();
            }
            if self.reserved_storage_cover() || self.is_volume_trash() {
                return Err(FsError::AccessDenied);
            }
        }
        // Check protected namespaces without requiring the owner's byte rights.
        ctx.check_namespace(self, Access::Write)?;
        if let FileHome::Acquired(owner) = self.detached_file_home()? {
            ctx.check_home_owner(self, owner)?;
        }
        let mut encoded = Allocation::new(crate::ext4::Volume::MAX_ACL_BYTES, 1)?;
        let mut rules = if matches!(change, AclChange::Merge(_)) {
            Some(Allocation::new(crate::ext4::Volume::MAX_ACL_BYTES, 1)?)
        } else {
            None
        };
        let length = self.with_acl(|acl| {
            if !matches!(ctx, AccessContext::Kernel)
                && !ctx.administers_files(self)
                && !matches!(ctx, AccessContext::Authenticated(subject) if subject.active() && acl.owner == subject.principal.uuid)
            {
                return Err(FsError::AccessDenied);
            }
            let acl = match change {
                #[cfg(not(feature = "qualification"))]
                AclChange::TransferOwner { expected, owner } => {
                    if acl.owner != expected {
                        return Err(FsError::Stale);
                    }
                    Acl { owner, ..acl }
                }
                AclChange::Merge(patch) => Acl {
                    access: patch
                        .merge(acl.access, rules.as_mut().unwrap().as_mut_slice())
                        .map_err(|_| FsError::NoSpace)?,
                    ..acl
                },
                AclChange::Replace(2, policy, typed) => {
                    if !typed && acl.access.has_users() {
                        return Err(FsError::Overflow);
                    }
                    Acl { access: policy, ..acl }
                }
                AclChange::Replace(select @ (3 | 4), policy, typed) => {
                    let defaults = acl.defaults.ok_or(FsError::NotDirectory)?;
                    let previous = if select == 3 { defaults.file } else { defaults.directory };
                    if !typed && previous.has_users() {
                        return Err(FsError::Overflow);
                    }
                    let defaults = if select == 3 {
                        Defaults {
                            file: policy,
                            ..defaults
                        }
                    } else {
                        Defaults {
                            directory: policy,
                            ..defaults
                        }
                    };
                    Acl {
                        defaults: Some(defaults),
                        ..acl
                    }
                }
                _ => return Err(FsError::Invalid),
            };
            acl.encode(encoded.as_mut_slice())
                .map_err(|_| FsError::NoSpace)
        })?;
        let chosen = Acl::decode(
            &encoded.as_slice()[..length],
            self.kind() == Kind::Directory,
        )
        .map_err(|_| FsError::Io)?;
        let _revision = self.inode().instance().revision.change();
        self.inode().set_acl(chosen)
    }

    pub(crate) fn quarantined(&self, ctx: &AccessContext) -> FsResult<bool> {
        ctx.check_path(self, Access::Lookup)?;
        if let AccessContext::Authenticated(subject) = ctx
            && !ctx.administers_files(self)
        {
            subject.with_tags(|tags| {
                self.with_acl(|acl| {
                    if acl.owner != subject.principal.uuid
                        && !acl.access.permits(
                            false,
                            Some(subject.principal.uuid),
                            |uuid| tags.contains(uuid),
                            acl::METADATA,
                        )
                    {
                        Err(FsError::AccessDenied)
                    } else {
                        Ok(())
                    }
                })
            })?;
        } else {
            ctx.check_rights(self, acl::METADATA)?;
        }
        self.inode().quarantined()
    }

    pub(crate) fn set_quarantine(&self, ctx: &AccessContext, marked: bool) -> FsResult<()> {
        let Some(volume) = self.inode().instance().volume() else {
            return Err(FsError::Unsupported);
        };
        if !self.writable_data() {
            return Err(FsError::ReadOnly);
        }
        let _writer = volume.namespace_lock()?;
        if !self.attached() {
            return Err(FsError::NotFound);
        }
        // Check protected namespaces without requiring the owner's byte rights.
        ctx.check_namespace(self, Access::Write)?;
        if let FileHome::Acquired(owner) = self.detached_file_home()? {
            ctx.check_home_owner(self, owner)?;
        }
        self.with_acl(|acl| {
            if !matches!(ctx, AccessContext::Kernel)
                && !ctx.administers_files(self)
                && !matches!(ctx, AccessContext::Authenticated(subject) if subject.active() && acl.owner == subject.principal.uuid)
            {
                return Err(FsError::AccessDenied);
            }
            Ok(())
        })?;
        let _revision = self.inode().instance().revision.change();
        self.inode().set_quarantine(marked)
    }

    fn check_sticky(&self, ctx: &AccessContext, selected: &Inode) -> FsResult<()> {
        if !self.sticky() || !ctx.uses_acl() || ctx.administers_data(self) {
            return Ok(());
        }
        // Unscoped creation records the system owner. Sticky ownership
        // requires the caller's authenticated UUID.
        let AccessContext::Authenticated(subject) = ctx else {
            return Err(FsError::AccessDenied);
        };
        if self.with_acl_for(Some(subject), |acl| Ok(acl.owner))? == subject.principal.uuid {
            return Ok(());
        }
        selected.with_acl(|acl| {
            let owns = if let Some(acl) = acl {
                acl.owner == subject.principal.uuid
            } else {
                subject.active()
                    && subject.principal.account >= gultall_core::account::FIRST_ORDINARY_ID
                    && selected
                        .linux_identity()
                        .is_some_and(|(owner, _)| owner == subject.principal.account)
            };
            if owns {
                Ok(())
            } else {
                Err(FsError::AccessDenied)
            }
        })
    }

    /// Admit a metadata operation on a pinned inode using current caller
    /// authority and the handle's acquired home binding. The syscall must
    /// separately check handle rights. Admission may sleep for ACL I/O.
    pub(crate) fn authorize_metadata(&self, ctx: &AccessContext) -> FsResult<()> {
        ctx.check(self, Access::Metadata)
    }

    pub(crate) fn content_revision(&self, ctx: &AccessContext) -> FsResult<[u64; 3]> {
        self.authorize_metadata(ctx)?;
        let inode = self.inode();
        Ok([
            inode.instance().id,
            inode.identity(),
            inode.content_revision()?,
        ])
    }

    /// Report the native ACL's owner and world bits as advisory Unix mode
    /// bits. Tags have no Unix group equivalent and remain enforced by VFS.
    pub(crate) fn advisory_permissions(&self, ctx: &AccessContext) -> FsResult<u64> {
        self.authorize_metadata(ctx)?;
        if !self.has_native_acl() {
            return Ok(0);
        }
        self.with_acl(|acl| Ok(u64::from(advisory_mode(acl.access))))
    }

    /// Update a pinned inode's times under native namespace and ACL policy.
    /// Explicit times require ownership, while setting both to now also
    /// admits a caller with the existing write authority.
    pub(crate) fn set_times(
        &self,
        ctx: &AccessContext,
        access: Option<FileTime>,
        modification: Option<FileTime>,
        write_suffices: bool,
    ) -> FsResult<()> {
        ctx.check(self, Access::Lookup)?;
        if access.is_none() && modification.is_none() {
            return Ok(());
        }
        if !self.writable_data() {
            return Err(FsError::ReadOnly);
        }
        let volume = self.inode().instance().volume();
        let _writer = volume.map(|volume| volume.namespace_lock()).transpose()?;
        let _local_writer = if matches!(self.inode().instance().backend, Backend::Ramfs) {
            Some(self.inode().data.lock()?)
        } else {
            None
        };
        ctx.check_namespace(self, Access::Write)?;
        if self.has_native_acl() && ctx.uses_acl() && !ctx.administers_files(self) {
            let owns = if let AccessContext::Authenticated(subject) = ctx {
                self.with_acl(|acl| Ok(acl.owner == subject.principal.uuid))?
            } else {
                false
            };
            if !owns {
                if !write_suffices {
                    return Err(FsError::AccessDenied);
                }
                ctx.check_rights(self, acl::WRITE)?;
            }
        }
        let _revision = self.inode().instance().revision.change();
        self.inode().set_times(access, modification)
    }

    /// Subscribe to changes on this retained native or confined local directory.
    /// Only opens granted enumeration use this operation. No VFS lock spans the wait.
    pub(crate) fn watch_directory(
        &self,
        ctx: &AccessContext,
        caller: &crate::task::Task,
        observer: &DirectoryObserver,
        since: u64,
    ) -> FsResult<u64> {
        self.watchable_directory()?;
        ctx.check_path(self, Access::Read)?;
        let generation = if let Some((session, _)) = self.host() {
            session.watch_directory(caller, observer, since)?
        } else {
            self.inode().watch_directory(caller, observer, since)?
        };
        ctx.check_path(self, Access::Read)?;
        Ok(generation)
    }

    pub(crate) fn cancel_directory_watch(&self, observer: &DirectoryObserver) -> FsResult<()> {
        self.watchable_directory()?;
        if let Some((session, _)) = self.host() {
            session.cancel_directory_watch(observer);
        } else {
            self.inode().cancel_directory_watch(observer);
        }
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn notify_directory_change(&self) {
        self.inode().notify_directory_change();
    }

    fn watchable_directory(&self) -> FsResult<()> {
        if self.inode().kind() != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        if let Some((session, _)) = self.host()
            && !session.supports_directory_watch()
        {
            return Err(FsError::Unsupported);
        }
        Ok(())
    }

    /// Retained-resource operations remain usable after unlink or namespace
    /// teardown. In-flight callers own a Strong reference for the whole call.
    pub fn metadata(&self, ctx: &AccessContext) -> FsResult<Metadata> {
        self.authorize_metadata(ctx)?;
        self.inode().metadata()
    }
    fn admit_read(&self, ctx: &AccessContext) -> FsResult<()> {
        #[cfg(feature = "m33-tests")]
        crate::m33_tests::read_checkpoint(crate::m33_tests::BEFORE_ADMISSION);
        ctx.check(self, Access::Read)?;
        #[cfg(feature = "m33-tests")]
        crate::m33_tests::read_checkpoint(crate::m33_tests::AFTER_ADMISSION);
        Ok(())
    }

    pub fn read(&self, ctx: &AccessContext, offset: u64, dst: &mut [u8]) -> FsResult<usize> {
        self.admit_read(ctx)?;
        self.inode().read(offset, dst)
    }

    pub(crate) fn is_ram_file(&self) -> bool {
        self.kind() == Kind::File && matches!(self.inode().instance().backend, Backend::Ramfs)
    }

    pub(crate) fn read_ram(
        &self,
        ctx: &AccessContext,
        offset: u64,
        dst: &crate::memory::ResidentIo<'_>,
    ) -> FsResult<usize> {
        self.admit_read(ctx)?;
        self.inode().read_ram(offset, dst)
    }

    pub(crate) fn write_ram(
        &self,
        ctx: &AccessContext,
        offset: Option<u64>,
        src: &crate::memory::ResidentIo<'_>,
    ) -> FsResult<usize> {
        ctx.check(self, Access::Write)?;
        let _revision = self.inode().instance().revision.change();
        self.inode().write_ram(offset, src)
    }
    /// Read a complete private data snapshot through the retained inode's
    /// backend without applying executable launch policy.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn data_snapshot(&self, ctx: &AccessContext) -> FsResult<crate::heap::Segmented> {
        ctx.check(self, Access::Read)?;
        self.inode().snapshot()
    }

    /// Ask the retained inode's backend for a version after checking execute
    /// authority. Only explicit refusal permits eager staging instead.
    #[cfg(feature = "qualification")]
    pub(crate) fn executable_snapshot(
        &self,
        ctx: &AccessContext,
    ) -> FsResult<Option<ExecutableSnapshot>> {
        ctx.check(self, Access::Execute)?;
        self.inode().executable_snapshot()
    }

    /// Copy a complete private executable image through the retained inode's
    /// backend after checking execute authority and launch eligibility.
    /// Virtio-fs does not synchronize this copy with host writers.
    pub fn snapshot(&self, ctx: &AccessContext) -> FsResult<crate::heap::Segmented> {
        ctx.check(self, Access::Execute)?;
        self.inode().stage_executable()
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn stage_executable_for_action(
        &self,
        ctx: &AccessContext,
        directory: Option<&Location>,
    ) -> FsResult<crate::heap::Segmented> {
        ctx.check(self, Access::Execute)?;
        self.inode()
            .stage_executable_for_action(directory.map(|loc| &**loc.inode()))
    }

    /// Acquire this location's executable image (lazy snapshot or eager copy)
    /// after checking execute authority and launch eligibility.
    pub(crate) fn accept_executable(
        &self,
        ctx: &AccessContext,
    ) -> FsResult<Result<ExecutableSnapshot, crate::heap::Segmented>> {
        ctx.check(self, Access::Execute)?;
        self.inode().accept_executable()
    }

    /// Acquire the executable image and apply quarantine to the retained
    /// script and directory at one common launch acceptance point.
    pub(crate) fn accept_executable_with(
        &self,
        ctx: &AccessContext,
        script: Option<&Location>,
        directory: Option<&Location>,
    ) -> FsResult<Result<ExecutableSnapshot, crate::heap::Segmented>> {
        ctx.check(self, Access::Execute)?;
        self.inode().accept_executable_with(
            script.map(|loc| &**loc.inode()),
            directory.map(|loc| &**loc.inode()),
        )
    }
    pub fn write(&self, ctx: &AccessContext, offset: u64, src: &[u8]) -> FsResult<usize> {
        ctx.check(self, Access::Write)?;
        let _revision = self.inode().instance().revision.change();
        self.inode().write(offset, src)
    }
    pub(crate) fn write_disk(
        &self,
        ctx: &AccessContext,
        offset: Option<u64>,
        slices: &[&[u8]],
        buffered: bool,
    ) -> FsResult<usize> {
        ctx.check(self, Access::Write)?;
        let inode = self.inode();
        let instance = inode.instance();
        let volume = instance.volume().ok_or(FsError::Unsupported)?;
        let inode = inode.ext4_binding()?;
        if inode.file_type != 1 {
            return Err(FsError::IsDirectory);
        }
        let _revision = instance.revision.change();
        volume.write_vectored(inode, offset, slices, buffered)
    }

    pub(crate) fn fsync(&self) -> FsResult<()> {
        let inode = self.inode();
        if !matches!(inode.kind(), Kind::File | Kind::Directory) {
            return Err(FsError::Unsupported);
        }
        let instance = inode.instance();
        if let Some(volume) = instance.volume() {
            volume.fsync()
        } else if instance.host_session().is_some() {
            Err(FsError::Unsupported)
        } else {
            Ok(())
        }
    }
    pub(crate) fn append(&self, ctx: &AccessContext, src: &[u8]) -> FsResult<usize> {
        ctx.check(self, Access::Write)?;
        let _revision = self.inode().instance().revision.change();
        self.inode().append(src)
    }
    pub fn truncate(&self, ctx: &AccessContext, size: u64) -> FsResult<()> {
        ctx.check(self, Access::Write)?;
        let _revision = self.inode().instance().revision.change();
        self.inode().truncate(size)
    }
}
impl Retire for Place {
    fn retire(&mut self, p: &mut Pending) {
        p.release(self.mount.take());
        p.release(self.entry.take());
        p.release(self.parent.take());
    }
}
pub(crate) struct Mount {
    id: u64,
    root: Option<Strong<Membership>>,
    covered: Option<Location>,
    session: Option<Strong<crate::login::Session>>,
    #[cfg_attr(feature = "qualification", allow(dead_code))]
    transient_cover: bool,
}
impl Retire for Mount {
    fn retire(&mut self, p: &mut Pending) {
        p.release(self.root.take());
        p.release(self.covered.take());
        p.release(self.session.take());
    }
}
struct MountLink {
    mount: Option<Strong<Mount>>,
    next: Option<Owned<MountLink>>,
}
struct Topology {
    head: Option<Owned<MountLink>>,
}
impl Topology {
    fn covering(&self, loc: &Place) -> Option<Strong<Mount>> {
        self.covering_entry(loc.mount().id, loc.entry().id)
    }
}
impl Drop for Topology {
    fn drop(&mut self) {
        while let Some(mut link) = self.head.take() {
            self.head = link.next.take();
        }
    }
}
// Bound the work of path resolution, including cycles and long acyclic chains.
const SYMLINK_FOLLOWS: usize = 40;

// Each target is walked before resuming its suffix. Keep original path bytes
// in place and retain only ext4 targets with outstanding components.
struct LinkPath {
    target: Allocation,
    cursor: usize,
    resume: Option<Owned<LinkPath>>,
}

pub struct Namespace {
    root: Strong<Mount>,
    topology: Sleeping<Topology>,
    pub(crate) topology_revision: crate::vfs_revision::Revision,
}
impl Namespace {
    pub fn new(instance: &Strong<Instance>) -> FsResult<Self> {
        let mount = Self::prepare_mount(instance, None)?;
        let link = Owned::new(MountLink {
            mount: Some(mount.clone()),
            next: None,
        })?;
        instance
            .mounted
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| FsError::Busy)?;
        Ok(Self {
            root: mount,
            topology: Sleeping::new(Topology { head: Some(link) }),
            topology_revision: crate::vfs_revision::Revision::new(),
        })
    }
    fn prepare_mount(
        instance: &Strong<Instance>,
        covered: Option<Location>,
    ) -> FsResult<Strong<Mount>> {
        Self::wrap_mount(Instance::root(instance)?, covered, false, None)
    }
    fn wrap_mount(
        inode: Strong<Inode>,
        covered: Option<Location>,
        transient_cover: bool,
        session: Option<Strong<crate::login::Session>>,
    ) -> FsResult<Strong<Mount>> {
        let entry = new_membership(b"", inode)?;
        Ok(Strong::new(Mount {
            id: ramfs::identity()?,
            root: Some(entry),
            covered,
            transient_cover,
            session,
        })?)
    }
    fn mount_root(mount: &Strong<Mount>) -> FsResult<Location> {
        Ok(Strong::new(Place {
            mount: Some(mount.clone()),
            entry: mount.root.clone(),
            parent: mount.covered.as_ref().and_then(|c| c.parent.clone()),
            root: true,
            file_home: FileHome::Historical,
        })?)
    }
    pub fn root(&self) -> FsResult<Location> {
        Self::mount_root(&self.root)
    }
    fn belongs(&self, loc: &Location) -> FsResult<()> {
        let mut mount = loc.mount();
        while let Some(covered) = &mount.covered {
            mount = covered.mount();
        }
        if mount.id == self.root.id {
            Ok(())
        } else {
            Err(FsError::Invalid)
        }
    }
    fn directory(loc: &Location) -> FsResult<DirectoryGuard<'_>> {
        loc.inode().directory()
    }
    pub fn resolve<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        start: &Location,
        path: &B,
    ) -> FsResult<Location> {
        self.resolve_follow(ctx, start, path, true)
    }

    /// With final following disabled a final symbolic link is returned as a
    /// location. Intermediate links and trailing-slash directory checks remain.
    pub(crate) fn resolve_follow<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        start: &Location,
        path: &B,
        follow_final: bool,
    ) -> FsResult<Location> {
        self.resolve_observed(ctx, start, path, follow_final, |_, _| Ok(()))
    }

    /// Observe locations before their access checks and named bindings before
    /// following symlinks or mounts. The callback runs without VFS locks.
    pub(crate) fn resolve_observed<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        start: &Location,
        path: &B,
        follow_final: bool,
        observe: impl FnMut(&Place, Option<&Place>) -> FsResult<()>,
    ) -> FsResult<Location> {
        self.resolve_path(ctx, start, path, follow_final, observe, |_, _| {
            Err(FsError::NotFound)
        })
    }

    /// Follow links as for an ordinary open. On a missing final component,
    /// pass its retained parent and name to the creator with no VFS locks held.
    pub(crate) fn resolve_or_create<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        start: &Location,
        path: &B,
        create: impl FnOnce(&Location, &dyn Bytes) -> FsResult<Location>,
    ) -> FsResult<Location> {
        self.resolve_path(ctx, start, path, true, |_, _| Ok(()), create)
    }

    fn resolve_path<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        start: &Location,
        path: &B,
        follow_final: bool,
        mut observe: impl FnMut(&Place, Option<&Place>) -> FsResult<()>,
        missing: impl FnOnce(&Location, &dyn Bytes) -> FsResult<Location>,
    ) -> FsResult<Location> {
        self.belongs(start)?;
        if path.len() == 0 {
            return Err(FsError::NotFound);
        }
        if (0..path.len()).any(|i| path.byte(i) == 0) {
            return Err(FsError::Invalid);
        }
        let mut at = if path.byte(0) == b'/' {
            self.root()?
        } else {
            start.clone()
        };
        let original = View {
            source: path,
            at: 0,
            len: path.len(),
        };
        let mut original_cursor = 0;
        let mut links: Option<Owned<LinkPath>> = None;
        let mut followed = 0;
        loop {
            observe(&at, None)?;
            let original_path = links.is_none();
            let last_segment = original_path
                || (original_cursor == original.len()
                    && links.as_ref().is_some_and(|link| link.resume.is_none()));
            let target;
            let (path, cursor): (&dyn Bytes, &mut usize) = if let Some(link) = links.as_deref_mut()
            {
                let bytes = link.target.as_slice();
                target = View {
                    source: bytes,
                    at: 0,
                    len: bytes.len(),
                };
                (&target, &mut link.cursor)
            } else {
                (&original, &mut original_cursor)
            };
            while *cursor < path.len() && path.byte(*cursor) == b'/' {
                *cursor += 1;
            }
            if *cursor == path.len() {
                let trailing = path.byte(path.len() - 1) == b'/';
                if trailing {
                    if at.host().is_some() {
                        Self::host_directory(&at)?;
                    } else {
                        drop(Self::directory(&at)?);
                    }
                }
                if let Some(mut link) = links {
                    links = link.resume.take();
                    continue;
                }
                ctx.check_path(
                    &at,
                    if trailing {
                        Access::Traverse
                    } else {
                        Access::Lookup
                    },
                )?;
                return Ok(at);
            }
            let start = *cursor;
            while *cursor < path.len() && path.byte(*cursor) != b'/' {
                *cursor += 1;
            }
            let component = View {
                source: path,
                at: start,
                len: *cursor - start,
            };
            let child = match self.walk_observed(ctx, &at, &component, &mut observe) {
                Err(FsError::NotFound) if last_segment && *cursor == path.len() => {
                    return missing(&at, &component);
                }
                result => result?,
            };
            observe(&child, None)?;
            ctx.check_path(&child, Access::Lookup)?;
            if child.inode().kind() != Kind::Symlink
                || (!follow_final && original_path && *cursor == path.len())
            {
                at = child;
                continue;
            }

            if followed == SYMLINK_FOLLOWS {
                return Err(FsError::SymlinkLoop);
            }
            followed += 1;
            // No directory/topology guard survives walk_component. The pinned
            // link inode remains valid if its name is concurrently unlinked.
            let target = child.inode().link_target()?;
            if target.as_slice()[0] == b'/' {
                at = self.root()?;
            }
            if let Some(link) = links.as_deref_mut()
                && link.cursor == link.target.as_slice().len()
            {
                links = link.resume.take();
            }
            links = Some(Owned::new(LinkPath {
                target,
                cursor: 0,
                resume: links,
            })?);
        }
    }

    fn walk_component<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        at: &Location,
        component: &B,
    ) -> FsResult<Location> {
        self.walk_observed(ctx, at, component, |_, _| Ok(()))
    }

    fn walk_observed<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        at: &Location,
        component: &B,
        mut observe: impl FnMut(&Place, Option<&Place>) -> FsResult<()>,
    ) -> FsResult<Location> {
        if at.kind() != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        ctx.check_path(at, Access::Traverse)?;
        if let Some((session, node)) = at.host() {
            Self::host_directory(at)?;
            if component.equals(b".") {
                return Ok(at.clone());
            }
            if component.equals(b"..") {
                return Ok(at.parent.as_ref().unwrap_or(at).clone());
            }
            let (remote, kind) = Session::lookup(session, node.id(), component)?;
            let inode = Inode::remote(at.inode().instance(), remote, kind)?;
            let candidate = Self::child(at, new_membership(component, inode)?)?;
            observe(at, Some(&candidate))?;
            return Ok(candidate);
        }
        let guard = Self::directory(at)?;
        if component.equals(b".") {
            return Ok(at.clone());
        }
        if component.equals(b"..") {
            return Ok(at.parent.as_ref().unwrap_or(at).clone());
        }
        // Allocate before topology protection. The directory guard pins the
        // binding at the point where we select a covering mount.
        let candidate = Self::child(at, guard.find(component)?)?;
        #[cfg(feature = "qualification")]
        crate::vfs_tests::checkpoint(1);
        let covering = {
            let topology = self.topology.lock()?;
            assert!(candidate.attached());
            topology.covering(&candidate)
        };
        drop(guard);
        observe(at, Some(&candidate))?;
        if let Some(mount) = covering {
            Self::mount_root(&mount)
        } else {
            Ok(candidate)
        }
    }
    /// Locate an entry beneath an installer-owned namespace. No component
    /// follows a symlink or accepts a parent or absolute path.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn install_parent<'a>(&self, path: &'a [u8]) -> FsResult<(Location, &'a [u8])> {
        let mut components = path.split(|&byte| byte == b'/').peekable();
        let mut location = self.root()?;
        while let Some(component) = components.next() {
            name_valid(component)?;
            if components.peek().is_none() {
                return Ok((location, component));
            }
            location = self.walk_component(&AccessContext::Kernel, &location, component)?;
            if location.inode().kind() != Kind::Directory {
                return Err(FsError::NotDirectory);
            }
        }
        Err(FsError::Invalid)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn install_create(
        &self,
        path: &[u8],
        entry: crate::ext4::NewEntry<'_>,
    ) -> FsResult<()> {
        let (parent, name) = self.install_parent(path)?;
        let mode = match entry {
            crate::ext4::NewEntry::File(mode) | crate::ext4::NewEntry::Directory(mode, _) => mode,
            crate::ext4::NewEntry::PrivateHome(..) => 0o700,
            crate::ext4::NewEntry::Symlink(..) => 0o755,
        };
        let rights = |bits: u16| (((bits & 4) >> 2) | (bits & 2) | ((bits & 1) << 2)) as u8;
        let owner = rights(mode >> 6) | acl::METADATA;
        let world = rights(mode) | if mode & 0o007 != 0 { acl::METADATA } else { 0 };
        let policy = Policy::basic(owner, world).map_err(|_| FsError::Invalid)?;
        let creation = Creation {
            policy: Some(policy),
            ..Creation::default()
        };
        Self::create_ext4(&AccessContext::Kernel, &parent, name, entry, creation).map(drop)
    }

    /// Open the signed-in caller's Trash directory on a retained native mount.
    /// Only the primary data root permits narrowly scoped system provisioning.
    /// On other roots, create_ext4 rechecks ordinary mutation authority under
    /// the volume writer before it publishes the system-owned sticky parent.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn trash_directory(
        &self,
        ctx: &AccessContext,
        source: &Location,
        provision: bool,
    ) -> FsResult<Location> {
        let AccessContext::Authenticated(subject) = ctx else {
            return Err(FsError::AccessDenied);
        };
        if !subject.active() || ctx.owner() == acl::SYSTEM {
            return Err(FsError::AccessDenied);
        }
        if !source.disk_backed() {
            return Err(FsError::Unsupported);
        }
        let root = Self::mount_root(source.mount())?;
        ctx.check_path(&root, Access::Traverse)?;
        if provision && !root.writable_data() {
            return Err(FsError::ReadOnly);
        }
        let mut outer = self.walk_component(ctx, &root, b".trash");
        if matches!(outer, Err(FsError::NotFound)) && provision {
            let creator = if root.is_primary_data_root() {
                &AccessContext::Kernel
            } else {
                ctx
            };
            let creation = Creation {
                policy: Some(Policy::basic(acl::ALL, acl::ALL).unwrap()),
                system_owner: true,
                ..Creation::default()
            };
            outer = Self::create_ext4(
                creator,
                &root,
                b".trash",
                crate::ext4::NewEntry::Directory(0o1777, 0),
                creation,
            );
            if matches!(outer, Err(FsError::Exists)) {
                outer = self.walk_component(ctx, &root, b".trash");
            }
        }
        let outer = outer?;
        if !outer.is_volume_trash()
            || outer.root
            || outer.mount_id() != root.mount_id()
            || outer.native_acl_owner()? != Some(acl::SYSTEM)
        {
            return Err(FsError::AccessDenied);
        }
        let name = trash_account_name(ctx.owner());
        let mut account = self.walk_component(ctx, &outer, &name);
        if matches!(account, Err(FsError::NotFound)) && provision {
            let creation = Creation {
                policy: Some(Policy::basic(acl::ALL, 0).unwrap()),
                ..Creation::default()
            };
            account = Self::create_ext4(
                ctx,
                &outer,
                &name,
                crate::ext4::NewEntry::Directory(0o700, 0),
                creation,
            );
            if matches!(account, Err(FsError::Exists)) {
                account = self.walk_component(ctx, &outer, &name);
            }
        }
        let account = account?;
        if account.kind() != Kind::Directory
            || account.root
            || account.mount_id() != root.mount_id()
        {
            return Err(FsError::AccessDenied);
        }
        account.with_acl(|acl| {
            if acl.owner != ctx.owner() || acl.access.world() != 0 || acl.access.rules().len() != 0
            {
                return Err(FsError::AccessDenied);
            }
            Ok(())
        })?;
        Ok(account)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn provision_home(
        &self,
        parent: &Location,
        name: &[u8],
        account: u32,
        uuid: Uuid,
    ) -> FsResult<Location> {
        if !parent.is_primary_home_root() || parent.root {
            return Err(FsError::AccessDenied);
        }
        let entry = crate::ext4::NewEntry::PrivateHome(account, uuid);
        match Self::create_ext4(
            &AccessContext::Kernel,
            parent,
            name,
            entry,
            Creation::default(),
        ) {
            Err(FsError::Exists) => {
                let home = self.walk_component(&AccessContext::Kernel, parent, name)?;
                let binding = home.install_binding()?;
                if home.root
                    || binding.file_type != 2
                    || binding.permissions != 0o700
                    || binding.owner != account
                    || home.native_acl_owner()? != Some(uuid)
                {
                    return Err(FsError::AccessDenied);
                }
                Ok(home)
            }
            result => result,
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn install_entry(&self, path: &[u8]) -> FsResult<Location> {
        let (parent, name) = self.install_parent(path)?;
        self.walk_component(&AccessContext::Kernel, &parent, name)
    }

    fn child(parent: &Location, entry: Strong<Membership>) -> FsResult<Location> {
        Self::child_with_home(parent, entry, FileHome::Historical)
    }

    fn child_with_home(
        parent: &Location,
        entry: Strong<Membership>,
        file_home: FileHome,
    ) -> FsResult<Location> {
        Ok(Strong::new(Place {
            mount: Some(parent.mount().clone()),
            entry: Some(entry),
            parent: Some(parent.clone()),
            root: false,
            file_home,
        })?)
    }

    /// Create a handle-only ramfs file. No namespace entry is inserted.
    pub(crate) fn script_source(
        &self,
        bytes: Strong<crate::heap::Segmented>,
    ) -> FsResult<Location> {
        let inode = Inode::script_source(bytes)?;
        let entry = new_membership(b"runas-script", inode)?;
        entry.attached.store(false, Ordering::Relaxed);
        Self::child(&self.root()?, entry)
    }

    /// Create a handle-only ramfs file. No namespace entry is inserted.
    pub(crate) fn temporary_file(
        &self,
        ctx: &AccessContext,
        directory: &Location,
    ) -> FsResult<Location> {
        self.belongs(directory)?;
        ctx.check(directory, Access::Mutate)?;
        if directory.inode().kind() != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        let instance = directory.inode().instance();
        if !matches!(instance.backend, Backend::Ramfs) {
            return Err(FsError::Unsupported);
        }
        let inode = Inode::new(instance, Kind::File)?;
        if matches!(ctx, AccessContext::Authenticated(_)) {
            let _directory = Self::directory(directory)?;
            ctx.check_path(directory, Access::Mutate)?;
            directory.with_acl(|acl| inode.set_acl(acl.child(ctx.owner(), false, None)))?;
        }
        let entry = new_membership(b".", inode)?;
        entry.attached.store(false, Ordering::Relaxed);
        Self::child(directory, entry)
    }

    fn host_directory(loc: &Location) -> FsResult<()> {
        if loc.inode().kind() != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        loc.host().unwrap().0.check()
    }

    // No cached membership can establish that a host path still names its
    // pinned object. Check the saved ancestor chain through fresh lookups, with
    // no topology/VM guard held. A host change can race after validation.
    fn validate_host_path(loc: &Location) -> FsResult<()> {
        let mut current = loc;
        while let Some((session, node)) = current.host() {
            if current.root {
                return session.attributes(node.id()).map(drop);
            }
            let parent = current.parent.as_ref().unwrap();
            let parent_id = parent.host().unwrap().1.id();
            let mut name = [0; 255];
            let name = &mut name[..current.name().len()];
            current.name().copy(name, 0);
            let (replacement, _) = Session::lookup_entry(session, parent_id, &*name)?;
            if replacement.id() != node.id() {
                return Err(FsError::NotFound);
            }
            current = parent;
        }
        Ok(())
    }

    pub fn create<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        kind: Kind,
    ) -> FsResult<Location> {
        self.create_with_acl(ctx, parent, name, kind, Creation::default())
    }

    pub(crate) fn create_with_acl<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        kind: Kind,
        creation: Creation<'_>,
    ) -> FsResult<Location> {
        self.belongs(parent)?;
        name_valid(name)?;
        ctx.check(parent, Access::Mutate)?;
        ctx.check_name(parent, name)?;
        if creation.stage || creation.quarantined {
            if parent.inode().kind() != Kind::Directory {
                return Err(FsError::NotDirectory);
            }
            if !parent.disk_backed() {
                return Err(FsError::Unsupported);
            }
            if !parent.writable_data() {
                return Err(FsError::ReadOnly);
            }
        }
        if let Some((session, node)) = parent.host() {
            if creation.policy.is_some() {
                return Err(FsError::Unsupported);
            }
            Self::host_directory(parent)?;
            Self::validate_host_path(parent)?;
            let inode = Inode::remote(parent.inode().instance(), RemoteNode::new(session)?, kind)?;
            let loc = Self::child(parent, new_membership(name, inode)?)?;
            // Everything needed to publish the result is funded already.
            session.create(node.id(), name, kind, loc.host().unwrap().1)?;
            return Ok(loc);
        }
        if let Some(volume) = parent.inode().instance().volume()
            && parent.writable_data()
        {
            // Native ext4 derives the executable hint from the initial mode.
            // Preserve explicit creation rights, including LLD's executable
            // temporary file, across rename and remount. On Linux volumes
            // keep the existing user creation mode for interoperability.
            let mut mode = 0o644;
            if (matches!(ctx, AccessContext::Kernel) || !volume.linux_mode_permissions())
                && let Some(policy) = creation.policy
            {
                mode = advisory_mode(policy);
            }
            let entry = match kind {
                Kind::File => crate::ext4::NewEntry::File(mode),
                Kind::Directory => crate::ext4::NewEntry::Directory(0o755, 0),
                _ => return Err(FsError::Unsupported),
            };
            return Self::create_ext4(ctx, parent, name, entry, creation);
        }
        if parent.read_only() {
            return Err(if parent.inode().kind() == Kind::Directory {
                FsError::ReadOnly
            } else {
                FsError::NotDirectory
            });
        }
        if !matches!(parent.inode().instance().backend, Backend::Ramfs) {
            return Err(FsError::Unsupported);
        }
        let inode = Inode::new(parent.inode().instance(), kind)?;
        self.insert_with_acl(parent, name, inode, |inode| {
            ctx.check_path(parent, Access::Mutate)?;
            if ctx.uses_acl() || creation.policy.is_some() {
                parent.with_acl(|acl| {
                    inode.set_acl(creation.child(acl, ctx, kind == Kind::Directory)?)
                })?;
            }
            Ok(())
        })
    }
    /// Create an exclusive ext4 link. Only the containing directory is
    /// resolved, so the target may refer to a missing or inaccessible name.
    pub(crate) fn symlink<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        target: &[u8],
    ) -> FsResult<()> {
        self.belongs(parent)?;
        name_valid(name)?;
        ctx.check(parent, Access::Mutate)?;
        ctx.check_name(parent, name)?;
        if parent.inode().kind() != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        if !parent.disk_backed() {
            return Err(FsError::Unsupported);
        }
        if !parent.writable_data() {
            return Err(FsError::ReadOnly);
        }
        Self::create_ext4(
            ctx,
            parent,
            name,
            crate::ext4::NewEntry::Symlink(target),
            Creation::default(),
        )
        .map(drop)
    }

    fn create_ext4<B: Bytes + ?Sized>(
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        kind: crate::ext4::NewEntry<'_>,
        creation: Creation<'_>,
    ) -> FsResult<Location> {
        let _writer = parent
            .inode()
            .instance()
            .volume()
            .unwrap()
            .namespace_lock()?;
        ctx.check(parent, Access::Mutate)?;
        let home = parent.detached_file_home()?;
        if let FileHome::Acquired(owner) = home {
            ctx.check_home_owner(parent, owner)?;
        }
        let mut dir = Self::directory(parent)?;
        if !parent.attached() {
            return Err(FsError::NotFound);
        }
        if dir.name(name).is_some() {
            return Err(FsError::Exists);
        }
        let next = dir.next_cookie()?;
        let prepare = |inode: Strong<Inode>| {
            let home = if inode.kind() == Kind::File {
                home
            } else {
                FileHome::Historical
            };
            Self::prepare_insert(parent, name, inode, home)
        };
        let _revision = parent.inode().instance().revision.change();
        let (loc, entry) = if ctx.uses_acl() || creation.policy.is_some() {
            parent.with_acl(|acl| {
                let directory = matches!(kind, crate::ext4::NewEntry::Directory(..));
                let acl = creation.child(acl, ctx, directory)?;
                let linux_uid = match ctx {
                    AccessContext::Authenticated(subject)
                        if !creation.system_owner
                            && subject.active()
                            && subject.principal.account
                                >= gultall_core::account::FIRST_ORDINARY_ID =>
                    {
                        Some(subject.principal.account)
                    }
                    _ => None,
                };
                parent.inode().create_ext4(
                    name,
                    kind,
                    crate::ext4::CreateAttrs {
                        acl: Some(acl),
                        quarantined: creation.quarantined,
                        linux_uid,
                    },
                    prepare,
                )
            })?
        } else {
            parent.inode().create_ext4(
                name,
                kind,
                crate::ext4::CreateAttrs {
                    quarantined: creation.quarantined,
                    ..Default::default()
                },
                prepare,
            )?
        };
        dir.commit(entry, next);
        parent.inode().notify_directory_change();
        Ok(loc)
    }

    /// Drivers alone may publish a fully prepared device in the device backend.
    pub(crate) fn register<B: Bytes + ?Sized>(
        &self,
        parent: &Location,
        name: &B,
        device: Strong<crate::device::Device>,
    ) -> FsResult<Location> {
        self.belongs(parent)?;
        name_valid(name)?;
        let inode = Inode::device(parent.inode().instance(), device)?;
        self.insert(parent, name, inode)
    }
    /// Only the report owner can populate this read-only virtual namespace.
    pub(crate) fn report_directory(&self, parent: &Location, name: &[u8]) -> FsResult<Location> {
        self.belongs(parent)?;
        name_valid(name)?;
        let instance = parent.inode().instance();
        if !matches!(instance.backend, Backend::Reports) {
            return Err(FsError::Invalid);
        }
        self.insert(parent, name, Inode::new(instance, Kind::Directory)?)
    }

    /// Only the report owner retires entries from the read-only report
    /// namespace. Directories must be empty; existing open handles retain
    /// their retired inode and report source while subsequent lookups fail.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn remove_report(&self, parent: &Location, name: &[u8]) -> FsResult<()> {
        self.belongs(parent)?;
        name_valid(name)?;
        if !matches!(parent.inode().instance().backend, Backend::Reports) {
            return Err(FsError::Invalid);
        }
        let mut guard = Self::directory(parent)?;
        if !parent.attached() {
            return Err(FsError::NotFound);
        }
        let entry = guard.find(name)?;
        let child = entry.inode();
        let child_guard = match child.kind() {
            Kind::Directory => Some(child.directory()?),
            Kind::Device => None,
            _ => return Err(FsError::Invalid),
        };
        let empty = child_guard.as_ref().is_none_or(|g| g.names.is_empty());
        let _revision;
        {
            let topology = self.topology.lock()?;
            if topology.protects_entry(parent.mount().id, entry.id) {
                return Err(FsError::Busy);
            }
            if !empty {
                return Err(FsError::NotEmpty);
            }
            _revision = parent.inode().instance().revision.change();
            entry.attached.store(false, Ordering::Release);
        }
        let removed = guard.unlink(&entry);
        parent.inode().changed_directory();
        entry.inode().notify_directory_change();
        drop(child_guard);
        drop(guard);
        drop(removed);
        Ok(())
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn register_device_alias(
        &self,
        parent: &Location,
        name: &[u8],
        target: &[u8],
    ) -> FsResult<()> {
        self.belongs(parent)?;
        name_valid(name)?;
        name_valid(target)?;
        let inode = Inode::device_alias(parent.inode().instance(), target)?;
        self.insert(parent, name, inode).map(drop)
    }

    /// Atomically replace a disk's devfs memberships. The caller owns the
    /// names and serializes updates for this device. New entries are funded
    /// before the directory lock, and existing handles retain old inodes.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn replace_devices(
        &self,
        parent: &Location,
        mut update: DeviceUpdate,
        remove: impl Iterator<Item = crate::block::admin::Name> + Clone,
    ) -> FsResult<()> {
        self.belongs(parent)?;
        if !matches!(parent.inode().instance().backend, Backend::Devices) {
            return Err(FsError::Unsupported);
        }
        let mut dir = Self::directory(parent)?;
        if !parent.attached() {
            return Err(FsError::NotFound);
        }
        dir.next_cookie
            .checked_add(update.count)
            .ok_or(FsError::Overflow)?;
        for name in remove.clone() {
            if dir.find(name.bytes())?.inode().kind() != Kind::Device {
                return Err(FsError::Invalid);
            }
        }
        let mut pending = update.head.as_deref();
        while let Some(node) = pending {
            let name = &membership(&node.entry.as_ref().unwrap().cookie.value).name;
            if dir
                .names
                .find(|entry| name.compare_name(entry.name()))
                .is_some()
                && !remove.clone().any(|old| name.compare(old.bytes()).is_eq())
            {
                return Err(FsError::Exists);
            }
            pending = node.next.as_deref();
        }
        let _revision = parent.inode().instance().revision.change();
        for name in remove {
            let entry = dir.find(name.bytes()).expect("validated device membership");
            entry.attached.store(false, Ordering::Release);
            drop(dir.unlink(&entry));
        }
        while let Some(node) = update.head.take() {
            // Owned stores its value indirectly, so move its prepared entry
            // through a takeable field before dropping the node.
            let mut node = node;
            update.head = node.next.take();
            let next = dir.next_cookie().expect("reserved device cookies");
            dir.commit(node.entry.take().unwrap(), next);
        }
        parent.inode().notify_directory_change();
        Ok(())
    }

    fn insert<B: Bytes + ?Sized>(
        &self,
        parent: &Location,
        name: &B,
        inode: Strong<Inode>,
    ) -> FsResult<Location> {
        self.insert_with_acl(parent, name, inode, |_| Ok(()))
    }

    fn insert_with_acl<B: Bytes + ?Sized>(
        &self,
        parent: &Location,
        name: &B,
        inode: Strong<Inode>,
        prepare: impl FnOnce(&Inode) -> FsResult<()>,
    ) -> FsResult<Location> {
        let (location, prepared) = Self::prepare_insert(parent, name, inode, FileHome::Historical)?;
        #[cfg(feature = "qualification")]
        {
            crate::vfs_tests::checkpoint(2);
            crate::filesystem_tests::checkpoint(10);
        }
        let mut guard = Self::directory(parent)?;
        let dir = &mut *guard;
        if !parent.attached() {
            return Err(FsError::NotFound);
        }
        if dir.name(name).is_some() {
            return Err(FsError::Exists);
        }
        let next = dir.next_cookie()?;
        prepare(location.inode())?;
        let _revision = parent.inode().instance().revision.change();
        dir.commit(prepared, next);
        parent.inode().changed_directory();
        #[cfg(feature = "qualification")]
        {
            crate::vfs_tests::checkpoint(8);
            crate::filesystem_tests::checkpoint(11);
        }
        drop(guard);
        Ok(location)
    }
    fn prepare_insert<B: Bytes + ?Sized>(
        parent: &Location,
        name: &B,
        inode: Strong<Inode>,
        home: FileHome,
    ) -> FsResult<(Location, PreparedEntry)> {
        let entry = new_membership(name, inode)?;
        let location = Self::child_with_home(parent, entry.clone(), home)?;
        Ok((location, PreparedEntry::new(entry)?))
    }
    pub fn remove<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        directory: bool,
    ) -> FsResult<()> {
        self.remove_internal(ctx, parent, name, directory, false, None, None, false)
    }
    pub fn remove_expected<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        directory: bool,
        expected: (u64, u64),
    ) -> FsResult<()> {
        self.remove_internal(
            ctx,
            parent,
            name,
            directory,
            false,
            Some(expected),
            None,
            false,
        )
    }
    /// Remove a pinned entry from its original containing directory inode,
    /// without re-resolving any pathname. Protects replacement entries by
    /// matching both the entry membership identity and `(instance, inode)`.
    pub fn remove_pinned(
        &self,
        ctx: &AccessContext,
        target: &Location,
        directory: bool,
    ) -> FsResult<()> {
        self.belongs(target)?;
        if target.root {
            return Err(if target.parent.is_none() {
                FsError::Invalid
            } else {
                FsError::Busy
            });
        }
        let parent = target.parent.as_ref().ok_or(FsError::Invalid)?;
        let expected = (target.inode().instance().id, target.inode().identity());
        let entry_id = target.entry().id;
        match &target.entry().name {
            Name::Small(bytes) => self.remove_internal(
                ctx,
                parent,
                bytes.as_slice(),
                directory,
                false,
                Some(expected),
                Some(entry_id),
                true,
            ),
            Name::Large(bytes) => self.remove_internal(
                ctx,
                parent,
                &bytes.cursor(),
                directory,
                false,
                Some(expected),
                Some(entry_id),
                true,
            ),
        }
    }
    pub(crate) fn unregister<B: Bytes + ?Sized>(
        &self,
        parent: &Location,
        name: &B,
    ) -> FsResult<()> {
        self.remove_internal(
            &AccessContext::Kernel,
            parent,
            name,
            false,
            true,
            None,
            None,
            false,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn remove_internal<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        directory: bool,
        driver: bool,
        expected: Option<(u64, u64)>,
        expected_entry: Option<u64>,
        allow_detached_parent: bool,
    ) -> FsResult<()> {
        self.belongs(parent)?;
        name_valid(name)?;
        ctx.check(parent, Access::Mutate)?;
        ctx.check_name(parent, name)?;
        if let Some((session, node)) = parent.host() {
            if let Some((instance, inode)) = expected {
                if expected_entry.is_some() || !session.supports_expected_remove() {
                    return Err(FsError::Unsupported);
                }
                Self::host_directory(parent)?;
                Self::validate_host_path(parent)?;
                if parent.inode().instance().id != instance {
                    return Err(FsError::Stale);
                }
                return session.remove_expected(node.id(), name, directory, inode);
            }
            Self::host_directory(parent)?;
            Self::validate_host_path(parent)?;
            return session.remove(node.id(), name, directory);
        }
        let _writer = match parent.inode().instance().volume() {
            Some(volume) => volume.namespace_lock()?,
            None => None,
        };
        ctx.check_path(parent, Access::Mutate)?;
        if matches!(parent.inode().instance().backend, Backend::Devices) && !driver {
            return Err(FsError::Unsupported);
        }
        let mut guard = Self::directory(parent)?;
        if !parent.disk_backed() {
            ctx.check_path(parent, Access::Mutate)?;
        }
        let dir = &mut *guard;
        if !allow_detached_parent && !parent.attached() {
            return Err(FsError::NotFound);
        }
        let entry = dir.find(name)?;
        let child = entry.inode();
        if let Some((instance, inode)) = expected
            && (child.instance().id != instance
                || child.identity() != inode
                || expected_entry.is_some_and(|id| entry.id != id))
        {
            return Err(FsError::Stale);
        }
        parent.check_sticky(ctx, child)?;
        let kind = child.kind();
        if directory && kind != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        if !directory && kind == Kind::Directory {
            return Err(FsError::IsDirectory);
        }
        if driver && kind != Kind::Device {
            return Err(FsError::Invalid);
        }
        if parent.read_only() && !parent.writable_data() {
            let topology = self.topology.lock()?;
            return Err(if topology.protects_entry(parent.mount().id, entry.id) {
                FsError::Busy
            } else {
                FsError::ReadOnly
            });
        }
        let removed_device = if driver { child.device_ref()? } else { None };
        let child_guard = if directory {
            Some(child.directory()?)
        } else {
            None
        };
        let empty = child_guard.as_ref().is_none_or(|g| g.names.is_empty());
        #[cfg(feature = "qualification")]
        crate::vfs_tests::checkpoint(3);
        let _revision;
        {
            let topology = self.topology.lock()?;
            // Avoid constructing a location (removal of prepared names is
            // allocation-free): identity plus retained parent is sufficient.
            let protected = topology.protects_entry(parent.mount().id, entry.id);
            if protected {
                return Err(FsError::Busy);
            }
            if !empty {
                return Err(FsError::NotEmpty);
            }
            _revision = parent.inode().instance().revision.change();
            if !parent.disk_backed() {
                entry.attached.store(false, Ordering::Release);
            }
        }
        if parent.disk_backed() {
            parent.inode().remove_ext4(name, child, directory)?;
            // Parent and (for rmdir) empty child directory locks exclude
            // insertion and installation of a mount at this entry.
            entry.attached.store(false, Ordering::Release);
        }
        let removed = dir.unlink(&entry);
        parent.inode().changed_directory();
        entry.inode().notify_directory_change();
        drop(child_guard);
        drop(guard);
        if let Some(device) = removed_device {
            device.disconnect();
        }
        drop(removed);
        Ok(())
    }

    /// Options for conditional rename checks performed atomically under the
    /// ext4 namespace writer and parent directory locks.
    pub fn rename_with_options<A: Bytes + ?Sized, B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        from: &Location,
        old_name: &A,
        to: &Location,
        new_name: &B,
        options: RenameOptions,
    ) -> FsResult<()> {
        self.belongs(from)?;
        self.belongs(to)?;
        name_valid(old_name)?;
        name_valid(new_name)?;
        if from.mount().id != to.mount().id {
            ctx.check_path(from, Access::Traverse)?;
            ctx.check_path(to, Access::Traverse)?;
            ctx.check_name(from, old_name)?;
            ctx.check_name(to, new_name)?;
            return Err(FsError::CrossDevice);
        }
        ctx.check(from, Access::Mutate)?;
        ctx.check(to, Access::Mutate)?;
        ctx.check_name(from, old_name)?;
        ctx.check_name(to, new_name)?;
        if let Some((session, source)) = from.host() {
            // Virtio-fs has no source-kind condition. The confined worker
            // checks source kind and performs rename in a single request.
            #[cfg(not(feature = "qualification"))]
            let local_rename = session.local().is_some();
            #[cfg(feature = "qualification")]
            let local_rename = false;
            if (!local_rename && (options.v2 || options.source_directory || options.no_replace))
                || options.expected_dest.is_some()
                || options.preserve_dest_acl
            {
                return Err(FsError::Unsupported);
            }
            Self::host_directory(from)?;
            Self::host_directory(to)?;
            Self::validate_host_path(from)?;
            Self::validate_host_path(to)?;
            if options
                .expected_source
                .is_some_and(|(instance, _)| instance != from.inode().instance().id)
            {
                return Err(FsError::Stale);
            }
            return session.rename(
                source.id(),
                old_name,
                to.host().unwrap().1.id(),
                new_name,
                options,
            );
        }
        let volume = from
            .inode()
            .instance()
            .volume()
            .ok_or(FsError::Unsupported)?;
        if !volume.writable_data() {
            return Err(FsError::ReadOnly);
        }
        let mut old_bytes = [0; u8::MAX as usize];
        let mut new_bytes = [0; u8::MAX as usize];
        let old = old_bytes
            .get_mut(..old_name.len())
            .ok_or(FsError::NameTooLong)?;
        let new = new_bytes
            .get_mut(..new_name.len())
            .ok_or(FsError::NameTooLong)?;
        old_name.read(0, old);
        new_name.read(0, new);

        let _writer = volume.namespace_lock()?;
        let authorize = || {
            ctx.check_path(from, Access::Mutate)?;
            ctx.check_path(to, Access::Mutate)
        };
        if let AccessContext::Authenticated(subject) = ctx {
            subject.with_tags(|_| authorize())?;
        } else {
            authorize()?;
        }
        if !from.attached() || !to.attached() {
            return Err(FsError::NotFound);
        }
        let mut from_dir = Self::directory(from)?;
        let mut to_dir = if core::ptr::eq(&**from.inode(), &**to.inode()) {
            None
        } else {
            Some(Self::directory(to)?)
        };
        let source = from_dir.find(old_name)?;
        from.check_sticky(ctx, source.inode())?;
        let directory = source.inode().kind() == Kind::Directory;
        if options.source_directory && !directory {
            return Err(FsError::NotDirectory);
        }
        let destination = {
            let dir = to_dir.as_deref().unwrap_or(&from_dir);
            if dir.name(new_name).is_some() {
                Some(dir.find(new_name)?)
            } else {
                None
            }
        };
        if options.no_replace && destination.is_some() {
            return Err(FsError::Exists);
        }
        if let Some((instance, inode)) = options.expected_source {
            let child = source.inode();
            if child.instance().id != instance || child.identity() != inode {
                return Err(FsError::Stale);
            }
        }
        if let Some((instance, inode)) = options.expected_dest {
            let Some(target) = &destination else {
                return Err(FsError::Stale);
            };
            let child = target.inode();
            if child.instance().id != instance || child.identity() != inode {
                return Err(FsError::Stale);
            }
        }
        if options.preserve_dest_acl && destination.is_none() {
            return Err(FsError::Stale);
        }
        if destination
            .as_ref()
            .is_some_and(|entry| entry.inode().id == source.inode().id)
        {
            return Ok(());
        }
        let target_guard = if let Some(target) = &destination {
            to.check_sticky(ctx, target.inode())?;
            let target_dir = target.inode().kind() == Kind::Directory;
            if target_dir != directory {
                return Err(if directory {
                    FsError::NotDirectory
                } else {
                    FsError::IsDirectory
                });
            }
            if target_dir {
                // These IDs are on the same mount. Never lock an affected
                // parent twice when a move names one of its own ancestors.
                if target.inode().id == from.inode().id || target.inode().id == to.inode().id {
                    return Err(FsError::Invalid);
                }
                let guard = target.inode().directory()?;
                if !guard.names.is_empty() {
                    return Err(FsError::NotEmpty);
                }
                Some(guard)
            } else {
                None
            }
        } else {
            None
        };
        let preserved_acl = if options.preserve_dest_acl {
            let Some(target) = &destination else {
                return Err(FsError::Stale);
            };
            let mut encoded = Allocation::new(crate::ext4::Volume::MAX_ACL_BYTES, 1)?;
            let length = source.inode().with_acl(|src| {
                let src = src.unwrap_or_else(|| Self::fallback_acl(from, old, source.inode()));
                if !matches!(ctx, AccessContext::Kernel)
                    && !ctx.administers_files(from)
                    && !matches!(
                        ctx,
                        AccessContext::Authenticated(subject)
                            if subject.active() && src.owner == subject.principal.uuid
                    )
                {
                    return Err(FsError::AccessDenied);
                }
                target.inode().with_acl(|dst| {
                    let dst = dst.unwrap_or_else(|| Self::fallback_acl(to, new, target.inode()));
                    if src.owner != dst.owner {
                        return Err(FsError::AccessDenied);
                    }
                    dst.encode(encoded.as_mut_slice())
                        .map_err(|_| FsError::NoSpace)
                })
            })?;
            Some((encoded, length))
        } else {
            None
        };
        {
            let topology = self.topology.lock()?;
            let mount = from.mount().id;
            if topology.protects_entry(mount, source.id)
                || destination
                    .as_ref()
                    .is_some_and(|target| topology.protects_entry(mount, target.id))
            {
                return Err(FsError::Busy);
            }
        }
        let insertion = PreparedEntry::new(new_membership(new_name, source.inode().clone())?)?;
        let next = to_dir.as_deref().unwrap_or(&from_dir).next_cookie()?;
        let _revision = from.inode().instance().revision.change();
        let acl = preserved_acl
            .as_ref()
            .map(|(encoded, length)| {
                Acl::decode(&encoded.as_slice()[..*length], directory).map_err(|_| FsError::Io)
            })
            .transpose()?;
        volume.rename_entry(
            crate::ext4::RenameSource {
                parent: from.inode().ext4_number()?,
                name: old,
                inode: source.inode().ext4_number()?,
            },
            crate::ext4::RenameTarget {
                parent: to.inode().ext4_number()?,
                name: new,
                inode: destination
                    .as_ref()
                    .map(|entry| entry.inode().ext4_number())
                    .transpose()?,
            },
            acl,
        )?;
        source.attached.store(false, Ordering::Release);
        let old_entry = from_dir.unlink(&source);
        let target = to_dir.as_deref_mut().unwrap_or(&mut from_dir);
        let replaced = destination.as_ref().map(|entry| {
            entry.attached.store(false, Ordering::Release);
            target.unlink(entry)
        });
        target.commit(insertion, next);
        from.inode().notify_directory_change();
        if !from.same(to) {
            to.inode().notify_directory_change();
        }
        source.inode().notify_directory_change();
        if let Some(destination) = &destination {
            destination.inode().notify_directory_change();
        }
        drop(target_guard);
        drop(to_dir);
        drop(from_dir);
        drop(old_entry);
        drop(replaced);
        Ok(())
    }

    fn is_sticky_child(parent: &Location, name: &[u8], directory: bool) -> bool {
        directory
            && ((parent.root && (name == b"tmp" || name == b"mnt"))
                || (parent.is_primary_data_root() && name == b"shared"))
    }

    fn fallback_acl(parent: &Location, name: &[u8], inode: &Inode) -> Acl<'static> {
        let directory = inode.kind() == Kind::Directory;
        let access = if Self::is_sticky_child(parent, name, directory) {
            Policy::basic(acl::ALL, acl::ALL).unwrap()
        } else if directory {
            Policy::basic(acl::ALL, acl::READ | acl::EXECUTE | acl::METADATA).unwrap()
        } else {
            Policy::DEFAULT_FILE
        };
        Acl {
            owner: acl::SYSTEM,
            access,
            defaults: directory.then_some(Defaults::BUILTIN),
        }
    }

    /// Rename within one writable mount. Retained descriptors pin their
    /// inode. Previously resolved locations retain their historical bindings.
    /// A mount crossing requires searchable parents and permitted names.
    /// It returns EXDEV before checking authority to mutate either parent.
    /// A source-directory constraint is checked under the ext4 namespace
    /// writer and parent locks, against the entry that will be moved.
    pub fn rename<A: Bytes + ?Sized, B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        from: &Location,
        old_name: &A,
        to: &Location,
        new_name: &B,
        source_directory: bool,
    ) -> FsResult<()> {
        self.rename_with_options(
            ctx,
            from,
            old_name,
            to,
            new_name,
            RenameOptions {
                source_directory,
                ..RenameOptions::default()
            },
        )
    }

    pub fn mount(
        &self,
        ctx: &AccessContext,
        covered: &Location,
        instance: &Strong<Instance>,
    ) -> FsResult<()> {
        self.mount_existing(ctx, covered, instance, None).map(drop)
    }

    /// Attach over a retained directory. Runtime callers must explicitly
    /// approve hiding its contents. Nested mount points cannot be hidden.
    pub(crate) fn mount_existing(
        &self,
        ctx: &AccessContext,
        covered: &Location,
        instance: &Strong<Instance>,
        cover_nonempty: Option<bool>,
    ) -> FsResult<Strong<Mount>> {
        self.belongs(covered)?;
        ctx.check(covered, Access::Mutate)?;
        if covered.root {
            return Err(FsError::Busy);
        }
        if covered.host().is_some() {
            return Err(FsError::Unsupported);
        }
        self.check_stable_mount_parent(covered)?;
        let mount = Self::prepare_mount(instance, Some(covered.clone()))?;
        let mut link = Owned::new(MountLink {
            mount: Some(mount.clone()),
            next: None,
        })?;
        let parent = covered.parent.as_ref().ok_or(FsError::Busy)?;
        let _writer = match covered.inode().instance().volume() {
            Some(volume) => volume.namespace_lock()?,
            None => None,
        };
        #[cfg(feature = "qualification")]
        crate::vfs_tests::checkpoint(4);
        let parent_guard = Self::directory(parent)?;
        let target_guard = Self::directory(covered)?;
        ctx.check_path(covered, Access::Mutate)?;
        parent.check_sticky(ctx, covered.inode())?;
        if instance.runtime_ramfs {
            // Preserve the mount point's policy at publication. The new
            // root and its ACL storage are private until insertion succeeds.
            let inode = mount.root.as_ref().unwrap().inode();
            covered.with_acl(|acl| inode.set_acl(acl))?;
        }
        #[cfg(feature = "qualification")]
        crate::vfs_tests::checkpoint(7);
        {
            let mut topology = self.topology.lock()?;
            if cover_nonempty.is_some()
                && topology.protects_entry(covered.mount().id, covered.entry().id)
            {
                return Err(FsError::Busy);
            }
            let mut ancestor = Some(covered);
            while let Some(a) = ancestor {
                if !a.attached() {
                    return Err(FsError::NotFound);
                }
                if topology.covering(a).is_some() {
                    return Err(FsError::Busy);
                }
                ancestor = a.parent.as_ref();
            }
            if cover_nonempty == Some(false) && !target_guard.names.is_empty() {
                return Err(FsError::NotEmpty);
            }
            instance
                .mounted
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| FsError::Busy)?;
            let _revision = self.topology_revision.change();
            link.next = topology.head.take();
            topology.head = Some(link);
        }
        drop(target_guard);
        parent.inode().notify_directory_change();
        covered.inode().notify_directory_change();
        drop(parent_guard);
        Ok(mount)
    }
    /// Publish a freshly created ramfs cover and its mount together. The
    /// caller passes a resolved parent. All preparation, including ext4 root
    /// decoding, finishes before the insertion and topology locks are held.
    pub(crate) fn mount_child(
        &self,
        parent: &Location,
        name: &[u8],
        instance: &Strong<Instance>,
    ) -> FsResult<()> {
        self.mount_new_child(&AccessContext::Kernel, parent, name, instance)
            .map(drop)
    }

    /// Publish a new directory and mount atomically in the namespace. For
    /// ext4, the parent writer and directory guards span the journal commit.
    pub(crate) fn mount_new_child<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        instance: &Strong<Instance>,
    ) -> FsResult<Strong<Mount>> {
        self.mount_child_scoped(ctx, parent, name, instance, None)
    }

    /// Scope a fresh mount to the life and identity of a signed-in session.
    pub(crate) fn mount_child_scoped<B: Bytes + ?Sized>(
        &self,
        ctx: &AccessContext,
        parent: &Location,
        name: &B,
        instance: &Strong<Instance>,
        session: Option<Strong<crate::login::Session>>,
    ) -> FsResult<Strong<Mount>> {
        self.belongs(parent)?;
        name_valid(name)?;
        ctx.check(parent, Access::Mutate)?;
        ctx.check_name(parent, name)?;
        let parent_instance = parent.inode().instance();
        self.check_stable_mount_parent(parent)?;
        let volume = parent_instance.volume();
        if !parent.writable_data() {
            return Err(FsError::ReadOnly);
        }
        let _writer = match volume {
            Some(volume) => volume.namespace_lock()?,
            None if matches!(parent_instance.backend, Backend::Ramfs) => None,
            None => return Err(FsError::Unsupported),
        };
        let root = Instance::root(instance)?;
        #[cfg(not(feature = "qualification"))]
        let transient_cover =
            matches!(parent_instance.backend, Backend::Ramfs) && instance.removable_attachment();
        #[cfg(feature = "qualification")]
        let transient_cover = false;
        #[cfg(feature = "m23-tests")]
        let allocation_fixture = crate::m23_tests::mount_allocations();
        let prepare = |inode| {
            let (covered, entry) = Self::prepare_insert(parent, name, inode, FileHome::Historical)?;
            let mount = Self::wrap_mount(root, Some(covered), transient_cover, session)?;
            let link = Owned::new(MountLink {
                mount: Some(mount.clone()),
                next: None,
            })?;
            Ok((entry, mount, link))
        };
        let ramfs = if volume.is_none() {
            Some(Inode::new(parent_instance, Kind::Directory)?)
        } else {
            None
        };
        // Allocate the mount before publishing the covered directory.
        let (prepared, disk_prepare) = match ramfs {
            Some(inode) => (Some(prepare(inode)?), None),
            None => (None, Some(prepare)),
        };
        #[cfg(feature = "m23-tests")]
        {
            drop(allocation_fixture);
            crate::m23_tests::before_mount_commit();
        }
        let mut dir = Self::directory(parent)?;
        ctx.check_path(parent, Access::Mutate)?;
        let prepared_acl = if matches!(ctx, AccessContext::Authenticated(_)) {
            let mut bytes = Allocation::new(crate::ext4::Volume::MAX_ACL_BYTES, 1)?;
            let len = parent.with_acl(|acl| {
                acl.child(ctx.owner(), true, None)
                    .encode(bytes.as_mut_slice())
                    .map_err(|_| FsError::NoSpace)
            })?;
            Some((bytes, len))
        } else {
            None
        };
        let acl = prepared_acl
            .as_ref()
            .map(|(bytes, len)| {
                Acl::decode(&bytes.as_slice()[..*len], true).map_err(|_| FsError::Io)
            })
            .transpose()?;
        if let (Some((entry, _, _)), Some(acl)) = (&prepared, acl) {
            membership(&entry.cookie.value).inode().set_acl(acl)?;
        }
        let mut topology = self.topology.lock()?;
        let mut ancestor = Some(parent);
        while let Some(location) = ancestor {
            if !location.attached() {
                return Err(FsError::NotFound);
            }
            if topology.covering(location).is_some() {
                return Err(FsError::Busy);
            }
            ancestor = location.parent.as_ref();
        }
        if dir.name(name).is_some() {
            return Err(FsError::Exists);
        }
        let next = dir.next_cookie()?;
        instance
            .mounted
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| FsError::Busy)?;
        let _revision = self.topology_revision.change();
        if let Some((prepared, mount, mut link)) = prepared {
            dir.commit(prepared, next);
            link.next = topology.head.take();
            topology.head = Some(link);
            parent.inode().notify_directory_change();
            return Ok(mount);
        }
        // The ext4 namespace writer serializes covering/removal in this
        // instance. Other instances cannot hide a live mount or its ancestors.
        drop(topology);
        let result = parent.inode().create_ext4(
            name,
            crate::ext4::NewEntry::Directory(0o755, 0),
            crate::ext4::CreateAttrs {
                acl,
                ..Default::default()
            },
            disk_prepare.unwrap(),
        );
        let (prepared, mount, mut link) = match result {
            Ok(prepared) => prepared,
            Err(error) => {
                instance.mounted.store(false, Ordering::Release);
                return Err(error);
            }
        };
        let mut topology = self.topology.cleanup();
        dir.commit(prepared, next);
        link.next = topology.head.take();
        topology.head = Some(link);
        parent.inode().notify_directory_change();
        Ok(mount)
    }

    pub(crate) fn mount_path<O: Output + ?Sized>(
        &self,
        mount: &Mount,
        dst: &mut O,
    ) -> FsResult<usize> {
        self.path(&AccessContext::Kernel, mount.covered.as_ref().unwrap(), dst)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn location_mount_path<O: Output + ?Sized>(
        &self,
        location: &Location,
        dst: &mut O,
    ) -> FsResult<usize> {
        if location.mount().covered.is_some() {
            self.mount_path(location.mount(), dst)
        } else if dst.capacity() != 0 {
            dst.put(0, b"/");
            Ok(1)
        } else {
            Err(FsError::Range)
        }
    }

    pub(crate) fn check_mount_directory(&self, dir: &Location, allow_cover: bool) -> FsResult<()> {
        if dir.root {
            return Err(FsError::Busy);
        }
        if dir.host().is_some() {
            return Err(FsError::Unsupported);
        }
        let guard = Self::directory(dir)?;
        if !allow_cover && !guard.names.is_empty() {
            return Err(FsError::NotEmpty);
        }
        Ok(())
    }

    fn check_stable_mount_parent(&self, _location: &Location) -> FsResult<()> {
        #[cfg(not(feature = "qualification"))]
        if _location
            .inode()
            .instance()
            .volume()
            .is_some_and(crate::ext4::Volume::removable_attachment)
        {
            return Err(FsError::Unsupported);
        }
        Ok(())
    }

    pub(crate) fn mount_instance(mount: &Mount) -> &Instance {
        mount.root.as_ref().unwrap().inode().instance()
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn mount_busy(mount: &Strong<Mount>) -> bool {
        mount.count() != 2
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn mount_session_ended(mount: &Mount) -> bool {
        mount
            .session
            .as_ref()
            .is_some_and(|session| !session.active())
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn mount_allows_session(
        mount: &Mount,
        session: Option<&crate::login::Session>,
    ) -> bool {
        mount.session.as_ref().is_none_or(|owner| {
            session.is_some_and(|session| session.active() && core::ptr::eq(session, &**owner))
        })
    }

    /// Attach a fresh instance over an existing empty native directory.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn mount_ramfs(&self, ctx: &AccessContext, target: &Location) -> FsResult<()> {
        if target.reserved_storage_cover() || !target.has_native_acl() {
            return Err(FsError::Busy);
        }
        let instance = Instance::runtime_ramfs()?;
        self.mount_existing(ctx, target, &instance, Some(false))
            .map(drop)
    }

    /// Take the second mount reference needed by unmount(), releasing the
    /// resolved location so it does not count as a busy user.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn unmount_ramfs(&self, ctx: &AccessContext, target: Location) -> FsResult<()> {
        self.belongs(&target)?;
        if !target.root || !target.inode().instance().runtime_ramfs {
            return Err(FsError::Invalid);
        }
        let mount = target.mount().clone();
        let covered = mount.covered.as_ref().unwrap();
        ctx.check_path(covered, Access::Mutate)?;
        let parent = covered.parent.as_ref().unwrap();
        parent.check_sticky(ctx, covered.inode())?;
        drop(target);
        self.unmount(&mount, || {})
    }

    /// The runtime registry and topology own one reference each. Lookup pins
    /// the mount under topology protection before publishing any Location.
    /// With precisely those counts, neither an open, cwd, child mount nor
    /// an in-flight lookup can outlive detach.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn unmount(&self, mount: &Strong<Mount>, finish: impl FnOnce()) -> FsResult<()> {
        self.detach_mount(mount, false, finish)
    }

    /// Open references retain the failed volume until release. Nested mounts
    /// are excluded at admission for dynamically removable volumes.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn detach_lost_mount(&self, mount: &Strong<Mount>) -> FsResult<()> {
        self.detach_mount(mount, true, || {})
    }

    #[cfg(not(feature = "qualification"))]
    fn detach_mount(
        &self,
        mount: &Strong<Mount>,
        lost: bool,
        finish: impl FnOnce(),
    ) -> FsResult<()> {
        let mut topology = self.topology.lock()?;
        if !lost && Self::mount_busy(mount) {
            return Err(FsError::Busy);
        }
        let mut at = &mut topology.head;
        while at
            .as_ref()
            .is_some_and(|link| link.mount.as_ref().unwrap().id != mount.id)
        {
            at = &mut at.as_mut().unwrap().next;
        }
        let _revision = self.topology_revision.change();
        let mut removed = at.take().ok_or(FsError::NotFound)?;
        finish();
        *at = removed.next.take();
        drop(topology);
        if let Some(covered) = mount.covered.as_ref() {
            if mount.transient_cover {
                // Remove only the empty directory this mount created. A
                // concurrent insertion or replacement keeps its own entry.
                let _ = self.remove_pinned(&AccessContext::Kernel, covered, true);
            }
            if let Some(parent) = covered.parent.as_ref() {
                parent.inode().notify_directory_change();
            }
        }
        drop(removed);
        Ok(())
    }

    pub fn metadata(&self, ctx: &AccessContext, loc: &Location) -> FsResult<Metadata> {
        self.belongs(loc)?;
        loc.metadata(ctx)
    }
    pub fn read(
        &self,
        ctx: &AccessContext,
        loc: &Location,
        offset: u64,
        dst: &mut [u8],
    ) -> FsResult<usize> {
        self.belongs(loc)?;
        loc.read(ctx, offset, dst)
    }
    pub fn write(
        &self,
        ctx: &AccessContext,
        loc: &Location,
        offset: u64,
        src: &[u8],
    ) -> FsResult<usize> {
        self.belongs(loc)?;
        loc.write(ctx, offset, src)
    }
    pub fn truncate(&self, ctx: &AccessContext, loc: &Location, size: u64) -> FsResult<()> {
        self.belongs(loc)?;
        loc.truncate(ctx, size)
    }
    /// Explicit cookie, one complete name. Range leaves output untouched.
    pub fn enumerate<O: Output + ?Sized>(
        &self,
        ctx: &AccessContext,
        loc: &Location,
        cookie: u64,
        dst: &mut O,
    ) -> FsResult<Option<DirEntry>> {
        self.belongs(loc)?;
        ctx.check_path(loc, Access::Read)?;
        let guard = Self::directory(loc)?;
        if cookie < 2 {
            return Self::dot_entry(loc, cookie, dst).map(Some);
        }
        let entry = guard.successor(cookie);
        let record = if let Some(entry) = &entry {
            // Enumeration and lookup identify the same visible mounted inode.
            let topology = self.topology.lock()?;
            let visible = topology
                .covering_entry(loc.mount().id, entry.id)
                .map(|mount| mount.root.as_ref().unwrap().inode().clone())
                .unwrap_or_else(|| entry.inode().clone());
            Some(DirEntry {
                inode: visible.identity(),
                kind: visible.kind(),
                name_len: entry.name.len(),
                next_cookie: entry.cookie.load(Ordering::Relaxed),
                executable_hint: visible.executable_hint(),
            })
        } else {
            None
        };
        drop(guard);
        // A rename may have detached an ancestor during enumeration. Check
        // again before returning an entry, EOF or a buffer-size error.
        ctx.check_path(loc, Access::Read)?;
        if let Some(entry) = entry {
            if dst.capacity() < entry.name.len() {
                return Err(FsError::Range);
            }
            entry.name.copy(dst, 0);
        }
        Ok(record)
    }

    fn dot_entry<O: Output + ?Sized>(
        loc: &Location,
        cookie: u64,
        dst: &mut O,
    ) -> FsResult<DirEntry> {
        let (name, target) = if cookie == 0 {
            (&b"."[..], loc)
        } else {
            (&b".."[..], loc.parent.as_ref().unwrap_or(loc))
        };
        if dst.capacity() < name.len() {
            return Err(FsError::Range);
        }
        dst.put(0, name);
        Ok(DirEntry {
            inode: target.inode().identity(),
            kind: Kind::Directory,
            name_len: name.len(),
            next_cookie: cookie + 1,
            executable_hint: false,
        })
    }

    /// Perform external I/O before pinning any process VM output. Only a
    /// new host cookie needs publication after delivery.
    pub(crate) fn stage_enumerate_open<'a, O: Output + ?Sized>(
        &self,
        ctx: &AccessContext,
        file: &'a crate::device::OpenFile,
        cookie: u64,
        dst: &mut O,
    ) -> FsResult<StagedEnumeration<'a>> {
        let Some((session, node)) = file.host() else {
            return Ok(StagedEnumeration {
                entry: self.enumerate(ctx, file, cookie, dst)?,
                continuation: None,
            });
        };
        self.belongs(file)?;
        ctx.check(file, Access::Read)?;
        Self::host_directory(file)?;
        if cookie < 2 {
            // Even a dot-only read must report daemon loss.
            session.attributes(node.id())?;
            return Ok(StagedEnumeration {
                entry: Some(Self::dot_entry(file, cookie, dst)?),
                continuation: None,
            });
        }
        let mut stream = file.directory.lock()?;
        if stream.is_none() {
            *stream = Some(DirectoryStream::new(session, node.id())?);
        }
        Ok(match stream.as_ref().unwrap().stage(cookie, dst)? {
            Some((entry, continuation)) => StagedEnumeration {
                entry: Some(entry),
                continuation: Some((stream, continuation)),
            },
            None => StagedEnumeration {
                entry: None,
                continuation: None,
            },
        })
    }

    pub fn path<O: Output + ?Sized>(
        &self,
        ctx: &AccessContext,
        loc: &Location,
        dst: &mut O,
    ) -> FsResult<usize> {
        self.location_path(ctx, loc, dst, false)
    }

    /// Reconstruct a retained location's absolute path with current metadata
    /// authority. A visible-path consumer cannot use covered locations.
    pub(crate) fn location_path<O: Output + ?Sized>(
        &self,
        ctx: &AccessContext,
        loc: &Location,
        dst: &mut O,
        require_visible: bool,
    ) -> FsResult<usize> {
        self.belongs(loc)?;
        ctx.check(loc, Access::Metadata)?;
        Self::validate_host_path(loc)?;
        self.write_path(loc, dst, Self::path_size(loc)?, require_visible)
    }

    /// Name the native location selected by lookup using its immutable
    /// membership chain. Fail if a component detached or is hidden by a mount.
    /// The caller has already authorized lookup and must validate any sampled
    /// revisions before acting on this name.
    pub(crate) fn resolved_native_path(
        &self,
        loc: &Location,
        mut observe: impl FnMut(&Strong<Instance>) -> FsResult<()>,
    ) -> FsResult<Segmented> {
        self.belongs(loc)?;
        let mut at = Some(loc);
        while let Some(place) = at {
            observe(place.witness_instance()?)?;
            at = place.parent.as_ref();
        }
        let count = Self::path_size(loc)?;
        let mut bytes = Segmented::new(count)?;
        self.write_path(loc, &mut bytes.writer(), count, true)?;
        Ok(bytes)
    }

    /// Serialize the immutable name of an already admitted location.
    /// A rename after admission does not change this startup path.
    pub(crate) fn admitted_image_path(&self, loc: &Location) -> FsResult<Segmented> {
        self.belongs(loc)?;
        let count = Self::path_size_with_visibility(loc, false)?;
        let mut bytes = Segmented::new(count)?;
        Self::copy_place_path(loc, &mut bytes.writer(), count);
        Ok(bytes)
    }

    fn path_size(loc: &Location) -> FsResult<usize> {
        Self::path_size_with_visibility(loc, true)
    }

    fn path_size_with_visibility(loc: &Location, require_attached: bool) -> FsResult<usize> {
        let mut len = 0usize;
        let mut at = Some(loc);
        while let Some(a) = at {
            if require_attached && !a.attached() {
                return Err(FsError::NotFound);
            }
            if a.parent.is_some() {
                len = len
                    .checked_add(a.name().len())
                    .and_then(|n| n.checked_add(1))
                    .ok_or(FsError::Overflow)?;
            }
            at = a.parent.as_ref();
        }
        Ok(len.max(1))
    }

    fn write_path<O: Output + ?Sized>(
        &self,
        loc: &Location,
        dst: &mut O,
        count: usize,
        require_visible: bool,
    ) -> FsResult<usize> {
        if dst.capacity() < count {
            return Err(FsError::Range);
        }
        // Ancestors can detach between passes: use topology to validate the chain
        // once more and copy immutable names without any backend lock/allocation.
        let topology = self.topology.lock()?;
        let mut at = Some(loc);
        while let Some(a) = at {
            if !a.attached() || require_visible && topology.covering(a).is_some() {
                return Err(FsError::NotFound);
            }
            at = a.parent.as_ref();
        }
        Self::copy_place_path(loc, dst, count);
        Ok(count)
    }

    fn copy_place_path<O: Output + ?Sized>(loc: &Location, dst: &mut O, count: usize) {
        if loc.parent.is_none() {
            dst.put(0, b"/");
            return;
        }
        let mut end = count;
        let mut at = Some(loc);
        while let Some(a) = at {
            if a.parent.is_some() {
                let name = a.name();
                end -= name.len();
                name.copy(dst, end);
                end -= 1;
                dst.put(end, b"/");
            }
            at = a.parent.as_ref();
        }
        assert_eq!(end, 0);
    }
}
impl Topology {
    fn covering_entry(&self, mount_id: u64, entry_id: u64) -> Option<Strong<Mount>> {
        let mut next = self.head.as_ref();
        while let Some(link) = next {
            let mount = link.mount.as_ref().unwrap();
            if mount
                .covered
                .as_ref()
                .is_some_and(|c| c.mount().id == mount_id && c.entry().id == entry_id)
            {
                return Some(mount.clone());
            }
            next = link.next.as_ref();
        }
        None
    }
    fn protects_entry(&self, mount_id: u64, entry_id: u64) -> bool {
        let mut next = self.head.as_ref();
        while let Some(link) = next {
            let mut ancestor = link.mount.as_ref().unwrap().covered.as_ref();
            while let Some(a) = ancestor {
                if a.mount().id == mount_id && a.entry().id == entry_id {
                    return true;
                }
                ancestor = a.parent.as_ref();
            }
            next = link.next.as_ref();
        }
        false
    }
}
#[cfg(feature = "qualification")]
impl Namespace {
    pub fn test_cookie_exhaustion(&self, dir: &Location) {
        Self::directory(dir).unwrap().next_cookie = u64::MAX;
        assert_eq!(
            self.create(&AccessContext::Kernel, dir, b"overflow", Kind::File)
                .err(),
            Some(FsError::Overflow)
        );
        assert!(Self::directory(dir).unwrap().names.is_empty());
    }
}
