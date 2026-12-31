//! The shell UI and its single VFS worker exchange ownership of one work item.
//! The UI's FIFO retains subsequent requests. The worker reads preferences,
//! discovers programs, and launches them while input and painting proceed.
use super::*;
use crate::desktop_shell::Work;
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicU8, AtomicU64, Ordering},
};

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
const FINISHED: u8 = 2;

pub(super) enum Job {
    Refresh,
    PollAppearance,
    Request(Work),
    Screenshot(screenshot::Snapshot),
    Desktop(icons::Job),
    RunAs(run_as::Selection),
}

pub(super) enum Completed {
    Refresh(Result<CatalogRef>),
    Appearance(
        Option<appearance::Appearance>,
        Option<Buffer<desktop_items::Item>>,
        Option<local_clock::Options>,
    ),
    Request(Work, Result<Option<CatalogRef>>),
    Screenshot(Result<screenshot::Name>),
    Desktop(Result<Option<Buffer<desktop_items::Item>>>),
    RunAs(Result<run_as::Pending>),
    Volume(icons::VolumeJob, Result<()>),
}

struct Mailbox {
    state: AtomicU8,
    start: AtomicU64,
    directory: AtomicU64,
    power: AtomicU64,
    job: UnsafeCell<Option<Job>>,
    result: UnsafeCell<Option<Completed>>,
}

// SAFETY: UI writes job before publishing RUNNING and reads result after
// acquiring FINISHED. The worker alone takes the job and writes the result.
// The state stays RUNNING through execution.
unsafe impl Sync for Mailbox {}

static MAILBOX: Mailbox = Mailbox {
    state: AtomicU8::new(IDLE),
    start: AtomicU64::new(0),
    directory: AtomicU64::new(0),
    power: AtomicU64::new(0),
    job: UnsafeCell::new(None),
    result: UnsafeCell::new(None),
};

pub(super) fn start(startup: &p::Startup, directory: u64, power: u64) -> Result<(Handle, Handle)> {
    let desc = p::SemaphoreDesc {
        size: 40,
        version: 1,
        flags: 0,
        initial: 0,
        maximum: 1,
    };
    // SAFETY: the initialization record remains resident through return.
    let wake = Handle::new(unsafe { p::semaphore_create(&desc as *const _ as u64) })?;
    MAILBOX.start.store(wake.0, Ordering::Release);
    MAILBOX.directory.store(directory, Ordering::Release);
    MAILBOX.power.store(power, Ordering::Release);
    let worker = thread_with_stack(entry, startup as *const _ as u64, 64 * 1024)?;
    Ok((wake, worker))
}

pub(super) fn idle() -> bool {
    MAILBOX.state.load(Ordering::Acquire) == IDLE
}

pub(super) fn submit(job: Job) -> Result<()> {
    debug_assert!(idle());
    // SAFETY: the sole UI producer owns the empty slot while IDLE.
    unsafe { *MAILBOX.job.get() = Some(job) };
    MAILBOX.state.store(RUNNING, Ordering::Release);
    // SAFETY: the owner keeps the worker semaphore live during service.
    status(unsafe { p::semaphore_release(MAILBOX.start.load(Ordering::Acquire)) }).map(drop)
}

pub(super) fn collect() -> Option<Completed> {
    if MAILBOX.state.load(Ordering::Acquire) != FINISHED {
        return None;
    }
    // SAFETY: FINISHED gives the sole UI consumer ownership of result.
    let completed = unsafe { (*MAILBOX.result.get()).take() };
    MAILBOX.state.store(IDLE, Ordering::Release);
    completed
}

fn refresh(home: Option<&[u8]>) -> Result<CatalogRef> {
    let (catalog, warning) = Catalog::load(home)?;
    if let Some(error) = warning {
        log_error(b"Quick Launch preferences unavailable", error);
    }
    CatalogRef::new(catalog)
}

struct Revision {
    instance: u64,
    inode: u64,
    // Pin the previous inode so an intervening replacement cannot reuse it.
    _file: Handle,
}

