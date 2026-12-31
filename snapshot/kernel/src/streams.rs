//! Native per-process standard bindings and bounded anonymous byte pipes.
use crate::{
    arch, console_session, filesystem,
    fs_ref::Strong,
    memory::kernel_va::Page,
    shared::Shared,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::{self, HandleStorage, Object, Process, WaitQueue},
    vfs::Sleeping,
};

pub const PIPE_READ: u8 = 15;
pub const PIPE_WRITE: u8 = 16;
pub const HOSTED_STREAM: u8 = 22;
pub const INHERIT: u64 = u64::MAX;
pub const INHERIT_IF_AVAILABLE: u64 = u64::MAX - 1;
const CAPACITY: usize = gultall_core::PAGE as usize;
const TRANSFER: usize = 256;

struct State {
    head: usize,
    len: usize,
    closed: [bool; 2],
    wait: [WaitQueue; 2],
}

struct Pipe {
    // One physical page bounds buffered bytes per pipe. The state lock protects
    // the ring contents, cursors, close flags, and wait registration.
    bytes: Page,
    state: Lock<State>,
}

pub struct End {
    pipe: Shared<Pipe>,
    write: bool,
}

impl Drop for End {
    fn drop(&mut self) {
        self.pipe.state.lock().closed[usize::from(self.write)] = true;
        self.pipe.notify(!self.write);
    }
}

impl Pipe {
    fn notify(&self, write: bool) {
        let side = usize::from(write);
        // Snapshot the population and wake in bounded critical sections.
        let count = self.state.lock().wait[side].len();
        for _ in 0..count {
            let flags = arch::disable();
            let mut wakes = WakeBatch::new();
            let mut state = self.state.lock();
            let waiter = state.wait[side].pop();
            if !waiter.is_null() {
                wakes.wake(waiter);
            }
            drop(state);
            wakes.publish();
            arch::restore(flags);
            if waiter.is_null() {
                break;
            }
        }
    }

    fn ready(state: &State, write: bool, requested: usize) -> bool {
        if write {
            state.closed[0] || CAPACITY - state.len >= requested
        } else {
            state.closed[1] || state.len != 0
        }
    }

    fn wait(&self, t: &Task, write: bool, requested: usize) {
        let side = usize::from(write);
        let p = core::ptr::from_ref(t).cast_mut();
        let flags = arch::disable();
        let mut state = self.state.lock();
        if filesystem::live(t).is_err() || Self::ready(&state, write, requested) {
            drop(state);
            arch::restore(flags);
            return;
        }
        task::prepare_park(p);
        state.wait[side].push(p);
        drop(state);
        task::park_job_boundary(flags);
        self.state.lock().wait[side].remove(p);
    }
}

