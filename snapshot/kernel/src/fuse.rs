//! The data-only FUSE subset used for virtio-fs and confined volume servers.
//! No entry, attribute, page or writeback caching.
#![cfg_attr(feature = "qualification", allow(dead_code))] // Guest qualification uses the legacy root.
use crate::{
    arch,
    directory_index::{Index, Node as IndexNode},
    fs_bytes::{Bytes, Output},
    fs_ref::{Retire, Strong},
    heap::{Owned, Segmented},
    shared::Shared,
    sync::Lock,
    task::{self, Task, WakeBatch},
    vfs::{DirEntry, FsError, FsResult, Kind},
    virtio_fs::{self},
};
use core::{
    ptr,
    sync::atomic::{AtomicU64, Ordering},
};

const LOOKUP: u32 = 1;
const FORGET: u32 = 2;
const GETATTR: u32 = 3;
const SETATTR: u32 = 4;
const MKNOD: u32 = 8;
const MKDIR: u32 = 9;
const UNLINK: u32 = 10;
const RMDIR: u32 = 11;
const RENAME: u32 = 12;
const OPEN: u32 = 14;
const READ: u32 = 15;
const WRITE: u32 = 16;
const RELEASE: u32 = 18;
const INIT: u32 = 26;
const OPENDIR: u32 = 27;
const READDIR: u32 = 28;
const RELEASEDIR: u32 = 29;
#[cfg(not(feature = "qualification"))]
const LOCAL_WRITE: u32 = 0x1000;
#[cfg(not(feature = "qualification"))]
const LOCAL_RENAME: u32 = 0x1001;
#[cfg(not(feature = "qualification"))]
const LOCAL_UNLINK_EXPECTED: u32 = 0x1002;
const O_RDONLY: u32 = 0;
const O_WRONLY: u32 = 1;
const REGULAR: u32 = 0o100000;
const DIRECTORY: u32 = 0o040000;
const ROOT: u64 = 1;
const NAME_MAX: usize = 255;
const PROTO_MINOR: u32 = 31;
const TRANSFER: usize = 512; // Native VFS data staging chunk for virtio-fs.
#[cfg(not(feature = "qualification"))]
pub(crate) const LOCAL_TRANSFER: usize = 32768; // Confined local volume chunk.
const ENTRY_BYTES: usize = 128;
const ATTR_BYTES: usize = 104;

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

struct Name {
    bytes: [u8; NAME_MAX + 1],
    len: usize,
}

impl Name {
    fn new(name: &(impl Bytes + ?Sized)) -> FsResult<Self> {
        let len = name.len();
        if len > NAME_MAX {
            return Err(FsError::NameTooLong);
        }
        let mut bytes = [0; NAME_MAX + 1];
        name.read(0, &mut bytes[..len]);
        Ok(Self { bytes, len })
    }

    fn wire(&self) -> &[u8] {
        &self.bytes[..=self.len]
    }
}

fn remote_error(error: i32) -> FsError {
    match error {
        -2 => FsError::NotFound,
        -12 | -23 | -24 => FsError::NoMemory,
        -1 | -13 => FsError::AccessDenied,
        -16 => FsError::Busy,
        -17 => FsError::Exists,
        -18 => FsError::CrossDevice,
        -20 => FsError::NotDirectory,
        -21 => FsError::IsDirectory,
        -22 => FsError::Invalid,
        -27 => FsError::FileTooLarge,
        -28 | -122 => FsError::NoSpace,
        -30 => FsError::ReadOnly,
        -31 => FsError::LinkLimit,
        -36 => FsError::NameTooLong,
        -38 | -40 | -95 => FsError::Unsupported,
        -39 => FsError::NotEmpty,
        -75 => FsError::Overflow,
        -116 => FsError::Stale,
        _ => FsError::Io,
    }
}

fn attr_kind(mode: u32) -> FsResult<Kind> {
    match mode & 0o170000 {
        REGULAR => Ok(Kind::File),
        DIRECTORY => Ok(Kind::Directory),
        _ => Err(FsError::Unsupported),
    }
}

struct Retired {
    next: Option<Owned<Self>>,
    id: u64,
    directory_handle: Option<u64>,
}

impl Retired {
    fn new(id: u64) -> FsResult<Owned<Self>> {
        Ok(Owned::new(Self {
            next: None,
            id,
            directory_handle: None,
        })?)
    }
}

