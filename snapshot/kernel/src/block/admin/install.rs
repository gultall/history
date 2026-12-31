//! Disk reservations tie destructive setup to the operator's approved map.
//! The whole-disk open owns the reservation. Each active ioctl pins that open.
mod accounts;
mod files;
mod review;

pub(crate) use review::control as review_control;
pub(super) use review::{Review, gate as review_gate};

use super::{
    Disk, DiskRef, Request, State, block_error, commit_gpt, snapshot_table, verify_current_gpt,
    verify_gpt,
};
use crate::{
    authority::Life,
    block::{
        Device, Span,
        gpt::{self, Map, Partition},
    },
    ext4, filesystem,
    filesystem::Context,
    fs_ref::Strong,
    heap::Owned,
    task::Task,
    threads::Process,
};
use core::sync::atomic::{AtomicBool, Ordering};

pub(super) const RESERVE: u64 = 0x412;
pub(super) const COMMIT: u64 = 0x413;
pub(super) const FORMAT: u64 = 0x414;
pub(super) const RELEASE: u64 = 0x415;
pub(super) const MOUNT: u64 = 0x416;
pub(super) const SEAL: u64 = 0x417;
pub(super) const FILE: u64 = 0x418;
pub(super) const ESP_BEGIN: u64 = 0x419;
pub(super) const ESP_WRITE: u64 = 0x41a;
pub(super) const ESP_FLUSH: u64 = 0x41b;
pub(super) const ESP_VERIFY: u64 = 0x41c;
pub(super) const ESP_READ: u64 = 0x41d;

const ESP: usize = 0;
const ROOT: usize = 1;
const FRESH_DATA: usize = 2;
const RETAINED_DATA: usize = 3;

pub(crate) struct InstallOpen {
    disk: &'static Disk,
    active: AtomicBool,
}

pub(super) struct Reservation {
    owner: usize,
    process: Strong<Life>,
    revision: u64,
    roles: [Option<Partition>; 4],
    pending: Option<(Owned<Map>, bool)>,
    phases: [Phase; 2],
    mounted: Option<(usize, Owned<files::Files>)>,
    retained_checked: bool,
    esp: EspPhase,
    failed: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Phase {
    Unformatted,
    Formatted,
    Written,
    Verified,
}

enum EspPhase {
    Idle,
    Writing { bytes: u64, offset: u64 },
    Verifying { bytes: u64, offset: u64 },
    Complete,
}

/// A private copy of one disk entry in an installation plan. It is
/// independent of user memory, which can change while I/O is in progress.
struct Draft {
    revision: u64,
    initialize: bool,
    slots: [u64; 4],
    edit: Option<gpt::Table>,
}

struct Prepared {
    roles: [Option<Partition>; 4],
    pending: Option<(Owned<Map>, bool)>,
}

impl Draft {
    fn capture(task: &Task, request: &Request) -> Result<Self, i64> {
        if request.cursor != 0 || request.length != 72 {
            return Err(-22);
        }
        let [_, _, _, edit, table, esp, root, data, keep] =
            filesystem::descriptor::<9>(task, request.buffer, 0)?;
        if (esp == 0) != (root == 0) || (data != 0 && keep != 0) || (keep != 0 && edit != 0) {
            return Err(-22);
        }
        let slots = [esp, root, data, keep];
        if slots.iter().all(|&slot| slot == 0)
            || slots.iter().enumerate().any(|(i, &slot)| {
                slot > gpt::ENTRY_COUNT as u64 || (slot != 0 && slots[..i].contains(&slot))
            })
        {
            return Err(-22);
        }
        let proposal = match edit {
            0 if table == 0 => None,
            1 | 2 => Some(snapshot_table(
                task,
                &Request {
                    revision: 0,
                    cursor: edit - 1,
                    buffer: table,
                    length: gpt::TABLE_BYTES as u64,
                },
            )?),
            _ => return Err(-22),
        };
        Ok(Self {
            revision: request.revision,
            initialize: edit == 2,
            slots,
            edit: proposal,
        })
    }

