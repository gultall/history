//! Runs the M31b walker off the window continuation. One outstanding batch
//! provides backpressure while the window owns the retained result set.

use crate::{
    buffer::Buffer,
    desktop::{self, Handle, Mapping, Result, header, join, send, sleep, status, thread},
};
use core::{
    cell::UnsafeCell,
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicI64, Ordering},
};
use gultall_syscall as p;

pub(super) const WAKE: u64 = 0x100;
const RUNNING: i64 = 1;
const CANCELLED: i64 = -125;
const BATCH_ROWS: usize = 32;
const BATCH_INTERVAL: u64 = 20_000_000;

#[derive(Clone, Copy)]
struct Row {
    start: usize,
    end: usize,
    kind: u64,
}

pub(super) struct Results {
    names: Buffer<u8>,
    rows: Buffer<Row>,
    path_columns: usize,
}

impl Results {
    pub const fn new() -> Self {
        Self {
            names: Buffer::new(),
            rows: Buffer::new(),
            path_columns: 0,
        }
    }

    fn push(&mut self, path: &[u8], kind: u64) -> Result<()> {
        self.rows.reserve_additional(1)?;
        let start = self.names.len();
        self.names.append(path)?;
        self.rows.push(Row {
            start,
            end: self.names.len(),
            kind,
        });
        self.path_columns = self
            .path_columns
            .max(desktop::path_chars(path, true).count());
        Ok(())
    }

    pub fn get(&self, index: usize) -> Option<(&[u8], u64)> {
        let row = self.rows.get(index)?;
        Some((&self.names[row.start..row.end], row.kind))
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn path_columns(&self) -> usize {
        self.path_columns
    }

    fn clear(&mut self) {
        self.rows.clear();
        self.names.clear();
        self.path_columns = 0;
    }
}

struct Shared {
    root: Buffer<u8>,
    pattern: Buffer<u8>,
    wake: u64,
    stop: AtomicBool,
    abandon: AtomicBool,
    done: AtomicI64,
    full: AtomicBool,
    batch: UnsafeCell<Results>,
}

impl Shared {
    fn notify(&self) {
        // A full reply FIFO already contains an event that can wake the client.
        let _ = send(self.wake, &header(WAKE, 0, 0), None);
    }
}

pub(super) struct Job {
    shared: NonNull<Shared>,
    completion: Handle,
    _memory: Mapping,
}

impl Job {
    pub fn start(root: &[u8], pattern: &[u8], wake: u64) -> Result<Self> {
        fn terminated(bytes: &[u8]) -> Result<Buffer<u8>> {
            let mut buffer = Buffer::new();
            buffer.append(bytes)?;
            buffer.append(b"\0")?;
            Ok(buffer)
        }

        let root = terminated(root)?;
        let pattern = terminated(pattern)?;
        let memory = Mapping::new(size_of::<Shared>())?;
        let shared = memory.ptr.cast::<Shared>();
        // SAFETY: the private aligned mapping holds one Shared, initialized
        // before the worker can see its address.
        unsafe {
            shared.as_ptr().write(Shared {
                root,
                pattern,
                wake,
                stop: AtomicBool::new(false),
                abandon: AtomicBool::new(false),
                done: AtomicI64::new(RUNNING),
                full: AtomicBool::new(false),
                batch: UnsafeCell::new(Results::new()),
            });
        }
        match thread(search_entry, shared.as_ptr() as u64) {
            Ok(completion) => Ok(Self {
                shared,
                completion,
                _memory: memory,
            }),
            Err(error) => {
                // SAFETY: worker creation failed and this scope owns Shared.
                unsafe { shared.as_ptr().drop_in_place() };
                Err(error)
            }
        }
    }

    fn shared(&self) -> &Shared {
        // SAFETY: the mapping is initialized and is retained until after join.
        unsafe { self.shared.as_ref() }
    }

    pub fn stop(&self) {
        self.shared().stop.store(true, Ordering::Release);
    }

    /// Drain at most one batch per turn to keep input and painting responsive.
    /// A final status is returned only after every published match is drained.
    pub fn collect(&self, results: &mut Results) -> Result<Option<i64>> {
        let shared = self.shared();
        let done = shared.done.load(Ordering::Acquire);
        if shared.full.load(Ordering::Acquire) {
            // SAFETY: the producer published this batch and will not touch it
            // until we recycle it by releasing full.
            let batch = unsafe { &mut *shared.batch.get() };
            for index in 0..batch.len() {
                let (path, kind) = batch.get(index).unwrap();
                results.push(path, kind)?;
            }
            batch.clear();
            shared.full.store(false, Ordering::Release);
        }
        Ok((done != RUNNING).then_some(done))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.shared().abandon.store(true, Ordering::Release);
        // The completion is private to Job. A join on a live worker must
        // succeed before the shared mapping can be released.
        if join(&self.completion).is_err() {
            p::exit_status(1);
        }
        // SAFETY: the worker has left, and we uniquely own the shared mapping.
        unsafe { self.shared.as_ptr().drop_in_place() };
    }
}

struct Producer<'a> {
    shared: &'a Shared,
    batch: Results,
    next_publish: u64,
    failure: i64,
}

