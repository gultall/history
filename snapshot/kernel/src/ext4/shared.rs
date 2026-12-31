//! VM-facing pages for writable native ext4 mappings. The volume checkpoint
//! orders cache insertion, ordinary I/O, and journal publication. User stores
//! may race snapshots and are accounted for independently of that gate.
use super::*;
use crate::{
    directory_index::{Index, Node},
    fs_ref::Strong,
    memory::Frame,
    vfs::MappedPage,
};

use core::sync::atomic::Ordering::Relaxed;
use gultall_core::PAGE;

pub(super) type Key = (u32, u64);

pub(super) struct Entry {
    key: Key,
    page: Strong<MappedPage>,
}

pub(super) type Pages = Lock<Index<Entry>>;

impl Volume {
    /// Admit writable sharing against the current inode. The caller must keep
    /// its tracked inode open through the matching unpin, including page fills.
    pub(crate) fn pin_writable_mapping(&self, source: &Inode) -> FsResult<()> {
        let runtime = self.writable_runtime()?;
        let _stable = runtime.checkpoint.read()?;
        let mut reader = Reader::new(self)?;
        let inode = reader.open_inode(source.number)?;
        if inode.file_type != 1 || !inode.extents || inode.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        runtime.orphans.pin_writable_mapping(inode.number)
    }

    /// Release writable admission without sleeping. Resident cache entries
    /// keep their own inode pins until the writeback worker can retire them.
    pub(crate) fn unpin_writable_mapping(&self, inode: &Inode) {
        self.runtime
            .as_ref()
            .unwrap()
            .orphans
            .unpin_writable_mapping(inode.number);
    }

    /// Fill and pin a cache-owned frame. Source admission holds the inode
    /// while the frame pin excludes resize until publication or rollback.
    pub(crate) fn mapped_page(
        &self,
        source: &Inode,
        offset: u64,
    ) -> FsResult<Option<Strong<MappedPage>>> {
        let runtime = self.writable_runtime()?;
        let key = (source.number, offset);
        let guard = runtime.checkpoint.write()?;
        if let Some(page) = self.cached_mapping(key) {
            return Ok(Some(page));
        }
        let mut reader = Reader::new(self)?;
        let mut inode = reader.open_inode(source.number)?;
        let count = inode.size.saturating_sub(offset).min(PAGE) as usize;
        if count == 0 {
            return Ok(None);
        }
        // Bound each volume to 1/1024 of managed RAM (1 MiB per GiB).
        // Count every mapped frame as potentially dirty, leaving room for
        // concurrent volumes, transaction scratch and unrelated processes.
        let (total, free) = crate::memory::physical_usage();
        let budget = (total / PAGE / 1024).max(1);
        let resident = runtime.mapped_count.load(Relaxed);
        if resident >= budget || (resident != 0 && free < total / 32) {
            self.evict_mapped(runtime, &guard)?;
            // Victim writeback may have materialized an extent in this inode.
            reader = Reader::new(self)?;
            inode = reader.open_inode(source.number)?;
        }
        let mut frame = Frame::alloc()?;
        reader.read_into(
            &inode,
            offset,
            count,
            &mut ReadTarget::frame(&mut frame, 0..count),
        )?;
        let page = Strong::new(MappedPage(frame))?;
        let entry = Node::prepare(Entry {
            key,
            page: page.clone(),
        })?;
        // The cache itself keeps the inode incarnation alive through delayed
        // writeback, even if the last mapping and file handle retire.
        runtime.orphans.pin_mapped_page(source.number)?;
        runtime
            .mapped
            .lock()
            .insert(entry, |a, b| a.key.cmp(&b.key));
        runtime.mapped_count.fetch_add(1, Relaxed);
        runtime.orphans.schedule();
        Ok(Some(page))
    }

