//! Persistent ext4 orphan chain and per-volume reaper. The reference registry
//! counts distinct VFS wrappers and shared cache pages for each on-disk inode.
//! Retirement only changes registry state and wakes the sleepable continuation.

use crate::{
    arch,
    directory_index::{Index, Node},
    sync::Lock,
    task::{self, Task, WakeBatch},
};
#[cfg(not(feature = "qualification"))]
use crate::{fs_ref::Strong, node::Instance};
use core::cell::Cell;

use super::*;

pub(super) struct Orphans(Lock<State>);

struct Live {
    number: u32,
    references: Cell<usize>,
    mapped_pages: Cell<usize>,
    executable: Cell<usize>,
    writable_maps: Cell<usize>,
    content_revision: Cell<u64>,
}

pub(super) struct ContentChange<'a> {
    orphans: &'a Orphans,
    number: u32,
}

impl Drop for ContentChange<'_> {
    fn drop(&mut self) {
        let state = self.orphans.0.lock();
        if let Some(node) = state.live.find(|node| self.number.cmp(&node.number)) {
            let revision = node.content_revision.get();
            node.content_revision.set(revision.saturating_add(1));
        }
    }
}

struct State {
    live: Index<Live>,
    sleeper: *mut Task,
    pending: bool,
    stopped: bool,
}

// SAFETY: the lock owns the registry and waiter registration. The worker
// keeps the volume alive and clears its sleeper pointer before retiring.
unsafe impl Send for State {}

impl Orphans {
    pub(super) const fn new() -> Self {
        Self(Lock::new(State {
            live: Index::new(),
            sleeper: core::ptr::null_mut(),
            pending: false,
            stopped: false,
        }))
    }

    pub(super) fn schedule(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut state = self.0.lock();
        state.pending = true;
        if !state.stopped && !state.sleeper.is_null() {
            wakes.wake(state.sleeper);
        }
        drop(state);
        wakes.publish();
        arch::restore(flags);
    }

    fn track(&self, number: u32) -> FsResult<()> {
        let key = |node: &Live| number.cmp(&node.number);
        if let Some(node) = self.0.lock().live.find(key) {
            node.references.set(node.references.get() + 1);
            return Ok(());
        }
        let node = Node::prepare(Live {
            number,
            references: Cell::new(1),
            mapped_pages: Cell::new(0),
            executable: Cell::new(0),
            writable_maps: Cell::new(0),
            content_revision: Cell::new(0),
        })?;
        let mut state = self.0.lock();
        if let Some(existing) = state.live.find(key) {
            existing.references.set(existing.references.get() + 1);
        } else {
            state.live.insert(node, |a, b| a.number.cmp(&b.number));
        }
        drop(state);
        Ok(())
    }

    /// The checkpoint writer and a live VFS reference cover insertion.
    pub(super) fn pin_mapped_page(&self, number: u32) -> FsResult<()> {
        let state = self.0.lock();
        let node = state
            .live
            .find(|node| number.cmp(&node.number))
            .expect("mapped inode");
        let count = node
            .mapped_pages
            .get()
            .checked_add(1)
            .ok_or(FsError::Overflow)?;
        node.mapped_pages.set(count);
        Ok(())
    }

    /// With the checkpoint writer held, a zero-link inode without VFS
    /// wrappers cannot gain a new user. Namespace lookup and inode reuse
    /// cannot restore access to this incarnation.
    pub(super) fn has_inode_users(&self, number: u32) -> bool {
        self.0
            .lock()
            .live
            .find(|node| number.cmp(&node.number))
            .expect("cache-pinned inode")
            .references
            .get()
            != 0
    }

    pub(super) fn unpin_mapped_page(&self, number: u32) {
        self.retire(number, |node| &node.mapped_pages);
    }

