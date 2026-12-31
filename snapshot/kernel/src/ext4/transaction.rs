//! Private whole-block images. Dropping a plan releases all reserved memory;
//! no disk allocation is visible until the journal publishes the transaction.

use super::*;

const FREE_BLOCKS: usize = 12;
const FREE_INODES: usize = 14;
const INODE_UNINIT: u16 = 1;
const BLOCK_UNINIT: u16 = 2;
const SUPERBLOCK: usize = 1024;

#[derive(Clone, Copy)]
enum AllocationBitmap {
    Block,
    Inode,
}

impl AllocationBitmap {
    fn checksum_offset(self) -> usize {
        match self {
            Self::Block => 24,
            Self::Inode => 26,
        }
    }

    fn checksum(self, descriptor: &[u8]) -> u32 {
        let at = self.checksum_offset();
        u32::from(word(descriptor, at))
            | if descriptor.len() == 64 {
                u32::from(word(descriptor, at + 32)) << 16
            } else {
                0
            }
    }

    fn set_checksum(self, descriptor: &mut [u8], checksum: u32) {
        let at = self.checksum_offset();
        put_word(descriptor, at, checksum as u16);
        if descriptor.len() == 64 {
            put_word(descriptor, at + 32, (checksum >> 16) as u16);
        }
    }
}

fn bitmap_checksum(volume: &Volume, bytes: &[u8]) -> u32 {
    let crc = crc32c(volume.seed, bytes);
    if volume.descriptor_bytes() == 64 {
        crc
    } else {
        crc & 0xffff
    }
}

struct Image {
    block: u32,
    bytes: Allocation,
    next: Option<Owned<Image>>,
}

/// Home-block images accepted by buffered writes. The checkpoint writer
/// excludes readers while the images are merged or committed to the journal.
#[derive(Default)]
pub(super) struct PendingWrites {
    images: Option<Owned<Image>>,
    count: usize,
}

impl PendingWrites {
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub(super) fn read(&self, block: u32, dst: &mut [u8]) -> bool {
        let mut at = self.images.as_deref();
        while let Some(image) = at {
            if image.block == block {
                dst.copy_from_slice(image.bytes.as_slice());
                return true;
            }
            at = image.next.as_deref();
        }
        false
    }

    fn contains(&self, block: u32) -> bool {
        core::iter::successors(self.images.as_deref(), |image| image.next.as_deref())
            .any(|image| image.block == block)
    }

    fn merge(&mut self, mut image: Owned<Image>, retired: &mut Self) {
        let mut at = &mut self.images;
        while at.as_ref().is_some_and(|old| old.block != image.block) {
            at = &mut at.as_mut().unwrap().next;
        }
        if let Some(mut old) = at.take() {
            image.next = old.next.take();
            old.next = retired.images.take();
            retired.images = Some(old);
        } else {
            self.count += 1;
        }
        *at = Some(image);
    }
}

impl Drop for PendingWrites {
    fn drop(&mut self) {
        while let Some(mut image) = self.images.take() {
            self.images = image.next.take();
        }
    }
}

