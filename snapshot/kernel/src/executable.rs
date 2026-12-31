//! VFS executable acquisition and private static ELF mapping. Ramfs pins
//! versions for lazy paging. Native ext4 can pin disk inodes for the same loader.
pub(crate) mod dynamic;
pub(crate) mod formats;

use crate::{
    filesystem,
    fs_ref::Strong,
    heap::{Owned, Segmented},
    memory::{self, Frame, Space},
    node::Instance,
    task,
    vfs::{AccessContext, BindingId, ExecutableSnapshot, FsError},
    vfs_revision::Revision,
};
use core::{
    marker::PhantomData,
    sync::atomic::{AtomicU64, Ordering},
};
use gultall_core::{
    Error, VirtAddr,
    elf::{self, Reader, Segment},
};
#[derive(Debug)]
pub enum LoadError {
    Filesystem(FsError),
    Elf(elf::Error),
    Shebang,
    Allocation(Error),
}
impl From<LoadError> for Error {
    fn from(e: LoadError) -> Self {
        match e {
            LoadError::Filesystem(FsError::NoMemory)
            | LoadError::Elf(elf::Error::NoMemory)
            | LoadError::Allocation(Error::Exhausted) => Error::Exhausted,
            LoadError::Elf(elf::Error::Unsupported) => Error::Unsupported,
            LoadError::Allocation(e) => e,
            _ => Error::Invalid,
        }
    }
}
impl elf::Reader for Segmented {
    fn len(&self) -> usize {
        self.len()
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        self.read(at, dst).unwrap();
    }
}
pub const RESERVED: &[(u64, u64)] = &[
    (task::DATA, task::DATA + 4096),
    (task::USER_STACK - 4096, task::USER_STACK + 8192),
];
pub(crate) enum Executable {
    Staged(Segmented),
    Snapshot(ExecutableSnapshot),
}

#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Staged(&'a Segmented),
    Snapshot(&'a ExecutableSnapshot),
}

impl Executable {
    pub(crate) fn source(&self) -> Source<'_> {
        match self {
            Self::Staged(bytes) => Source::Staged(bytes),
            Self::Snapshot(snapshot) => Source::Snapshot(snapshot),
        }
    }
}

impl From<elf::Error> for LoadError {
    fn from(error: elf::Error) -> Self {
        Self::Elf(error)
    }
}

impl Source<'_> {
    fn len(self) -> usize {
        match self {
            Self::Staged(bytes) => bytes.len(),
            Self::Snapshot(snapshot) => snapshot.len(),
        }
    }
    fn read(self, at: usize, dst: &mut [u8]) -> Result<(), LoadError> {
        match self {
            Self::Staged(bytes) => {
                Reader::read(bytes, at, dst);
                Ok(())
            }
            Self::Snapshot(snapshot) => snapshot.read(at, dst).map_err(LoadError::Filesystem),
        }
    }
}

#[cfg(feature = "qualification")]
pub fn snapshot<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: &filesystem::Context,
    access: &AccessContext,
    path: &B,
) -> Result<Segmented, LoadError> {
    resolve(ctx, access, path)?
        .snapshot(access)
        .map_err(LoadError::Filesystem)
}

fn resolve<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: &filesystem::Context,
    access: &AccessContext,
    path: &B,
) -> Result<crate::vfs::Location, LoadError> {
    ctx.namespace
        .resolve(access, &ctx.snapshot(), path)
        .map_err(LoadError::Filesystem)
}

pub(crate) fn open_location<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: &filesystem::Context,
    access: &AccessContext,
    path: &B,
) -> Result<(crate::vfs::Location, Executable), LoadError> {
    open_action(ctx, access, path, None)
}