    fn matches(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.initialize == other.initialize
            && self.slots == other.slots
            && match (&self.edit, &other.edit) {
                (None, None) => true,
                (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| a.as_slice() == b.as_slice()),
                _ => false,
            }
    }

    /// Verify the actual GPT while the disk gate pins its published revision.
    fn prepare(&self, disk: &Disk, state: &State) -> Result<Prepared, i64> {
        if self.revision != state.revision {
            return Err(super::STALE);
        }
        let geometry = disk.device.geometry();
        let initialize = self.initialize;
        let current = verify_gpt(disk, state)?;
        let mut map = match (current, initialize) {
            (Some(map), false) => map,
            (None, true) => gpt::empty_map(geometry).map_err(block_error)?,
            _ => return Err(-95),
        };
        let changed = self.edit.is_some();
        if let Some(proposal) = &self.edit {
            let mut copy = gpt::allocate_table().map_err(block_error)?;
            for (page, source) in copy.iter_mut().zip(proposal) {
                page.as_mut_slice().copy_from_slice(source.as_slice());
            }
            map.edit(copy, geometry.logical_size).map_err(block_error)?;
        }
        let mut roles = [None; 4];
        for (role, slot) in self
            .slots
            .into_iter()
            .enumerate()
            .filter(|&(_, slot)| slot != 0)
        {
            let partition = map
                .partitions()
                .find(|entry| u64::from(entry.index) == slot)
                .ok_or(-22)?;
            if partition.kind != if role == ESP { gpt::ESP } else { gpt::LINUX } {
                return Err(-22);
            }
            if matches!(role, ROOT | FRESH_DATA) {
                ext4::format::capacity(disk.span(&partition).geometry())
                    .map_err(filesystem::errno)?;
            }
            roles[role] = Some(partition);
        }
        let pending = if changed {
            Some((Owned::new(map).map_err(|_| -12)?, initialize))
        } else {
            None
        };
        Ok(Prepared { roles, pending })
    }
}

impl InstallOpen {
    pub(super) fn new(disk: &'static Disk) -> Self {
        Self {
            disk,
            active: AtomicBool::new(false),
        }
    }

    fn owner(&self) -> usize {
        // The open is stored inside a published shared filesystem object.
        // Its address stays unique until the final reference releases it.
        core::ptr::from_ref(self).addr()
    }

    pub(super) fn operate(
        &self,
        task: &Task,
        context: &Context,
        handle: u64,
        operation: u64,
        request: &Request,
        review: Option<&mut review::Review>,
    ) -> Result<u64, i64> {
        if operation == RESERVE {
            return self.reserve(task, handle, request, review);
        }
        if let Some(review) = review
            && operation != RELEASE
        {
            let read_only = (operation == MOUNT && request.revision == 2) || operation == SEAL;
            review.validate(!read_only)?;
        }
        let has_partition = matches!(operation, FORMAT | MOUNT | ESP_BEGIN);
        let mount_mode = if operation == MOUNT {
            request.revision
        } else {
            0
        };
        let esp_chunk = matches!(operation, ESP_WRITE | ESP_VERIFY);
        if (request.revision != 0 && !matches!(mount_mode, 1..=3) && !esp_chunk)
            || (!matches!(operation, FILE | ESP_BEGIN)
                && !esp_chunk
                && (request.buffer != 0 || request.length != 0))
            || (operation == FILE && request.length != 80)
            || (operation == ESP_BEGIN && request.buffer != 0)
            || (!has_partition && request.cursor != 0)
        {
            return Err(-22);
        }
        let disk = self.disk;
        let partition = if has_partition {
            let object =
                crate::threads::lookup(&task.space, request.cursor, 6, filesystem::CONTROL)?;
            let file = object.fs.as_ref().ok_or(-95)?;
            let device = file.location.device().map_err(filesystem::errno)?;
            let node = device
                .as_ref()
                .and_then(|device| device.block.as_ref())
                .ok_or(-95)?;
            if !core::ptr::eq(&*node.disk, disk) {
                return Err(-22);
            }
            Some(node.partition.ok_or(-22)?)
        } else {
            None
        };

        let mut state = disk.state.lock().map_err(filesystem::errno)?;
        let plan = state.install.as_ref().ok_or(-22)?;
        if plan.owner != self.owner() || !core::ptr::eq(&*plan.process, &*task.space.life) {
            return Err(-13);
        }
        if operation == RELEASE {
            self.release(&mut state);
            return Ok(0);
        }
        let mut plan = state.install.take().unwrap();
        let result = if plan.failed || plan.revision != state.revision {
            Err(super::STALE)
        } else if operation == FILE {
            plan.mounted.as_ref().ok_or(-22).and_then(|(role, files)| {
                if *role == RETAINED_DATA {
                    return Err(-13);
                }
                files.operate(task, request.buffer, *role == FRESH_DATA)
            })
        } else if operation >= ESP_BEGIN {
            self.esp_io(task, operation, request, partition, &state, &mut plan)
        } else {
            self.apply(
                context, operation, partition, mount_mode, &mut state, &mut plan,
            )
            .map(|()| 0)
        };
        plan.failed |= result.is_err();
        state.install = Some(plan);
        result
    }