impl End {
    pub fn transfer(&self, t: &Task, address: u64, len: usize) -> Result<u64, i64> {
        let n = len.min(TRANSFER);
        if n == 0 {
            return Ok(0);
        }
        if self.write {
            let mut input = [0; TRANSFER];
            // SAFETY: private resident staging and a live caller continuation.
            unsafe {
                t.space
                    .copy_user(address, &mut input[..n])
                    .map_err(filesystem::copy_error)?;
            }
            loop {
                filesystem::live(t)?;
                {
                    let mut state = self.pipe.state.lock();
                    if state.closed[0] {
                        return Err(-32);
                    }
                    if CAPACITY - state.len >= n {
                        let tail = (state.head + state.len) % CAPACITY;
                        let first = n.min(CAPACITY - tail);
                        // SAFETY: the ring lock excludes all readers and writers;
                        // both destination ranges lie within the owned frame.
                        unsafe {
                            let bytes = self.pipe.bytes.ptr::<u8>();
                            bytes
                                .add(tail)
                                .copy_from_nonoverlapping(input.as_ptr(), first);
                            bytes.copy_from_nonoverlapping(input.as_ptr().add(first), n - first);
                        }
                        state.len += n;
                        drop(state);
                        self.pipe.notify(false);
                        return Ok(n as u64);
                    }
                }
                self.pipe.wait(t, true, n);
            }
        }
        let mut output = [0; TRANSFER];
        loop {
            filesystem::live(t)?;
            {
                // Prepare fallible user pages under the VM guard without holding
                // the pipe spinlock, then recheck the readable prefix under lock.
                let vm = t.space.resident().map_err(|_| -125)?;
                let mut prepared = 0;
                loop {
                    let mut state = self.pipe.state.lock();
                    if state.len != 0 {
                        let count = n.min(state.len);
                        if count > prepared {
                            drop(state);
                            if vm.writable(address, count as u64).is_err() {
                                filesystem::live(t)?;
                                return Err(-14);
                            }
                            prepared = count;
                            continue;
                        }
                        let first = count.min(CAPACITY - state.head);
                        // SAFETY: the ring lock pins count initialized bytes and the
                        // private staging buffer is large enough for both ranges.
                        unsafe {
                            let bytes = self.pipe.bytes.ptr::<u8>();
                            bytes
                                .add(state.head)
                                .copy_to_nonoverlapping(output.as_mut_ptr(), first);
                            bytes.copy_to_nonoverlapping(
                                output.as_mut_ptr().add(first),
                                count - first,
                            );
                        }
                        state.head = (state.head + count) % CAPACITY;
                        state.len -= count;
                        drop(state);
                        vm.write(address, &output[..count])
                            .expect("pinned pipe output");
                        drop(vm);
                        self.pipe.notify(true);
                        return Ok(count as u64);
                    }
                    if state.closed[1] {
                        return Ok(0);
                    }
                    break;
                }
            }
            self.pipe.wait(t, false, n);
        }
    }
}

/// Create two handles with only their directional right. Pre-fund both handles
/// and backing before copying their IDs into the caller's resident array.
pub fn create(t: &Task, address: u64) -> Result<u64, i64> {
    let read_slot = HandleStorage::new(&t.space)?;
    let write_slot = HandleStorage::new(&t.space)?;
    let pipe = Shared::new(Pipe {
        bytes: Page::alloc().map_err(|_| -12)?,
        state: Lock::new(State {
            head: 0,
            len: 0,
            closed: [false; 2],
            wait: [WaitQueue::new(), WaitQueue::new()],
        }),
    })
    .map_err(|_| -12)?;
    let mut read = Object::new(PIPE_READ, 0).map_err(|_| -12)?;
    read.pipe = Some(End {
        pipe: pipe.clone(),
        write: false,
    });
    let mut write = Object::new(PIPE_WRITE, 0).map_err(|_| -12)?;
    write.pipe = Some(End { pipe, write: true });
    let vm = t.space.resident().map_err(|_| -125)?;
    vm.writable(address, 16).map_err(|_| -14)?;
    let [r, w] = HandleStorage::install_pipe_pair(&t.space, (read_slot, read), (write_slot, write));
    let mut result = [0; 16];
    result[..8].copy_from_slice(&r.to_le_bytes());
    result[8..].copy_from_slice(&w.to_le_bytes());
    vm.write(address, &result).expect("pinned pipe handles");
    Ok(0)
}

pub enum Binding {
    Pipe(Shared<Object>),
    File(Shared<Object>, Sleeping<u64>),
    HostedFile(Shared<Object>),
    Console(Strong<console_session::Endpoint>, u64),
}

#[derive(Clone)]
pub(crate) struct Bound {
    pub(crate) binding: Shared<Binding>,
    pub(crate) metadata: bool,
}

impl core::ops::Deref for Bound {
    type Target = Binding;

    fn deref(&self) -> &Self::Target {
        &self.binding
    }
}

#[derive(Clone, Default)]
pub(crate) struct Standard {
    pub(crate) values: [Option<Bound>; 3],
    /// A missing explicit stream stays unavailable even with a console handle.
    pub(crate) exact: bool,
}