pub(crate) fn open_action<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: &filesystem::Context,
    access: &AccessContext,
    path: &B,
    directory: Option<&crate::vfs::Location>,
) -> Result<(crate::vfs::Location, Executable), LoadError> {
    let loc = if let Some(directory) = directory {
        let absolute = path.len() != 0 && path.byte(0) == b'/';
        if !absolute && !filesystem::direct_child(path) {
            return Err(LoadError::Filesystem(FsError::Invalid));
        }
        let loc = ctx
            .namespace
            .resolve_follow(access, directory, path, absolute)
            .map_err(LoadError::Filesystem)?;
        if !absolute && loc.kind() != crate::vfs::Kind::File {
            return Err(LoadError::Filesystem(FsError::Invalid));
        }
        loc
    } else {
        resolve(ctx, access, path)?
    };
    let image = match loc
        .accept_executable_with(access, None, directory)
        .map_err(LoadError::Filesystem)?
    {
        Ok(snapshot) => Executable::Snapshot(snapshot),
        Err(bytes) => Executable::Staged(bytes),
    };
    Ok((loc, image))
}

pub(crate) fn open<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: &filesystem::Context,
    access: &AccessContext,
    path: &B,
) -> Result<(Executable, crate::crash::Path), LoadError> {
    let (loc, image) = open_location(ctx, access, path)?;
    Ok((image, loc.crash_path()))
}

pub(crate) fn open_interpreter<B: crate::fs_bytes::Bytes + ?Sized>(
    ctx: &filesystem::Context,
    access: &AccessContext,
    path: &B,
    script: &crate::vfs::Location,
    directory: Option<&crate::vfs::Location>,
) -> Result<(crate::vfs::Location, Executable), LoadError> {
    let loc = resolve(ctx, access, path)?;
    let image = match loc
        .accept_executable_with(access, Some(script), directory)
        .map_err(LoadError::Filesystem)?
    {
        Ok(snapshot) => Executable::Snapshot(snapshot),
        Err(bytes) => Executable::Staged(bytes),
    };
    Ok((loc, image))
}

#[cfg(not(feature = "qualification"))]
pub(crate) const INSTALLER_PATH: &[u8] = b"/bin/bitblast";

/// Acquire the native installer through its immutable system volume bindings
/// using the invoking principal's ordinary execute access.
#[cfg(not(feature = "qualification"))]
pub(crate) fn installer_snapshot(
    ctx: &filesystem::Context,
    access: &AccessContext,
    directory: Option<&crate::vfs::Location>,
) -> Result<(Segmented, crate::crash::Path), LoadError> {
    let deny = LoadError::Filesystem(FsError::AccessDenied);
    let loc = ctx
        .namespace
        .resolve_observed(
            access,
            &ctx.snapshot(),
            INSTALLER_PATH,
            true,
            |parent, entry| {
                if parent.on_read_only_system()
                    && entry.is_none_or(|entry| entry.on_read_only_system())
                {
                    Ok(())
                } else {
                    Err(FsError::AccessDenied)
                }
            },
        )
        .map_err(LoadError::Filesystem)?;
    let path = loc.crash_path();
    if !loc.on_read_only_system() || path.truncated || &path.bytes[..path.len] != INSTALLER_PATH {
        return Err(deny);
    }
    let bytes = loc
        .stage_executable_for_action(access, directory)
        .map_err(LoadError::Filesystem)?;
    // The system volume becomes writable only once per boot. A second
    // check after copying rejects a snapshot that overlapped that transition.
    if !loc.on_read_only_system() {
        return Err(deny);
    }
    if shebang(Source::Staged(&bytes))?.is_some() {
        return Err(LoadError::Shebang);
    }
    Ok((bytes, path))
}

/// Resolve a service executable through protected native bindings and map
/// only the private snapshot returned by this lookup.
pub(crate) fn service_snapshot(
    owner: &task::Task,
    ctx: &filesystem::Context,
    path: &Segmented,
) -> Result<(Segmented, crate::crash::Path), LoadError> {
    let file = service_location(owner, ctx, &path.cursor()).map_err(LoadError::Filesystem)?;
    let bytes = file
        .snapshot(&AccessContext::Kernel)
        .map_err(LoadError::Filesystem)?;
    if shebang(Source::Staged(&bytes))?.is_some() {
        return Err(LoadError::Shebang);
    }
    Ok((bytes, file.crash_path()))
}

