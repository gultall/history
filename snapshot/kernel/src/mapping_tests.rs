//! Installed-image M39e observations and address-space-local failpoints.
use crate::memory::{PageError, Space};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use gultall_core::Error;

use crate::{
    directory_index::{Index, Node},
    sync::Lock,
};

static WATCHED: Lock<Index<ReclaimedFrame>> = Lock::new(Index::new());
static NEXT_SPACE: AtomicU64 = AtomicU64::new(1);
static NEXT_LIFETIME: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy)]
struct ReclaimedFrame {
    root: u64,
    va: u64,
    pa: u64,
    data: bool,
    space: u64,
    lifetime: u64,
}

impl ReclaimedFrame {
    fn log(self, event: &str) {
        let kind = if self.data { "data" } else { "table" };
        crate::log!(
            "M39E FRAME_{event} root={:#x} va={:#x} pa={:#x} kind={kind} lifetime={} space={}\n",
            self.root,
            self.va,
            self.pa,
            self.lifetime,
            self.space
        );
    }
}

pub(crate) fn watch_frame(space: &Space, va: u64, pa: u64, data: bool) {
    if !space.mapping_probe.watching_frames() {
        return;
    }
    let root = space.cr3().value();
    let record = ReclaimedFrame {
        root,
        va,
        pa,
        data,
        space: space.mapping_probe.space_id(),
        lifetime: 0,
    };
    if !crate::arch::preemptible() {
        crate::log!("M39E TRACE_LOST root={root:#x} pa={pa:#x} reason=context\n");
        return;
    }
    let Ok(node) = Node::prepare(record) else {
        crate::log!("M39E TRACE_LOST root={root:#x} pa={pa:#x} reason=allocation\n");
        return;
    };
    // The frame is still owned by the caller and cannot be returned yet.
    // A shared frame can have several simultaneous aliases. Record only
    // its first observation, and assign a lifetime only to that observation.
    let mut watched = WATCHED.lock();
    if watched.find(|entry| pa.cmp(&entry.pa)).is_some() {
        return;
    }
    let Ok(lifetime) =
        NEXT_LIFETIME.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
    else {
        drop(watched);
        crate::log!("M39E TRACE_LOST root={root:#x} pa={pa:#x} reason=lifetime\n");
        return;
    };
    let mut node = node;
    node.value.lifetime = lifetime;
    let record = node.value;
    watched.insert(node, |a, b| a.pa.cmp(&b.pa));
    drop(watched);
    record.log("ALLOC");
}

pub(crate) fn table_allocated(root: u64, va: u64, pa: u64, live: bool) {
    if !live {
        return;
    }
    let current = crate::task::current();
    if current.is_null() {
        return;
    }
    // SAFETY: the running continuation pins its own task and address space.
    let space = &unsafe { &*current }.space;
    if space.cr3().value() == root {
        watch_frame(space, va, pa, false);
    }
}

/// Observe the end of exclusive ownership before the allocator can reuse it.
pub(crate) fn reclaim_frame(pa: u64) {
    let record = {
        let key = |record: &ReclaimedFrame| pa.cmp(&record.pa);
        let mut watched = WATCHED.lock();
        watched.find(key).is_some().then(|| watched.remove(key))
    };
    if let Some(record) = record {
        record.value.log("RECLAIMED");
    }
}

const IO: u64 = 1;
const FRAME: u64 = 2;
const PAUSE: u64 = 4;
const HOLD: u64 = 8;
const REACHED: u64 = 16;
pub(super) const SPLIT: u64 = 32;
const WITNESS: u64 = 64;
const TABLE: u64 = 128;
const SYNC_PAUSE: u64 = 256;
const SHRINK_FAILURE: u64 = 512;

pub(crate) struct Probe {
    space_id: AtomicU64,
    pub address: AtomicU64,
    pub action: AtomicU64,
    pub watch_frames: AtomicBool,
}

impl Probe {
    pub const fn new() -> Self {
        Self {
            space_id: AtomicU64::new(0),
            address: AtomicU64::new(0),
            action: AtomicU64::new(0),
            watch_frames: AtomicBool::new(false),
        }
    }

    pub(crate) fn space_id(&self) -> u64 {
        let existing = self.space_id.load(Ordering::Relaxed);
        if existing != 0 {
            return existing;
        }
        let Ok(id) =
            NEXT_SPACE.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        else {
            crate::log!("M39E TRACE_LOST reason=space-id\n");
            return 0;
        };
        self.space_id
            .compare_exchange(0, id, Ordering::Relaxed, Ordering::Relaxed)
            .map_or_else(|existing| existing, |_: u64| id)
    }

    pub fn watching_frames(&self) -> bool {
        self.watch_frames.load(Ordering::Acquire)
    }

    pub fn take(&self, address: u64, mask: u64) -> u64 {
        let action = self.action.load(Ordering::Acquire);
        if action & mask == 0 || self.address.load(Ordering::Relaxed) != address {
            return 0;
        }
        self.action.fetch_and(!mask, Ordering::AcqRel) & mask
    }

    fn wait(&self, mask: u64, expected: u64) -> Result<(), Error> {
        let deadline = crate::clock::monotonic_ns()
            .unwrap_or(0)
            .saturating_add(5_000_000_000);
        while self.action.load(Ordering::Acquire) & mask != expected {
            if crate::memory::vm_cancelled()
                || crate::clock::monotonic_ns().unwrap_or(deadline) >= deadline
            {
                return Err(Error::Invalid);
            }
            core::hint::spin_loop();
        }
        Ok(())
    }
}