    fn retire(&self, number: u32, count: impl FnOnce(&Live) -> &Cell<usize>) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut state = self.0.lock();
        let key = |node: &Live| number.cmp(&node.number);
        let node = state.live.find(key).expect("tracked ext4 inode");
        let count = count(node);
        count.set(count.get() - 1);
        let retired = if node.references.get() == 0 {
            assert_eq!(node.executable.get(), 0);
            assert_eq!(node.writable_maps.get(), 0);
            let retired = (node.mapped_pages.get() == 0).then(|| state.live.remove(key));
            state.pending = true;
            if !state.stopped && !state.sleeper.is_null() {
                wakes.wake(state.sleeper);
            }
            retired
        } else {
            None
        };
        drop(state);
        wakes.publish();
        arch::restore(flags);
        drop(retired);
    }

    pub(super) fn pin_executable(&self, number: u32) -> FsResult<()> {
        let state = self.0.lock();
        let inode = state
            .live
            .find(|node| number.cmp(&node.number))
            .expect("pinned inode");
        if inode.writable_maps.get() != 0 {
            return Err(FsError::TextBusy);
        }
        let count = inode
            .executable
            .get()
            .checked_add(1)
            .ok_or(FsError::Overflow)?;
        inode.executable.set(count);
        Ok(())
    }

    pub(super) fn pin_writable_mapping(&self, number: u32) -> FsResult<()> {
        let state = self.0.lock();
        let inode = state
            .live
            .find(|node| number.cmp(&node.number))
            .expect("open inode");
        if inode.executable.get() != 0 {
            return Err(FsError::TextBusy);
        }
        inode.writable_maps.set(
            inode
                .writable_maps
                .get()
                .checked_add(1)
                .ok_or(FsError::Overflow)?,
        );
        inode
            .content_revision
            .set(inode.content_revision.get().saturating_add(2));
        Ok(())
    }

    pub(super) fn unpin_writable_mapping(&self, number: u32) {
        let state = self.0.lock();
        let inode = state
            .live
            .find(|node| number.cmp(&node.number))
            .expect("mapped inode");
        inode.writable_maps.set(inode.writable_maps.get() - 1);
        drop(state);
        self.schedule();
    }

    pub(super) fn has_writable_mapping(&self, number: u32) -> bool {
        self.0
            .lock()
            .live
            .find(|node| number.cmp(&node.number))
            .is_some_and(|node| node.writable_maps.get() != 0)
    }

    pub(super) fn unpin_executable(&self, number: u32) {
        let state = self.0.lock();
        let inode = state
            .live
            .find(|node| number.cmp(&node.number))
            .expect("pinned inode");
        inode.executable.set(inode.executable.get() - 1);
    }

    /// The checkpoint writer serializes changes, and the open inode pins
    /// the live registry entry. An odd generation marks an active writer.
    pub(super) fn change_content(&self, number: u32) -> FsResult<Option<ContentChange<'_>>> {
        let state = self.0.lock();
        let Some(node) = state.live.find(|node| number.cmp(&node.number)) else {
            return Ok(None);
        };
        if node.executable.get() != 0 {
            return Err(FsError::TextBusy);
        }
        let revision = node.content_revision.get();
        node.content_revision.set(revision.saturating_add(1));
        Ok(Some(ContentChange {
            orphans: self,
            number,
        }))
    }

    fn is_live(&self, number: u32) -> bool {
        self.0
            .lock()
            .live
            .find(|node| number.cmp(&node.number))
            .is_some()
    }

    fn wait(&self) -> bool {
        let current = task::current();
        loop {
            let flags = arch::disable();
            let mut state = self.0.lock();
            if state.stopped || core::mem::take(&mut state.pending) {
                state.sleeper = core::ptr::null_mut();
                let running = !state.stopped;
                drop(state);
                arch::restore(flags);
                return running;
            }
            state.sleeper = current;
            task::prepare_park(current);
            drop(state);
            task::park(flags);
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(super) fn stop(&self) {
        let flags = arch::disable();
        let mut wakes = WakeBatch::new();
        let mut state = self.0.lock();
        state.stopped = true;
        if !state.sleeper.is_null() {
            wakes.wake(core::mem::replace(
                &mut state.sleeper,
                core::ptr::null_mut(),
            ));
        }
        drop(state);
        wakes.publish();
        arch::restore(flags);
    }
}

#[derive(Clone, Copy)]
enum Reclaim<'a> {
    Boot,
    Retired,
    Resize(u32, &'a gate::Commit<'a>),
}

