//! One job borrows the document session by ownership transfer. An open
//! creates a different session and leaves the current one untouched.
use crate::{buffer::Buffer, desktop::*, fs, protocol::*};
use core::{
    cell::UnsafeCell,
    ptr::NonNull,
    sync::atomic::{AtomicU32, Ordering},
};
use gultall_syscall as p;

pub struct Frame {
    pub top: isize,
    pub count: u32,
    pub points: (f32, f32),
    pub view: View,
    pub width: usize,
    pub height: usize,
    pixels: Mapping,
}
impl Frame {
    pub fn pixels(&self) -> &[u32] {
        // SAFETY: the private aligned mapping was filled completely before publication.
        unsafe {
            core::slice::from_raw_parts(
                self.pixels.ptr.cast::<u32>().as_ptr(),
                self.width * self.height,
            )
        }
    }
}

fn pipe() -> Result<(Handle, Handle)> {
    let mut ends = p::PipeEnds::default();
    // SAFETY: exclusive resident output until return.
    status(unsafe { p::pipe_create(&mut ends) })?;
    Ok((Handle(ends.read), Handle(ends.write)))
}

fn write(pipe: &Handle, mut data: &[u8]) -> Result<()> {
    while !data.is_empty() {
        let d = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: pipe.0,
            offset: 0,
            buffer: data.as_ptr() as u64,
            bytes: data.len().min(65536) as u64,
        };
        // SAFETY: descriptor and source remain resident through each short write.
        let n = status(unsafe { p::fs_write(&d as *const _ as u64) })? as usize;
        if n == 0 {
            return Err(-5);
        }
        data = data.get(n..).ok_or(-5)?;
    }
    Ok(())
}
fn read(pipe: &Handle, mut data: &mut [u8]) -> Result<()> {
    while !data.is_empty() {
        let len = data.len().min(65536);
        let n = fs::read(pipe, 0, &mut data[..len])?;
        if n == 0 {
            return Err(-5);
        }
        data = &mut data[n..];
    }
    Ok(())
}

struct Session {
    input: Handle,
    output: Handle,
}
impl Session {
    fn start(file: &Handle) -> Result<Self> {
        let size = fs::stat(file)?.bytes;
        if size == 0 {
            return Err(-22);
        }
        let (input, send_to) = pipe()?;
        let (output, from_child) = pipe()?;
        let path = b"/usr/libexec/pdf-render";
        let arg = p::Arg {
            address: path.as_ptr() as u64,
            bytes: path.len() as u64,
        };
        let fds = [
            p::SpawnFd {
                fd: 0,
                parent_handle: input.0,
            },
            p::SpawnFd {
                fd: 1,
                parent_handle: from_child.0,
            },
            p::SpawnFd {
                fd: 3,
                parent_handle: file.0,
            },
        ];
        let call = p::SpawnHostedDesc {
            fds: fds.as_ptr() as u64,
            fd_count: fds.len() as u64,
            base: p::SpawnStreamsDesc {
                base: p::SpawnConsoleDesc {
                    base: p::SpawnEnvironmentDesc {
                        size: size_of::<p::SpawnHostedDesc>() as u64,
                        version: 8,
                        flags: 0,
                        path: path.as_ptr() as u64,
                        path_bytes: path.len() as u64,
                        arguments: &arg as *const _ as u64,
                        argument_count: 1,
                        grants: 0,
                        grant_count: 0,
                        environment: 0,
                        environment_count: 0,
                    },
                    foreground: 0,
                    console_rights: 0,
                    output_grant: 0,
                    input_authority: 0,
                    input_profile: 0,
                },
                stdin_handle: 0,
                stdout_handle: 0,
                stderr_handle: 0,
            },
        };
        // SAFETY: all referenced handles, path and descriptor survive spawn. No desktop grants.
        let _child = Handle::new(unsafe { p::process_spawn(&call as *const _ as u64) })?;
        drop((input, from_child));
        write(&send_to, &size.to_le_bytes())?;
        Ok(Self {
            input: send_to,
            output,
        })
    }
    fn render(&self, view: View) -> Result<Frame> {
        write(&self.input, &view.encode())?;
        let mut header = [0; 12];
        read(&self.output, &mut header)?;
        let [count, w, h] = header
            .as_chunks::<4>()
            .0
            .first_chunk::<3>()
            .ok_or(-5)?
            .map(u32::from_le_bytes);
        if count < view.page {
            return Err(-22);
        }
        let points = (f32::from_bits(w), f32::from_bits(h));
        let layout = view.layout(points).ok_or(-22)?;
        let (width, height) = layout.visible;
        let view = View {
            pan: layout.origin,
            ..view
        };
        let size = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or(-75)?;
        let pixels = Mapping::new(size)?;
        // SAFETY: private writable mapping covers exactly the validated frame payload.
        read(&self.output, unsafe {
            core::slice::from_raw_parts_mut(pixels.ptr.as_ptr(), size)
        })?;
        Ok(Frame {
            top: 0,
            view,
            points,
            count,
            width,
            height,
            pixels,
        })
    }
}
pub struct Document {
    file: Handle,
    original: Option<p::FsContentRevision>,
    session: Option<Session>,
}
impl Document {
    fn open(path: &[u8]) -> Result<Self> {
        let file = fs::open(
            path,
            p::FS_REGULAR | p::FS_HOSTED_CURSOR,
            p::FS_READ | p::FS_METADATA,
            None,
        )?;
        let original = fs::revision(&file)?;
        Ok(Self {
            file,
            original,
            session: None,
        })
    }
    fn check(&self) -> Result<()> {
        if self.original.is_some() && fs::revision(&self.file)? != self.original {
            return Err(-116);
        }
        Ok(())
    }
    fn render(&mut self, view: View) -> Result<Frame> {
        self.check()?;
        // A failed transfer may leave unread bytes in a pipe. Drop both ends
        // and use the pinned handle to restart cleanly on the next request.
        let session = match self.session.take() {
            Some(s) => s,
            None => Session::start(&self.file)?,
        };
        let frame = session.render(view)?;
        self.check()?;
        self.session = Some(session);
        Ok(frame)
    }
}