    #[inline(never)]
    fn reserve(
        &self,
        task: &Task,
        handle: u64,
        request: &Request,
        mut review: Option<&mut review::Review>,
    ) -> Result<u64, i64> {
        let draft = Draft::capture(task, request)?;
        let disk = self.disk;
        disk.installing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| -16)?;
        let result = (|| {
            let mut state = disk.state.lock().map_err(filesystem::errno)?;
            // Close detaches the entry before waiting for the review gate (or
            // the disk gate for a scoped fixture). Admission either sees the
            // detach or publishes before close examines reservation ownership.
            let live = crate::threads::lookup(&task.space, handle, 6, filesystem::CONTROL)?;
            let live_open = live.fs.as_ref().and_then(|file| file.install.as_ref());
            if !live_open.is_some_and(|open| core::ptr::eq(open, self)) {
                return Err(-9);
            }
            #[cfg(feature = "m38c-install-close-test")]
            if review.is_some() && draft.slots[ESP] == 0 && draft.slots[RETAINED_DATA] != 0 {
                self.wait_for_test_close(task, handle)?;
            }
            if disk.in_use(&state, None) {
                return Err(-16);
            }
            if draft.revision != state.revision {
                return Err(super::STALE);
            }
            let prepared = if let Some(review) = &mut review {
                // The prepared edit and generated identities are exactly those
                // rendered to the operator. The current map still has to agree
                // with the published revision before attachment.
                verify_current_gpt(disk, &state)?;
                review.bind(self, &draft)?
            } else {
                draft.prepare(disk, &state)?
            };
            let plan = Owned::new(Reservation {
                owner: self.owner(),
                process: task.space.life.clone(),
                revision: state.revision,
                roles: prepared.roles,
                pending: prepared.pending,
                phases: [Phase::Unformatted; 2],
                mounted: None,
                retained_checked: false,
                esp: EspPhase::Idle,
                failed: false,
            })
            .map_err(|_| -12)?;
            state.install = Some(plan);
            self.active.store(true, Ordering::Release);
            if let Some(review) = review {
                review.attached(self);
            }
            task.space
                .installation_reserved
                .store(true, Ordering::Release);
            Ok(0)
        })();
        if result.is_err() {
            disk.installing.store(false, Ordering::Release);
        }
        result
    }

    #[cfg(feature = "m38c-install-close-test")]
    fn wait_for_test_close(&self, task: &Task, handle: u64) -> Result<(), i64> {
        // Admission has checked the handle and still holds both gates. Wait
        // until the sibling has detached the handle and queued for cleanup.
        let now = || crate::clock::monotonic_ns().map_err(|_| -5);
        let deadline = now()?.saturating_add(5_000_000_000);
        loop {
            let review_waiter = review::close_waiting();
            if (review_waiter || self.disk.state.has_waiters())
                && matches!(
                    crate::threads::lookup(&task.space, handle, 6, filesystem::CONTROL),
                    Err(-9)
                )
            {
                let gate = if review_waiter { "review" } else { "disk" };
                crate::klog::public!("installer close test: detached while waiting on {gate} gate");
                return Ok(());
            }
            if now()? >= deadline {
                return Err(-110);
            }
            core::hint::spin_loop();
        }
    }