impl Volume {
    pub(crate) fn content_revision(&self, number: u32) -> FsResult<u64> {
        if self.has_mapped_pages(number) {
            return Err(FsError::Busy);
        }
        let Some(runtime) = self.runtime.as_ref() else {
            return Ok(0);
        };
        let state = runtime.orphans.0.lock();
        let node = state
            .live
            .find(|node| number.cmp(&node.number))
            .ok_or(FsError::Stale)?;
        let revision = node.content_revision.get();
        if revision == u64::MAX {
            return Err(FsError::Overflow);
        }
        if revision % 2 != 0 || node.writable_maps.get() != 0 {
            return Err(FsError::Busy);
        }
        Ok(revision)
    }

    pub(crate) fn track_inode(&self, number: u32) -> FsResult<bool> {
        let Some(runtime) = &self.runtime else {
            return Ok(false);
        };
        runtime.orphans.track(number)?;
        Ok(true)
    }

    pub(crate) fn retire_inode(&self, number: u32) {
        self.runtime
            .as_ref()
            .unwrap()
            .orphans
            .retire(number, |node| &node.references);
    }

    pub(super) fn recover_orphans(&self, boot: bool) -> FsResult<()> {
        let mode = if boot {
            Reclaim::Boot
        } else {
            Reclaim::Retired
        };
        loop {
            let guard = self.write_checkpoint()?;
            if !boot && self.runtime.as_ref().unwrap().orphans.0.lock().stopped {
                return Ok(());
            }
            if !self.reclaim(&guard, mode)? {
                if boot {
                    return self.drain_checkpoint(&guard);
                }
                #[cfg(feature = "m23-tests")]
                if crate::m23_tests::hold_background_checkpoint() {
                    self.runtime.as_ref().unwrap().orphans.schedule();
                    return Ok(());
                }
                self.flush_mapped_background(&guard)?;
                return self.checkpoint_committed(&guard, false);
            }
        }
    }

    pub(super) fn finish_truncate(
        &self,
        guard: &gate::Guard<'_>,
        admitted: &gate::Commit<'_>,
        number: u32,
    ) -> FsResult<()> {
        loop {
            if !self.reclaim(guard, Reclaim::Resize(number, admitted))? {
                return Ok(());
            }
        }
    }

