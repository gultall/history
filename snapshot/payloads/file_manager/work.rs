//! A worker owns its input and publishes its result once. The window
//! requests cancellation and joins before releasing storage. Filesystem
//! work runs outside the desktop lock.
use super::{
    icons::{self, Choice, Thumb},
    model::{self, Listing},
    trash,
};
use crate::{
    buffer::Buffer,
    desktop::{self, Handle, Mapping, Result, header, join, send, thread_with_stack},
};
use core::{
    cell::UnsafeCell,
    ptr::NonNull,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use gultall_syscall as p;

pub(super) enum Task {
    Listing {
        path: Buffer<u8>,
        hidden: bool,
        displayed: bool,
        order: model::Order,
    },
    Watch(u64, u64),
    TreeListing(Buffer<u8>, bool),
    Registry(Option<Buffer<u8>>, bool),
    File(Buffer<u8>, Option<Buffer<u8>>),
    Preview(crate::thumbnail::Request),
    ClearCache(Buffer<u8>, usize),
    Choice(Buffer<u8>),
    Global(Buffer<u8>),
    Local(Buffer<u8>, Buffer<u8>),
    TrashList,
    TrashItem(Buffer<u8>, u64),
    TrashRestore(trash::Entry, Option<Buffer<u8>>),
    TrashDelete(Buffer<trash::Entry>),
    Delete(Buffer<(Buffer<u8>, u64)>),
    DesktopLink(
        Buffer<u8>,
        Buffer<u8>,
        Buffer<u8>,
        crate::desktop_geometry::Point,
        crate::desktop_geometry::Point,
    ),
    Transfer {
        source: Buffer<u8>,
        destination: Buffer<u8>,
        kind: u64,
        moving: bool,
        guard: Option<model::TransferGuard>,
        default: Option<ChoiceOnConflict>,
    },
}

pub(super) enum Output {
    Listing(Buffer<u8>, Listing, Option<super::watch::Subscription>),
    DirectoryChanged,
    TreeListing(Listing),
    Choice(Choice),
    Registry(crate::associations::Registry, Buffer<super::GlobalIcon>),
    Icon(Thumb),
    Preview(crate::thumbnail::Preview),
    Transfer,
    TrashUnavailable(i64),
    TrashList(Listing, Buffer<trash::Entry>),
}

impl Task {
    fn run(&self, shared: &Shared) -> Result<Output> {
        let stop = &shared.stop;
        match self {
            Self::Listing {
                path,
                hidden,
                displayed,
                order,
            } => Listing::read_resolved(path, *hidden, *displayed, *order, stop)
                .map(|(resolved, listing, watch)| Output::Listing(resolved, listing, watch)),
            Self::Watch(directory, since) => {
                super::watch::generation(*directory, *since).map(|_| Output::DirectoryChanged)
            }
            Self::TreeListing(path, hidden) => {
                Listing::directories(path, *hidden, stop).map(Output::TreeListing)
            }
            Self::Registry(home, preload) => {
                let db = crate::associations::Registry::load(home.as_deref())?;
                let mut icons = Buffer::<super::GlobalIcon>::new();
                // One small, bounded gallery warm-up per tab. Unknown IDs still
                // use the normal on-demand path when they become visible.
                if *preload {
                    for kind in db.types.iter().take(32) {
                        model::checkpoint(stop)?;
                        if let Some(id) = db.icon(&kind.mime)
                            && !icons.iter().any(|item| item.id.as_ref() == id)
                            && let Ok(thumbnail) = icons::global(id)
                            && let Ok(key) = crate::launcher_descriptor::bytes(&[id])
                            && icons.reserve_additional(1).is_ok()
                        {
                            icons.push(super::GlobalIcon {
                                id: key,
                                thumbnail: Some(thumbnail),
                            });
                        }
                    }
                }
                Ok(Output::Registry(db, icons))
            }
            Self::File(path, art) => icons::file(path, art.as_deref()),
            Self::Preview(req) => req.run(stop).map(Output::Preview),
            Self::ClearCache(home, slots) => {
                crate::thumbnail::trim(home, *slots, stop).map(|_| Output::Transfer)
            }
            Self::Choice(path) => icons::choice(path).map(Output::Choice),
            Self::Global(id) => icons::global(id).map(Output::Icon),
            Self::Local(path, name) => icons::local(path, name).map(Output::Icon),
            Self::TrashList => {
                trash::list(stop).map(|(listing, entries)| Output::TrashList(listing, entries))
            }
            Self::TrashItem(path, kind) => {
                trash::move_item(path, *kind, stop).map(|outcome| match outcome {
                    trash::Move::Moved => Output::Transfer,
                    trash::Move::Unavailable(error) => Output::TrashUnavailable(error),
                })
            }
            Self::TrashRestore(entry, directory) => {
                trash::restore(entry, directory.as_deref(), stop).map(|()| Output::Transfer)
            }
            Self::TrashDelete(entries) => {
                let mut failure = None;
                for entry in entries.iter() {
                    model::checkpoint(stop)?;
                    if let Err(error) = trash::delete(entry, stop) {
                        failure.get_or_insert(error);
                    }
                }
                failure.map_or(Ok(Output::Transfer), Err)
            }
            Self::Delete(targets) => {
                let mut failure = None;
                for (path, kind) in targets.iter() {
                    model::checkpoint(stop)?;
                    if let Err(error) = trash::delete_tree(path, *kind, stop) {
                        failure.get_or_insert(error);
                    }
                }
                failure.map_or(Ok(Output::Transfer), Err)
            }
            Self::DesktopLink(home, source, name, point, extent) => {
                model::checkpoint(stop)?;
                crate::desktop_items::add_link(home, source, name, *point, *extent)
                    .map(|()| Output::Transfer)
            }
            Self::Transfer {
                source,
                destination,
                kind,
                moving,
                guard,
                default,
            } => {
                let conflicts = Conflicts {
                    shared,
                    default: core::cell::Cell::new(*default),
                };
                model::transfer(
                    source,
                    destination,
                    *kind,
                    *moving,
                    guard.as_ref(),
                    stop,
                    &conflicts,
                )?;
                Ok(Output::Transfer)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChoiceOnConflict {
    Skip,
    Overwrite,
}

pub(super) struct Conflict {
    pub source: Buffer<u8>,
    pub target: Buffer<u8>,
}

const IDLE: u32 = 0;
const ASK: u32 = 1;
const CANCEL: u32 = 2;
const SKIP: u32 = 3;
const OVERWRITE: u32 = 4;
const REPEAT: u32 = 8;

/// Only the worker calls choose. It retains its place in a recursive copy
/// and its handles across each owner-modal prompt without holding UI locks.
pub(super) struct Conflicts<'a> {
    shared: &'a Shared,
    default: core::cell::Cell<Option<ChoiceOnConflict>>,
}

impl Conflicts<'_> {
    pub fn choose(&self, source: &[u8], target: &[u8]) -> Result<ChoiceOnConflict> {
        if let Some(choice) = self.default.get() {
            return Ok(choice);
        }
        let conflict = Conflict {
            source: crate::launcher_descriptor::bytes(&[source])?,
            target: crate::launcher_descriptor::bytes(&[target])?,
        };
        let shared = self.shared;
        // SAFETY: only the worker writes before publishing ASK. It cannot
        // reuse this slot until the UI releases its answer after taking it.
        unsafe { *shared.conflict.get() = Some(conflict) };
        let state = &shared.decision;
        state
            .compare_exchange(IDLE, ASK, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| -125)?;
        let _ = send(shared.wake, &header(0x100, 0, 0), None);
        loop {
            let answer = state.load(Ordering::Acquire);
            let choice = match answer & !REPEAT {
                ASK => match p::futex_wait(state, ASK, None) {
                    0 | -11 => continue,
                    error => return Err(error),
                },
                SKIP => ChoiceOnConflict::Skip,
                OVERWRITE => ChoiceOnConflict::Overwrite,
                _ => return Err(-125),
            };
            state
                .compare_exchange(answer, IDLE, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| -125)?;
            if answer & REPEAT != 0 {
                self.default.set(Some(choice));
            }
            return Ok(choice);
        }
    }
}

struct Shared {
    decision: AtomicU32,
    conflict: UnsafeCell<Option<Conflict>>,
    task: Task,
    wake: u64,
    finished: AtomicBool,
    stop: AtomicBool,
    output: UnsafeCell<Option<Result<Output>>>,
}

pub(super) struct Job {
    ptr: NonNull<Shared>,
    completion: Handle,
    _store: Mapping,
}

impl Job {
    pub fn start(task: Task, wake: u64) -> Result<Self> {
        let store = Mapping::new(size_of::<Shared>())?;
        let ptr = store.ptr.cast::<Shared>();
        // SAFETY: the mapping is aligned and exclusively owns an initialized
        // Shared before spawn makes it available to the worker.
        unsafe {
            ptr.as_ptr().write(Shared {
                decision: AtomicU32::new(IDLE),
                conflict: UnsafeCell::new(None),
                task,
                wake,
                finished: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                output: UnsafeCell::new(None),
            });
        }
        match thread_with_stack(worker_entry, ptr.as_ptr() as u64, 128 * 1024) {
            Ok(completion) => Ok(Self {
                ptr,
                completion,
                _store: store,
            }),
            Err(error) => {
                // SAFETY: thread creation failed; only this scope owns Shared.
                unsafe { ptr.as_ptr().drop_in_place() };
                Err(error)
            }
        }
    }

    fn shared(&self) -> &Shared {
        // SAFETY: initialized in start and retained until after the join.
        unsafe { self.ptr.as_ref() }
    }

    pub fn cancel(&self) {
        self.shared().stop.store(true, Ordering::Relaxed);
        let state = &self.shared().decision;
        if state.swap(CANCEL, Ordering::AcqRel) == ASK {
            p::futex_wake(state, 1);
        }
    }

    pub fn conflict(&mut self) -> Option<Conflict> {
        let shared = self.shared();
        if shared.decision.load(Ordering::Acquire) != ASK {
            return None;
        }
        // SAFETY: the UI exclusively takes a published request. Worker
        // waits for the reply and cancellation joins it before freeing Shared.
        unsafe { &mut *shared.conflict.get() }.take()
    }

    pub fn answer(&self, choice: Option<ChoiceOnConflict>, repeat: bool) {
        let answer = match choice {
            None => CANCEL,
            Some(ChoiceOnConflict::Skip) => SKIP,
            Some(ChoiceOnConflict::Overwrite) => OVERWRITE,
        } | if repeat { REPEAT } else { 0 };
        let state = &self.shared().decision;
        if state
            .compare_exchange(ASK, answer, Ordering::Release, Ordering::Relaxed)
            .is_ok()
        {
            p::futex_wake(state, 1);
        }
    }

    pub fn take(&mut self) -> Option<Result<Output>> {
        let shared = self.shared();
        if !shared.finished.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: the worker published once and no longer accesses the slot.
        // The window owns the only mutable Job reference.
        unsafe { &mut *shared.output.get() }.take()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if join(&self.completion).is_err() {
            p::exit_status(1);
        }
        // SAFETY: the worker has retired and Shared is exclusively owned.
        unsafe { self.ptr.as_ptr().drop_in_place() };
    }
}

desktop::entry!(worker_entry, worker_main);
extern "C" fn worker_main(raw: u64) -> ! {
    // SAFETY: the owner initialized Shared and joins before releasing it.
    let shared = unsafe { &*(raw as *const Shared) };
    let result = shared.task.run(shared);
    // SAFETY: only this worker accesses the slot before publishing finished.
    unsafe { *shared.output.get() = Some(result) };
    shared.finished.store(true, Ordering::Release);
    // A saturated queue already contains events that wake the window.
    let _ = send(shared.wake, &header(0x100, 0, 0), None);
    desktop::thread_exit()
}