    /// Foreground backpressure. Never publish a second frame for a key
    /// while the first is live. Skip pinned copies and retryable failures
    /// so one sparse dirty hole cannot block reclaim of a clean neighbor.
    fn evict_mapped(&self, runtime: &JournalRuntime, guard: &gate::Guard<'_>) -> FsResult<()> {
        self.flush_pending(runtime, guard)?;
        // Rotate across keys so repeated faults on low offsets cannot
        // keep evicting each other while cold higher offsets stay pinned.
        let mut cursor = *runtime.eviction_cursor.lock();
        let mut error = FsError::NoMemory;
        for _ in 0..runtime.mapped_count.load(Relaxed) {
            if guard.cancelled() {
                return Err(FsError::Cancelled);
            }
            let ((number, offset), page) = {
                let pages = runtime.mapped.lock();
                let first = || pages.successor(|_| core::cmp::Ordering::Less);
                let entry = cursor
                    .and_then(|key| pages.successor(|entry| key.cmp(&entry.key)))
                    .or_else(first)
                    .expect("nonempty mapped cache under checkpoint");
                (entry.key, entry.page.clone())
            };
            cursor = Some((number, offset));
            if !exclusive(&page) {
                continue;
            }
            drop(page);
            match self.flush_mapped(guard, Some((number, offset, offset + PAGE))) {
                Err(e @ (FsError::NoSpace | FsError::TransactionTooLarge)) => error = e,
                Err(e) => return Err(e),
                Ok(()) => {
                    *runtime.eviction_cursor.lock() = cursor;
                    #[cfg(feature = "m39e-mapping-tests")]
                    crate::log!("M46H EVICT inode={number} offset={offset}\n");
                    return Ok(());
                }
            }
        }
        Err(error)
    }

    fn cached_mapping(&self, key: Key) -> Option<Strong<MappedPage>> {
        self.runtime
            .as_ref()?
            .mapped
            .lock()
            .find(|entry| key.cmp(&entry.key))
            .map(|entry| entry.page.clone())
    }

    pub(super) fn read_mapped(
        &self,
        reader: &mut Reader<'_>,
        inode: &Inode,
        offset: u64,
        count: usize,
        dst: &mut ReadTarget<'_>,
    ) -> FsResult<()> {
        if !self.has_mapped_pages(inode.number) {
            return reader.read_into(inode, offset, count, dst);
        }
        let mut done = 0;
        let mut scratch = None;
        while done < count {
            let at = offset + done as u64;
            let within = (at % PAGE) as usize;
            let n = (count - done).min(PAGE as usize - within);
            if let Some(page) = self.cached_mapping((inode.number, at - within as u64)) {
                let buffer = match &mut scratch {
                    Some(buffer) => buffer,
                    slot @ None => slot.insert(Allocation::new(PAGE as usize, 1)?),
                };
                let bytes = &mut buffer.as_mut_slice()[..n];
                page.read(within, bytes);
                dst.write(done, bytes);
            } else {
                reader.read_into_at(inode, at, n, dst, done)?;
            }
            done += n;
        }
        Ok(())
    }

    pub(super) fn update_mapped(
        &self,
        inode: u32,
        mut at: u64,
        mut length: usize,
        mut input: WriteInput<'_>,
    ) {
        if !self.has_mapped_pages(inode) {
            return;
        }
        for slice in input.slices {
            let mut bytes = &slice[input.within..];
            input.within = 0;
            while !bytes.is_empty() && length != 0 {
                let within = (at % PAGE) as usize;
                let n = length.min(bytes.len()).min(PAGE as usize - within);
                if let Some(page) = self.cached_mapping((inode, at - within as u64)) {
                    page.write(within, &bytes[..n]);
                }
                length -= n;
                at += n as u64;
                bytes = &bytes[n..];
            }
            if length == 0 {
                break;
            }
        }
    }

    pub(super) fn has_mapped_pages(&self, number: u32) -> bool {
        self.runtime.as_ref().is_some_and(|runtime| {
            runtime
                .mapped
                .lock()
                .successor(|entry| (number, 0).cmp(&entry.key).then(core::cmp::Ordering::Less))
                .is_some_and(|entry| entry.key.0 == number)
        })
    }

    pub(super) fn reject_writable_image(&self, number: u32) -> FsResult<()> {
        if self
            .runtime
            .as_ref()
            .is_some_and(|runtime| runtime.orphans.has_writable_mapping(number))
            || self.has_mapped_pages(number)
        {
            return Err(FsError::TextBusy);
        }
        Ok(())
    }