#[derive(Clone)]
struct Updates<'a> {
    next: Option<&'a Image>,
    remaining: usize,
}
impl<'a> Iterator for Updates<'a> {
    type Item = jbd2::Update<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let image = self.next?;
        self.next = image.next.as_deref();
        self.remaining -= 1;
        Some(jbd2::Update {
            block: image.block,
            bytes: image.bytes.as_slice(),
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}
impl ExactSizeIterator for Updates<'_> {}

pub(super) struct RollingJournal {
    journal: jbd2::Journal,
    committed: Option<Owned<Committed>>,
    blocks: usize,
}

struct Committed {
    record: Option<jbd2::Published>,
    images: PendingWrites,
    next: Option<Owned<Committed>>,
}

impl RollingJournal {
    pub(super) fn new(journal: jbd2::Journal) -> Self {
        Self {
            journal,
            committed: None,
            blocks: 0,
        }
    }

    pub(super) fn capacity(&self) -> usize {
        self.journal.capacity()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.committed.is_none()
    }

    pub(super) fn below_checkpoint_watermark(&self) -> bool {
        self.blocks > 0 && self.blocks * 2 < self.capacity().max(32)
    }

    pub(super) fn failed(&self) -> bool {
        self.journal.failed()
    }

    pub(super) fn read(&self, block: u32, dst: &mut [u8]) -> bool {
        core::iter::successors(self.committed.as_deref(), |entry| entry.next.as_deref())
            .any(|entry| entry.images.read(block, dst))
    }

    /// Retire the oldest complete transaction. The caller holds the volume
    /// writer gate so reads cannot miss an image while it reaches its home.
    pub(super) fn checkpoint(
        &mut self,
        disk: &mut JournalStorage<'_>,
        scratch: &mut [u8],
    ) -> FsResult<()> {
        let mut link = &mut self.committed;
        loop {
            match link {
                Some(entry) if entry.next.is_none() => break,
                Some(entry) => link = &mut entry.next,
                None => return Ok(()),
            }
        }
        let entry = link.as_deref().unwrap();
        #[cfg(feature = "m23-tests")]
        let _retirement = crate::m23_tests::RetirementScope::enter();
        self.journal
            .retire(
                disk,
                scratch,
                entry.record.as_ref().unwrap(),
                Updates {
                    next: entry.images.images.as_deref(),
                    remaining: entry.images.count,
                },
            )
            .map_err(journal_error)?;
        self.blocks -= entry.images.count;
        *link = None;
        Ok(())
    }
}

impl Drop for RollingJournal {
    fn drop(&mut self) {
        while let Some(mut entry) = self.committed.take() {
            self.committed = entry.next.take();
        }
    }
}

pub(super) struct Transaction<'a> {
    pub(super) volume: &'a Volume,
    images: Option<Owned<Image>>,
    count: usize,
    capacity: usize,
    superblock: Allocation,
}

impl<'a> Transaction<'a> {
    pub(super) fn new(volume: &'a Volume) -> FsResult<Self> {
        Self::prepare(volume, false)
    }

    pub(super) fn on_disk(volume: &'a Volume) -> FsResult<Self> {
        Self::prepare(volume, true)
    }

    fn prepare(volume: &'a Volume, on_disk: bool) -> FsResult<Self> {
        let mut superblock = Allocation::new(volume.block_bytes, 1)?;
        if on_disk {
            volume.read_home_block(volume.first, superblock.as_mut_slice())?;
        } else {
            volume.read_block(volume.first, superblock.as_mut_slice())?;
        }
        let sb = &superblock.as_slice()[SUPERBLOCK..2 * SUPERBLOCK];
        require(valid_superblock(sb))?;
        let capacity = volume.journal_capacity(sb)?;
        Ok(Self {
            volume,
            images: None,
            count: 0,
            capacity,
            superblock,
        })
    }

    /// On overflow return the plan unpublished. Its caller drains the current
    /// batch before preparing a fresh plan against the next journal sequence.
    pub(super) fn enqueue(&mut self, pending: &Lock<PendingWrites>) -> bool {
        const DIRTY_BLOCKS: usize = 32;
        if self.find(self.volume.first).is_some() {
            let sb = &mut self.edit(self.volume.first, false).unwrap()[SUPERBLOCK..2 * SUPERBLOCK];
            let recovery = dword(sb, 0x60) & RECOVER != 0;
            set_recovery(sb, recovery);
        }
        let mut retired = PendingWrites::default();
        let mut pending = pending.lock();
        let extra = core::iter::successors(self.images.as_deref(), |image| image.next.as_deref())
            .filter(|image| !pending.contains(image.block))
            .count();
        if pending.count + extra > self.capacity.min(DIRTY_BLOCKS) {
            return false;
        }
        while let Some(mut image) = self.images.take() {
            self.images = image.next.take();
            pending.merge(image, &mut retired);
        }
        true
    }