    fn reclaim(&self, guard: &gate::Guard<'_>, mode: Reclaim<'_>) -> FsResult<bool> {
        let commit = |tx: Transaction<'_>| match mode {
            Reclaim::Resize(_, admitted) => tx.commit_admitted(admitted),
            _ => tx.commit(guard),
        };
        let runtime = self.runtime.as_ref().unwrap();
        let mut tx = Transaction::new(self)?;
        let mut number = tx.last_orphan();
        let mut previous = None;
        let mut reader = Reader::new(self)?;
        let mut visited = 0;
        let mut inode = loop {
            if number == 0 {
                return if matches!(mode, Reclaim::Resize(..)) {
                    Err(FsError::Io)
                } else {
                    Ok(false)
                };
            }
            require(
                (self.first_normal_inode..=self.inodes).contains(&number) && visited < self.inodes,
            )?;
            visited += 1;
            let inode = reader.open_inode(number)?;
            if inode.file_type == 7 {
                require(inode.links == 0)?;
                inode.link_inline(self.block_bytes)?;
            } else {
                require(inode.extents && matches!(inode.file_type, 1 | 2))?;
            }
            let selected = match mode {
                Reclaim::Boot => true,
                Reclaim::Retired => !runtime.orphans.is_live(number),
                Reclaim::Resize(wanted, _) => wanted == number,
            };
            if selected {
                break inode;
            }
            number = inode.orphan_next;
            previous = Some(inode);
        };
        let resizing = matches!(mode, Reclaim::Resize(..));
        require(!resizing || inode.file_type == 1)?;
        let keep = if inode.links == 0 && !resizing {
            0
        } else {
            inode.size.div_ceil(self.block_bytes as u64)
        };
        if !resizing || inode.links != 0 {
            if let Some(parent) = previous {
                self.stage_orphan_fields(
                    &mut reader,
                    &mut tx,
                    &parent,
                    parent.links,
                    inode.orphan_next,
                )?;
            } else {
                tx.set_last_orphan(inode.orphan_next)?;
            }
        }
        if inode.links == 0 && !resizing {
            reader.validate_acl(&inode)?;
            if inode.external_xattr != 0 {
                tx.release_blocks(inode.external_xattr, 1)?;
            }
            tx.release_inode(number, inode.file_type == 2)?;
        } else {
            self.stage_inode(&mut reader, &mut tx, &inode, 0)?;
            if inode.links != 0 {
                self.stage_orphan_fields(&mut reader, &mut tx, &inode, inode.links, 0)?;
            }
        }
        // A fast symlink puts bytes in i_block, so it has no tree to trim.
        let trim = if inode.extents {
            extents::trim(&mut reader, &mut tx, &mut inode, keep)
        } else {
            Ok(0)
        };
        let released = match trim {
            Ok(released) => released,
            Err(FsError::TransactionTooLarge) => {
                tx = Transaction::new(self)?;
                inode = reader.open_inode(number)?;
                let last = extents::last_group_run(&mut reader, &inode)?.ok_or(FsError::Io)?;
                let released = extents::trim(&mut reader, &mut tx, &mut inode, last.max(keep))?;
                require(released > 0)?;
                self.stage_inode(&mut reader, &mut tx, &inode, -released)?;
                commit(tx)?;
                return Ok(true);
            }
            Err(error) => return Err(error),
        };
        if resizing || inode.links != 0 {
            self.stage_inode(&mut reader, &mut tx, &inode, -released)?;
        }
        commit(tx)?;
        #[cfg(feature = "m23-tests")]
        crate::log!("M24 ext4 orphan reclaimed\n");
        Ok(!resizing)
    }

    pub(super) fn stage_orphan_fields(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        inode: &Inode,
        links: u16,
        next: u32,
    ) -> FsResult<()> {
        let group = reader.group((inode.number - 1) / self.inodes_per_group)?;
        let (block, offset) = self.inode_address(group, inode.number);
        let raw = &mut tx.edit(block, false)?[offset..offset + INODE_BYTES];
        put_dword(raw, 20, next);
        put_word(raw, 26, links);
        update_inode_checksum(raw, inode.seed);
        Ok(())
    }

    pub(crate) fn prepare_orphan_worker(&self) -> FsResult<Option<*mut Task>> {
        self.writable_data()
            .then(|| self.construct_orphan_worker())
            .transpose()
    }

    /// Stop orphan transactions while the caller retains this volume's final
    /// checkpoint. A worker queued on that gate observes the stop before I/O.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn stop_orphan_worker(&self, _checkpoint: &PowerFlush<'_>) {
        self.runtime.as_ref().unwrap().orphans.stop();
    }

    pub(super) fn construct_orphan_worker(&self) -> FsResult<*mut Task> {
        Ok(task::construct_worker_with_argument(
            worker as *const () as u64,
            self as *const Self as u64,
        )?)
    }
}