fn standard(process: &Process, slot: usize) -> (Option<Bound>, bool) {
    let bindings = process.standard.lock();
    (bindings.values[slot].clone(), bindings.exact)
}

impl Binding {
    /// Resolve in the caller's capability table before publishing the child.
    /// A delegated input lease supersedes inherited console input, so reads
    /// and SYNC use the borrower's default endpoint and its live lease state.
    pub(crate) fn resolve(
        parent: &Process,
        handle: u64,
        stream: usize,
        delegated_input: bool,
    ) -> Result<Option<Bound>, i64> {
        let write = stream != 0;
        if handle == 0 {
            return Ok(None);
        }
        if matches!(handle, INHERIT | INHERIT_IF_AVAILABLE) {
            let (bound, exact) = standard(parent, stream);
            if let Some(bound) = bound {
                if delegated_input && matches!(&*bound.binding, Self::Console(..)) {
                    return Ok(None);
                }
                return Ok(Some(bound));
            }
            if exact {
                return if handle == INHERIT_IF_AVAILABLE {
                    Ok(None)
                } else {
                    Err(-13)
                };
            }
            let (endpoint, rights) = match console_session::stream_console(parent, write) {
                Err(-13) if handle == INHERIT_IF_AVAILABLE => return Ok(None),
                result => result?,
            };
            if delegated_input {
                return Ok(None);
            }
            return Shared::new(Self::Console(endpoint, rights))
                .map(|binding| {
                    Some(Bound {
                        binding,
                        metadata: false,
                    })
                })
                .map_err(|_| -12);
        }
        let right = if write {
            filesystem::WRITE
        } else {
            filesystem::READ
        };
        let kind = if write { PIPE_WRITE } else { PIPE_READ };
        match threads::lookup_with_rights(parent, handle, HOSTED_STREAM, right) {
            Ok((object, handle_rights)) => {
                let binding = object.hosted_stream.as_ref().unwrap();
                if delegated_input && matches!(&**binding, Self::Console(..)) {
                    return Ok(None);
                }
                let metadata = matches!(&**binding, Self::File(..) | Self::HostedFile(..))
                    && (handle_rights & filesystem::METADATA) != 0;
                return Ok(Some(Bound {
                    binding: binding.clone(),
                    metadata,
                }));
            }
            Err(-9) => (),
            Err(e) => return Err(e),
        }
        let (binding, metadata) = match threads::lookup(parent, handle, kind, right) {
            Ok(object) => (Self::Pipe(object), false),
            Err(-9) => {
                let (object, handle_rights) =
                    threads::lookup_with_rights(parent, handle, 6, right)?;
                let file = object.fs.as_ref().unwrap();
                if file.device().map_err(filesystem::errno)?.is_some() {
                    return Err(-95);
                }
                let metadata = (handle_rights & filesystem::METADATA) != 0;
                if file.hosted_cursor.is_some() {
                    if file.location.kind() != crate::vfs::Kind::File {
                        return Err(-21);
                    }
                    (Self::HostedFile(object), metadata)
                } else {
                    (Self::File(object, Sleeping::new(0)), metadata)
                }
            }
            Err(code) => return Err(code),
        };
        Shared::new(binding)
            .map(|binding| Some(Bound { binding, metadata }))
            .map_err(|_| -12)
    }

    pub(crate) fn transfer(
        &self,
        t: &Task,
        write: bool,
        address: u64,
        len: usize,
    ) -> Result<u64, i64> {
        match self {
            Self::Pipe(pipe) => pipe.pipe.as_ref().unwrap().transfer(t, address, len),
            Self::File(file, offset) => cursor_io(t, file, offset, write, address, len),
            Self::HostedFile(file) => {
                let offset = file.fs.as_ref().unwrap().hosted_cursor.as_ref().unwrap();
                cursor_io(t, file, offset, write, address, len)
            }
            Self::Console(console, _) if write => console.write(t, address, len),
            Self::Console(console, _) => console.read(t, address, len),
        }
    }
}