    fn find(&self, block: u32) -> Option<&Image> {
        let mut cursor = self.images.as_deref();
        while let Some(image) = cursor {
            if image.block == block {
                return Some(image);
            }
            cursor = image.next.as_deref();
        }
        None
    }

    pub(super) fn staged(&self, block: u32) -> Option<&[u8]> {
        self.find(block).map(|image| image.bytes.as_slice())
    }

    pub(super) fn last_orphan(&self) -> u32 {
        dword(&self.superblock.as_slice()[SUPERBLOCK..], LAST_ORPHAN)
    }

    pub(super) fn set_last_orphan(&mut self, number: u32) -> FsResult<()> {
        let sb = &mut self.edit(self.volume.first, false)?[SUPERBLOCK..2 * SUPERBLOCK];
        put_dword(sb, LAST_ORPHAN, number);
        Ok(())
    }

    pub(super) fn edit(&mut self, block: u32, fresh: bool) -> FsResult<&mut [u8]> {
        if self.find(block).is_none() {
            let capacity = self.capacity;
            #[cfg(feature = "m23-tests")]
            let capacity = crate::m23_tests::transaction_capacity(capacity);
            if self.count == capacity {
                // This operation cannot be described in one transaction.
                return Err(FsError::TransactionTooLarge);
            }
            let mut bytes = Allocation::new(self.volume.block_bytes, 1)?;
            if fresh {
                bytes.as_mut_slice().fill(0);
            } else {
                self.volume.read_block(block, bytes.as_mut_slice())?;
            }
            let mut node = Owned::new(Image {
                block,
                bytes,
                next: None,
            })?;
            node.next = self.images.take();
            self.images = Some(node);
            self.count += 1;
        }
        let mut cursor = self.images.as_deref_mut();
        while let Some(image) = cursor {
            if image.block == block {
                return Ok(image.bytes.as_mut_slice());
            }
            cursor = image.next.as_deref_mut();
        }
        unreachable!("transaction image was staged")
    }