    fn apply(
        &self,
        context: &Context,
        operation: u64,
        partition: Option<(u64, Partition)>,
        mount_mode: u64,
        state: &mut State,
        plan: &mut Reservation,
    ) -> Result<(), i64> {
        let disk = self.disk;
        verify_current_gpt(disk, state)?;
        match operation {
            COMMIT => {
                let (map, initialize) = plan.pending.take().ok_or(-22)?;
                commit_gpt(
                    &DiskRef::Boot(disk),
                    state,
                    context.namespace,
                    &map,
                    initialize,
                )?;
            }
            FORMAT | MOUNT => {
                if plan.pending.is_some() || plan.mounted.is_some() {
                    return Err(-16);
                }
                let (layout, part) = partition.ok_or(-22)?;
                if layout != state.layout {
                    return Err(super::STALE);
                }
                if mount_mode == 2 {
                    if plan.roles[RETAINED_DATA] != Some(part) {
                        return Err(-13);
                    }
                    if plan.retained_checked || plan.phases[0] != Phase::Unformatted {
                        return Err(-16);
                    }
                    let files = files::Files::mount(disk.span(&part), false)?;
                    files.validate_accounts(part.id.bytes())?;
                    plan.mounted = Some((RETAINED_DATA, Owned::new(files).map_err(|_| -12)?));
                    return Ok(());
                }
                let role = (ROOT..=FRESH_DATA)
                    .find(|&role| plan.roles[role] == Some(part))
                    .ok_or(-13)?;
                if mount_mode == 3 && role != FRESH_DATA {
                    return Err(-13);
                }
                let span = disk.span(&part);
                let phase = &mut plan.phases[role - ROOT];
                if operation == FORMAT && *phase == Phase::Unformatted {
                    if plan.roles[RETAINED_DATA].is_some() && !plan.retained_checked {
                        return Err(-13);
                    }
                    state.revision = state.revision.checked_add(1).ok_or(-75)?;
                    ext4::format::create(&span, gultall_core::acl::SYSTEM)
                        .map_err(filesystem::errno)?;
                    *phase = Phase::Formatted;
                } else if operation == MOUNT
                    && *phase
                        == if mount_mode != 0 {
                            Phase::Written
                        } else {
                            Phase::Formatted
                        }
                {
                    let files = files::Files::mount(span, mount_mode == 0)?;
                    if mount_mode == 3 {
                        files.validate_accounts(part.id.bytes())?;
                    }
                    plan.mounted = Some((role, Owned::new(files).map_err(|_| -12)?));
                } else {
                    return Err(-22);
                }
            }
            SEAL => {
                let (role, files) = plan.mounted.take().ok_or(-22)?;
                files.seal()?;
                if role == RETAINED_DATA {
                    plan.retained_checked = true;
                    return Ok(());
                }
                let phase = &mut plan.phases[role - ROOT];
                *phase = if *phase == Phase::Formatted {
                    Phase::Written
                } else {
                    Phase::Verified
                };
            }
            _ => return Err(-22),
        }
        plan.revision = state.revision;
        Ok(())
    }