    /// Serializes resize with new fills. Never wait for a VM lock under
    /// the checkpoint. Retrying also resamples EOF for append. Return
    /// the old size only when cached pages require resize handling.
    pub(super) fn resize_checkpoint(
        &self,
        number: u32,
        buffered: bool,
        target: impl Fn(u64) -> FsResult<u64>,
    ) -> FsResult<(gate::Guard<'_>, Option<u64>)> {
        let runtime = self.writable_runtime()?;
        loop {
            let guard = runtime.checkpoint.write()?;
            if !buffered {
                self.flush_pending(runtime, &guard)?;
            }
            // No resident translation or unpublished fill can exist
            // without a cache pin. Avoid extra inode I/O on ordinary writes.
            if !self.has_mapped_pages(number) {
                return Ok((guard, None));
            }
            let size = Reader::new(self)?.open_inode(number)?.size;
            let end = target(size)?;
            if size == end || self.quiesce_from(runtime, number, size.min(end)) {
                return Ok((guard, Some(size)));
            }
            if guard.cancelled() {
                return Err(FsError::Cancelled);
            }
            drop(guard);
            // A resident copy can need this checkpoint to finish a fill.
            let deadline = crate::process::now().saturating_add(100_000);
            #[cfg(not(feature = "qualification"))]
            crate::process::StoragePoll::park(deadline, false);
            // Qualification tasks lack the inline device polling timer.
            #[cfg(feature = "qualification")]
            crate::process::TaskDeadline::new()?.park_until(deadline);
        }
    }

    fn quiesce_from(&self, runtime: &JournalRuntime, number: u32, boundary: u64) -> bool {
        let mut first = (number, boundary - boundary % PAGE);
        loop {
            let next = runtime
                .mapped
                .lock()
                .successor(|entry| first.cmp(&entry.key).then(core::cmp::Ordering::Less))
                .filter(|entry| entry.key.0 == number)
                .map(|entry| (entry.key, entry.page.clone()));
            let Some((key, page)) = next else { return true };
            if !exclusive(&page) {
                return false;
            }
            first.1 = key.1 + PAGE;
        }
    }

    /// Only the cache owns affected pages. On growth clear old padding
    /// before applying any accepted write prefix. On shrink discard whole
    /// pages only after size publication, preserving dirty surviving bytes.
    pub(super) fn finish_mapped_resize(&self, runtime: &JournalRuntime, number: u32, size: u64) {
        static ZERO_PAGE: [u8; PAGE as usize] = [0; PAGE as usize];
        let tail = (size % PAGE) as usize;
        let boundary = size - tail as u64;
        if tail != 0
            && let Some(page) = self.cached_mapping((number, boundary))
        {
            page.write(tail, &ZERO_PAGE[..PAGE as usize - tail]);
        }
        // Start after the partial page, or at EOF for a page-aligned size.
        let first = (number, boundary + if tail == 0 { 0 } else { PAGE });
        loop {
            let removed = {
                let mut index = runtime.mapped.lock();
                let key = index
                    .successor(|entry| first.cmp(&entry.key).then(core::cmp::Ordering::Less))
                    .map(|entry| entry.key);
                let Some(key) = key.filter(|key| key.0 == number) else {
                    break;
                };
                index.remove(|entry| key.cmp(&entry.key))
            };
            drop(removed);
            runtime.mapped_count.fetch_sub(1, Relaxed);
            runtime.orphans.unpin_mapped_page(number);
        }
    }

    /// Synchronously publish shared changes for the intersecting file pages.
    pub(crate) fn sync_mapping(&self, inode: &Inode, start: u64, end: u64) -> FsResult<()> {
        let guard = self.write_checkpoint()?;
        self.flush_mapped(&guard, Some((inode.number, start, end)))
    }

    /// Sync uses the same JBD2 commit as ordinary writes. A page with an
    /// outstanding VM reference always remains a writeback candidate. Racing
    /// user stores may miss this snapshot but will be observed by a later pass.
    /// Check exclusivity *before* copying and under the checkpoint writer.
    /// This also handles stores made immediately before the last TLB shootdown.
    pub(super) fn flush_mapped(
        &self,
        guard: &gate::Guard<'_>,
        range: Option<(u32, u64, u64)>,
    ) -> FsResult<()> {
        self.flush_mapped_pages(guard, range, &mut None, usize::MAX)
    }