pub(crate) fn service_location<B: crate::fs_bytes::Bytes + ?Sized>(
    _owner: &task::Task,
    ctx: &filesystem::Context,
    path: &B,
) -> Result<crate::vfs::Location, FsError> {
    if path.len() == 0 || path.byte(0) != b'/' {
        return Err(FsError::AccessDenied);
    }
    let resolve = |administrator| {
        let authorized_owner = |uuid| administrator == Some(uuid);
        let access = AccessContext::Kernel;
        let root = ctx.namespace.root()?;
        let file =
            ctx.namespace
                .resolve_observed(&access, &root, path, true, |parent, entry| {
                    parent.protect_service_place(authorized_owner)?;
                    if let Some(entry) = entry {
                        entry.protect_service_place(authorized_owner)?;
                    }
                    Ok(())
                })?;
        file.protect_service_place(authorized_owner)?;
        Ok(file)
    };
    let initial = resolve(None);
    #[cfg(not(feature = "qualification"))]
    if matches!(initial, Err(FsError::AccessDenied))
        && let Ok((administrator, _)) = filesystem::service_administrator(_owner)
    {
        return resolve(Some(administrator));
    }
    initial
}

struct Step {
    parent: BindingId,
    entry: BindingId,
    next: Option<Owned<Step>>,
}

#[derive(Default)]
struct Route(Option<Owned<Step>>);

impl Route {
    fn same(&self, other: &Self) -> bool {
        let (mut a, mut b) = (self.0.as_deref(), other.0.as_deref());
        while let (Some(left), Some(right)) = (a, b) {
            if left.parent != right.parent || left.entry != right.entry {
                return false;
            }
            a = left.next.as_deref();
            b = right.next.as_deref();
        }
        a.is_none() && b.is_none()
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        while let Some(mut step) = self.0.take() {
            self.0 = step.next.take();
        }
    }
}

struct Image {
    source_location: crate::vfs::Location,
    binding: BindingId,
    route: Route,
    location: Segmented,
    bytes: Strong<Segmented>,
}

struct Dependency {
    instance: Strong<Instance>,
    generation: u64,
    next: Option<Owned<Dependency>>,
}

/// The native instances consulted during exact executable revalidation.
/// Hold their revisions only through the final scheduler insertion.
pub(crate) struct Revalidation {
    topology: u64,
    cwd: Option<u64>,
    instances: Option<Owned<Dependency>>,
}

impl Revalidation {
    fn new(ctx: &filesystem::Context, relative: bool) -> Result<Self, i64> {
        let topology = ctx.namespace.topology_revision.sample().ok_or(-116)?;
        let cwd = if relative {
            Some(ctx.cwd_revision.sample().ok_or(-116)?)
        } else {
            None
        };
        Ok(Self {
            topology,
            cwd,
            instances: None,
        })
    }

    fn observe(&mut self, instance: &Strong<Instance>) -> Result<(), FsError> {
        let mut rest = self.instances.as_deref();
        while let Some(other) = rest {
            if other.instance.id == instance.id {
                return Ok(());
            }
            rest = other.next.as_deref();
        }
        let generation = instance.revision.sample().ok_or(FsError::Busy)?;
        let mut entry = Owned::new(Dependency {
            instance: instance.clone(),
            generation,
            next: None,
        })?;
        entry.next = self.instances.take();
        self.instances = Some(entry);
        Ok(())
    }

