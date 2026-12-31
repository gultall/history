//! A one-volume filesystem server. A kernel-owned mailbox transfers filesystem
//! requests, and only the confined server's original thread may access it or
//! submit I/O against the partition span. Mount authority stays with the caller.
use crate::{
    arch,
    block::{Device, Span},
    fs_ref::{Pending, Retire, Strong},
    heap::{Owned, Segmented},
    shared::Shared,
    sync::Lock,
    task::{self, Task, WakeBatch},
    threads::{Process, WaitQueue},
    vfs::{FsError, FsResult, Sleeping},
};

const MESSAGE: usize = 36864;
const SECTOR: usize = 4096;
const DEADLINE_NS: u64 = 5_000_000_000;
pub(crate) const RECEIVE: u64 = 0x420;
pub(crate) const REPLY: u64 = 0x421;
pub(crate) const GEOMETRY: u64 = 0x422;
pub(crate) const READ: u64 = 0x423;
pub(crate) const WRITE: u64 = 0x424;
pub(crate) const FLUSH: u64 = 0x425;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Request { bytes: usize, reply: bool },
    Serving,
    Response(usize),
    Closed,
}

struct State {
    phase: Phase,
    waiters: WaitQueue<true>,
}

pub(crate) struct Channel {
    span: Span,
    message: Sleeping<Segmented>,
    sector: Sleeping<Owned<[u8; SECTOR]>>,
    state: Lock<State>,
}

impl Retire for Channel {
    fn retire(&mut self, _: &mut Pending) {}
}

impl Channel {
    fn new(span: Span) -> FsResult<Strong<Self>> {
        Ok(Strong::new(Self {
            span,
            message: Sleeping::new(Segmented::new(MESSAGE)?),
            sector: Sleeping::new(Owned::array_init(|| 0)?),
            state: Lock::new(State {
                phase: Phase::Idle,
                waiters: WaitQueue::new(),
            }),
        })?)
    }

    fn transition(&self, change: impl FnOnce(Phase) -> FsResult<Phase>) -> FsResult<()> {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let result = {
            let mut state = self.state.lock();
            change(state.phase).map(|next| {
                state.phase = next;
                state.waiters.wake_all(&mut wakes);
            })
        };
        wakes.publish();
        arch::restore(flags);
        result
    }

    fn phase(&self) -> Phase {
        let flags = arch::disable();
        let phase = self.state.lock().phase;
        arch::restore(flags);
        phase
    }

    pub(crate) fn close(&self) {
        let _ = self.transition(|_| Ok(Phase::Closed));
    }

    fn wait(
        &self,
        caller: &Task,
        deadline: Option<u64>,
        ready: impl Fn(Phase) -> bool,
    ) -> FsResult<Phase> {
        let owner = task::current();
        crate::process::with_deadline(caller, deadline, || {
            loop {
                let flags = arch::disable();
                let mut state = self.state.lock();
                let phase = state.phase;
                let result = if caller.cancellation_requested() {
                    Some(Err(FsError::Cancelled))
                } else if phase == Phase::Closed {
                    Some(Err(FsError::Io))
                } else if ready(phase) {
                    Some(Ok(phase))
                } else if deadline.is_some_and(|until| crate::process::now() >= until) {
                    Some(Err(FsError::Io))
                } else {
                    None
                };
                if let Some(result) = result {
                    drop(state);
                    arch::restore(flags);
                    return result;
                }
                task::prepare_park(owner);
                state.waiters.push(owner);
                drop(state);
                task::park_job_boundary(flags);
                let flags = arch::disable();
                self.state.lock().waiters.remove(owner);
                arch::restore(flags);
            }
        })
    }