    fn esp_io(
        &self,
        task: &Task,
        operation: u64,
        request: &Request,
        part: Option<(u64, Partition)>,
        state: &State,
        plan: &mut Reservation,
    ) -> Result<u64, i64> {
        let target = plan.roles[ESP].ok_or(-13)?;
        let span = self.disk.span(&target);
        let block = u64::from(span.geometry().logical_size);
        if operation == ESP_BEGIN {
            verify_gpt(self.disk, state)?;
            let (layout, partition) = part.ok_or(-22)?;
            if layout != state.layout {
                return Err(super::STALE);
            }
            if target != partition {
                return Err(-13);
            }
            if !matches!(plan.esp, EspPhase::Idle)
                || plan.pending.is_some()
                || plan.mounted.is_some()
                || plan.phases[0] != Phase::Verified
                || (plan.roles[FRESH_DATA].is_some() && plan.phases[1] != Phase::Verified)
            {
                return Err(-16);
            }
            if request.length == 0 || !request.length.is_multiple_of(block) {
                return Err(-22);
            }
            if request.length / block > span.geometry().blocks {
                return Err(-28);
            }
            plan.esp = EspPhase::Writing {
                bytes: request.length,
                offset: 0,
            };
            return Ok(0);
        }
        if operation == ESP_FLUSH {
            if let EspPhase::Writing { bytes, offset } = plan.esp
                && bytes == offset
            {
                span.flush().map_err(block_error)?;
                plan.esp = EspPhase::Verifying { bytes, offset: 0 };
                return Ok(0);
            }
            return Err(-22);
        }
        let (bytes, offset) = match (&mut plan.esp, operation) {
            (EspPhase::Writing { bytes, offset }, ESP_WRITE)
            | (EspPhase::Verifying { bytes, offset }, ESP_VERIFY) => (*bytes, offset),
            _ => return Err(-22),
        };
        if request.revision != *offset
            || !request.length.is_multiple_of(block)
            || request.length > bytes - *offset
        {
            return Err(-22);
        }
        let mut expected = files::buffer(request.length)?;
        files::copy_in(task, request.buffer, expected.as_mut_slice())?;
        let first = *offset / block;
        if operation == ESP_WRITE {
            span.write(first, expected.as_slice())
                .map_err(|error| block_error(error.cause()))?;
        } else {
            let mut actual = files::buffer(request.length)?;
            span.read(first, actual.as_mut_slice())
                .map_err(block_error)?;
            if expected.as_slice() != actual.as_slice() {
                return Err(-5);
            }
        }
        *offset += request.length;
        if operation == ESP_VERIFY && *offset == bytes {
            plan.esp = EspPhase::Complete;
        }
        Ok(0)
    }

    fn release(&self, state: &mut State) {
        let plan = state.install.take().expect("owned disk reservation");
        assert_eq!(plan.owner, self.owner());
        self.active.store(false, Ordering::Release);
        self.disk.installing.store(false, Ordering::Release);
    }

    pub(crate) fn close(&self, process: &Process) {
        // The review gate orders close against publication, even when this
        // open has not yet been marked active. The handle table is unlocked.
        if process.installer_review {
            review::close(self, &process.life);
        }
        if self.disk.installing.load(Ordering::Acquire) {
            let mut state = self.disk.state.cleanup();
            if state.install.as_ref().is_some_and(|plan| {
                plan.owner == self.owner() && core::ptr::eq(&*plan.process, &*process.life)
            }) {
                self.release(&mut state);
            }
        }
    }
}

impl Drop for InstallOpen {
    fn drop(&mut self) {
        if *self.active.get_mut() {
            let mut state = self.disk.state.cleanup();
            if state
                .install
                .as_ref()
                .is_some_and(|plan| plan.owner == self.owner())
            {
                self.release(&mut state);
            }
        }
    }
}

/// The reaper has drained the process's syscalls, including calls whose open
/// descriptions may have been delegated to a child. Release its reservations
/// before dropping its filesystem and publishing completion.
pub(crate) fn release_process(process: &Life) {
    review::release_for(process);
    for disk in super::disks().filter(|disk| disk.installing.load(Ordering::Acquire)) {
        let mut state = disk.state.cleanup();
        if state
            .install
            .as_ref()
            .is_some_and(|plan| core::ptr::eq(&*plan.process, process))
        {
            state.install = None;
            disk.installing.store(false, Ordering::Release);
        }
    }
}

/// Read bounded sectors from an offline ESP to identify an existing install.
pub(super) fn read_esp(task: &Task, span: Span, request: &Request) -> Result<u64, i64> {
    let block = u64::from(span.geometry().logical_size);
    if !request.length.is_multiple_of(block) {
        return Err(-22);
    }
    let mut bytes = files::buffer(request.length)?;
    span.read(request.cursor, bytes.as_mut_slice())
        .map_err(block_error)?;
    files::copy_out(task, request.buffer, bytes.as_slice())
}