pub(crate) fn cursor_io(
    t: &Task,
    object: &Object,
    cursor: &Sleeping<u64>,
    write: bool,
    address: u64,
    len: usize,
) -> Result<u64, i64> {
    let file = object.fs.as_ref().unwrap();
    if write && file.append {
        return filesystem::file_io(t, true, file, address, len, 0);
    }
    let mut offset = cursor.lock().map_err(filesystem::errno)?;
    if file.hosted_cursor.is_some() && (*offset).saturating_add(len as u64) > i64::MAX as u64 {
        return Err(-75);
    }
    let count = filesystem::file_io(t, write, file, address, len, *offset)?;
    *offset += count;
    Ok(count)
}

fn seek_cursor(
    t: &Task,
    file: &crate::device::OpenFile,
    cursor: &Sleeping<u64>,
    displacement: i64,
    whence: u64,
) -> Result<u64, i64> {
    let mut offset = cursor.lock().map_err(filesystem::errno)?;
    if file.location.kind() == crate::vfs::Kind::Directory {
        if whence == 1 && displacement == 0 {
            return if *offset <= i64::MAX as u64 {
                Ok(*offset)
            } else {
                Err(-75)
            };
        }
        if whence != 0 || displacement < 0 {
            return Err(-22);
        }
    }
    let base = match whence {
        0 => 0,
        1 => *offset,
        2 => {
            file.metadata(&filesystem::access(t))
                .map_err(filesystem::errno)?
                .size
        }
        _ => return Err(-22),
    };
    let next = i64::try_from(base)
        .map_err(|_| -75)?
        .checked_add(displacement)
        .ok_or(-75)?;
    if next < 0 {
        return Err(-22);
    }
    *offset = next as u64;
    Ok(*offset)
}

pub(crate) fn hosted(t: &Task, operation: u64, argument: u64, third: u64) -> Result<u64, i64> {
    filesystem::live(t)?;
    match operation {
        0 if argument <= 2 && third == 0 => {
            let bound = Binding::resolve(&t.space, INHERIT_IF_AVAILABLE, argument as usize, false)?
                .ok_or(-9)?;
            let mut object = Object::new(HOSTED_STREAM, 0).map_err(|_| -12)?;
            object.hosted_stream = Some(bound.binding);
            let mut rights = if argument == 0 {
                filesystem::READ
            } else {
                filesystem::WRITE
            };
            if bound.metadata {
                rights |= filesystem::METADATA;
            }
            threads::install_exact(&t.space, object, rights)
        }
        1 => {
            let [_, version, displacement, whence] = filesystem::read_descriptor(t, third)?;
            if version != 1 {
                return Err(-22);
            }
            let (owner, rights) = threads::hosted_descriptor(&t.space, argument)?;
            match owner.kind {
                6 => {
                    if whence == 2 && rights & filesystem::METADATA == 0 {
                        return Err(-13);
                    }
                    let file = owner.fs.as_ref().unwrap();
                    seek_cursor(
                        t,
                        file,
                        file.hosted_cursor.as_ref().unwrap(),
                        displacement as i64,
                        whence,
                    )
                }
                HOSTED_STREAM => match &**owner.hosted_stream.as_ref().unwrap() {
                    Binding::File(file, offset) => {
                        if whence == 2 && rights & filesystem::METADATA == 0 {
                            return Err(-13);
                        }
                        seek_cursor(
                            t,
                            file.fs.as_ref().unwrap(),
                            offset,
                            displacement as i64,
                            whence,
                        )
                    }
                    Binding::HostedFile(file) => {
                        if whence == 2 && rights & filesystem::METADATA == 0 {
                            return Err(-13);
                        }
                        let file = file.fs.as_ref().unwrap();
                        seek_cursor(
                            t,
                            file,
                            file.hosted_cursor.as_ref().unwrap(),
                            displacement as i64,
                            whence,
                        )
                    }
                    _ => Err(-29),
                },
                _ => Err(-29),
            }
        }
        2 => {
            let data = t.space.hosted_startup.as_ref().ok_or(-61)?;
            let count = data.len() as u64 / 32;
            if argument == 0 && third == 0 {
                return Ok(count);
            }
            if third < count {
                return Err(-34);
            }
            let vm = t.space.resident().map_err(|_| -125)?;
            vm.writable(argument, data.len() as u64).map_err(|_| -14)?;
            let mut at = argument;
            for segment in data.segments() {
                vm.write(at, segment)
                    .expect("validated hosted descriptor output");
                at += segment.len() as u64;
            }
            Ok(count)
        }
        3 if third == 0 => {
            let object = threads::lookup(&t.space, argument, HOSTED_STREAM, 0)?;
            Ok(match &**object.hosted_stream.as_ref().unwrap() {
                Binding::File(..) | Binding::HostedFile(..) => 1,
                Binding::Pipe(..) => 2,
                Binding::Console(..) => 3,
            })
        }
        4 if argument == 0 && third == 0 => {
            let old = {
                let mut standard = t.space.standard.lock();
                standard.exact = true;
                core::mem::take(&mut standard.values)
            };
            drop(old);
            Ok(0)
        }
        5 if third == 0 => {
            let object = threads::lookup(&t.space, argument, HOSTED_STREAM, filesystem::READ)?;
            let Binding::Console(console, rights) = &**object.hosted_stream.as_ref().unwrap()
            else {
                return Err(-25);
            };
            if rights & console_session::READ == 0 {
                return Err(-13);
            }
            console_session::hosted_input_handle(t, console)
        }
        _ => Err(-22),
    }
}