    /// Bound work under one background checkpoint writer, preserving a cursor
    /// so a large or temporarily unwritable file cannot monopolize the worker.
    pub(super) fn flush_mapped_background(&self, guard: &gate::Guard<'_>) -> FsResult<()> {
        let runtime = self.runtime.as_ref().unwrap();
        let mut cursor = *runtime.mapped_cursor.lock();
        let result = self.flush_mapped_pages(guard, None, &mut cursor, WRITE_BATCH_BLOCKS);
        *runtime.mapped_cursor.lock() = cursor;
        if !runtime.mapped.lock().is_empty() {
            runtime.orphans.schedule();
        }
        match result {
            Err(FsError::NoSpace | FsError::TransactionTooLarge) => Ok(()),
            result => result,
        }
    }

    fn flush_mapped_pages(
        &self,
        guard: &gate::Guard<'_>,
        range: Option<(u32, u64, u64)>,
        previous: &mut Option<Key>,
        limit: usize,
    ) -> FsResult<()> {
        let Some(runtime) = &self.runtime else {
            return Ok(());
        };
        let mut scratch = None;
        for _ in 0..limit {
            let next = {
                let index = runtime.mapped.lock();
                index
                    .successor(|entry| {
                        if let Some(key) = *previous {
                            return key.cmp(&entry.key);
                        }
                        range.map_or(core::cmp::Ordering::Less, |(number, start, _)| {
                            (number, start)
                                .cmp(&entry.key)
                                .then(core::cmp::Ordering::Less)
                        })
                    })
                    .map(|entry| (entry.key, entry.page.count() == 1, entry.page.clone()))
            };
            let Some(((number, offset), exclusive, page)) = next else {
                *previous = None;
                break;
            };
            if let Some((target, _, end)) = range
                && (target != number || offset >= end)
            {
                break;
            }
            if guard.cancelled() {
                return Err(FsError::Cancelled);
            }
            *previous = Some((number, offset));
            let mut reader = Reader::new(self)?;
            let inode = reader.open_inode(number)?;
            let count = inode.size.saturating_sub(offset).min(PAGE) as usize;
            // A dead orphan cannot expose dirty bytes again. Free its cache
            // pins without allocating blocks that the orphan itself may hold.
            let discard = exclusive && inode.links == 0 && !runtime.orphans.has_inode_users(number);
            if !discard && count != 0 {
                let (live, stored) = match &mut scratch {
                    Some(pair) => pair,
                    slot @ None => slot.insert((
                        Allocation::new(PAGE as usize, 1)?,
                        Allocation::new(PAGE as usize, 1)?,
                    )),
                };
                let live = &mut live.as_mut_slice()[..count];
                let stored = &mut stored.as_mut_slice()[..count];
                page.read(0, live);
                reader.read(&inode, offset, stored)?;
                if live != stored {
                    #[cfg(feature = "m39e-mapping-tests")]
                    crate::mapping_tests::after_shared_snapshot(offset)?;
                    let _change = runtime.orphans.change_content(number)?;
                    let mut input = WriteInput {
                        slices: &[live],
                        within: 0,
                    };
                    let tx = self.prepare_write(&inode, offset, count, &mut input)?;
                    Self::commit_write(tx, guard)?;
                }
            }
            if exclusive {
                let removed = runtime
                    .mapped
                    .lock()
                    .remove(|entry| (number, offset).cmp(&entry.key));
                drop(removed);
                drop(page);
                runtime.mapped_count.fetch_sub(1, Relaxed);
                runtime.orphans.unpin_mapped_page(number);
            }
        }
        Ok(())
    }
}

/// Caller holds the checkpoint writer, one temporary pin and the cache pin.
/// This proof covers unpublished fills and roots already retired from the
/// process registry as well as all acknowledged translation removals.
fn exclusive(page: &Strong<MappedPage>) -> bool {
    if page.count() > 2 {
        crate::memory::file::revoke(page);
    }
    page.count() == 2
}