extern "C" fn worker(argument: u64) -> ! {
    // SAFETY: publication follows boot mount installation. The boot namespace
    // owns the instance permanently, and this worker is never published on a
    // mount failure. There is no unmount operation in the boot namespace.
    let volume = unsafe { &*(argument as *const Volume) };
    reap(volume);
    task::finish_worker()
}

#[cfg(not(feature = "qualification"))]
pub(crate) struct DynamicOrphanWorker {
    worker: *mut Task,
    instance: Option<Strong<Instance>>,
}

#[cfg(not(feature = "qualification"))]
impl DynamicOrphanWorker {
    pub(crate) fn prepare(instance: &Strong<Instance>) -> FsResult<Self> {
        let instance = instance.clone();
        let worker = task::construct_worker_with_argument(
            dynamic_worker as *const () as u64,
            instance.as_token(),
        )?;
        Ok(Self {
            worker,
            instance: Some(instance),
        })
    }

    pub(crate) fn publish(mut self) {
        self.instance.take().unwrap().into_token();
        let worker = core::mem::replace(&mut self.worker, core::ptr::null_mut());
        // SAFETY: transfer the private task and one instance count together.
        unsafe { task::publish_worker(worker) };
    }
}

#[cfg(not(feature = "qualification"))]
impl Drop for DynamicOrphanWorker {
    fn drop(&mut self) {
        if !self.worker.is_null() {
            // SAFETY: this owner still owns the unpublished task exclusively.
            unsafe { task::discard_thread(self.worker) };
        }
    }
}

#[cfg(not(feature = "qualification"))]
extern "C" fn dynamic_worker(token: u64) -> ! {
    // SAFETY: publication transfers a single instance count to this worker.
    let instance = unsafe { Strong::<Instance>::from_token(token) };
    reap(instance.volume().unwrap());
    drop(instance);
    task::finish_worker()
}

fn reap(volume: &Volume) {
    let runtime = volume.runtime.as_ref().unwrap();
    while runtime.orphans.wait() {
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::hold_background_checkpoint()
            && let Ok(now) = crate::clock::monotonic_ns()
        {
            runtime
                .orphan_retry
                .park_until(now.saturating_add(20_000_000));
        }
        let wait_ns = if !runtime.writes.lock().is_empty() {
            20_000_000
        } else if !runtime.mapped.lock().is_empty()
            || runtime
                .rolling
                .lock()
                .as_ref()
                .is_some_and(RollingJournal::below_checkpoint_watermark)
        {
            60_000_000
        } else {
            0
        };
        if wait_ns != 0
            && let Ok(now) = crate::clock::monotonic_ns()
        {
            // Coalesce short successive writes and pace background checkpoints
            // below the watermark so active sync writers are not serialized
            // behind every retired transaction.
            runtime.orphan_retry.park_until(now.saturating_add(wait_ns));
        }
        #[cfg(feature = "m23-tests")]
        let mut retried = false;
        loop {
            match volume.recover_orphans(false) {
                Ok(()) => {
                    #[cfg(feature = "m23-tests")]
                    if retried {
                        crate::klog::public!("ext4 writeback worker allocation retry PASS");
                    }
                    break;
                }
                Err(FsError::NoMemory) => {
                    #[cfg(feature = "m23-tests")]
                    {
                        retried = true;
                    }
                    let Ok(now) = crate::clock::monotonic_ns() else {
                        break;
                    };
                    let until = now.saturating_add(100_000_000);
                    runtime.orphan_retry.wait(until, || {
                        let flags = arch::disable();
                        let current = task::current();
                        task::prepare_park(current);
                        if !crate::clock::monotonic_ns().is_ok_and(|time| time < until) {
                            let mut wakes = WakeBatch::new();
                            wakes.wake(current);
                            wakes.publish();
                        }
                        task::park(flags);
                    });
                }
                Err(error) => {
                    crate::klog::event(format_args!(
                        "ext4: orphan reclamation deferred: {:?}",
                        error
                    ));
                    break;
                }
            }
        }
    }
}