impl Revision {
    fn read(path: Option<&[u8]>) -> Result<Option<Self>> {
        let Some(path) = path else { return Ok(None) };
        match fs::open(path, 0, p::FS_METADATA, None) {
            Ok(file) => {
                let metadata = fs::stat(&file)?;
                Ok(Some(Self {
                    instance: metadata.instance,
                    inode: metadata.inode,
                    _file: file,
                }))
            }
            Err(-2) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn id(&self) -> (u64, u64) {
        (self.instance, self.inode)
    }
}

fn poll_appearance(
    home: Option<&[u8]>,
    path: Option<&[u8]>,
    previous: &mut Option<Option<Revision>>,
) -> Option<appearance::Appearance> {
    let revision = Revision::read(path);
    let Ok(revision) = revision else {
        // Initial loading still gets the standard fallback and diagnostics.
        return previous.is_none().then(|| {
            *previous = Some(None);
            appearance::Appearance::load(home)
        });
    };
    let id = revision.as_ref().map(Revision::id);
    if previous
        .as_ref()
        .is_some_and(|old| old.as_ref().map(Revision::id) == id)
    {
        return None;
    }
    // Record the identity from before the read. A concurrent replacement can
    // at worst cause another load on the next poll.
    *previous = Some(revision);
    Some(appearance::Appearance::load(home))
}

entry!(entry, work);
extern "C" fn work(startup: u64) -> ! {
    // SAFETY: the validated native record is resident until process exit.
    let startup = unsafe { &*(startup as *const p::Startup) };
    let mut environment = p::Environment::new();
    // SAFETY: this reads only the validated startup environment.
    if let Err(error) = unsafe { environment.from_startup(startup) } {
        log_error(b"could not load launch environment", error);
        p::exit_status(1);
    }
    let home = environment.get(b"HOME").ok().flatten();
    let path = home.and_then(|home| match appearance_settings::personal_path(home) {
        Ok(path) => Some(path),
        Err(error) => {
            log_error(b"could not watch Appearance preferences", error);
            None
        }
    });
    let mut revision = None;
    let mut removable_icons = false;
    let clock_path = home.and_then(|home| {
        let mut path = Buffer::new();
        for part in [home, b"/etc/", local_clock::FILE] {
            path.append(part).ok()?;
        }
        Some(path)
    });
    let mut clock_revision = None;
    let directory = MAILBOX.directory.load(Ordering::Acquire);
    let power = MAILBOX.power.load(Ordering::Acquire);
    loop {
        // SAFETY: init publishes a live private semaphore before thread start.
        let wait = unsafe { p::semaphore_acquire(MAILBOX.start.load(Ordering::Acquire)) };
        if let Err(error) = status(wait) {
            log_error(b"could not wait for launch work", error);
            p::exit_status(1);
        }
        assert_eq!(MAILBOX.state.load(Ordering::Acquire), RUNNING);
        // SAFETY: only this worker consumes, and publication happened before
        // signaling. UI keeps the slot untouched until it collects the result.
        let job = unsafe { (*MAILBOX.job.get()).take().unwrap() };
        let completed = match job {
            Job::Refresh => Completed::Refresh(refresh(home)),
            Job::PollAppearance => {
                let appearance = poll_appearance(home, path.as_deref(), &mut revision);
                if let Some(appearance) = &appearance {
                    removable_icons = appearance.options.removable_icons;
                }
                Completed::Appearance(
                    appearance,
                    if desktop_shell::authenticated() {
                        home.and_then(|home| icons::load(home, removable_icons).ok())
                    } else {
                        None
                    },
                    home.and_then(|home| {
                        let next = Revision::read(clock_path.as_deref()).ok()?;
                        let identity = next.as_ref().map(Revision::id);
                        if clock_revision
                            .as_ref()
                            .is_some_and(|old: &Option<Revision>| {
                                old.as_ref().map(Revision::id) == identity
                            })
                        {
                            return None;
                        }
                        clock_revision = Some(next);
                        match local_clock::Options::read(home) {
                            Ok(options) => Some(options),
                            Err(error) => {
                                log_error(b"could not load Clock preferences", error);
                                None
                            }
                        }
                    }),
                )
            }
            Job::Desktop(icons::Job::Volume(job)) => {
                let result = job.run(directory, &environment);
                Completed::Volume(job, result)
            }
            Job::Desktop(job) => {
                let result = job.run(home, directory, &environment).and_then(|items| {
                    if items.is_some() && removable_icons {
                        icons::load(home.ok_or(-13)?, true).map(Some)
                    } else {
                        Ok(items)
                    }
                });
                Completed::Desktop(result)
            }
            Job::RunAs(selection) => Completed::RunAs(selection.start(&environment)),
            Job::Screenshot(snapshot) => Completed::Screenshot(
                home.ok_or(-2)
                    .and_then(|home| screenshot::save(home, snapshot)),
            ),
            Job::Request(work) => {
                let result = match work.request {
                    Request::FindFiles => {
                        desktop_shell::launch_builtin(directory, b"/bin/find-window", &environment)
                            .map(|()| None)
                    }
                    Request::Clipboard => desktop_shell::launch_builtin(
                        directory,
                        b"/bin/clipboard-preferences",
                        &environment,
                    )
                    .map(|()| None),
                    Request::ControlPanel => desktop_shell::launch_builtin(
                        directory,
                        crate::control_panel_entries::CONTROL_PANEL,
                        &environment,
                    )
                    .map(|()| None),
                    Request::Appearance => {
                        desktop_shell::launch_builtin(directory, b"/bin/appearance", &environment)
                            .map(|()| None)
                    }
                    Request::DateTime => desktop_shell::launch_builtin(
                        directory,
                        b"/bin/date-time-settings",
                        &environment,
                    )
                    .map(|()| None),
                    Request::Launch(index) => {
                        let start = crate::desktop::profile_time();
                        let descriptor = Descriptor::read(work.id(index));
                        crate::desktop::profile("menu-descriptor", start);
                        descriptor
                            .and_then(|app| {
                                desktop_shell::launch(directory, power, &app, &environment)
                            })
                            .map(|()| None)
                    }
                    Request::SetPin { index, pinned } => home
                        .ok_or(-2)
                        .and_then(|home| Catalog::set_pin(home, work.id(index), pinned))
                        .and_then(|()| refresh(home))
                        .map(Some),
                    Request::Action(_) | Request::Screenshot => Err(-22),
                };
                Completed::Request(work, result)
            }
        };
        // SAFETY: completed is private until FINISHED is published.
        unsafe { *MAILBOX.result.get() = Some(completed) };
        MAILBOX.state.store(FINISHED, Ordering::Release);
    }
}