    /// Enter only with the scheduler queue locked. All remaining work must
    /// use locks already held or lock-free links, and must not park.
    pub(crate) fn pin<'a>(&'a self, ctx: &'a filesystem::Context) -> Result<Pins<'a>, i64> {
        let mut pins = Pins {
            topology: None,
            cwd: None,
            instances: self.instances.as_deref(),
            acquired: 0,
            _local: PhantomData,
        };
        let topology = &ctx.namespace.topology_revision;
        if !topology.pin(self.topology) {
            return Err(-116);
        }
        pins.topology = Some(topology);
        if let Some(cwd) = self.cwd {
            if !ctx.cwd_revision.pin(cwd) {
                return Err(-116);
            }
            pins.cwd = Some(&ctx.cwd_revision);
        }
        let mut rest = pins.instances;
        while let Some(entry) = rest {
            if !entry.instance.revision.pin(entry.generation) {
                return Err(-116);
            }
            pins.acquired += 1;
            rest = entry.next.as_deref();
        }
        Ok(pins)
    }
}

impl Drop for Revalidation {
    fn drop(&mut self) {
        while let Some(mut entry) = self.instances.take() {
            self.instances = entry.next.take();
        }
    }
}

pub(crate) struct Pins<'a> {
    topology: Option<&'a Revision>,
    cwd: Option<&'a Revision>,
    instances: Option<&'a Dependency>,
    acquired: usize,
    _local: PhantomData<*mut ()>,
}

impl Drop for Pins<'_> {
    fn drop(&mut self) {
        let mut rest = self.instances;
        for _ in 0..self.acquired {
            let entry = rest.expect("one dependency for each acquired pin");
            entry.instance.revision.unpin();
            rest = entry.next.as_deref();
        }
        if let Some(cwd) = self.cwd {
            cwd.unpin();
        }
        if let Some(topology) = self.topology {
            topology.unpin();
        }
    }
}