struct Cleanup {
    head: Option<Owned<Retired>>,
    worker: usize,
    closed: bool,
}

enum Transport {
    Virtio(Owned<crate::virtio_fs::Transport>),
    #[cfg(not(feature = "qualification"))]
    Local(crate::userfs::Transport),
}

pub(crate) struct Session {
    io: Transport,
    unique: AtomicU64,
    cleanup: Lock<Cleanup>,
    directory_changes: crate::node::DirectoryWatch,
}

impl Retire for Session {
    fn retire(&mut self, _: &mut crate::fs_ref::Pending) {
        let mut head = self.cleanup.get_mut().head.take();
        while let Some(mut item) = head {
            head = item.next.take();
        }
    }
}

pub(crate) struct Worker(*mut Task, Option<Shared<Strong<Session>>>);

impl Worker {
    pub(crate) fn publish(mut self) {
        let session = self.1.take().unwrap();
        session.cleanup.lock().worker = self.0 as usize;
        core::mem::forget(session);
        // SAFETY: this owner holds the private initialized task and transfers
        // its already retained session argument.
        unsafe { task::publish_worker(self.0) };
        self.0 = ptr::null_mut();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: private unpublished cleanup worker owned by this token.
            unsafe { task::discard_thread(self.0) };
        }
    }
}

extern "C" fn worker_entry(argument: u64) -> ! {
    // SAFETY: publication transferred a retained argument to this worker.
    let session = unsafe { Shared::<Strong<Session>>::from_ptr(argument as *mut _) };
    let mut pending: Option<Owned<Retired>> = None;
    loop {
        if let Some(mut work) = pending.take() {
            pending = work.next.take();
            if let Some(handle) = work.directory_handle {
                session.release(work.id, handle, O_RDONLY, true);
            } else {
                session.forget(work.id);
            }
            continue;
        }
        let flags = arch::disable();
        let mut state = session.cleanup.lock();
        if state.closed {
            state.worker = 0;
            drop(state);
            arch::restore(flags);
            break;
        } else if state.head.is_none() {
            task::prepare_park(task::current());
            drop(state);
            task::park(flags);
        } else {
            let mut batch = state.head.take();
            drop(state);
            arch::restore(flags);
            // Reverse outside the spin lock so RELEASEDIR precedes FORGET.
            while let Some(mut work) = batch {
                batch = work.next.take();
                work.next = pending.take();
                pending = Some(work);
            }
        }
    }
    drop(session);
    task::finish_worker()
}