fn console_input(t: &Task) -> Result<Option<Strong<console_session::Endpoint>>, i64> {
    let (bound, exact) = standard(&t.space, 0);
    match bound {
        Some(bound) => match &*bound.binding {
            Binding::Console(console, _) => Ok(Some(console.clone())),
            _ => Ok(None),
        },
        None if exact => Err(-13),
        None => console_session::default_endpoint(&t.space, false).map(Some),
    }
}

/// Resolve the actual stdout endpoint without falling back after redirection.
pub(crate) fn console_output(process: &Process) -> Result<Strong<console_session::Endpoint>, i64> {
    let (bound, exact) = standard(process, 1);
    match bound.as_ref().map(|b| &*b.binding) {
        Some(Binding::Console(endpoint, _)) => Ok(endpoint.clone()),
        Some(_) => Err(-25),
        None if exact => Err(-25),
        None => console_session::default_endpoint(process, true),
    }
}

/// Sequential bytes for files and pipes, native seat records for console
/// stdin. Character translation remains in userspace.
pub fn syscall(t: &Task, operation: u64, address: u64, len: u64) -> Result<u64, i64> {
    match operation {
        0..=2 => transfer(t, operation, address, len),
        3 if address == 0 && len == 0 => Ok(u64::from(console_input(t)?.is_some())),
        4 if len == 0 => console_input(t)?.ok_or(-25)?.ioctl(t, 0x201, address),
        _ => Err(-22),
    }
}

/// Standard stdin reads, stdout/stderr write. An absent explicit binding uses
/// the existing native console endpoint, including its lease checks.
pub fn transfer(t: &Task, stream: u64, address: u64, len: u64) -> Result<u64, i64> {
    if stream > 2 {
        return Err(-22);
    }
    let len = filesystem::interval(address, len)?;
    let write = stream != 0;
    let (bound, exact) = standard(&t.space, stream as usize);
    match bound {
        Some(bound) => bound.binding.transfer(t, write, address, len),
        None if exact => Err(-13),
        None => {
            let console = console_session::default_endpoint(&t.space, write)?;
            if write {
                console.write(t, address, len)
            } else {
                console.read(t, address, len)
            }
        }
    }
}