    fn serve(&self, caller: &Task, op: u64, arg: u64) -> Result<u64, i64> {
        use crate::filesystem::errno;
        let [size, version, flags, revision, cursor, buffer, length] =
            crate::process::descriptor::<7>(caller, arg)?;
        if size != 56 || version != 1 || flags != 0 || revision != 0 {
            return Err(-22);
        }
        let length = usize::try_from(length).map_err(|_| -22)?;
        if length > MESSAGE {
            return Err(-22);
        }
        if op == RECEIVE {
            if cursor != 0 || length != MESSAGE {
                return Err(-22);
            }
            let phase = self.wait(caller, None, |p| matches!(p, Phase::Request { .. }));
            let Phase::Request { bytes, reply } = phase.map_err(errno)? else {
                unreachable!();
            };
            let vm = caller.space.resident().map_err(|_| -125)?;
            vm.writable(buffer, bytes as u64).map_err(|_| -14)?;
            let message = self.message.lock().map_err(errno)?;
            let mut copied = 0usize;
            for segment in message.segments() {
                let n = segment.len().min(bytes - copied);
                if n == 0 {
                    break;
                }
                vm.write(buffer + copied as u64, &segment[..n])
                    .map_err(|_| -14)?;
                copied += n;
            }
            drop(message);
            self.transition(|phase| {
                if phase == (Phase::Request { bytes, reply }) {
                    Ok(if reply { Phase::Serving } else { Phase::Idle })
                } else {
                    Err(FsError::Io)
                }
            })
            .map_err(errno)?;
            return Ok(bytes as u64);
        }

        if self.phase() != Phase::Serving {
            return Err(-5);
        }
        match op {
            REPLY => {
                if cursor != 0 || length < 16 {
                    return Err(-22);
                }
                let vm = caller.space.resident().map_err(|_| -125)?;
                let mut message = self.message.lock().map_err(errno)?;
                let mut copied = 0usize;
                for segment in message.segments_mut() {
                    let n = segment.len().min(length - copied);
                    if n == 0 {
                        break;
                    }
                    vm.read(buffer + copied as u64, &mut segment[..n])
                        .map_err(|_| -14)?;
                    copied += n;
                }
                drop(message);
                self.transition(|phase| match phase {
                    Phase::Serving => Ok(Phase::Response(length)),
                    _ => Err(FsError::Io),
                })
                .map_err(errno)?;
                Ok(0)
            }
            GEOMETRY => {
                if cursor != 0 || length != 24 {
                    return Err(-22);
                }
                let geometry = self.span.geometry();
                let words = [
                    geometry.blocks,
                    u64::from(geometry.logical_size),
                    u64::from(self.span.is_read_only()),
                ];
                let vm = caller.space.resident().map_err(|_| -125)?;
                vm.writable(buffer, 24).map_err(|_| -14)?;
                vm.write(buffer, crate::filesystem::words_bytes(&words))
                    .map_err(|_| -14)?;
                Ok(0)
            }
            READ | WRITE => {
                if length == 0 || length > SECTOR {
                    return Err(-22);
                }
                let mut storage = self.sector.lock().map_err(errno)?;
                let data = &mut storage[..length];
                if op == WRITE {
                    caller
                        .space
                        .resident()
                        .map_err(|_| -125)?
                        .read(buffer, data)
                        .map_err(|_| -14)?;
                    self.span
                        .write(cursor, data)
                        .map_err(|error| crate::block::admin::block_error(error.cause()))?;
                } else {
                    caller
                        .space
                        .resident()
                        .map_err(|_| -125)?
                        .writable(buffer, length as u64)
                        .map_err(|_| -14)?;
                    self.span
                        .read(cursor, data)
                        .map_err(crate::block::admin::block_error)?;
                    let vm = caller.space.resident().map_err(|_| -125)?;
                    vm.writable(buffer, length as u64).map_err(|_| -14)?;
                    vm.write(buffer, data).map_err(|_| -14)?;
                }
                Ok(length as u64)
            }
            FLUSH => {
                if cursor != 0 || buffer != 0 || length != 0 {
                    return Err(-22);
                }
                self.span
                    .flush()
                    .map_err(crate::block::admin::block_error)?;
                Ok(0)
            }
            _ => Err(-25),
        }
    }
}

pub(crate) fn ioctl(caller: &Task, handle: u64, op: u64, arg: u64) -> Result<u64, i64> {
    if handle != 0 || caller.id != caller.space.observation.pid {
        return Err(-13);
    }
    caller
        .space
        .volume_worker
        .as_ref()
        .ok_or(-13)?
        .serve(caller, op, arg)
}