impl Session {
    pub(crate) fn connect() -> FsResult<Option<Strong<Self>>> {
        let Some(io) = virtio_fs::attach_selected()? else {
            return Ok(None);
        };
        Self::begin(Transport::Virtio(Owned::new(io)?)).map(Some)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn connect_volume(
        caller: &Task,
        span: crate::block::Span,
    ) -> FsResult<Strong<Self>> {
        Self::begin(Transport::Local(crate::userfs::Transport::start(
            caller, span,
        )?))
    }

    fn begin(io: Transport) -> FsResult<Strong<Self>> {
        let session = Strong::new(Self {
            io,
            unique: AtomicU64::new(1),
            cleanup: Lock::new(Cleanup {
                head: None,
                worker: 0,
                closed: false,
            }),
            directory_changes: crate::node::DirectoryWatch::new(),
        })?;
        let mut in_args = [0; 16];
        in_args[..4].copy_from_slice(&7u32.to_le_bytes());
        in_args[4..8].copy_from_slice(&PROTO_MINOR.to_le_bytes());
        // No advanced FUSE features, including writeback, readdirplus,
        // permissions extensions, or no-open support.
        let mut out = [0; 64];
        let len = session.request(INIT, 0, &[&in_args], &mut out)?;
        let min_write = session.transfer_limit() as u32;
        if len < 24
            || u32_at(&out, 0) != 7
            || u32_at(&out, 4) < PROTO_MINOR
            || u32_at(&out, 20) < min_write
        {
            return Err(FsError::Unsupported);
        }
        let (kind, _, _) = session.attributes(ROOT)?;
        if kind != Kind::Directory {
            return Err(FsError::Io);
        }
        Ok(session)
    }

    pub(crate) fn prepare_worker(session: &Strong<Self>) -> FsResult<Worker> {
        let argument = Shared::new(session.clone())?;
        let worker = task::construct_worker_with_argument(
            worker_entry as *const () as u64,
            argument.as_ptr() as u64,
        )?;
        Ok(Worker(worker, Some(argument)))
    }

    pub(crate) fn check(&self) -> FsResult<()> {
        match &self.io {
            Transport::Virtio(io) => io.check(),
            #[cfg(not(feature = "qualification"))]
            Transport::Local(io) => io.check(),
        }
    }

    fn fail(&self) {
        match &self.io {
            Transport::Virtio(io) => io.fail(),
            #[cfg(not(feature = "qualification"))]
            Transport::Local(io) => io.fail(),
        }
        self.notify_directory_change();
    }

    pub(crate) fn supports_directory_watch(&self) -> bool {
        #[cfg(not(feature = "qualification"))]
        {
            self.local().is_some()
        }
        #[cfg(feature = "qualification")]
        {
            false
        }
    }

    pub(crate) fn notify_directory_change(&self) {
        if self.supports_directory_watch() {
            self.directory_changes.notify();
        }
    }

    pub(crate) fn watch_directory(
        &self,
        caller: &Task,
        observer: &crate::node::DirectoryObserver,
        since: u64,
    ) -> FsResult<u64> {
        if !self.supports_directory_watch() {
            return Err(FsError::Unsupported);
        }
        self.directory_changes.wait(caller, observer, since)
    }

    pub(crate) fn cancel_directory_watch(&self, observer: &crate::node::DirectoryObserver) {
        self.directory_changes.cancel(observer);
    }

    #[allow(clippy::type_complexity)]
    fn exchange(
        &self,
        input: &[&[u8]],
        reply: Option<(&mut [u8; 16], &mut [u8])>,
        cleanup: bool,
    ) -> FsResult<usize> {
        match &self.io {
            Transport::Virtio(io) => io.exchange(input, reply, cleanup),
            #[cfg(not(feature = "qualification"))]
            Transport::Local(io) => io.exchange(input, reply, cleanup),
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn local(&self) -> Option<&crate::userfs::Transport> {
        match &self.io {
            Transport::Local(io) => Some(io),
            Transport::Virtio(_) => None,
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn disconnect(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        {
            let mut state = self.cleanup.lock();
            state.closed = true;
            if state.worker != 0 {
                wakes.wake(state.worker as *mut Task);
            }
        }
        wakes.publish();
        arch::restore(flags);
        self.fail();
    }

    fn retire_later(&self, mut item: Owned<Retired>) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        {
            let mut state = self.cleanup.lock();
            if state.closed {
                drop(state);
                arch::restore(flags);
                return;
            }
            item.next = state.head.take();
            state.head = Some(item);
            if state.worker != 0 {
                wakes.wake(state.worker as *mut Task);
            }
        }
        wakes.publish();
        arch::restore(flags);
    }

    fn header(&self, opcode: u32, id: u64, payload: usize) -> FsResult<([u8; 40], u64)> {
        let unique = self
            .unique
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
            .map_err(|_| FsError::Overflow)?;
        let mut bytes = [0; 40];
        bytes[..4].copy_from_slice(&((40 + payload) as u32).to_le_bytes());
        bytes[4..8].copy_from_slice(&opcode.to_le_bytes());
        bytes[8..16].copy_from_slice(&unique.to_le_bytes());
        bytes[16..24].copy_from_slice(&id.to_le_bytes());
        // One guest identity. Host mapping is configured on virtiofsd.
        Ok((bytes, unique))
    }

    fn request(&self, opcode: u32, id: u64, parts: &[&[u8]], out: &mut [u8]) -> FsResult<usize> {
        let (header, unique) = self.header(opcode, id, parts.iter().map(|p| p.len()).sum())?;
        let mut response = [0; 16];
        let mut input = [&[][..]; 4];
        input[0] = &header;
        input[1..=parts.len()].copy_from_slice(parts);
        let cleanup = matches!(opcode, RELEASE | RELEASEDIR);
        let count = self.exchange(&input[..=parts.len()], Some((&mut response, out)), cleanup)?;
        let error = u32_at(&response, 4) as i32;
        if u32_at(&response, 0) as usize != count + 16
            || u64_at(&response, 8) != unique
            || !(-4095..=0).contains(&error)
            || (error < 0 && count != 0)
        {
            self.fail();
            return Err(FsError::Io);
        }
        if error != 0 {
            return Err(remote_error(error));
        }
        Ok(count)
    }

    fn expect(&self, opcode: u32, id: u64, parts: &[&[u8]], out: &mut [u8]) -> FsResult<()> {
        if self.request(opcode, id, parts, out)? != out.len() {
            self.fail();
            return Err(FsError::Io);
        }
        Ok(())
    }

    fn forget(&self, id: u64) {
        if let Ok((header, _)) = self.header(FORGET, id, 8) {
            let _ = self.exchange(&[&header, &1u64.to_le_bytes()], None, true);
        }
    }

    fn entry(&self, opcode: u32, parent: u64, parts: &[&[u8]], node: &RemoteNode) -> FsResult<u32> {
        let mut out = [0; ENTRY_BYTES];
        self.expect(opcode, parent, parts, &mut out)?;
        let id = u64_at(&out, 0);
        if id == 0 {
            return if opcode == LOOKUP {
                Err(FsError::NotFound)
            } else {
                self.fail();
                Err(FsError::Io)
            };
        }
        node.install(id);
        Ok(u32_at(&out, 100))
    }

    pub(crate) fn lookup(
        session: &Strong<Self>,
        parent: u64,
        name: &(impl Bytes + ?Sized),
    ) -> FsResult<(RemoteNode, Kind)> {
        let (node, mode) = Self::lookup_entry(session, parent, name)?;
        Ok((node, attr_kind(mode)?))
    }

    /// Pin the identity returned by LOOKUP even for kinds outside the VFS.
    /// Retained-binding checks compare this identity without traversing it.
    pub(crate) fn lookup_entry(
        session: &Strong<Self>,
        parent: u64,
        name: &(impl Bytes + ?Sized),
    ) -> FsResult<(RemoteNode, u32)> {
        let name = Name::new(name)?;
        let node = RemoteNode::new(session)?;
        let mode = session.entry(LOOKUP, parent, &[name.wire()], &node)?;
        Ok((node, mode))
    }

    pub(crate) fn create(
        &self,
        parent: u64,
        name: &(impl Bytes + ?Sized),
        kind: Kind,
        node: &RemoteNode,
    ) -> FsResult<()> {
        let name = Name::new(name)?;
        let mut args = [0; 16];
        let (mode, opcode, len) = match kind {
            Kind::File => (REGULAR | 0o644, MKNOD, 16),
            Kind::Directory => (0o755, MKDIR, 8),
            Kind::Device | Kind::Symlink => return Err(FsError::Unsupported),
        };
        args[..4].copy_from_slice(&mode.to_le_bytes());
        // The daemon can publish the name before preparing its inode reply.
        // Preserve its error. A lookup cannot establish ownership of the name
        // under concurrent host mutation, so there is no guest rollback.
        let mode = self.entry(opcode, parent, &[&args[..len], name.wire()], node)?;
        if attr_kind(mode) != Ok(kind) {
            self.fail();
            return Err(FsError::Io);
        }
        self.notify_directory_change();
        Ok(())
    }

    pub(crate) fn remove(
        &self,
        parent: u64,
        name: &(impl Bytes + ?Sized),
        directory: bool,
    ) -> FsResult<()> {
        let name = Name::new(name)?;
        self.expect(
            if directory { RMDIR } else { UNLINK },
            parent,
            &[name.wire()],
            &mut [],
        )?;
        self.notify_directory_change();
        Ok(())
    }

    pub(crate) fn supports_expected_remove(&self) -> bool {
        #[cfg(not(feature = "qualification"))]
        {
            self.local().is_some()
        }
        #[cfg(feature = "qualification")]
        {
            false
        }
    }

    pub(crate) fn remove_expected(
        &self,
        parent: u64,
        name: &(impl Bytes + ?Sized),
        directory: bool,
        expected_inode: u64,
    ) -> FsResult<()> {
        #[cfg(not(feature = "qualification"))]
        if self.local().is_some() {
            let name = Name::new(name)?;
            let mut args = [0; 16];
            args[..8].copy_from_slice(&expected_inode.to_le_bytes());
            args[8] = u8::from(directory);
            self.expect(
                LOCAL_UNLINK_EXPECTED,
                parent,
                &[&args, name.wire()],
                &mut [],
            )?;
            self.notify_directory_change();
            return Ok(());
        }
        let _ = (parent, name, directory, expected_inode);
        Err(FsError::Unsupported)
    }

    pub(crate) fn rename<A: Bytes + ?Sized, B: Bytes + ?Sized>(
        &self,
        parent: u64,
        old: &A,
        target: u64,
        new: &B,
        options: crate::vfs::RenameOptions,
    ) -> FsResult<()> {
        let source_directory = options.source_directory;
        let no_replace = options.no_replace;
        let expected = options.expected_source.map(|(_, inode)| inode);
        let old = Name::new(old)?;
        let new = Name::new(new)?;
        #[cfg(not(feature = "qualification"))]
        if self.local().is_some() {
            // Private LOCAL_RENAME header. The worker serializes both
            // conditions with the mutation, including FAT alias resolution.
            let mut args = [0; 24];
            args[..8].copy_from_slice(&target.to_le_bytes());
            args[8] = u8::from(source_directory)
                | (u8::from(no_replace) << 1)
                | (u8::from(expected.is_some()) << 2);
            args[16..].copy_from_slice(&expected.unwrap_or_default().to_le_bytes());
            self.expect(
                LOCAL_RENAME,
                parent,
                &[&args, old.wire(), new.wire()],
                &mut [],
            )?;
            self.notify_directory_change();
            return Ok(());
        }
        if source_directory || no_replace || expected.is_some() {
            return Err(FsError::Unsupported);
        }
        self.expect(
            RENAME,
            parent,
            &[&target.to_le_bytes(), old.wire(), new.wire()],
            &mut [],
        )
    }

    pub(crate) fn attributes(&self, id: u64) -> FsResult<(Kind, u64, [crate::vfs::FileTime; 3])> {
        use crate::vfs::FileTime;
        let mut bytes = [0; ATTR_BYTES];
        self.expect(GETATTR, id, &[&[0; 16]], &mut bytes)?;
        let kind = attr_kind(u32_at(&bytes, 76))?;
        let mtime_ns = u32_at(&bytes, 68);
        let atime_ns = u32_at(&bytes, 64);
        if mtime_ns >= 1_000_000_000 || atime_ns >= 1_000_000_000 {
            return Err(FsError::Io);
        }
        Ok((
            kind,
            if kind == Kind::File {
                u64_at(&bytes, 24)
            } else {
                0
            },
            [
                FileTime::from_seconds(i64::MIN),
                FileTime {
                    seconds: u64_at(&bytes, 48) as i64,
                    nanos: mtime_ns,
                },
                FileTime {
                    seconds: u64_at(&bytes, 40) as i64,
                    nanos: atime_ns,
                },
            ],
        ))
    }

    pub(crate) fn set_times(
        &self,
        id: u64,
        access: Option<crate::vfs::FileTime>,
        modification: Option<crate::vfs::FileTime>,
    ) -> FsResult<()> {
        let mut input = [0; 88];
        let mut valid = 0u32;
        for (time, flag, seconds, nanos) in
            [(access, 1 << 4, 32, 56), (modification, 1 << 5, 40, 60)]
        {
            if let Some(time) = time {
                valid |= flag;
                input[seconds..seconds + 8].copy_from_slice(&time.seconds.to_le_bytes());
                input[nanos..nanos + 4].copy_from_slice(&time.nanos.to_le_bytes());
            }
        }
        input[..4].copy_from_slice(&valid.to_le_bytes());
        self.expect(SETATTR, id, &[&input], &mut [0; ATTR_BYTES])
    }

    pub(crate) fn truncate(&self, id: u64, size: u64) -> FsResult<()> {
        // Host off_t is signed. Avoid a truncated/negative size on the host.
        if size > i64::MAX as u64 {
            return Err(FsError::FileTooLarge);
        }
        let mut input = [0; 88];
        input[..4].copy_from_slice(&(1u32 << 3).to_le_bytes()); // FATTR_SIZE
        input[16..24].copy_from_slice(&size.to_le_bytes());
        self.expect(SETATTR, id, &[&input], &mut [0; ATTR_BYTES])
    }

    fn open(&self, id: u64, flags: u32, directory: bool) -> FsResult<u64> {
        let mut opt = [0; 8];
        opt[..4].copy_from_slice(&flags.to_le_bytes());
        let mut out = [0; 16];
        self.expect(
            if directory { OPENDIR } else { OPEN },
            id,
            &[&opt],
            &mut out,
        )?;
        Ok(u64_at(&out, 0))
    }

    fn release(&self, id: u64, handle: u64, flags: u32, directory: bool) {
        let mut input = [0; 24];
        input[..8].copy_from_slice(&handle.to_le_bytes());
        input[8..12].copy_from_slice(&flags.to_le_bytes());
        let _ = self.expect(
            if directory { RELEASEDIR } else { RELEASE },
            id,
            &[&input],
            &mut [],
        );
    }

    #[cfg(not(feature = "qualification"))]
    fn request_local_segmented(
        &self,
        opcode: u32,
        id: u64,
        parts: &[&[u8]],
        src: Option<(&Segmented, usize)>,
        dst: &mut Segmented,
        dst_cap: usize,
    ) -> FsResult<usize> {
        let Some(io) = self.local() else {
            return Err(FsError::Unsupported);
        };
        let payload = parts.iter().map(|p| p.len()).sum::<usize>() + src.map_or(0, |(_, len)| len);
        let (header, unique) = self.header(opcode, id, payload)?;
        let mut response = [0; 16];
        let mut input = [&[][..]; 4];
        input[0] = &header;
        input[1..=parts.len()].copy_from_slice(parts);
        let count =
            io.exchange_segmented(&input[..=parts.len()], src, &mut response, dst, dst_cap)?;
        let error = u32_at(&response, 4) as i32;
        if u32_at(&response, 0) as usize != count + 16
            || u64_at(&response, 8) != unique
            || !(-4095..=0).contains(&error)
            || (error < 0 && count != 0)
        {
            self.fail();
            return Err(FsError::Io);
        }
        if error != 0 {
            return Err(remote_error(error));
        }
        Ok(count)
    }

    pub(crate) fn read_segmented(
        &self,
        id: u64,
        offset: u64,
        dst: &mut Segmented,
        len: usize,
    ) -> FsResult<usize> {
        #[cfg(not(feature = "qualification"))]
        if self.local().is_some() {
            if offset >= i64::MAX as u64 {
                self.check()?;
                return Ok(0);
            }
            let count = len
                .min(LOCAL_TRANSFER)
                .min(dst.len())
                .min((i64::MAX as u64 - offset) as usize);
            let handle = self.open(id, O_RDONLY, false)?;
            let args = io_args(handle, offset, count, O_RDONLY);
            let result = self.request_local_segmented(READ, id, &[&args], None, dst, count);
            self.release(id, handle, O_RDONLY, false);
            return result;
        }
        let _ = (id, offset, dst, len);
        Err(FsError::Unsupported)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn local_write_segmented(
        &self,
        id: u64,
        offset: Option<u64>,
        src: &Segmented,
        len: usize,
    ) -> FsResult<usize> {
        if self.local().is_none() {
            return Err(FsError::Unsupported);
        }
        let count = len.min(LOCAL_TRANSFER).min(src.len());
        let position = offset.unwrap_or(u64::MAX).to_le_bytes();
        let mut reply = Segmented::new(8)?;
        if self.request_local_segmented(
            LOCAL_WRITE,
            id,
            &[&position],
            Some((src, count)),
            &mut reply,
            8,
        )? != 8
        {
            self.fail();
            return Err(FsError::Io);
        }
        let mut out = [0; 8];
        reply.read(0, &mut out)?;
        let written = u32_at(&out, 0) as usize;
        if written > count {
            self.fail();
            return Err(FsError::Io);
        }
        Ok(written)
    }

    fn transfer_limit(&self) -> usize {
        #[cfg(not(feature = "qualification"))]
        if self.local().is_some() {
            return LOCAL_TRANSFER;
        }
        TRANSFER
    }

    pub(crate) fn read(&self, id: u64, offset: u64, dst: &mut [u8]) -> FsResult<usize> {
        if offset >= i64::MAX as u64 {
            self.check()?;
            return Ok(0);
        }
        let count = dst
            .len()
            .min(self.transfer_limit())
            .min((i64::MAX as u64 - offset) as usize);
        let handle = self.open(id, O_RDONLY, false)?;
        let result = self.read_open(id, handle, offset, &mut dst[..count]);
        self.release(id, handle, O_RDONLY, false);
        result
    }

    fn read_open(&self, id: u64, handle: u64, offset: u64, dst: &mut [u8]) -> FsResult<usize> {
        self.request(
            READ,
            id,
            &[&io_args(handle, offset, dst.len(), O_RDONLY)],
            dst,
        )
    }

    /// Collect the observed length from a retained inode into private storage.
    /// A single host open keeps the source identity across reads. Host writes
    /// can change the bytes during collection. A short reply aborts the load
    /// without poisoning the session, since a host truncate can cause it.
    pub(crate) fn stage_executable(&self, id: u64) -> FsResult<Segmented> {
        let (kind, size, _) = self.attributes(id)?;
        if kind != Kind::File {
            return Err(FsError::IsDirectory);
        }
        let len = usize::try_from(size).map_err(|_| FsError::Overflow)?;
        if len > isize::MAX as usize {
            return Err(FsError::Overflow);
        }
        let mut bytes = Segmented::new(len)?;
        let handle = self.open(id, O_RDONLY, false)?;
        let mut offset = 0;
        let chunk = self.transfer_limit();
        let result = bytes
            .segments_mut()
            .flat_map(|segment| segment.chunks_mut(chunk))
            .try_for_each(|dst| {
                if self.read_open(id, handle, offset, dst)? != dst.len() {
                    return Err(FsError::Io);
                }
                offset += dst.len() as u64;
                Ok(())
            });
        self.release(id, handle, O_RDONLY, false);
        result?;
        Ok(bytes)
    }

    /// Local FAT serializes open, EOF selection, write and sync in one
    /// request. Keeping those steps together avoids stale FatFs file sizes.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn local_write(&self, id: u64, offset: Option<u64>, src: &[u8]) -> FsResult<usize> {
        if self.local().is_none() {
            return Err(FsError::Unsupported);
        }
        let count = src.len().min(LOCAL_TRANSFER);
        let mut out = [0; 8];
        let position = offset.unwrap_or(u64::MAX).to_le_bytes();
        self.expect(LOCAL_WRITE, id, &[&position, &src[..count]], &mut out)?;
        let written = u32_at(&out, 0) as usize;
        if written > count {
            self.fail();
            return Err(FsError::Io);
        }
        Ok(written)
    }

    pub(crate) fn write(&self, id: u64, offset: u64, src: &[u8]) -> FsResult<usize> {
        if offset >= i64::MAX as u64 {
            return Err(FsError::FileTooLarge);
        }
        #[cfg(not(feature = "qualification"))]
        if self.local().is_some() {
            return self.local_write(id, Some(offset), src);
        }
        let count = src
            .len()
            .min(TRANSFER)
            .min((i64::MAX as u64 - offset) as usize);
        let handle = self.open(id, O_WRONLY, false)?;
        let mut out = [0; 8];
        let result = self.expect(
            WRITE,
            id,
            &[&io_args(handle, offset, count, O_WRONLY), &src[..count]],
            &mut out,
        );
        self.release(id, handle, O_WRONLY, false);
        result?;
        let written = u32_at(&out, 0) as usize;
        if written > count {
            self.fail();
            return Err(FsError::Io);
        }
        Ok(written)
    }
}

fn io_args(handle: u64, offset: u64, count: usize, flags: u32) -> [u8; 40] {
    let mut args = [0; 40];
    args[..8].copy_from_slice(&handle.to_le_bytes());
    args[8..16].copy_from_slice(&offset.to_le_bytes());
    args[16..20].copy_from_slice(&(count as u32).to_le_bytes());
    args[32..36].copy_from_slice(&flags.to_le_bytes());
    args
}

/// Each non-root node owns one daemon lookup count and its retirement storage.
pub(crate) struct RemoteNode {
    id: AtomicU64,
    retired: Option<Owned<Retired>>,
    session: Strong<Session>,
}

impl RemoteNode {
    pub(crate) fn root(session: &Strong<Session>) -> Self {
        Self {
            id: AtomicU64::new(ROOT),
            retired: None,
            session: session.clone(),
        }
    }

    pub(crate) fn new(session: &Strong<Session>) -> FsResult<Self> {
        Ok(Self {
            id: AtomicU64::new(0),
            retired: Some(Retired::new(0)?),
            session: session.clone(),
        })
    }

    pub(crate) fn id(&self) -> u64 {
        self.id.load(Ordering::Acquire)
    }

    fn install(&self, id: u64) {
        assert!(self.retired.is_some() && self.id.swap(id, Ordering::Release) == 0);
    }
}

impl Drop for RemoteNode {
    fn drop(&mut self) {
        if let Some(mut retired) = self.retired.take()
            && *self.id.get_mut() != 0
        {
            retired.id = *self.id.get_mut();
            self.session.retire_later(retired);
        }
    }
}

/// One daemon handle and its opaque offsets belong to an open description.
/// Guest cookies are nonreused, increasing tokens. Unrelated opens never share
/// a directory cursor or retain its continuation storage.
pub(crate) struct DirectoryStream {
    session: Strong<Session>,
    retired: Option<Owned<Retired>>,
    next_cookie: u64,
    offsets: Index<(u64, u64)>,
}

/// Private offset reservation. Dropping it leaves the stream unchanged.
pub(crate) struct DirectoryContinuation {
    token: Owned<IndexNode<(u64, u64)>>,
    next_cookie: u64,
}

impl DirectoryStream {
    pub(crate) fn new(session: &Strong<Session>, id: u64) -> FsResult<Self> {
        let mut retired = Retired::new(id)?;
        retired.directory_handle = Some(session.open(id, O_RDONLY, true)?);
        Ok(Self {
            session: session.clone(),
            retired: Some(retired),
            next_cookie: 3,
            offsets: Index::new(),
        })
    }

    pub(crate) fn stage(
        &self,
        cookie: u64,
        output: &mut (impl Output + ?Sized),
    ) -> FsResult<Option<(DirEntry, DirectoryContinuation)>> {
        let mut offset = if cookie == 2 {
            0
        } else {
            self.offsets
                .find(|entry| cookie.cmp(&entry.0))
                .ok_or(FsError::Invalid)?
                .1
        };
        let work = self.retired.as_ref().unwrap();
        let mut buf = [0; TRANSFER];
        loop {
            let id = work.id;
            let args = io_args(work.directory_handle.unwrap(), offset, buf.len(), O_RDONLY);
            let count = self.session.request(READDIR, id, &[&args], &mut buf)?;
            if count == 0 {
                return Ok(None);
            }
            let mut rest = &buf[..count];
            while !rest.is_empty() {
                let (next, name, tail) =
                    parse_dirent(rest, offset).inspect_err(|_| self.session.fail())?;
                offset = next;
                rest = tail;
                if matches!(name, b"." | b"..") {
                    continue;
                }
                let (node, kind) = match Session::lookup(&self.session, id, name) {
                    Ok(entry) => entry,
                    // Host changes can race enumeration. Skip vanished names
                    // and kinds that the native VFS cannot represent.
                    Err(FsError::NotFound | FsError::Unsupported) => continue,
                    Err(e) => return Err(e),
                };
                if output.capacity() < name.len() {
                    return Err(FsError::Range);
                }
                let cookie = self.next_cookie;
                let next_cookie = cookie.checked_add(1).ok_or(FsError::Overflow)?;
                let token = IndexNode::prepare((cookie, offset))?;
                output.put(0, name);
                return Ok(Some((
                    DirEntry {
                        inode: node.id(),
                        kind,
                        name_len: name.len(),
                        next_cookie: cookie,
                        executable_hint: false,
                    },
                    DirectoryContinuation { token, next_cookie },
                )));
            }
        }
    }

    pub(crate) fn commit(&mut self, continuation: DirectoryContinuation) {
        debug_assert_eq!(self.next_cookie, continuation.token.value.0);
        self.offsets
            .insert(continuation.token, |a, b| a.0.cmp(&b.0));
        self.next_cookie = continuation.next_cookie;
    }
}

impl Drop for DirectoryStream {
    fn drop(&mut self) {
        self.session.retire_later(self.retired.take().unwrap());
    }
}

fn parse_dirent(bytes: &[u8], offset: u64) -> FsResult<(u64, &[u8], &[u8])> {
    if bytes.len() < 24 {
        return Err(FsError::Io);
    }
    let next = u64_at(bytes, 8);
    let len = u32_at(bytes, 16) as usize;
    if !(1..=NAME_MAX).contains(&len) || next == 0 || next == offset {
        return Err(FsError::Io);
    }
    let record = (24 + len).next_multiple_of(8);
    if record > bytes.len() {
        return Err(FsError::Io);
    }
    let name = &bytes[24..24 + len];
    if name.iter().any(|b| matches!(b, 0 | b'/')) {
        return Err(FsError::Io);
    }
    Ok((next, name, &bytes[record..]))
}
