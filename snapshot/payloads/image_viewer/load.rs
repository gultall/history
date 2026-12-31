//! Read and decode one VFS file without suspending the window event loop.
use crate::{buffer::Buffer, desktop::*, image::Image};
use core::{
    cell::UnsafeCell,
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const OPEN_DONE: u64 = 0x36d;

struct Load {
    path: Buffer<u8>,
    reply: u64,
    ready: AtomicBool,
    result: UnsafeCell<Option<Result<Image>>>,
}

pub(super) struct Job {
    state: NonNull<Load>,
    thread: Handle,
    _mapping: Mapping,
}

impl Job {
    pub(super) fn start(path: &[u8], reply: u64) -> Result<Self> {
        let mut name = Buffer::new();
        name.append(path)?;
        let memory = Mapping::new(size_of::<Load>())?;
        let state = memory.ptr.cast::<Load>();
        // SAFETY: the private aligned mapping has room for one Load and is
        // initialized before starting the worker that borrows it.
        unsafe {
            state.as_ptr().write(Load {
                path: name,
                reply,
                ready: AtomicBool::new(false),
                result: UnsafeCell::new(None),
            })
        };
        match thread_with_stack(load_entry, state.as_ptr() as u64, 128 * 1024) {
            Ok(thread) => Ok(Self {
                state,
                thread,
                _mapping: memory,
            }),
            Err(error) => {
                // SAFETY: creation failed and this scope owns all fields.
                unsafe { state.as_ptr().drop_in_place() };
                Err(error)
            }
        }
    }

    pub(super) fn take(&mut self) -> Option<Result<Image>> {
        // SAFETY: this mapping is initialized and owned until Drop joins.
        let state = unsafe { self.state.as_ref() };
        if !state.ready.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: the worker's release transfers exclusive access to the
        // result, including a decoder with no retained worker references.
        unsafe { (&mut *state.result.get()).take() }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = join(&self.thread);
        // SAFETY: the worker has exited and the owning mapping is still live.
        unsafe { self.state.as_ptr().drop_in_place() };
    }
}

entry!(load_entry, worker);

extern "C" fn worker(context: u64) -> ! {
    // SAFETY: the job keeps this initialized context and the reply queue
    // capability live through join.
    let state = unsafe { &*(context as *const Load) };
    let opened = Image::open(&state.path);
    // SAFETY: before ready is published the worker exclusively owns the
    // result slot. Image and its native decoder can transfer a unique owner.
    unsafe { *state.result.get() = Some(opened) };
    state.ready.store(true, Ordering::Release);
    // An already full reply queue contains an event that will wake the loop.
    let _ = send(state.reply, &header(OPEN_DONE, 0, 0), None);
    thread_exit()
}