pub(crate) struct Transport {
    channel: Strong<Channel>,
    worker: Shared<Process>,
    request: Sleeping<()>,
}

// SAFETY: Shared pins the process with atomic references. The transport
// only invokes Process::terminate, which synchronizes with its members.
unsafe impl Send for Transport {}
// SAFETY: both rendezvous and device I/O have their own synchronization.
// The pinned Process is accessed only through its synchronized termination.
unsafe impl Sync for Transport {}

impl Transport {
    pub(crate) fn start(caller: &Task, span: Span) -> FsResult<Self> {
        const PATH: &[u8] = b"/usr/libexec/fat-volume";
        let ctx = crate::filesystem::context()?;
        let file = crate::executable::service_location(caller, &ctx, PATH)?;
        let bytes = file.snapshot(&crate::vfs::AccessContext::Kernel)?;
        let channel = Channel::new(span)?;
        let child = task::construct_native(
            ctx,
            crate::executable::Source::Staged(&bytes),
            file.crash_path(),
        )
        .map_err(|error| match error {
            crate::executable::LoadError::Allocation(e) => FsError::from(e),
            _ => FsError::Io,
        })?;
        // SAFETY: this function exclusively owns the unpublished task.
        let result = unsafe {
            let process = &mut *child;
            process.space.observation.set_name(PATH);
            process.space.fs = None;
            process.space.volume_worker = Some(channel.clone());
            process
                .space
                .private_region(4096)
                .map_err(FsError::from)
                .and_then(|base| {
                    process.replace_startup(base);
                    process.startup_record(0, 0, 0);
                    let worker = process.space.clone();
                    task::commit_process(caller, child, None, || {})
                        .map(|()| worker)
                        .map_err(|_| FsError::Cancelled)
                })
        };
        let worker = result.inspect_err(|_| {
            // SAFETY: commit_process publishes only on success.
            unsafe { task::discard_thread(child) };
        })?;
        Ok(Self {
            channel,
            worker,
            request: Sleeping::new(()),
        })
    }

    pub(crate) fn check(&self) -> FsResult<()> {
        if self.channel.phase() == Phase::Closed {
            Err(FsError::Io)
        } else {
            Ok(())
        }
    }

    pub(crate) fn read_only(&self) -> bool {
        self.channel.span.is_read_only()
    }

