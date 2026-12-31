//! Shared namespace nodes with explicit ramfs, device and ext4 storage.
use crate::memory::{Frame, ReadTarget};
use crate::{
    ext4,
    fs_ref::{Pending, Retire, Strong},
    fuse,
    heap::Allocation,
    ramfs::{Pages, Retired, identity, interval},
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::WaitQueue,
    vfs::{Directory, FileTime, FsError, FsResult, Guard, Kind, Metadata, Sleeping},
    vfs_revision::Revision,
};
use core::{
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicBool, AtomicPtr, Ordering},
};
use gultall_core::acl::Acl;
pub(crate) enum Backend {
    Ramfs,
    #[cfg_attr(feature = "qualification", allow(dead_code))]
    EmptyDirectory,
    Snapshot,
    Devices,
    Reports,
    Ext4(ext4::Volume),
    #[cfg_attr(feature = "qualification", allow(dead_code))]
    Host(Strong<fuse::Session>),
}
pub struct Instance {
    pub(crate) backend: Backend,
    pub(crate) runtime_ramfs: bool,
    pub(crate) id: u64,
    pub(crate) mounted: AtomicBool,
    pub(crate) revision: Revision,
}
impl Instance {
    pub fn new() -> FsResult<Strong<Self>> {
        Self::with_backend(Backend::Ramfs)
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn runtime_ramfs() -> FsResult<Strong<Self>> {
        Self::allocate(Backend::Ramfs, true)
    }
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn empty_directory() -> FsResult<Strong<Self>> {
        Self::with_backend(Backend::EmptyDirectory)
    }
    pub fn devices() -> FsResult<Strong<Self>> {
        Self::with_backend(Backend::Devices)
    }
    pub(crate) fn reports() -> FsResult<Strong<Self>> {
        Self::with_backend(Backend::Reports)
    }
    pub fn ext4(volume: ext4::Volume) -> FsResult<Strong<Self>> {
        Self::with_backend(Backend::Ext4(volume))
    }
    #[cfg_attr(feature = "qualification", allow(dead_code))]
    pub(crate) fn host(session: &Strong<fuse::Session>) -> FsResult<Strong<Self>> {
        Self::with_backend(Backend::Host(session.clone()))
    }
    pub(crate) fn host_session(&self) -> Option<&Strong<fuse::Session>> {
        match &self.backend {
            Backend::Host(session) => Some(session),
            _ => None,
        }
    }
    pub(crate) fn volume(&self) -> Option<&ext4::Volume> {
        match &self.backend {
            Backend::Ext4(volume) => Some(volume),
            _ => None,
        }
    }
    pub(crate) fn read_only(&self) -> bool {
        matches!(
            self.backend,
            Backend::EmptyDirectory | Backend::Snapshot | Backend::Reports | Backend::Ext4(_)
        )
    }
    pub(crate) fn writable_data(&self) -> bool {
        match &self.backend {
            Backend::EmptyDirectory | Backend::Snapshot | Backend::Reports => false,
            Backend::Ext4(volume) => volume.writable_data(),
            #[cfg(not(feature = "qualification"))]
            Backend::Host(session) => session.local().is_none_or(|disk| !disk.read_only()),
            _ => true,
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn removable_attachment(&self) -> bool {
        self.volume()
            .is_some_and(ext4::Volume::removable_attachment)
            || self
                .host_session()
                .is_some_and(|session| session.local().is_some())
    }
    pub(crate) fn root(instance: &Strong<Self>) -> FsResult<Strong<Inode>> {
        if let Some(session) = instance.host_session() {
            return Inode::remote(instance, fuse::RemoteNode::root(session), Kind::Directory);
        }
        let Some(volume) = instance.volume() else {
            return Inode::new(instance, Kind::Directory);
        };
        let inode = ext4::Reader::new(volume)?.inode(2).inspect_err(|error| {
            crate::klog::public!("ext4: root inode 2 could not be read ({error:?})");
        })?;
        if inode.file_type != 2 {
            return Err(FsError::Io);
        }
        let root = Inode::ext4(instance, inode, 2)?;
        drop(root.directory().inspect_err(|error| {
            crate::klog::public!("ext4: root directory could not be loaded ({error:?})");
        })?);
        Ok(root)
    }
    fn with_backend(backend: Backend) -> FsResult<Strong<Self>> {
        Self::allocate(backend, false)
    }

    fn allocate(backend: Backend, runtime_ramfs: bool) -> FsResult<Strong<Self>> {
        Ok(Strong::new(Self {
            id: identity()?,
            backend,
            runtime_ramfs,
            mounted: AtomicBool::new(false),
            revision: Revision::new(),
        })?)
    }
}
impl Retire for Instance {
    fn retire(&mut self, _: &mut Pending) {}
}
pub struct Inode {
    pub(crate) id: u64,
    kind: Kind,
    executable_hint: bool,
    backing: Option<Backing>,
    acl: Sleeping<Option<Allocation>>,
    pub(crate) data: Sleeping<Data>,
    local_times: Lock<[FileTime; 3]>,
    content_revision: Revision,
    directory_changes: DirectoryWatch,
}
struct DirectoryChanges {
    generation: u64,
    waiters: WaitQueue,
}

impl DirectoryChanges {
    const fn new() -> Self {
        Self {
            generation: 1,
            waiters: WaitQueue::new(),
        }
    }
}

pub(crate) struct DirectoryWatch(Lock<DirectoryChanges>);

impl DirectoryWatch {
    pub(crate) const fn new() -> Self {
        Self(Lock::new(DirectoryChanges::new()))
    }

    pub(crate) fn notify(&self) {
        let flags = crate::arch::disable();
        let mut wakes = WakeBatch::new();
        {
            let mut changes = self.0.lock();
            changes.generation = changes.generation.saturating_add(1);
            changes.waiters.wake_all(&mut wakes);
        }
        wakes.publish();
        crate::arch::restore(flags);
    }

    pub(crate) fn cancel(&self, observer: &DirectoryObserver) {
        let flags = crate::arch::disable();
        let mut wakes = WakeBatch::new();
        {
            let mut changes = self.0.lock();
            observer.canceled.store(true, Ordering::Relaxed);
            let waiter = observer.waiter.load(Ordering::Relaxed);
            if !waiter.is_null() {
                changes.waiters.remove(waiter);
                wakes.wake(waiter);
            }
        }
        wakes.publish();
        crate::arch::restore(flags);
    }

    // The condition lock orders changes and cancellation with park registration.
    // The waiter retains the open description and owner across the park.
    pub(crate) fn wait(
        &self,
        caller: &Task,
        observer: &DirectoryObserver,
        since: u64,
    ) -> FsResult<u64> {
        let current = task::current();
        loop {
            let flags = crate::arch::disable();
            let mut changes = self.0.lock();
            let result =
                if observer.canceled.load(Ordering::Relaxed) || caller.cancellation_requested() {
                    Some(Err(FsError::Cancelled))
                } else if changes.generation == u64::MAX {
                    Some(Err(FsError::Overflow))
                } else if since != changes.generation {
                    Some(Ok(changes.generation))
                } else if !observer.waiter.load(Ordering::Relaxed).is_null() {
                    Some(Err(FsError::Busy))
                } else {
                    None
                };
            if let Some(result) = result {
                drop(changes);
                crate::arch::restore(flags);
                return result;
            }
            task::prepare_park(current);
            observer.waiter.store(current, Ordering::Relaxed);
            changes.waiters.push(current);
            drop(changes);
            task::park_job_boundary(flags);
            let mut changes = self.0.lock();
            changes.waiters.remove(current);
            observer
                .waiter
                .store(core::ptr::null_mut(), Ordering::Relaxed);
        }
    }
}

/// Cancellation belongs to a single open description. This open's inode
/// condition serializes the observer fields with wait registration/removal.
pub(crate) struct DirectoryObserver {
    canceled: AtomicBool,
    waiter: AtomicPtr<Task>,
}

impl DirectoryObserver {
    pub const fn new() -> Self {
        Self {
            canceled: AtomicBool::new(false),
            waiter: AtomicPtr::new(core::ptr::null_mut()),
        }
    }
}

fn local_times(tracked: bool) -> Lock<[FileTime; 3]> {
    let now = if tracked {
        ext4::current_time()
    } else {
        i64::MIN
    };
    Lock::new([FileTime::from_seconds(now); 3])
}

impl Inode {
    /// The syscall pins its validated user pages before taking the inode lock.
    /// Only the RAM backend may use these operations while the VM lock is held.
    pub(crate) fn read_ram(
        &self,
        offset: u64,
        dst: &crate::memory::ResidentIo<'_>,
    ) -> FsResult<usize> {
        interval(offset, dst.len)?;
        let data = self.data.lock()?;
        let Data::File(pages) = &*data else {
            return Err(FsError::Unsupported);
        };
        let count = pages.read_into(offset, ReadTarget::Resident(dst));
        if count != 0 {
            self.touch_local(true);
        }
        Ok(count)
    }

    pub(crate) fn write_ram(
        &self,
        offset: Option<u64>,
        src: &crate::memory::ResidentIo<'_>,
    ) -> FsResult<usize> {
        let _change = self.content_revision.change();
        let mut data = self.data.lock()?;
        let Data::File(pages) = &mut *data else {
            return Err(FsError::Unsupported);
        };
        let offset = offset.unwrap_or(pages.size);
        interval(offset, src.len)?;
        let mut done = 0;
        while done < src.len {
            let at = offset + done as u64;
            let within = (at % 4096) as usize;
            let count = (4096 - within).min(src.len - done);
            let frame = match pages.ensure(at / 4096) {
                Ok(frame) => frame,
                Err(_) if done != 0 => break,
                Err(error) => return Err(error),
            };
            src.write_to_frame(done, frame, within, count);
            pages.size = pages.size.max(at + count as u64);
            done += count;
        }
        if done != 0 {
            self.touch_local(false);
        }
        Ok(done)
    }

    pub(crate) fn content_revision(&self) -> FsResult<u64> {
        if self.kind != Kind::File {
            return Err(FsError::Unsupported);
        }
        if let Some(disk) = self.disk() {
            return disk.volume().content_revision(disk.inode.number);
        }
        if self.remote_node().is_some() {
            return Err(FsError::Unsupported);
        }
        self.content_revision.sample().ok_or(FsError::Busy)
    }

    fn touch_local(&self, access: bool) {
        let now = ext4::current_time();
        if now != i64::MIN {
            let now = FileTime::from_seconds(now);
            let mut times = self.local_times.lock();
            if access {
                times[2] = times[2].max(now);
            } else {
                times[1] = now;
            }
        }
    }

    pub(crate) fn set_times(
        &self,
        access: Option<FileTime>,
        modification: Option<FileTime>,
    ) -> FsResult<()> {
        if let Some((session, node)) = self.remote_node() {
            return session.set_times(node.id(), access, modification);
        }
        if let Some(disk) = self.disk() {
            return self
                .instance()
                .volume()
                .unwrap()
                .set_times(&disk.inode, access, modification);
        }
        if !matches!(self.instance().backend, Backend::Ramfs) || self.kind == Kind::Device {
            return Err(FsError::Unsupported);
        }
        let mut times = self.local_times.lock();
        if let Some(time) = modification {
            times[1] = time;
        }
        if let Some(time) = access {
            times[2] = time;
        }
        Ok(())
    }
}

enum Backing {
    Local(Strong<Instance>),
    Ext4(Strong<DiskInode>),
    Remote(Option<Strong<Instance>>, fuse::RemoteNode),
}

struct DiskInode {
    instance: Option<Strong<Instance>>,
    inode: ext4::Inode,
    parent: u32,
    tracked: AtomicBool,
}

impl DiskInode {
    fn volume(&self) -> &ext4::Volume {
        self.instance.as_ref().unwrap().volume().unwrap()
    }
}

impl Retire for DiskInode {
    fn retire(&mut self, pending: &mut Pending) {
        if *self.tracked.get_mut() {
            self.volume().retire_inode(self.inode.number);
        }
        pending.release(self.instance.take());
    }
}

/// One lease on the inode's contents, shared by its mappings and in-flight reads.
pub(crate) struct DiskExecutable {
    disk: Option<Strong<DiskInode>>,
    version: ext4::Inode,
    verified: Lock<Option<ext4::VerifiedRun>>,
}

impl Retire for DiskExecutable {
    fn retire(&mut self, pending: &mut Pending) {
        pending.release(self.release());
    }
}

impl DiskExecutable {
    /// Executable leases exclude content changes and prevent inode-number reuse.
    pub(crate) fn identity(&self) -> (u64, u32) {
        let disk = self.disk.as_ref().unwrap();
        (disk.instance.as_ref().unwrap().id, self.version.number)
    }

    pub(crate) fn len(&self) -> usize {
        self.version.size as usize
    }

    pub(crate) fn read(&self, offset: usize, dst: ReadTarget<'_>) -> FsResult<()> {
        self.disk.as_ref().unwrap().volume().read_executable(
            &self.version,
            &self.verified,
            offset,
            dst,
        )
    }

    fn release(&mut self) -> Option<Strong<DiskInode>> {
        let disk = self.disk.take()?;
        disk.volume().unpin_executable(&self.version);
        Some(disk)
    }
}

impl Drop for DiskExecutable {
    fn drop(&mut self) {
        // Allocation failure drops the unpublished lease without Retire.
        drop(self.release());
    }
}

pub(crate) enum Data {
    Directory(Option<Directory>),
    File(Pages),
    Snapshot(Strong<crate::heap::Segmented>),
    DiskFile,
    #[cfg(not(feature = "qualification"))]
    DeviceAlias(crate::heap::Allocation),
    Remote,
    Device(Option<Strong<crate::device::Device>>),
}
/// Backend boundary: only kernel buffers and typed errors cross this interface.
/// Namespace mutation uses a locked Directory's prepared, infallible commit.
/// Another backend can replace Data/storage without changing path traversal.
pub trait NodeOps {
    fn read(&self, offset: u64, dst: &mut [u8]) -> FsResult<usize>;
    fn write(&self, offset: u64, src: &[u8]) -> FsResult<usize>;
    fn truncate(&self, size: u64) -> FsResult<()>;
}
impl Inode {
    /// Select EOF under the same lock as data and size changes. The caller
    /// stages user bytes before entry and may submit more than one chunk.
    pub(crate) fn append(&self, src: &[u8]) -> FsResult<usize> {
        #[cfg(not(feature = "qualification"))]
        if let Some((session, node)) = self.remote_node() {
            return session.local_write(node.id(), None, src);
        }
        if let Some(disk) = self.disk() {
            return self.instance().volume().unwrap().append(&disk.inode, src);
        }
        let _change = self.content_revision.change();
        let mut data = self.data.lock()?;
        let Data::File(pages) = &mut *data else {
            return Err(FsError::Unsupported);
        };
        let offset = pages.size;
        interval(offset, src.len())?;
        let mut written = 0;
        while written < src.len() {
            match Self::write_page(pages, offset + written as u64, &src[written..]) {
                Ok(n) => written += n,
                Err(_) if written != 0 => break,
                Err(error) => return Err(error),
            }
        }
        if written != 0 {
            self.touch_local(false);
        }
        Ok(written)
    }

    fn write_page(pages: &mut Pages, offset: u64, src: &[u8]) -> FsResult<usize> {
        if src.is_empty() {
            return Ok(0);
        }
        let within = (offset % 4096) as usize;
        let count = (4096 - within).min(src.len());
        let frame = pages.ensure(offset / 4096)?;
        frame.write_bytes(within, &src[..count]);
        pages.size = pages.size.max(offset + count as u64);
        Ok(count)
    }

    pub(crate) fn new(instance: &Strong<Instance>, kind: Kind) -> FsResult<Strong<Self>> {
        Self::local(instance, kind, false)
    }

    pub(crate) fn script_source(bytes: Strong<crate::heap::Segmented>) -> FsResult<Strong<Self>> {
        Ok(Strong::new(Self {
            id: identity()?,
            kind: Kind::File,
            executable_hint: false,
            backing: Some(Backing::Local(Instance::with_backend(Backend::Snapshot)?)),
            acl: Sleeping::new(None),
            directory_changes: DirectoryWatch::new(),
            local_times: local_times(false),
            content_revision: Revision::new(),
            data: Sleeping::new(Data::Snapshot(bytes)),
        })?)
    }
    fn local(
        instance: &Strong<Instance>,
        kind: Kind,
        executable_hint: bool,
    ) -> FsResult<Strong<Self>> {
        if matches!(instance.backend, Backend::Ext4(_) | Backend::Host(_))
            || (matches!(instance.backend, Backend::EmptyDirectory) && kind != Kind::Directory)
        {
            return Err(FsError::ReadOnly);
        }
        if matches!(kind, Kind::Device | Kind::Symlink)
            || (matches!(instance.backend, Backend::Devices | Backend::Reports)
                && kind != Kind::Directory)
        {
            return Err(FsError::Unsupported);
        }
        Ok(Strong::new(Self {
            id: identity()?,
            kind,
            executable_hint,
            backing: Some(Backing::Local(instance.clone())),
            acl: Sleeping::new(None),
            directory_changes: DirectoryWatch::new(),
            local_times: local_times(matches!(instance.backend, Backend::Ramfs)),
            content_revision: Revision::new(),
            data: Sleeping::new(match kind {
                Kind::Directory => Data::Directory(Some(Directory::new())),
                Kind::File => Data::File(Pages::new()),
                Kind::Device | Kind::Symlink => unreachable!(),
            }),
        })?)
    }
    fn ext4(
        instance: &Strong<Instance>,
        inode: ext4::Inode,
        parent: u32,
    ) -> FsResult<Strong<Self>> {
        let (kind, data) = match inode.file_type {
            1 => (Kind::File, Data::DiskFile),
            2 => (Kind::Directory, Data::Directory(None)),
            7 => (Kind::Symlink, Data::DiskFile),
            _ => return Err(FsError::Unsupported),
        };
        let backing = Strong::new(DiskInode {
            instance: Some(instance.clone()),
            inode,
            parent,
            tracked: AtomicBool::new(false),
        })?;
        let number = backing.inode.number;
        let tracked = instance.volume().unwrap().track_inode(number)?;
        backing
            .tracked
            .store(tracked, core::sync::atomic::Ordering::Relaxed);
        Ok(Strong::new(Self {
            id: u64::from(number),
            kind,
            executable_hint: backing.inode.executable_hint,
            backing: Some(Backing::Ext4(backing)),
            acl: Sleeping::new(None),
            directory_changes: DirectoryWatch::new(),
            local_times: local_times(false),
            content_revision: Revision::new(),
            data: Sleeping::new(data),
        })?)
    }
    pub(crate) fn remote(
        instance: &Strong<Instance>,
        node: fuse::RemoteNode,
        kind: Kind,
    ) -> FsResult<Strong<Self>> {
        Ok(Strong::new(Self {
            id: 0, // identity is supplied by the host rather than allocated locally
            kind,
            executable_hint: false,
            backing: Some(Backing::Remote(Some(instance.clone()), node)),
            acl: Sleeping::new(None),
            directory_changes: DirectoryWatch::new(),
            local_times: local_times(false),
            content_revision: Revision::new(),
            data: Sleeping::new(Data::Remote),
        })?)
    }

    pub(crate) fn remote_node(&self) -> Option<(&Strong<fuse::Session>, &fuse::RemoteNode)> {
        match self.backing.as_ref().unwrap() {
            Backing::Remote(instance, node) => {
                Some((instance.as_ref().unwrap().host_session().unwrap(), node))
            }
            _ => None,
        }
    }

    pub(crate) fn identity(&self) -> u64 {
        self.remote_node().map_or(self.id, |(_, node)| node.id())
    }

    fn disk(&self) -> Option<&DiskInode> {
        match self.backing.as_ref().unwrap() {
            Backing::Ext4(disk) => Some(disk),
            Backing::Local(_) | Backing::Remote(..) => None,
        }
    }
    pub(crate) fn ext4_number(&self) -> FsResult<u32> {
        Ok(self.disk().ok_or(FsError::Unsupported)?.inode.number)
    }
    pub(crate) fn instance(&self) -> &Strong<Instance> {
        match self.backing.as_ref().unwrap() {
            Backing::Local(instance) => instance,
            Backing::Ext4(disk) => disk.instance.as_ref().unwrap(),
            Backing::Remote(instance, _) => instance.as_ref().unwrap(),
        }
    }

    /// Borrow one coherent native ACL. Ramfs holds only the inode ACL lock.
    /// Ext4 copies an immutable checkpoint snapshot before invoking the callback.
    pub(crate) fn with_acl<T>(
        &self,
        apply: impl FnOnce(Option<Acl<'_>>) -> FsResult<T>,
    ) -> FsResult<T> {
        let apply = |storage: Option<&Allocation>| {
            let acl = storage
                .map(|bytes| {
                    Acl::decode(bytes.as_slice(), self.kind == Kind::Directory)
                        .map_err(|_| FsError::Io)
                })
                .transpose()?;
            apply(acl)
        };
        match &self.instance().backend {
            Backend::Ramfs => apply(self.acl.lock()?.as_ref()),
            Backend::Ext4(volume) => apply(volume.native_acl(self.ext4_number()?)?.as_ref()),
            _ => Err(FsError::Unsupported),
        }
    }

    /// VFS holds the namespace writer for ext4 and the directory lock for
    /// ramfs directory edits. Published ramfs files use the inode data lock.
    /// Newly created inodes are still private. The bytes are private until publication.
    pub(crate) fn set_acl(&self, acl: Acl<'_>) -> FsResult<()> {
        match &self.instance().backend {
            Backend::Ext4(volume) => volume.set_native_acl(self.ext4_number()?, acl),
            Backend::Ramfs => {
                // Match the largest supported native xattr value so an ACL
                // created in ramfs can be represented on a 4 KiB native volume.
                if acl.bytes() > ext4::Volume::MAX_ACL_BYTES {
                    return Err(FsError::NoSpace);
                }
                let mut bytes = Allocation::new(acl.bytes(), 1)?;
                acl.encode(bytes.as_mut_slice())
                    .map_err(|_| FsError::NoSpace)?;
                let old = self.acl.lock()?.replace(bytes);
                drop(old);
                Ok(())
            }
            _ => Err(FsError::Unsupported),
        }
    }

    pub(crate) fn quarantined(&self) -> FsResult<bool> {
        let Some(disk) = self.disk() else {
            return Err(FsError::Unsupported);
        };
        self.instance()
            .volume()
            .unwrap()
            .quarantined(disk.inode.number)
    }

    pub(crate) fn set_quarantine(&self, marked: bool) -> FsResult<()> {
        let Some(disk) = self.disk() else {
            return Err(FsError::Unsupported);
        };
        self.instance()
            .volume()
            .unwrap()
            .set_quarantine(disk.inode.number, marked)
    }

    pub(crate) fn create_ext4<B: crate::fs_bytes::Bytes + ?Sized, T>(
        &self,
        name: &B,
        entry: ext4::NewEntry<'_>,
        attrs: ext4::CreateAttrs<'_>,
        prepare: impl FnOnce(Strong<Inode>) -> FsResult<T>,
    ) -> FsResult<T> {
        let disk = self.disk().ok_or(FsError::Unsupported)?;
        let mut bytes = [0; u8::MAX as usize];
        let name_bytes = bytes.get_mut(..name.len()).ok_or(FsError::NameTooLong)?;
        name.read(0, name_bytes);
        let instance = self.instance();
        instance.volume().unwrap().create_entry(
            disk.inode.number,
            name_bytes,
            entry,
            attrs,
            |inode| prepare(Self::ext4(instance, inode, disk.inode.number)?),
        )
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn device_alias(
        instance: &Strong<Instance>,
        target: &[u8],
    ) -> FsResult<Strong<Self>> {
        if !matches!(instance.backend, Backend::Devices) {
            return Err(FsError::Unsupported);
        }
        let mut bytes = crate::heap::Allocation::new(target.len(), 1)?;
        bytes.as_mut_slice().copy_from_slice(target);
        Ok(Strong::new(Self {
            id: identity()?,
            kind: Kind::Symlink,
            executable_hint: false,
            backing: Some(Backing::Local(instance.clone())),
            acl: Sleeping::new(None),
            directory_changes: DirectoryWatch::new(),
            local_times: local_times(false),
            content_revision: Revision::new(),
            data: Sleeping::new(Data::DeviceAlias(bytes)),
        })?)
    }

    /// Copy the immutable target while this node keeps its disk inode live.
    pub(crate) fn link_target(&self) -> FsResult<crate::heap::Allocation> {
        #[cfg(not(feature = "qualification"))]
        if self.disk().is_none() {
            let data = self.data.lock()?;
            let Data::DeviceAlias(target) = &*data else {
                return Err(FsError::Unsupported);
            };
            let mut copy = crate::heap::Allocation::new(target.as_slice().len(), 1)?;
            copy.as_mut_slice().copy_from_slice(target.as_slice());
            return Ok(copy);
        }
        let disk = self.disk().ok_or(FsError::Unsupported)?;
        self.instance().volume().unwrap().link_target(&disk.inode)
    }

    pub(crate) fn linux_identity(&self) -> Option<(u32, u16)> {
        #[cfg(not(feature = "qualification"))]
        if self
            .instance()
            .volume()
            .is_some_and(ext4::Volume::linux_mode_permissions)
        {
            return self
                .ext4_binding()
                .ok()
                .map(|inode| (inode.owner, inode.permissions));
        }
        None
    }

    pub(crate) fn ext4_binding(&self) -> FsResult<&ext4::Inode> {
        Ok(&self.disk().ok_or(FsError::Unsupported)?.inode)
    }

    pub(crate) fn remove_ext4<B: crate::fs_bytes::Bytes + ?Sized>(
        &self,
        name: &B,
        child: &Self,
        directory: bool,
    ) -> FsResult<()> {
        let parent = self.disk().ok_or(FsError::Unsupported)?;
        let number = child.disk().ok_or(FsError::Io)?.inode.number;
        let mut bytes = [0; u8::MAX as usize];
        let name_bytes = bytes.get_mut(..name.len()).ok_or(FsError::NameTooLong)?;
        name.read(0, name_bytes);
        self.instance().volume().unwrap().remove_entry(
            parent.inode.number,
            name_bytes,
            number,
            directory,
        )
    }
    pub(crate) fn directory(&self) -> FsResult<DirectoryGuard<'_>> {
        if self.kind != Kind::Directory {
            return Err(FsError::NotDirectory);
        }
        if self.remote_node().is_some() {
            return Err(FsError::Unsupported);
        }
        let mut guard = self.data.lock()?;
        if let Some(volume) = self.instance().volume() {
            volume.check_checkpoint()?;
        }
        if let Data::Directory(slot @ None) = &mut *guard {
            let disk = self.disk().unwrap();
            let instance = self.instance();
            let mut directory = Directory::new();
            instance
                .volume()
                .unwrap()
                .directory(&disk.inode, disk.parent, |name, child| {
                    let node = if matches!(child.file_type, 1 | 2 | 7) {
                        Some(Self::ext4(instance, child, disk.inode.number)?)
                    } else {
                        None
                    };
                    directory.stage_disk(name, node)
                })?;
            *slot = Some(directory);
        }
        Ok(DirectoryGuard(guard))
    }
    /// Immutable hint for native regular files. Execution admission uses
    /// the loader rather than this display metadata.
    pub(crate) fn executable_hint(&self) -> bool {
        self.executable_hint
    }

    pub(crate) fn changed_directory(&self) {
        if matches!(self.instance().backend, Backend::Ramfs) {
            self.touch_local(false);
        }
        self.notify_directory_change();
    }

    pub(crate) fn notify_directory_change(&self) {
        if self.kind != Kind::Directory {
            return;
        }
        self.directory_changes.notify();
    }

    pub(crate) fn cancel_directory_watch(&self, observer: &DirectoryObserver) {
        self.directory_changes.cancel(observer);
    }

    pub(crate) fn watch_directory(
        &self,
        caller: &Task,
        observer: &DirectoryObserver,
        since: u64,
    ) -> FsResult<u64> {
        self.directory_changes.wait(caller, observer, since)
    }

    pub(crate) fn metadata(&self) -> FsResult<Metadata> {
        let (size, times) = if let Some((session, node)) = self.remote_node() {
            let (kind, size, times) = session.attributes(node.id())?;
            if kind != self.kind {
                return Err(FsError::Io);
            }
            (size, times)
        } else if let Some(disk) = self.disk() {
            let (size, times) = self
                .instance()
                .volume()
                .unwrap()
                .inode_status(&disk.inode)?;
            (
                if self.kind == Kind::Directory {
                    0
                } else {
                    size
                },
                times,
            )
        } else {
            let size = match &*self.data.lock()? {
                Data::File(pages) => pages.size,
                Data::Snapshot(bytes) => bytes.len() as u64,
                _ => 0,
            };
            (size, *self.local_times.lock())
        };
        Ok(Metadata {
            instance: self.instance().id,
            inode: self.identity(),
            kind: self.kind,
            size,
            times,
            executable_hint: self.executable_hint,
        })
    }
    /// Physical file allocation. Ramfs counts data pages and ext4 counts
    /// the inode's allocated sectors, including extent metadata.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn allocated_bytes(&self) -> FsResult<Option<u64>> {
        if let Some(disk) = self.disk() {
            return self
                .instance()
                .volume()
                .unwrap()
                .allocated_bytes(&disk.inode)
                .map(Some);
        }
        if self.remote_node().is_some() {
            return Ok(None);
        }
        Ok(Some(match &*self.data.lock()? {
            Data::File(pages) => pages.allocated_bytes(),
            Data::Snapshot(bytes) => bytes.len().div_ceil(4096) as u64 * 4096,
            _ => 0,
        }))
    }

    /// Only backends that read the retained file under their mutation
    /// checkpoint can supply private data pages.
    pub(crate) fn supports_file_pages(&self) -> bool {
        self.kind == Kind::File
            && match self.backing.as_ref() {
                Some(Backing::Local(instance)) => matches!(instance.backend, Backend::Ramfs),
                Some(Backing::Ext4(disk)) => ext4::Volume::supports_file_pages(&disk.inode),
                _ => false,
            }
    }

    /// Admit a writable ext4 mapping. Its retained VFS location supplies
    /// inode and mount lifetime until the corresponding unpin.
    pub(crate) fn pin_writable_mapping(&self) -> FsResult<()> {
        let disk = self.disk().ok_or(FsError::Unsupported)?;
        disk.volume().pin_writable_mapping(&disk.inode)
    }

    pub(crate) fn unpin_writable_mapping(&self) {
        let disk = self.disk().expect("admitted writable mapping");
        disk.volume().unpin_writable_mapping(&disk.inode);
    }

    /// Admit a frame reference against an existing writable mapping grant.
    /// The caller cannot hold a VM lock through this filesystem operation.
    pub(crate) fn mapped_page(
        &self,
        offset: u64,
    ) -> FsResult<Option<Strong<crate::vfs::MappedPage>>> {
        let disk = self.disk().expect("admitted writable mapping");
        disk.volume().mapped_page(&disk.inode, offset)
    }

    /// Publish mapped bytes through the retained ext4 file and journal.
    /// The caller cannot hold a VM lock through this filesystem operation.
    pub(crate) fn sync_mapping(&self, start: u64, end: u64) -> FsResult<()> {
        let disk = self.disk().expect("admitted writable mapping");
        disk.volume().sync_mapping(&disk.inode, start, end)
    }

    /// Fill a private zeroed frame under the backend's ordinary read admission.
    /// The destination stays physical while waiting for disk or an inode lock.
    pub(crate) fn read_frame(&self, offset: u64, frame: &mut Frame) -> FsResult<usize> {
        let length = gultall_core::PAGE as usize;
        interval(offset, length)?;
        if let Some(disk) = self.disk() {
            return self.instance().volume().unwrap().read_into(
                &disk.inode,
                offset,
                ReadTarget::frame(frame, 0..length),
            );
        }
        let data = self.data.lock()?;
        let count = match &*data {
            Data::File(pages) => pages.read_into(offset, ReadTarget::frame(frame, 0..length)),
            Data::Snapshot(bytes) => {
                let count = (bytes.len() as u64)
                    .saturating_sub(offset)
                    .min(length as u64);
                if count != 0 {
                    frame.with_bytes_mut(|dst| {
                        bytes.read(offset as usize, &mut dst[..count as usize])
                    })?;
                }
                return Ok(count as usize);
            }
            _ => return Err(FsError::Unsupported),
        };
        if count != 0 {
            self.touch_local(true);
        }
        Ok(count)
    }

    /// Pin one ramfs file version under its mutation lock. Backend refusal is
    /// distinct from a failed acquisition of a supported file.
    pub(crate) fn executable_snapshot(&self) -> FsResult<Option<crate::vfs::ExecutableSnapshot>> {
        if self.kind != Kind::File {
            return Ok(None);
        }
        if !matches!(self.backing.as_ref(), Some(Backing::Local(instance)) if matches!(instance.backend, Backend::Ramfs))
        {
            return Ok(None);
        }
        let data = self.data.lock()?;
        let Data::File(pages) = &*data else {
            return Ok(None);
        };
        // Preserve bounded crash identity work: each page of a lazy image
        // must already be backed by a physical file page. Sparse executables
        // still have the resource accounting and behavior of eager staging.
        if !pages.densely_backed() {
            return Ok(None);
        }
        crate::vfs::ExecutableSnapshot::ramfs(pages.clone()).map(Some)
    }

    /// Acquire `self`'s executable image (lazy snapshot or eager copy) after
    /// verifying launch eligibility under the backend's mutation ordering.
    pub(crate) fn accept_executable(
        &self,
    ) -> FsResult<Result<crate::vfs::ExecutableSnapshot, crate::heap::Segmented>> {
        if let Some(Backing::Ext4(disk)) = self.backing.as_ref() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return match self
                .instance()
                .volume()
                .unwrap()
                .accept_executable(&disk.inode)?
            {
                ext4::AcceptedExecutable::Pinned(version) => Ok(Ok(
                    crate::vfs::ExecutableSnapshot::Ext4(Strong::new(DiskExecutable {
                        verified: Lock::new(None),
                        disk: Some(disk.clone()),
                        version,
                    })?),
                )),
                ext4::AcceptedExecutable::Staged(bytes) => Ok(Err(bytes)),
            };
        }
        match self.executable_snapshot()? {
            Some(snapshot) => Ok(Ok(snapshot)),
            None => Ok(Err(self.stage_executable()?)),
        }
    }

    fn launch_inode(&self) -> Option<(&ext4::Volume, &ext4::Inode)> {
        Some((self.instance().volume()?, &self.disk()?.inode))
    }

    /// Acquire the executable while ordering admission with mark changes on
    /// the retained script and action directory. Backends other than ext4
    /// explicitly do not support quarantine.
    pub(crate) fn accept_executable_with(
        &self,
        script: Option<&Inode>,
        directory: Option<&Inode>,
    ) -> FsResult<Result<crate::vfs::ExecutableSnapshot, crate::heap::Segmented>> {
        let script = script.and_then(Inode::launch_inode);
        let directory = directory.and_then(Inode::launch_inode);
        if script.is_none() && directory.is_none() {
            return self.accept_executable();
        }
        let Some(Backing::Ext4(disk)) = self.backing.as_ref() else {
            let image = self.accept_executable()?;
            return ext4::Volume::launch_checkpoint(None, script, directory, || Ok(image));
        };
        if self.kind != Kind::File {
            return Err(FsError::IsDirectory);
        }
        match self.instance().volume().unwrap().accept_executable_with(
            &disk.inode,
            script,
            directory,
        )? {
            ext4::AcceptedExecutable::Pinned(version) => Ok(Ok(
                crate::vfs::ExecutableSnapshot::Ext4(Strong::new(DiskExecutable {
                    verified: Lock::new(None),
                    disk: Some(disk.clone()),
                    version,
                })?),
            )),
            ext4::AcceptedExecutable::Staged(bytes) => Ok(Err(bytes)),
        }
    }

    /// Stage a private executable image, applying backend launch eligibility.
    /// Native backends synchronize the copy with writers. Virtio-fs can
    /// collect bytes across concurrent host writes.
    pub(crate) fn stage_executable(&self) -> FsResult<crate::heap::Segmented> {
        if let Some(disk) = self.disk() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return self
                .instance()
                .volume()
                .unwrap()
                .stage_executable(&disk.inode);
        }
        self.snapshot()
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn stage_executable_for_action(
        &self,
        directory: Option<&Inode>,
    ) -> FsResult<crate::heap::Segmented> {
        let Some(directory) = directory.and_then(Inode::launch_inode) else {
            return self.stage_executable();
        };
        if let Some((volume, inode)) = self.launch_inode() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return volume.stage_executable_with_directory(inode, directory);
        }
        let image = self.stage_executable()?;
        ext4::Volume::launch_checkpoint(None, None, Some(directory), || Ok(image))
    }

    /// Stage a coherent private data copy of the file. Does not apply
    /// executable launch policy.
    pub(crate) fn snapshot(&self) -> FsResult<crate::heap::Segmented> {
        if let Some((session, node)) = self.remote_node() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return session.stage_executable(node.id());
        }
        if let Some(disk) = self.disk() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return self.instance().volume().unwrap().snapshot(&disk.inode);
        }
        let data = self.data.lock()?;
        let Data::File(pages) = &*data else {
            return Err(if self.kind == Kind::Device {
                FsError::Unsupported
            } else {
                FsError::IsDirectory
            });
        };
        let len = usize::try_from(pages.size).map_err(|_| FsError::Overflow)?;
        if len > isize::MAX as usize {
            return Err(FsError::Overflow);
        }
        let mut bytes = crate::heap::Segmented::new(len)?;
        let mut at = 0;
        for dst in bytes.segments_mut() {
            at += pages.read(at, dst) as u64;
        }
        Ok(bytes)
    }
    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }
}
/// Prepared directory transaction. The backend state remains locked until the
/// caller finishes lookup/publication/removal and its topology ordering point.
pub(crate) struct DirectoryGuard<'a>(Guard<'a, Data>);
impl Deref for DirectoryGuard<'_> {
    type Target = Directory;
    fn deref(&self) -> &Directory {
        let Data::Directory(Some(d)) = &*self.0 else {
            unreachable!()
        };
        d
    }
}
impl DerefMut for DirectoryGuard<'_> {
    fn deref_mut(&mut self) -> &mut Directory {
        let Data::Directory(Some(d)) = &mut *self.0 else {
            unreachable!()
        };
        d
    }
}
impl Retire for Inode {
    fn retire(&mut self, pending: &mut Pending) {
        match self.data.get_mut() {
            Data::Directory(Some(dir)) => dir.retire(pending),
            Data::Device(device) => pending.release(device.take()),
            #[cfg(not(feature = "qualification"))]
            Data::DeviceAlias(_) => {}
            Data::File(_)
            | Data::Snapshot(_)
            | Data::Directory(None)
            | Data::DiskFile
            | Data::Remote => {}
        }
        match self.backing.take() {
            Some(Backing::Local(instance)) => pending.release(Some(instance)),
            Some(Backing::Ext4(disk)) => pending.release(Some(disk)),
            Some(Backing::Remote(instance, node)) => {
                drop(node);
                pending.release(instance);
            }
            None => {}
        }
    }
}
impl Inode {
    pub(crate) fn device(
        instance: &Strong<Instance>,
        device: Strong<crate::device::Device>,
    ) -> FsResult<Strong<Self>> {
        if !matches!(instance.backend, Backend::Devices | Backend::Reports) {
            return Err(FsError::Invalid);
        }
        Ok(Strong::new(Self {
            id: identity()?,
            kind: Kind::Device,
            executable_hint: false,
            backing: Some(Backing::Local(instance.clone())),
            acl: Sleeping::new(None),
            directory_changes: DirectoryWatch::new(),
            local_times: local_times(false),
            content_revision: Revision::new(),
            data: Sleeping::new(Data::Device(Some(device))),
        })?)
    }
    pub(crate) fn device_ref(&self) -> FsResult<Option<Strong<crate::device::Device>>> {
        if self.kind != Kind::Device {
            return Ok(None);
        }
        let data = self.data.lock()?;
        Ok(if let Data::Device(d) = &*data {
            d.clone()
        } else {
            None
        })
    }
}
impl NodeOps for Inode {
    fn read(&self, offset: u64, dst: &mut [u8]) -> FsResult<usize> {
        interval(offset, dst.len())?;
        if let Some((session, node)) = self.remote_node() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return session.read(node.id(), offset, dst);
        }
        if let Some(disk) = self.disk() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return self
                .instance()
                .volume()
                .unwrap()
                .read(&disk.inode, offset, dst);
        }
        let data = self.data.lock()?;
        if let Data::Snapshot(bytes) = &*data {
            let count = (bytes.len() as u64)
                .saturating_sub(offset)
                .min(dst.len() as u64) as usize;
            if count != 0 {
                bytes
                    .read(offset as usize, &mut dst[..count])
                    .map_err(FsError::from)?;
            }
            return Ok(count);
        }
        let Data::File(pages) = &*data else {
            return Err(if self.kind == Kind::Device {
                FsError::Unsupported
            } else {
                FsError::IsDirectory
            });
        };
        let count = pages.read(offset, dst);
        if count != 0 {
            self.touch_local(true);
        }
        Ok(count)
    }
    fn write(&self, offset: u64, src: &[u8]) -> FsResult<usize> {
        if let Some((session, node)) = self.remote_node() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return session.write(node.id(), offset, src);
        }
        if let Some(disk) = self.disk() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return self
                .instance()
                .volume()
                .unwrap()
                .write(&disk.inode, offset, src);
        }
        interval(offset, src.len())?;
        let _change = self.content_revision.change();
        let mut done = 0;
        // Bounded kernel stack staging, stable before the sleeping lock; future
        // user copies occur outside this backend. No request-sized allocation.
        let mut stage = [0u8; 512];
        loop {
            let at = offset + done as u64;
            let within = (at % 4096) as usize;
            let n = (4096 - within).min(src.len() - done).min(stage.len());
            stage[..n].copy_from_slice(&src[done..done + n]);
            let step = (|| {
                let mut data = self.data.lock()?;
                let Data::File(pages) = &mut *data else {
                    return Err(if self.kind == Kind::Device {
                        FsError::Unsupported
                    } else {
                        FsError::IsDirectory
                    });
                };
                Self::write_page(pages, at, &stage[..n])?;
                if n != 0 {
                    self.touch_local(false);
                }
                Ok(())
            })();
            if let Err(e) = step {
                return if done == 0 { Err(e) } else { Ok(done) };
            }
            done += n;
            if done == src.len() {
                return Ok(done);
            }
            #[cfg(feature = "qualification")]
            {
                crate::vfs_tests::checkpoint(6);
                crate::executable_tests::checkpoint(1);
            }
        }
    }
    fn truncate(&self, size: u64) -> FsResult<()> {
        if let Some((session, node)) = self.remote_node() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return session.truncate(node.id(), size);
        }
        if let Some(disk) = self.disk() {
            if self.kind != Kind::File {
                return Err(FsError::IsDirectory);
            }
            return self
                .instance()
                .volume()
                .unwrap()
                .truncate(&disk.inode, size);
        }
        let _change = self.content_revision.change();
        let mut retired = Retired::default();
        {
            let mut data = self.data.lock()?;
            let Data::File(pages) = &mut *data else {
                return Err(if self.kind == Kind::Device {
                    FsError::Unsupported
                } else {
                    FsError::IsDirectory
                });
            };
            if size != pages.size {
                pages.truncate(size, &mut retired)?;
                self.touch_local(false);
            }
        }
        drop(retired);
        Ok(())
    }
}