pub struct Request {
    pub path: Option<Buffer<u8>>,
    pub view: View,
    pub document: Option<Document>,
    pub cached: Option<Frame>,
}
impl Request {
    pub fn page(view: View) -> Self {
        Self {
            view,
            path: None,
            document: None,
            cached: None,
        }
    }
    pub fn open(path: Buffer<u8>) -> Self {
        Self {
            path: Some(path),
            document: None,
            cached: None,
            view: View {
                page: 1,
                percent: 0,
                viewport: (0, 0),
                pan: (0, 0),
            },
        }
    }
    fn run(&mut self) -> Result<Frame> {
        if let Some(path) = &self.path {
            // Always reopen under the caller's authority. Only a matching
            // native revision on two live handles permits reusing frames.
            let mut candidate = Document::open(path)?;
            let same = candidate.original.is_some()
                && self
                    .document
                    .as_ref()
                    .is_some_and(|d| d.original == candidate.original);
            if !same {
                // Keep the active document in the request until the new
                // first page is complete. Failure returns it untouched.
                let frame = candidate.render(self.view)?;
                self.document = Some(candidate);
                return Ok(frame);
            }
        }
        let document = self.document.as_mut().ok_or(-5)?;
        if let Some(frame) = self.cached.take() {
            // Even a local frame hit must pass the pinned revision check.
            document.check()?;
            return Ok(frame);
        }
        document.render(self.view)
    }
}
type Reply = (Request, Result<Frame>);
// One producer and one consumer. The UI owns both slots in IDLE,
// the worker in RUNNING, and the UI takes the result in COMPLETE.
// STOP can interrupt any phase. The owner joins before reclaiming slots.
const IDLE: u32 = 0;
const RUNNING: u32 = 1;
const COMPLETE: u32 = 2;
const STOP: u32 = 3;

struct Load {
    reply: u64,
    phase: AtomicU32,
    request: UnsafeCell<Option<Request>>,
    result: UnsafeCell<Option<Reply>>,
}
pub struct Worker {
    state: NonNull<Load>,
    thread: Handle,
    _mapping: Mapping,
}
impl Worker {
    fn new(reply: u64) -> Result<Self> {
        let memory = Mapping::new(size_of::<Load>())?;
        let state = memory.ptr.cast::<Load>();
        // SAFETY: aligned private mapping is initialized before worker publication.
        unsafe {
            state.as_ptr().write(Load {
                reply,
                phase: AtomicU32::new(IDLE),
                request: UnsafeCell::new(None),
                result: UnsafeCell::new(None),
            })
        };
        let thread = thread_with_stack(load_entry, state.as_ptr() as u64, 128 * 1024)?;
        Ok(Self {
            state,
            thread,
            _mapping: memory,
        })
    }

    pub fn submit(
        slot: &mut Option<Self>,
        request: &mut Option<Request>,
        reply: u64,
    ) -> Result<()> {
        if slot.is_none() {
            *slot = Some(Self::new(reply)?);
        }
        // SAFETY: the worker mapping remains live until join.
        let state = unsafe { slot.as_ref().unwrap().state.as_ref() };
        if state.phase.load(Ordering::Acquire) != IDLE {
            return Err(-16);
        }
        // SAFETY: only the UI accesses the request slot until release below.
        unsafe { *state.request.get() = request.take() };
        state.phase.store(RUNNING, Ordering::Release);
        p::futex_wake(&state.phase, 1);
        Ok(())
    }

    pub fn take(&mut self) -> Option<Reply> {
        // SAFETY: mapping remains live through join.
        let state = unsafe { self.state.as_ref() };
        if state.phase.load(Ordering::Acquire) != COMPLETE {
            return None;
        }
        // SAFETY: worker published the result and waits for the next submit.
        let reply = unsafe { (&mut *state.result.get()).take() };
        state.phase.store(IDLE, Ordering::Release);
        reply
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // SAFETY: the mapping stays resident until the join below.
        let state = unsafe { self.state.as_ref() };
        state.phase.store(STOP, Ordering::Release);
        p::futex_wake(&state.phase, 1);
        let _ = join(&self.thread);
        // SAFETY: worker has exited before we drop any unclaimed data.
        unsafe { self.state.as_ptr().drop_in_place() };
    }
}
entry!(load_entry, worker);
extern "C" fn worker(context: u64) -> ! {
    // SAFETY: Worker owns the context and retains the reply capability through join.
    let state = unsafe { &*(context as *const Load) };
    loop {
        match state.phase.load(Ordering::Acquire) {
            STOP => break,
            RUNNING => {
                // SAFETY: submit published exclusive ownership until COMPLETE.
                let mut request = unsafe { (&mut *state.request.get()).take().unwrap() };
                let result = request.run();
                // SAFETY: the UI cannot consume the reply until publication.
                unsafe { *state.result.get() = Some((request, result)) };
                if state
                    .phase
                    .compare_exchange(RUNNING, COMPLETE, Ordering::Release, Ordering::Relaxed)
                    .is_err()
                {
                    break;
                }
                let _ = send(state.reply, &header(0x47b, 0, 0), None);
            }
            phase => {
                // A concurrent submit or shutdown changes the comparison word.
                p::futex_wait(&state.phase, phase, None);
            }
        }
    }
    thread_exit()
}