    pub(crate) fn flush(&self, force: bool) -> FsResult<crate::vfs::Guard<'_, ()>> {
        let guard = self.request.lock()?;
        let result = self.check().and_then(|()| {
            if self.read_only() {
                return Ok(());
            }
            self.channel.span.flush().map_err(|_| FsError::Io)
        });
        match result {
            Err(FsError::Io) if force => self.fail(),
            result => result?,
        }
        Ok(guard)
    }

    pub(crate) fn fail(&self) {
        self.channel.close();
        self.worker.terminate();
    }

    pub(crate) fn exchange(
        &self,
        input: &[&[u8]],
        reply: Option<(&mut [u8; 16], &mut [u8])>,
        cleanup: bool,
    ) -> FsResult<usize> {
        let _guard = if cleanup {
            self.request.cleanup()
        } else {
            self.request.lock()?
        };
        let length: usize = input.iter().map(|piece| piece.len()).sum();
        if length > MESSAGE {
            return Err(FsError::Invalid);
        }
        let result = self.exchange_locked(input, length, reply);
        if result.is_err() {
            self.fail();
        }
        result
    }

    pub(crate) fn exchange_segmented(
        &self,
        input: &[&[u8]],
        src: Option<(&Segmented, usize)>,
        reply_header: &mut [u8; 16],
        reply_dst: &mut Segmented,
        reply_cap: usize,
    ) -> FsResult<usize> {
        let _guard = self.request.lock()?;
        let prefix: usize = input.iter().map(|piece| piece.len()).sum();
        let extra = src.map_or(0, |(_, len)| len);
        let length = prefix.checked_add(extra).ok_or(FsError::Invalid)?;
        if length > MESSAGE {
            return Err(FsError::Invalid);
        }
        let result =
            self.exchange_segmented_locked(input, src, length, reply_header, reply_dst, reply_cap);
        if result.is_err() {
            self.fail();
        }
        result
    }

    fn exchange_segmented_locked(
        &self,
        input: &[&[u8]],
        src: Option<(&Segmented, usize)>,
        length: usize,
        reply_header: &mut [u8; 16],
        reply_dst: &mut Segmented,
        reply_cap: usize,
    ) -> FsResult<usize> {
        self.check()?;
        {
            let mut message = self.channel.message.cleanup();
            let mut at = 0;
            for piece in input {
                message.write(at, piece)?;
                at += piece.len();
            }
            if let Some((data, mut remaining)) = src {
                for segment in data.segments() {
                    let n = segment.len().min(remaining);
                    if n == 0 {
                        break;
                    }
                    message.write(at, &segment[..n])?;
                    at += n;
                    remaining -= n;
                }
            }
        }
        self.channel.transition(|phase| match phase {
            Phase::Idle => Ok(Phase::Request {
                bytes: length,
                reply: true,
            }),
            _ => Err(FsError::Io),
        })?;
        let deadline = crate::process::now().saturating_add(DEADLINE_NS);
        // SAFETY: the running continuation remains pinned for the rendezvous.
        let caller = unsafe { &*task::current() };
        let result = self.channel.wait(caller, Some(deadline), |phase| {
            matches!(phase, Phase::Response(_) | Phase::Idle)
        })?;
        let Phase::Response(bytes) = result else {
            return Err(FsError::Io);
        };
        let body = bytes.checked_sub(reply_header.len()).ok_or(FsError::Io)?;
        if body > reply_cap {
            return Err(FsError::Io);
        }
        {
            let message = self.channel.message.cleanup();
            message.read(0, reply_header)?;
            let mut copied = 0;
            for segment in reply_dst.segments_mut() {
                let n = segment.len().min(body - copied);
                if n == 0 {
                    break;
                }
                message.read(16 + copied, &mut segment[..n])?;
                copied += n;
            }
        }
        self.channel.transition(|phase| match phase {
            Phase::Response(_) => Ok(Phase::Idle),
            _ => Err(FsError::Io),
        })?;
        Ok(body)
    }

    fn exchange_locked(
        &self,
        input: &[&[u8]],
        length: usize,
        reply: Option<(&mut [u8; 16], &mut [u8])>,
    ) -> FsResult<usize> {
        self.check()?;
        {
            let mut message = self.channel.message.cleanup();
            let mut at = 0;
            for piece in input {
                message.write(at, piece)?;
                at += piece.len();
            }
        }
        self.channel.transition(|phase| match phase {
            Phase::Idle => Ok(Phase::Request {
                bytes: length,
                reply: reply.is_some(),
            }),
            _ => Err(FsError::Io),
        })?;
        let deadline = crate::process::now().saturating_add(DEADLINE_NS);
        // SAFETY: the running continuation remains pinned for the rendezvous.
        let caller = unsafe { &*task::current() };
        let result = self.channel.wait(caller, Some(deadline), |phase| {
            matches!(phase, Phase::Response(_) | Phase::Idle)
        })?;
        match (reply, result) {
            (None, Phase::Idle) => Ok(0),
            (Some((header, out)), Phase::Response(bytes)) => {
                let body = bytes.checked_sub(header.len()).ok_or(FsError::Io)?;
                if body > out.len() {
                    return Err(FsError::Io);
                }
                {
                    let message = self.channel.message.cleanup();
                    message.read(0, header)?;
                    if body != 0 {
                        message.read(16, &mut out[..body])?;
                    }
                }
                self.channel.transition(|phase| match phase {
                    Phase::Response(_) => Ok(Phase::Idle),
                    _ => Err(FsError::Io),
                })?;
                Ok(body)
            }
            _ => Err(FsError::Io),
        }
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.fail();
    }
}