impl Producer<'_> {
    fn publish(&mut self) {
        if self.batch.len() == 0 {
            return;
        }
        while self.shared.full.load(Ordering::Acquire) {
            if self.shared.abandon.load(Ordering::Acquire) {
                return;
            }
            if let Err(error) = sleep(1_000_000) {
                self.failure = error;
                return;
            }
        }
        // SAFETY: the consumer only borrows the slot while full is set.
        core::mem::swap(&mut self.batch, unsafe { &mut *self.shared.batch.get() });
        self.shared.full.store(true, Ordering::Release);
        self.shared.notify();
        self.next_publish = p::monotonic_time().saturating_add(BATCH_INTERVAL);
    }

    fn check(&mut self) -> i64 {
        if self.shared.abandon.load(Ordering::Acquire) {
            return CANCELLED;
        }
        if self.batch.len() != 0
            && (self.batch.len() >= BATCH_ROWS || p::monotonic_time() >= self.next_publish)
        {
            self.publish();
        }
        if self.failure != 0 {
            self.failure
        } else if self.shared.stop.load(Ordering::Acquire) {
            CANCELLED
        } else {
            0
        }
    }

    fn search(&mut self) -> Result<i64> {
        let root = absolute_root(&self.shared.root)?;
        // SAFETY: both buffers are terminated and alive throughout the
        // synchronous walk. Only the two callbacks dereference this context.
        Ok(unsafe {
            find_window_walk(
                root.as_ptr(),
                self.shared.pattern.as_ptr(),
                self as *mut Self as *mut (),
                matched,
                checkpoint,
            )
        })
    }
}

fn absolute_root(root: &[u8]) -> Result<Buffer<u8>> {
    let mut path = Buffer::new();
    if !root.starts_with(b"/") {
        let mut capacity = 4096usize;
        loop {
            path.reserve(capacity)?;
            while path.len() < capacity {
                path.push(0);
            }
            let desc = p::FsBufferDesc {
                size: size_of::<p::FsBufferDesc>() as u64,
                version: 1,
                flags: 0,
                buffer: path.as_mut_ptr() as u64,
                capacity: capacity as u64,
            };
            // SAFETY: exclusive writable buffer and private descriptor are resident.
            let rc = unsafe { p::fs_getcwd(&desc as *const _ as u64) };
            if rc == -34 {
                capacity = capacity.checked_mul(2).ok_or(-12)?;
                continue;
            }
            path.truncate_bytes(status(rc)? as usize);
            break;
        }
        if !path.ends_with(b"/") {
            path.append(b"/")?;
        }
    }
    path.append(root)?;
    Ok(path)
}

type MatchCallback = extern "C" fn(*mut (), *const u8, usize, u64);
type CheckCallback = extern "C" fn(*mut ()) -> i64;

unsafe extern "C" {
    fn find_window_walk(
        root: *const u8,
        pattern: *const u8,
        context: *mut (),
        on_match: MatchCallback,
        check: CheckCallback,
    ) -> i64;
}

extern "C" fn matched(context: *mut (), path: *const u8, len: usize, kind: u64) {
    // SAFETY: the walker supplies the worker's exclusive context and an
    // initialized counted pathname, valid for the duration of this callback.
    let (producer, path) = unsafe {
        (
            &mut *context.cast::<Producer<'_>>(),
            core::slice::from_raw_parts(path, len),
        )
    };
    if let Err(error) = producer.batch.push(path, kind) {
        producer.failure = error;
    }
}

extern "C" fn checkpoint(context: *mut ()) -> i64 {
    // SAFETY: the walker calls only from the worker with its live context.
    unsafe { &mut *context.cast::<Producer<'_>>() }.check()
}

desktop::entry!(search_entry, search_main);
extern "C" fn search_main(argument: u64) -> ! {
    // SAFETY: Job initializes Shared before thread creation and joins before
    // freeing it. Only the phase-protected batch is mutated by either thread.
    let shared = unsafe { &*(argument as *const Shared) };
    {
        let mut producer = Producer {
            shared,
            batch: Results::new(),
            next_publish: 0,
            failure: 0,
        };
        let outcome = producer.search().unwrap_or_else(|error| error);
        if !shared.abandon.load(Ordering::Acquire) {
            producer.publish();
        }
        let outcome = if producer.failure != 0 {
            producer.failure
        } else {
            outcome
        };
        shared.done.store(outcome, Ordering::Release);
        shared.notify();
    }
    desktop::thread_exit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_keep_literal_paths_after_growth_and_reuse_storage() {
        let mut results = Results::new();
        results.push(b"/a b/notes", p::FS_FILE_KIND).unwrap();
        for _ in 0..500 {
            results.push(b"/other/notes", p::FS_DIRECTORY_KIND).unwrap();
        }
        assert_eq!(results.names.reserve_additional(usize::MAX), Err(-12));
        assert_eq!(
            results.get(0),
            Some((b"/a b/notes".as_slice(), p::FS_FILE_KIND))
        );
        assert_eq!(
            results.get(500),
            Some((b"/other/notes".as_slice(), p::FS_DIRECTORY_KIND))
        );
        results.clear();
        assert!(results.get(0).is_none());
        results.push(b"/new", p::FS_SYMLINK_KIND).unwrap();
        assert_eq!(
            results.get(0),
            Some((b"/new".as_slice(), p::FS_SYMLINK_KIND))
        );
    }

    #[test]
    fn path_columns_include_escaped_bytes_beyond_the_old_pan_limit() {
        let mut results = Results::new();
        let path = [b"abcd".as_slice(), &[0xff; 4200], b"tail"].concat();
        results.push(&path, p::FS_FILE_KIND).unwrap();
        results.push(b"/short", p::FS_FILE_KIND).unwrap();
        assert_eq!(results.path_columns(), 16808);
        assert_eq!(results.get(0).unwrap().0, path);
        results.clear();
        assert_eq!(results.path_columns(), 0);
    }
}