impl Image {
    fn capture(
        ctx: &filesystem::Context,
        resolver: &AccessContext,
        executor: &AccessContext,
        caller: &AccessContext,
        path: &Segmented,
        protected: bool,
        mut revisions: Option<&mut Revalidation>,
    ) -> Result<Self, LoadError> {
        let mut route = Route::default();
        let loc = ctx
            .namespace
            .resolve_observed(
                resolver,
                &ctx.snapshot(),
                &path.cursor(),
                true,
                |parent, entry| {
                    let Some(entry) = entry else {
                        if let Some(revisions) = revisions.as_deref_mut() {
                            revisions.observe(parent.witness_instance()?)?;
                        }
                        return Ok(());
                    };
                    if protected {
                        parent.protect_binding(caller, entry)?;
                    }
                    let mut step = Owned::new(Step {
                        parent: parent.binding_id()?,
                        entry: entry.binding_id()?,
                        next: None,
                    })?;
                    step.next = route.0.take();
                    route.0 = Some(step);
                    Ok(())
                },
            )
            .map_err(LoadError::Filesystem)?;
        if protected {
            loc.protect_executable(caller)
                .map_err(LoadError::Filesystem)?;
        }
        Ok(Self {
            source_location: loc.clone(),
            binding: loc.binding_id().map_err(LoadError::Filesystem)?,
            route,
            location: ctx
                .namespace
                .resolved_native_path(&loc, |instance| {
                    if let Some(revisions) = revisions.as_deref_mut() {
                        revisions.observe(instance)?;
                    }
                    Ok(())
                })
                .map_err(LoadError::Filesystem)?,
            bytes: Strong::new(loc.snapshot(executor).map_err(LoadError::Filesystem)?)
                .map_err(LoadError::Allocation)?,
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.binding == other.binding
            && self.route.same(&other.route)
            && self.location.len() == other.location.len()
            && self.location.segments().eq(other.location.segments())
            && self.bytes.len() == other.bytes.len()
            && self.bytes.segments().eq(other.bytes.segments())
    }
}

/// A private, immutable admission witness for the requested executable. The
/// copied bytes are the eventual loader input. A script additionally pins a
/// snapshot of its chosen ELF interpreter. The witness is not launch authority.
pub(crate) struct Witness {
    path: Segmented,
    requested: Image,
    interpreter: Option<(Segmented, Image)>,
    loader: Option<(Segmented, Image)>,
    protected: bool,
    published: AtomicU64,
    claimed: core::sync::atomic::AtomicBool,
}

impl Witness {
    /// Immutable counted pathname of the requested image, including for scripts.
    pub(crate) fn location(&self) -> &Segmented {
        &self.requested.location
    }

    /// The remount grant is only for the protected, native packaged command.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn remount_image(&self) -> bool {
        const PATH: &[u8] = b"/bin/remount-root";
        let mut path = [0; PATH.len()];
        self.protected
            && self.interpreter.is_none()
            && self.path.len() == path.len()
            && self.path.read(0, &mut path).is_ok()
            && path == PATH
            && self.requested.location.len() == path.len()
            && self.requested.location.read(0, &mut path).is_ok()
            && path == PATH
    }

    pub(crate) fn capture(
        ctx: &filesystem::Context,
        caller: &AccessContext,
        executor: &AccessContext,
        path: Segmented,
        protected: bool,
    ) -> Result<Self, LoadError> {
        if path.len() == 0 || (protected && crate::fs_bytes::Bytes::byte(&path.cursor(), 0) != b'/')
        {
            return Err(LoadError::Filesystem(FsError::Invalid));
        }
        let requested = Image::capture(ctx, caller, executor, caller, &path, protected, None)?;
        let interpreter = if let Some(directive) = shebang(Source::Staged(&requested.bytes))? {
            let path = directive.interpreter;
            let image = Image::capture(ctx, executor, executor, caller, &path, protected, None)?;
            Some((path, image))
        } else {
            None
        };
        let main = interpreter.as_ref().map_or(&requested, |(_, image)| image);
        let loader = if dynamic::is_dynamic(Source::Staged(&main.bytes))? {
            let loader_path = gultall_core::elf::dynamic::INTERPRETER;
            let mut path = Segmented::new(loader_path.len()).map_err(LoadError::Allocation)?;
            path.write(0, loader_path).map_err(LoadError::Allocation)?;
            let image = Image::capture(ctx, executor, executor, caller, &path, protected, None)?;
            dynamic::Program::from_witness(main, &image, None)?;
            Some((path, image))
        } else {
            validate(Source::Staged(&main.bytes))?;
            None
        };
        Ok(Self {
            path,
            requested,
            interpreter,
            loader,
            protected,
            published: AtomicU64::new(0),
            claimed: core::sync::atomic::AtomicBool::new(false),
        })
    }

    pub(crate) fn claim(&self) -> Result<(), i64> {
        if self.claimed.swap(true, Ordering::AcqRel) {
            return Err(-16);
        }
        Ok(())
    }

    /// Called once after runnable publication, before the scheduler queue
    /// unlocks. The process may finish before the broker samples this ID.
    pub(crate) fn record_publication(&self, process: u64) {
        self.published.store(process, Ordering::Release);
    }

    pub(crate) fn published_process(&self) -> Result<u64, i64> {
        match self.published.load(Ordering::Acquire) {
            0 => Err(-2),
            process => Ok(process),
        }
    }

    pub(crate) fn protected(&self) -> bool {
        self.protected
    }

    pub(crate) fn dynamic_program(
        &self,
        protection: Option<crate::login::Subject>,
    ) -> Result<Option<dynamic::Program>, LoadError> {
        self.loader
            .as_ref()
            .map(|(_, loader)| {
                let main = self
                    .interpreter
                    .as_ref()
                    .map_or(&self.requested, |(_, image)| image);
                dynamic::Program::from_witness(main, loader, protection)
            })
            .transpose()
    }

    pub(crate) fn native_image(&self) -> &Segmented {
        &self
            .interpreter
            .as_ref()
            .map_or(&self.requested, |(_, interpreter)| interpreter)
            .bytes
    }

    pub(crate) fn native_path(&self) -> crate::crash::Path {
        let image = self
            .interpreter
            .as_ref()
            .map_or(&self.requested, |(_, image)| image);
        crate::crash::Path::suffix(&image.location.cursor())
    }

    pub(crate) fn script(&self) -> Result<Option<(Shebang, Strong<Segmented>)>, i64> {
        if self.interpreter.is_none() {
            return Ok(None);
        }
        // Parse only the already captured source. This also supplies owned
        // argv pieces without allocating a second copy of the script body.
        let directive = shebang(Source::Staged(&self.requested.bytes))
            .map_err(crate::process::load_errno)?
            .ok_or(-8)?;
        Ok(Some((directive, self.requested.bytes.clone())))
    }

    /// Exercise the publication fence using an actual native write that
    /// preserves the image bytes. Only the bootstrap fixture selects it.
    #[cfg(feature = "m37a-broker-tests")]
    pub(crate) fn qualify_rewrite(&self, ctx: &filesystem::Context) -> Result<(), i64> {
        let access = AccessContext::Kernel;
        let image = ctx
            .namespace
            .resolve(&access, &ctx.snapshot(), &self.path.cursor())
            .map_err(filesystem::errno)?;
        image.witness_instance().map_err(filesystem::errno)?;
        let mut byte = [0];
        if image
            .read(&access, 0, &mut byte)
            .map_err(filesystem::errno)?
            != 1
            || image.write(&access, 0, &byte).map_err(filesystem::errno)? != 1
        {
            return Err(-5);
        }
        Ok(())
    }

    /// Compare the current pathname bindings and bytes with the captured
    /// image. The caller must still order publication against request
    /// cancellation and run from the original owned snapshot.
    pub(crate) fn revalidate(
        &self,
        ctx: &filesystem::Context,
        caller: &AccessContext,
        executor: &AccessContext,
    ) -> Result<(), i64> {
        self.recheck(ctx, caller, executor, None)
    }

    pub(crate) fn revalidate_for_publication(
        &self,
        ctx: &filesystem::Context,
        caller: &AccessContext,
        executor: &AccessContext,
    ) -> Result<Revalidation, i64> {
        let relative = crate::fs_bytes::Bytes::byte(&self.path.cursor(), 0) != b'/';
        let mut proof = Revalidation::new(ctx, relative)?;
        self.recheck(ctx, caller, executor, Some(&mut proof))?;
        Ok(proof)
    }

    fn recheck(
        &self,
        ctx: &filesystem::Context,
        caller: &AccessContext,
        executor: &AccessContext,
        mut revisions: Option<&mut Revalidation>,
    ) -> Result<(), i64> {
        let final_admission = revisions.is_some();
        let mut current = |resolver, path| {
            Image::capture(
                ctx,
                resolver,
                executor,
                caller,
                path,
                self.protected,
                revisions.as_deref_mut(),
            )
            .map_err(|error| match error {
                LoadError::Filesystem(
                    FsError::NotFound | FsError::NotDirectory | FsError::SymlinkLoop,
                ) => -116,
                LoadError::Filesystem(FsError::Busy) if final_admission => -116,
                error => crate::process::load_errno(error),
            })
        };
        if !self.requested.same(&current(caller, &self.path)?) {
            return Err(-116);
        }
        if let Some((path, interpreter)) = &self.interpreter
            && !interpreter.same(&current(executor, path)?)
        {
            return Err(-116);
        }
        if let Some((path, loader)) = &self.loader
            && !loader.same(&current(executor, path)?)
        {
            return Err(-116);
        }
        Ok(())
    }
}

// The shebang directive, including its newline if present, fits in this
// conventional bounded header. The body has no separate format limit.
const SHEBANG_HEADER_BYTES: usize = 256;

pub struct Shebang {
    pub interpreter: Segmented,
    pub operand: Option<Segmented>,
}

/// Detect a script from its acquired version. The first line names an
/// absolute VFS path and optionally one opaque argument.
pub(crate) fn shebang(bytes: Source<'_>) -> Result<Option<Shebang>, LoadError> {
    dispatch(bytes, false).map(|(directive, _)| directive)
}

pub(crate) fn dispatch(
    bytes: Source<'_>,
    registered: bool,
) -> Result<(Option<Shebang>, bool), LoadError> {
    let mut prefix = [0; SHEBANG_HEADER_BYTES];
    let count = bytes.len().min(prefix.len());
    bytes.read(0, &mut prefix[..count])?;
    let Some(header) = prefix[..count].strip_prefix(b"#!") else {
        if registered && let Some(handler) = formats::select(&prefix[..count])? {
            return Ok((Some(handler), true));
        }
        return Ok((None, false));
    };
    let line = match header.iter().position(|&b| b == b'\n') {
        Some(end) => header[..end].strip_suffix(b"\r").unwrap_or(&header[..end]),
        None if count == bytes.len() => header,
        None => return Err(LoadError::Shebang),
    };
    if line.iter().any(|&b| matches!(b, 0 | b'\r')) {
        return Err(LoadError::Shebang);
    }
    let space = |b: &u8| matches!(b, b' ' | b'\t');
    let start = line.iter().position(|b| !space(b)).unwrap_or(line.len());
    let line = &line[start..];
    let end = line.iter().position(space).unwrap_or(line.len());
    let (interpreter, rest) = line.split_at(end);
    if !interpreter.starts_with(b"/") {
        return Err(LoadError::Shebang);
    }
    let operand = rest
        .iter()
        .position(|b| !space(b))
        .zip(rest.iter().rposition(|b| !space(b)))
        .map(|(start, end)| &rest[start..=end]);
    let copy = |source: &[u8]| {
        let mut result = Segmented::new(source.len()).map_err(LoadError::Allocation)?;
        result.write(0, source).unwrap();
        Ok::<_, LoadError>(result)
    };
    Ok((
        Some(Shebang {
            interpreter: copy(interpreter)?,
            operand: operand.map(copy).transpose()?,
        }),
        false,
    ))
}
// Each node owns one validated load header. Iterative list destruction and
// bottom-up merge sorting use bounded stack independent of caller populations.
struct Node {
    segment: Segment,
    next: Option<Owned<Node>>,
}
struct List {
    head: Option<Owned<Node>>,
}
impl List {
    const fn new() -> Self {
        Self { head: None }
    }
    fn pop(&mut self) -> Option<Owned<Node>> {
        self.head.take().map(|mut n| {
            self.head = n.next.take();
            n
        })
    }
    fn merge(mut a: Self, mut b: Self, file: bool) -> Self {
        let key = |s: Segment| if file { s.offset } else { s.start() };
        let mut result = Self::new();
        let mut tail = &mut result.head;
        while a.head.is_some() && b.head.is_some() {
            let node =
                if key(a.head.as_ref().unwrap().segment) <= key(b.head.as_ref().unwrap().segment) {
                    a.pop()
                } else {
                    b.pop()
                };
            *tail = node;
            tail = &mut tail.as_mut().unwrap().next;
        }
        *tail = if a.head.is_some() {
            a.head.take()
        } else {
            b.head.take()
        };
        result
    }
    fn sort(&mut self, file: bool) {
        // One bin per bit of addressable node count, not a resource ceiling.
        let mut bins = [const { Self::new() }; usize::BITS as usize];
        while let Some(node) = self.pop() {
            let mut run = Self { head: Some(node) };
            let mut i = 0;
            while bins[i].head.is_some() {
                run = Self::merge(core::mem::replace(&mut bins[i], Self::new()), run, file);
                i += 1;
            }
            bins[i] = run;
        }
        for bin in &mut bins {
            *self = Self::merge(
                core::mem::replace(self, Self::new()),
                core::mem::replace(bin, Self::new()),
                file,
            );
        }
    }
}
impl Drop for List {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}
pub struct Plan {
    entry: u64,
    segments: List,
}
pub(crate) fn validate(source: Source<'_>) -> Result<Plan, LoadError> {
    match source {
        Source::Staged(bytes) => {
            let cursor = bytes.cursor();
            validate_reader(bytes.len(), |at, dst| {
                cursor.read(at, dst);
                Ok(())
            })
        }
        Source::Snapshot(snapshot) if snapshot.disk_backed() => {
            let mut buffer =
                crate::heap::Allocation::new(4096, 1).map_err(LoadError::Allocation)?;
            let mut cached = None;
            validate_reader(snapshot.len(), |mut at, mut dst| {
                while !dst.is_empty() {
                    let page = at & !4095;
                    let within = at - page;
                    let span = (snapshot.len() - page).min(4096);
                    if cached != Some(page) {
                        snapshot
                            .read(page, &mut buffer.as_mut_slice()[..span])
                            .map_err(LoadError::Filesystem)?;
                        cached = Some(page);
                    }
                    let count = dst.len().min(span - within);
                    dst[..count].copy_from_slice(&buffer.as_slice()[within..within + count]);
                    dst = &mut dst[count..];
                    at += count;
                }
                Ok(())
            })
        }
        Source::Snapshot(_) => validate_reader(source.len(), |at, dst| source.read(at, dst)),
    }
}

fn validate_reader(
    len: usize,
    read: impl FnMut(usize, &mut [u8]) -> Result<(), LoadError>,
) -> Result<Plan, LoadError> {
    let mut segments = List::new();
    let entry = elf::scan_with(len, read, RESERVED, |segment| {
        let mut node = Owned::new(Node {
            segment,
            next: None,
        })
        .map_err(|_| LoadError::Elf(elf::Error::NoMemory))?;
        node.next = segments.head.take();
        segments.head = Some(node);
        Ok(())
    })?;
    segments.sort(false);
    let mut node = segments.head.as_deref();
    let mut end = 0;
    while let Some(n) = node {
        if n.segment.start() < end {
            return Err(LoadError::Elf(elf::Error::Malformed));
        }
        end = n.segment.end();
        node = n.next.as_deref();
    }
    segments.sort(true);
    Ok(Plan { entry, segments })
}
pub(crate) fn map(space: &mut Space, source: Source<'_>, plan: &Plan) -> Result<u64, Error> {
    match source {
        Source::Staged(bytes) => map_eager(space, &bytes.cursor(), plan)?,
        Source::Snapshot(snapshot) => {
            let mut node = plan.segments.head.as_deref();
            while let Some(n) = node {
                space.executable_region(snapshot.clone(), n.segment)?;
                node = n.next.as_deref();
            }
        }
    }
    Ok(plan.entry)
}

pub(crate) fn fill_page<E>(
    segment: Segment,
    va: u64,
    frame: &mut Frame,
    read: impl FnOnce(usize, memory::ReadTarget<'_>) -> Result<(), E>,
) -> Result<(), E> {
    let start = va.max(segment.address);
    let end = (va + 4096).min(segment.address + segment.filesz);
    if start < end {
        let dst = memory::ReadTarget::frame(frame, (start - va) as usize..(end - va) as usize);
        read((segment.offset + (start - segment.address)) as usize, dst)?;
    }
    Ok(())
}

fn map_eager(space: &mut Space, reader: &impl Reader, plan: &Plan) -> Result<(), Error> {
    let mut node = plan.segments.head.as_deref();
    while let Some(n) = node {
        let s = n.segment;
        node = n.next.as_deref();
        let flags = memory::USER
            | if s.flags & 2 != 0 { memory::WRITE } else { 0 }
            | if s.flags & 1 == 0 { memory::NX } else { 0 };
        for va in (s.start()..s.end()).step_by(4096) {
            let mut frame = Frame::alloc()?;
            fill_page::<Error>(s, va, &mut frame, |at, dst| {
                let memory::ReadTarget::Frame { frame, range } = dst else {
                    unreachable!("ELF fill requires a frame");
                };
                frame.with_bytes_mut(|bytes| reader.read(at, &mut bytes[range]));
                Ok(())
            })?;
            space.map(VirtAddr::new(va)?, frame, flags)?;
        }
    }
    Ok(())
}