pub(crate) fn before_read(
    space: &Space,
    address: u64,
    offset: u64,
    fault: bool,
) -> Result<(), PageError> {
    let root = space.cr3().value();
    crate::log!(
        "M39E FILL root={root:#x} va={address:#x} offset={offset:#x} fault={fault} space={}\n",
        space.mapping_probe.space_id()
    );
    let action = space.mapping_probe.take(address, IO | FRAME | PAUSE);
    if action & PAUSE != 0 {
        crate::log!("M39E PAUSE root={root:#x} va={address:#x}\n");
        space
            .mapping_probe
            .action
            .fetch_or(REACHED, Ordering::Release);
        space.mapping_probe.wait(HOLD, 0)?;
        crate::log!("M39E RESUME root={root:#x} va={address:#x}\n");
    }
    match action & (IO | FRAME) {
        IO => Err(PageError::FileIo),
        FRAME => Err(Error::Exhausted.into()),
        _ => Ok(()),
    }
}

/// Pause an explicitly armed foreground sync after it captures a page.
pub(crate) fn after_shared_snapshot(offset: u64) -> crate::vfs::FsResult<()> {
    let task = crate::task::current();
    if task.is_null() {
        return Ok(());
    }
    // SAFETY: execution pins the current writer and its address space.
    let probe = &unsafe { &*task }.space.mapping_probe;
    if probe.take(offset, SYNC_PAUSE) != 0 {
        crate::log!("M46G SYNC_SNAPSHOT offset={offset:#x}\n");
        probe.action.fetch_or(REACHED, Ordering::Release);
        probe
            .wait(HOLD, 0)
            .map_err(|_| crate::vfs::FsError::Cancelled)?;
    }
    Ok(())
}

/// Reject a staged shrink before it publishes a new EOF.
pub(crate) fn before_shrink_commit(size: u64) -> crate::vfs::FsResult<()> {
    let task = crate::task::current();
    if !task.is_null() {
        // SAFETY: execution pins the current task and its address space.
        let probe = &unsafe { &*task }.space.mapping_probe;
        if probe.take(size, SHRINK_FAILURE) != 0 {
            return Err(crate::vfs::FsError::NoMemory);
        }
    }
    Ok(())
}

pub(crate) fn table_allocation(
    root: u64,
    address: u64,
    shift: u32,
    live: bool,
) -> Result<(), Error> {
    if !live || shift != 21 {
        return Ok(());
    }
    let current = crate::task::current();
    if current.is_null() {
        return Ok(());
    }
    // SAFETY: the running continuation pins its own task and address space.
    let space = &unsafe { &*current }.space;
    if space.cr3().value() == root && space.mapping_probe.take(address, TABLE) != 0 {
        crate::log!(
            "M39E TABLE_OOM root={root:#x} va={address:#x} space={}\n",
            space.mapping_probe.space_id()
        );
        return Err(Error::Exhausted);
    }
    Ok(())
}

pub(crate) fn control(task: &crate::task::Task, op: u64, address: u64, argument: u64) -> i64 {
    let probe = &task.space.mapping_probe;
    match op {
        0 => {
            probe.address.store(address, Ordering::Relaxed);
            probe.action.store(argument, Ordering::Release);
            0
        }
        1 => {
            probe.action.fetch_and(!HOLD, Ordering::Release);
            0
        }
        2 => {
            let Ok(vm) = task.space.resident() else {
                return -125;
            };
            let mut byte = [0];
            vm.read(address, &mut byte)
                .map_or_else(crate::filesystem::copy_error, |()| i64::from(byte[0]))
        }
        3 => (probe.action.load(Ordering::Acquire) & REACHED != 0) as i64,
        4 => task.space.mapping_waiters() as i64,
        5 | 6 => {
            let Ok(vm) = task.space.resident() else {
                return -125;
            };
            let root = task.space.cr3().value();
            let mut byte = [0];
            if op == 5 {
                crate::log!("M39E FIRST_COPY_LOCKED root={root:#x}\n");
                probe.action.fetch_or(REACHED, Ordering::Release);
                if probe.wait(HOLD, 0).is_err() {
                    return -125;
                }
            }
            if let Err(error) = vm.read(address, &mut byte) {
                return crate::filesystem::copy_error(error);
            }
            if op == 6 && probe.wait(WITNESS, WITNESS).is_err() {
                return -125;
            }
            crate::log!("M39E COPY_DONE root={root:#x} op={op}\n");
            drop(vm);
            i64::from(byte[0])
        }
        7 => {
            crate::log!(
                "M39E WITNESS root={:#x} value={argument:#x}\n",
                task.space.cr3().value()
            );
            probe.action.fetch_or(WITNESS, Ordering::Release);
            0
        }
        8 => {
            probe.watch_frames.store(argument != 0, Ordering::Release);
            0
        }
        9 => {
            probe.address.store(address, Ordering::Relaxed);
            probe.action.store(SYNC_PAUSE | HOLD, Ordering::Release);
            0
        }
        10 => {
            match argument {
                0 => crate::log!("M46G mapped writeback race and allocation retry PASS\n"),
                1 => crate::log!("M46G mapped delayed writeback error PASS\n"),
                _ => return -22,
            }
            0
        }
        11 => {
            probe.address.store(address, Ordering::Relaxed);
            probe.action.store(SHRINK_FAILURE, Ordering::Release);
            0
        }
        _ => -22,
    }
}