    fn descriptor<'image>(
        &'image self,
        reader: &'image mut Reader<'_>,
        block: u32,
        at: usize,
    ) -> FsResult<&'image [u8]> {
        let bytes = match self.staged(block) {
            Some(bytes) => bytes,
            None => reader.scratch(block)?,
        };
        Ok(&bytes[at..at + self.volume.descriptor_bytes()])
    }

    pub(super) fn allocate_block(&mut self, preferred: u32) -> FsResult<u32> {
        let volume = self.volume;
        let mut reader = Reader::new(volume)?;
        for distance in 0..volume.groups {
            let number =
                ((u64::from(preferred) + u64::from(distance)) % u64::from(volume.groups)) as u32;
            let group = reader.group(number)?;
            let (descriptor, at) = volume.group_descriptor(number);
            let desc = self.descriptor(&mut reader, descriptor, at)?;
            let free = word(desc, FREE_BLOCKS);
            if free == 0 {
                continue;
            }
            let flags = word(desc, 18);
            let checksum = AllocationBitmap::Block.checksum(desc);
            let (start, end) = volume.group_span(number);
            reader.validate_flex_metadata(group.block_bitmap)?;
            let flex = reader.flex_metadata(number)?;
            let available = |index| {
                volume.is_data_address(group, start + index)
                    && flex.is_none_or(|bits| !bit(bits, index))
            };
            let bitmap_bytes = (volume.blocks_per_group / 8) as usize;
            let bits = self.edit(group.block_bitmap, flags & BLOCK_UNINIT != 0)?;
            if flags & BLOCK_UNINIT != 0 {
                bits[bitmap_bytes..].fill(0xff);
                for index in 0..volume.blocks_per_group {
                    if index >= end - start || !available(index) {
                        set_bit(bits, index, true);
                    }
                }
                require(
                    (0..end - start).filter(|&index| !bit(bits, index)).count()
                        == usize::from(free),
                )?;
            } else {
                require(bitmap_checksum(volume, &bits[..bitmap_bytes]) == checksum)?;
            }
            let index = (0..end - start)
                .find(|&index| !bit(bits, index) && available(index))
                .ok_or(FsError::Io)?;
            set_bit(bits, index, true);
            let crc = bitmap_checksum(volume, &bits[..bitmap_bytes]);
            let desc = &mut self.edit(descriptor, false)?[at..at + volume.descriptor_bytes()];
            put_word(desc, FREE_BLOCKS, free - 1);
            put_word(desc, 18, flags & !BLOCK_UNINIT);
            AllocationBitmap::Block.set_checksum(desc, crc);
            volume.update_group_checksum(number, desc);
            self.adjust_free_blocks(-1)?;
            return Ok(start + index);
        }
        Err(FsError::NoSpace)
    }

    pub(super) fn release_blocks(&mut self, mut first: u32, len: u32) -> FsResult<()> {
        let volume = self.volume;
        let end = first.checked_add(len).ok_or(FsError::Io)?;
        require(first >= volume.first && end <= volume.blocks)?;
        let mut reader = Reader::new(volume)?;
        while first < end {
            let number = (first - volume.first) / volume.blocks_per_group;
            let group = reader.group(number)?;
            let (start, group_end) = volume.group_span(number);
            let next = end.min(group_end);
            let (desc_block, at) = volume.group_descriptor(number);
            let desc = self.descriptor(&mut reader, desc_block, at)?;
            let free = word(desc, FREE_BLOCKS);
            let flags = word(desc, 18);
            let old_crc = AllocationBitmap::Block.checksum(desc);
            reader.validate_flex_metadata(group.block_bitmap)?;
            let flex = reader.flex_metadata(number)?;
            require(flags & BLOCK_UNINIT == 0)?;
            let bits = self.edit(group.block_bitmap, false)?;
            let bitmap_bytes = (volume.blocks_per_group / 8) as usize;
            require(bitmap_checksum(volume, &bits[..bitmap_bytes]) == old_crc)?;
            for block in first..next {
                let index = block - start;
                require(
                    volume.is_data_address(group, block)
                        && flex.is_none_or(|metadata| !bit(metadata, index))
                        && bit(bits, index),
                )?;
                set_bit(bits, index, false);
            }
            let crc = bitmap_checksum(volume, &bits[..bitmap_bytes]);
            let desc = &mut self.edit(desc_block, false)?[at..at + volume.descriptor_bytes()];
            let released = next - first;
            let free = u32::from(free) + released;
            require(free <= group_end - start)?;
            put_word(desc, FREE_BLOCKS, free as u16);
            AllocationBitmap::Block.set_checksum(desc, crc);
            volume.update_group_checksum(number, desc);
            self.adjust_free_blocks(i64::from(released))?;
            first = next;
        }
        Ok(())
    }

    pub(super) fn allocate_inode(
        &mut self,
        preferred: u32,
        directory: bool,
    ) -> FsResult<(u32, Group)> {
        let volume = self.volume;
        let mut reader = Reader::new(volume)?;
        for distance in 0..volume.groups {
            let number =
                ((u64::from(preferred) + u64::from(distance)) % u64::from(volume.groups)) as u32;
            let group = reader.group(number)?;
            let (desc_block, at) = volume.group_descriptor(number);
            let desc = self.descriptor(&mut reader, desc_block, at)?;
            let free = word(desc, FREE_INODES);
            if free == 0 {
                continue;
            }
            let flags = word(desc, 18);
            let checksum = AllocationBitmap::Inode.checksum(desc);
            let uninit = flags & INODE_UNINIT != 0;
            let first = (number * volume.inodes_per_group + 1).max(volume.first_normal_inode);
            let base = number * volume.inodes_per_group + 1;
            let bitmap_bytes = volume.inodes_per_group as usize / 8;
            reader.validate_flex_metadata(group.inode_bitmap)?;
            let bits = self.edit(group.inode_bitmap, uninit)?;
            if uninit {
                require(first == base && u32::from(free) == volume.inodes_per_group)?;
                bits[bitmap_bytes..].fill(0xff);
            } else {
                require(bitmap_checksum(volume, &bits[..bitmap_bytes]) == checksum)?;
            }
            let index = (first - base..volume.inodes_per_group)
                .find(|&index| !bit(bits, index))
                .ok_or(FsError::Io)?;
            let inode_table = volume.inode_address(group, base + index).0;
            reader.validate_flex_metadata(inode_table)?;
            set_bit(bits, index, true);
            let crc = bitmap_checksum(volume, &bits[..bitmap_bytes]);
            let desc = &mut self.edit(desc_block, false)?[at..at + volume.descriptor_bytes()];
            put_word(desc, FREE_INODES, free - 1);
            put_word(desc, 18, flags & !INODE_UNINIT);
            AllocationBitmap::Inode.set_checksum(desc, crc);
            let unused =
                word(desc, INODE_TABLE_UNUSED).min((volume.inodes_per_group - index - 1) as u16);
            put_word(desc, INODE_TABLE_UNUSED, unused);
            if directory {
                let directories = word(desc, 16).checked_add(1).ok_or(FsError::NoSpace)?;
                put_word(desc, 16, directories);
            }
            volume.update_group_checksum(number, desc);
            let sb = &mut self.edit(volume.first, false)?[SUPERBLOCK..2 * SUPERBLOCK];
            let free = dword(sb, 16).checked_sub(1).ok_or(FsError::Io)?;
            put_dword(sb, 16, free);
            return Ok((base + index, group));
        }
        Err(FsError::NoSpace)
    }

    pub(super) fn release_inode(&mut self, number: u32, directory: bool) -> FsResult<()> {
        let volume = self.volume;
        let mut reader = Reader::new(volume)?;
        let group = reader.group((number - 1) / volume.inodes_per_group)?;
        let index = (number - 1) % volume.inodes_per_group;
        let (desc_block, offset) = volume.group_descriptor(group.number);
        let desc = self.descriptor(&mut reader, desc_block, offset)?;
        let old_crc = AllocationBitmap::Inode.checksum(desc);
        require(number >= volume.first_normal_inode && word(desc, 18) & INODE_UNINIT == 0)?;
        let bytes = volume.inodes_per_group as usize / 8;
        reader.validate_flex_metadata(group.inode_bitmap)?;
        reader.validate_flex_metadata(volume.inode_address(group, number).0)?;
        let bitmap = self.edit(group.inode_bitmap, false)?;
        require(bitmap_checksum(volume, &bitmap[..bytes]) == old_crc && bit(bitmap, index))?;
        set_bit(bitmap, index, false);
        let checksum = bitmap_checksum(volume, &bitmap[..bytes]);
        let desc = &mut self.edit(desc_block, false)?[offset..offset + volume.descriptor_bytes()];
        let free = u32::from(word(desc, FREE_INODES)) + 1;
        require(free <= volume.inodes_per_group)?;
        put_word(desc, FREE_INODES, free as u16);
        AllocationBitmap::Inode.set_checksum(desc, checksum);
        if directory {
            let used = word(desc, 16).checked_sub(1).ok_or(FsError::Io)?;
            put_word(desc, 16, used);
        }
        volume.update_group_checksum(group.number, desc);
        let sb = &mut self.edit(volume.first, false)?[SUPERBLOCK..2 * SUPERBLOCK];
        let free = dword(sb, 16).checked_add(1).ok_or(FsError::Io)?;
        require(free <= volume.inodes)?;
        put_dword(sb, 16, free);
        let (table, offset) = volume.inode_address(group, number);
        let raw = &mut self.edit(table, false)?[offset..offset + INODE_BYTES];
        let generation = dword(raw, 100);
        raw.fill(0);
        put_dword(raw, 100, generation);
        put_word(raw, 128, 32);
        let seed = crc32c(
            crc32c(volume.seed, &number.to_le_bytes()),
            &generation.to_le_bytes(),
        );
        update_inode_checksum(raw, seed);
        Ok(())
    }

    pub(super) fn enable_xattrs(&mut self) -> FsResult<()> {
        let feature_offset = SUPERBLOCK + 0x5c;
        let image = self
            .find(self.volume.first)
            .map_or(self.superblock.as_slice(), |image| image.bytes.as_slice());
        let features = dword(image, feature_offset);
        if features & EXT_ATTR == 0 {
            put_dword(
                self.edit(self.volume.first, false)?,
                feature_offset,
                features | EXT_ATTR,
            );
        }
        Ok(())
    }

    fn adjust_free_blocks(&mut self, delta: i64) -> FsResult<()> {
        let sb = &mut self.edit(self.volume.first, false)?[SUPERBLOCK..2 * SUPERBLOCK];
        let free = i64::from(dword(sb, FREE_BLOCKS)) + delta;
        put_dword(
            sb,
            FREE_BLOCKS,
            u32::try_from(free).map_err(|_| FsError::Io)?,
        );
        Ok(())
    }

    pub(super) fn commit(self, guard: &gate::Guard<'_>) -> FsResult<()> {
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::fs007_pause(crate::m23_tests::Fs007Phase::Prepared);
        let admitted = guard.admit_commit()?;
        self.commit_admitted(&admitted)
    }

    /// A large truncate keeps this admission through its required cleanup
    /// transactions after it has published the new size and orphan intent.
    pub(super) fn commit_admitted(mut self, admitted: &gate::Commit<'_>) -> FsResult<()> {
        let mut may_have_written = false;
        let result = self.commit_images(&mut may_have_written);
        if result.is_err() && may_have_written {
            admitted.fail();
        }
        result
    }

    /// The checkpoint writer keeps the dirty batch private across I/O.
    /// Restore it without allocating if a transient failure occurred before
    /// any write could reach the device.
    pub(super) fn commit_pending(
        mut self,
        admitted: &gate::Commit<'_>,
        pending: &Lock<PendingWrites>,
    ) -> FsResult<()> {
        {
            let mut pending = pending.lock();
            self.images = pending.images.take();
            self.count = core::mem::take(&mut pending.count);
        }
        let mut may_have_written = false;
        let result = self.commit_images(&mut may_have_written);
        if let Err(error) = result {
            let mut pending = pending.lock();
            pending.images = self.images.take();
            pending.count = self.count;
            if may_have_written || !matches!(error, FsError::NoMemory | FsError::Cancelled) {
                admitted.fail();
            }
        }
        result
    }

    fn commit_images(&mut self, may_have_written: &mut bool) -> FsResult<()> {
        if self.count == 0 {
            return Ok(());
        }
        let volume = self.volume;
        let block_bytes = volume.block_bytes;
        const PAGES: usize = crate::virtio_blk::READ_BATCH_PAGES;
        let mut descriptor = Allocation::new(block_bytes, 1)?;
        let mut pages = [const { None }; PAGES];
        let batch = (self.count + 3).min(PAGES);
        for page in &mut pages[..batch] {
            *page = Some(Allocation::new(block_bytes, 1)?);
        }
        let mut buffers: [&mut [u8]; PAGES] = core::array::from_fn(|_| &mut [][..]);
        for (buffer, page) in buffers.iter_mut().zip(pages[..batch].iter_mut()) {
            *buffer = page.as_mut().unwrap().as_mut_slice();
        }
        let mut entry = Owned::new(Committed {
            record: None,
            images: PendingWrites::default(),
            next: None,
        })?;
        let placement = volume.journal().unwrap();
        let runtime = volume.writable_runtime()?;
        let mut rolling = runtime
            .rolling
            .lock()
            .take()
            .expect("writer prepared the journal");
        let result = (|| {
            // Account retained images separately from the bounded pending
            // batch and the current plan. Always leave room for one maximum
            // sized transaction in the retained-image budget.
            let budget = rolling.capacity().max(32);
            while rolling.blocks + self.count > budget || !rolling.journal.can_append(self.count) {
                require(!rolling.is_empty())?;
                #[cfg(feature = "m23-tests")]
                crate::m23_tests::record_m42e_stat(0);
                let mut storage = JournalStorage {
                    volume,
                    placement,
                    sb: &self.superblock.as_slice()[SUPERBLOCK..2 * SUPERBLOCK],
                    not_submitted: false,
                };
                if let Err(error) = rolling.checkpoint(&mut storage, descriptor.as_mut_slice()) {
                    *may_have_written = rolling.failed();
                    return Err(error);
                }
            }
            if dword(self.superblock.as_slice(), SUPERBLOCK + 0x60) & RECOVER == 0 {
                // The log is still empty. This image is the current on-disk
                // superblock, before changing any counts in this transaction.
                // A successful flag write with an empty journal is safe to
                // retry; the eventual body flush makes the flag stable.
                let mut flag_written = false;
                if let Err(error) = volume.stage_recovery_flag(
                    self.superblock.as_mut_slice(),
                    true,
                    SuperblockBackup::Previous,
                    &mut flag_written,
                ) {
                    *may_have_written = flag_written;
                    return Err(error);
                }
            }
            if let Some(image) = self.images.as_deref_mut().and_then(|first| {
                let mut image = first;
                while image.block != volume.first {
                    image = image.next.as_deref_mut()?;
                }
                Some(image)
            }) {
                set_recovery(
                    &mut image.bytes.as_mut_slice()[SUPERBLOCK..2 * SUPERBLOCK],
                    true,
                );
            }
            #[cfg(feature = "m23-tests")]
            if crate::m23_tests::boot_case() == 27 {
                volume.disk.flush().map_err(disk_error)?;
                crate::m23_tests::cut_m24_marker(false);
            }
            #[cfg(feature = "m23-tests")]
            crate::m23_tests::fs007_pause(crate::m23_tests::Fs007Phase::Journal);
            let mut storage = JournalStorage {
                volume,
                placement,
                sb: &self.superblock.as_slice()[SUPERBLOCK..2 * SUPERBLOCK],
                not_submitted: false,
            };
            let result = rolling
                .journal
                .append(
                    &mut storage,
                    descriptor.as_mut_slice(),
                    &mut buffers[..batch],
                    Updates {
                        next: self.images.as_deref(),
                        remaining: self.count,
                    },
                )
                .map_err(journal_error);
            *may_have_written = rolling.failed();
            let published = result?;
            #[cfg(feature = "m23-tests")]
            if published.wrapped() {
                crate::m23_tests::record_m42e_stat(1);
            }
            entry.record = Some(published);
            entry.images.images = self.images.take();
            entry.images.count = self.count;
            entry.next = rolling.committed.take();
            rolling.committed = Some(entry);
            rolling.blocks += self.count;
            runtime.orphans.schedule();
            Ok(())
        })();
        *runtime.rolling.lock() = Some(rolling);
        result
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        while let Some(mut image) = self.images.take() {
            self.images = image.next.take();
        }
    }
}

pub(super) fn bit(bytes: &[u8], index: u32) -> bool {
    bytes[index as usize / 8] & (1 << (index % 8)) != 0
}

pub(super) fn set_bit(bytes: &mut [u8], index: u32, value: bool) {
    let byte = &mut bytes[index as usize / 8];
    let mask = 1 << (index % 8);
    if value {
        *byte |= mask;
    } else {
        *byte &= !mask;
    }
}
