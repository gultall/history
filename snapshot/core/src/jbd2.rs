//! Internal JBD2 v2 journal with CRC32C v3 tags.
//! The filesystem owns the journal mapping, exclusion, and ext4 recovery flag.

use crate::crc32c::crc32c;

const MAGIC: u32 = 0xc03b_3998;
const DESCRIPTOR: u32 = 1;
const COMMIT: u32 = 2;
const SUPERBLOCK_V2: u32 = 4;
const REVOKE: u32 = 5;
const CSUM_V3: u32 = 0x10;
const OPTIONAL_INCOMPAT: u32 = 0x01 | 0x02; // REVOKE and 64BIT.
const ESCAPE: u32 = 1;
const SAME_UUID: u32 = 2;
const LAST_TAG: u32 = 8;
const HEADER_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const UUID_BYTES: usize = 16;
const TAIL_BYTES: usize = 4;
const SECTOR_BYTES: usize = 512;
const SUPERBLOCK_BYTES: usize = 1024;
const SUPERBLOCK_CHECKSUM: usize = 252;
const COMMIT_CHECKSUM: usize = 16;

/// Offending journal sequence and logical journal block reported when
/// validation or replay encounters a corrupt or unsupported record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    pub sequence: u32,
    pub block: u32,
}

/// Journal error paired with the offending sequence and logical block when known.
pub type DetailError<E> = (Error<E>, Option<Fault>);

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Io(E),
    Corrupt,
    Unsupported,
    Capacity,
    RecoveryRequired,
}

/// Journal block addresses are logical offsets into the pinned journal inode.
/// `is_home` checks that a physical destination is within the filesystem and
/// cannot overwrite the journal mapping or its contents. A successful flush
/// makes preceding successful writes stable.
pub trait Storage {
    type Error;
    fn is_home(&self, block: u32) -> bool;
    /// Protect filesystem metadata that is needed to find the journal on reboot.
    fn validate_home(&mut self, block: u32, bytes: &[u8]) -> Result<bool, Self::Error>;
    fn read_log(&mut self, logical: u32, dst: &mut [u8]) -> Result<(), Self::Error>;
    fn write_log(&mut self, logical: u32, src: &[u8]) -> Result<(), Self::Error>;
    /// Submit consecutive blocks without crossing the end of the journal.
    fn write_log_batch(&mut self, logical: u32, blocks: &[&mut [u8]]) -> Result<(), Self::Error> {
        for (index, block) in blocks.iter().enumerate() {
            self.write_log(logical + index as u32, block)?;
        }
        Ok(())
    }

    /// True after a failed write that did not submit any part of that
    /// request. Implementations that cannot prove this leave the default.
    fn write_not_submitted(&self) -> bool {
        false
    }

    fn write_home(&mut self, physical: u32, src: &[u8]) -> Result<(), Self::Error>;
    fn flush(&mut self) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy)]
pub struct Update<'a> {
    pub block: u32,
    pub bytes: &'a [u8],
}

pub struct Journal {
    block_bytes: usize,
    uuid: [u8; UUID_BYTES],
    seed: u32,
    incompat: u32,
    first: u32,
    end: u32,
    sequence: u32,
    start: u32,
    head: Cursor,
    failed: bool,
}

impl Journal {
    /// Write a clean, single-user CRC32C v3 journal superblock.
    pub fn initialize(block: &mut [u8; 4096], length: u32, uuid: [u8; 16]) {
        block.fill(0);
        for (offset, value) in [
            (0, MAGIC),
            (4, SUPERBLOCK_V2),
            (12, 4096),
            (16, length),
            (20, 1),
            (24, 1),
            (40, CSUM_V3),
            (64, 1),
        ] {
            put32(block, offset, value);
        }
        block[48..64].copy_from_slice(&uuid);
        block[80] = 4;
        put_checksum(
            u32::MAX,
            &mut block[..SUPERBLOCK_BYTES],
            SUPERBLOCK_CHECKSUM,
        );
    }

    /// Enable checksum v3 in a clean, single-user journal currently using
    /// no checksum feature. Preserve its geometry and sequence.
    /// The caller owns the journal exclusively and must persist the changed
    /// superblock before publishing any records in the new format.
    pub fn enable_checksums_on_clean<E>(
        block: &mut [u8],
        inode_blocks: u32,
        uuid: [u8; UUID_BYTES],
    ) -> Result<(), Error<E>> {
        if !matches!(block.len(), 1024 | 2048 | 4096)
            || be32(block, 0) != MAGIC
            || be32(block, 4) != SUPERBLOCK_V2
            || be32(block, 12) as usize != block.len()
            || be32(block, 16) != inode_blocks
            || be32(block, 20) == 0
            || inode_blocks.saturating_sub(be32(block, 20)) < 4
            || uuid != block[48..64]
        {
            return Err(Error::Corrupt);
        }
        if be32(block, 28) != 0 {
            return Err(Error::RecoveryRequired);
        }
        let incompat = be32(block, 40);
        if be32(block, 32) != 0
            || be32(block, 36) != 0
            || incompat & !OPTIONAL_INCOMPAT != 0
            || be32(block, 44) != 0
            || be32(block, 64) != 1
            || be32(block, 68) != 0
            || block[80] != 0
        {
            return Err(Error::Unsupported);
        }
        put32(block, 40, incompat | CSUM_V3);
        block[80] = 4;
        put_checksum(
            u32::MAX,
            &mut block[..SUPERBLOCK_BYTES],
            SUPERBLOCK_CHECKSUM,
        );
        Ok(())
    }

    /// Parse a full journal superblock read from journal offset zero and check
    /// its declared length against the verified journal inode.
    pub fn open<E>(
        block: &[u8],
        inode_blocks: u32,
        uuid: [u8; UUID_BYTES],
    ) -> Result<Self, Error<E>> {
        if !matches!(block.len(), 1024 | 2048 | 4096)
            || be32(block, 0) != MAGIC
            || be32(block, 4) != SUPERBLOCK_V2
            || be32(block, 12) as usize != block.len()
        {
            return Err(Error::Corrupt);
        }
        let incompat = be32(block, 40);
        if be32(block, 36) != 0
            || incompat & !OPTIONAL_INCOMPAT != CSUM_V3
            || be32(block, 44) != 0
            || be32(block, 64) != 1
            || be32(block, 68) != 0
            || block[80] != 4
        {
            return Err(Error::Unsupported);
        }
        if be32(block, 32) != 0
            || uuid != block[48..64]
            || !checksum_matches(u32::MAX, &block[..SUPERBLOCK_BYTES], SUPERBLOCK_CHECKSUM)
        {
            return Err(Error::Corrupt);
        }
        let first = be32(block, 20);
        let end = be32(block, 16);
        let start = be32(block, 28);
        if first == 0 || end != inode_blocks || end.saturating_sub(first) < 4 {
            return Err(Error::Corrupt);
        }
        if start != 0 && !(first..end).contains(&start) {
            return Err(Error::Corrupt);
        }
        Ok(Self {
            block_bytes: block.len(),
            uuid,
            seed: crc32c(u32::MAX, &uuid),
            incompat,
            first,
            end,
            sequence: be32(block, 24),
            start,
            head: Cursor {
                block: first,
                sequence: be32(block, 24),
            },
            failed: false,
        })
    }

    pub fn needs_replay(&self) -> bool {
        self.start != 0
    }

    /// One descriptor, its payload blocks, a commit, and an end marker must fit.
    pub fn capacity(&self) -> usize {
        let tags = (self.block_bytes - HEADER_BYTES - UUID_BYTES - TAIL_BYTES) / TAG_BYTES;
        tags.min((self.end - self.first - 3) as usize)
    }

    /// Whether an indeterminate write or flush fenced the live cursor.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Whether a transaction and the new stopping block fit without retiring
    /// any currently published record. The live head is established by append.
    pub fn can_append(&self, count: usize) -> bool {
        let free = if !self.needs_replay() {
            self.end - self.first
        } else if self.start > self.head.block {
            self.start - self.head.block
        } else {
            (self.end - self.head.block) + (self.start - self.first)
        };
        !self.failed && count <= self.capacity() && count + 3 <= free as usize
    }

    /// Publish immutable full-block updates. The owner must stage the ext4
    /// recovery flag before the body flush and keep it set while the log is
    /// live. Only a journal opened clean or advanced by this writer can append.
    /// The descriptor and each submission buffer must be one journal block.
    pub fn append<'a, S: Storage>(
        &mut self,
        disk: &mut S,
        descriptor: &mut [u8],
        buffers: &mut [&mut [u8]],
        updates: impl ExactSizeIterator<Item = Update<'a>> + Clone,
    ) -> Result<Published, Error<S::Error>> {
        if self.failed || (self.needs_replay() && self.sequence == self.head.sequence) {
            return Err(Error::RecoveryRequired);
        }
        let count = updates.len();
        if count == 0
            || !self.can_append(count)
            || buffers.is_empty()
            || descriptor.len() != self.block_bytes
            || buffers
                .iter()
                .any(|buffer| buffer.len() != self.block_bytes)
        {
            return Err(Error::Capacity);
        }
        self.validate_updates(disk, updates.clone())?;
        let cursor = self.head;
        header(descriptor, DESCRIPTOR, cursor.sequence);
        for (index, update) in updates.clone().enumerate() {
            self.encode_tag(descriptor, update, cursor.sequence, index, count);
        }
        put_checksum(self.seed, descriptor, self.block_bytes - TAIL_BYTES);
        let mut updates = updates;
        let live = self.needs_replay();
        self.failed = true;
        if live {
            // Phase 1: write payloads, zeroed commit slot, and zeroed next
            // stopping block while cursor.block remains all zeros on media.
            let total = count + 2;
            let mut written = 0;
            while written < total {
                let position = self.advance(cursor.block, 1 + written as u32);
                let batch = (total - written)
                    .min(buffers.len())
                    .min((self.end - position) as usize);
                for block in &mut buffers[..batch] {
                    if let Some(update) = updates.next() {
                        Self::copy_payload(block, update.bytes);
                    } else {
                        block.fill(0);
                    }
                }
                if let Err(error) = disk.write_log_batch(position, &buffers[..batch]) {
                    self.failed = written != 0 || !disk.write_not_submitted();
                    return Err(Error::Io(error));
                }
                written += batch;
            }
            disk.flush().map_err(Error::Io)?;
            // Phase 2: commit slot and stopping block are now durably zeroed,
            // so publishing the descriptor cannot pair with stale reused bytes.
            disk.write_log(cursor.block, descriptor)
                .map_err(Error::Io)?;
            disk.flush().map_err(Error::Io)?;
        } else {
            // Journal start is still zero on disk, so none of these blocks are
            // reachable until set_start publishes the ring after commit flush.
            let total = count + 3;
            let mut written = 0;
            while written < total {
                let position = self.advance(cursor.block, written as u32);
                let batch = (total - written)
                    .min(buffers.len())
                    .min((self.end - position) as usize);
                for (offset, block) in buffers[..batch].iter_mut().enumerate() {
                    if written + offset == 0 {
                        block.copy_from_slice(descriptor);
                    } else if let Some(update) = updates.next() {
                        Self::copy_payload(block, update.bytes);
                    } else {
                        block.fill(0);
                    }
                }
                if let Err(error) = disk.write_log_batch(position, &buffers[..batch]) {
                    self.failed = written != 0 || !disk.write_not_submitted();
                    return Err(Error::Io(error));
                }
                written += batch;
            }
            disk.flush().map_err(Error::Io)?;
        }

        let commit_block = self.advance(cursor.block, count as u32 + 1);
        header(descriptor, COMMIT, cursor.sequence);
        put_checksum(self.seed, descriptor, COMMIT_CHECKSUM);
        disk.write_log(commit_block, descriptor)
            .map_err(Error::Io)?;
        disk.flush().map_err(Error::Io)?;
        if !live {
            self.set_start(disk, descriptor, cursor.block, cursor.sequence)?;
        }
        let next = self.next_transaction(cursor, count as u32 + 2);
        self.head = next;
        self.failed = false;
        Ok(Published { cursor, next })
    }

    /// Checkpoint the oldest publication using the same immutable images that
    /// were appended. The owner retains the receipt and images until success.
    /// A failed write or flush fences the journal and leaves recovery in charge.
    pub fn retire<'a, S: Storage>(
        &mut self,
        disk: &mut S,
        scratch: &mut [u8],
        record: &Published,
        updates: impl Iterator<Item = Update<'a>>,
    ) -> Result<(), Error<S::Error>> {
        if self.failed
            || self.start != record.cursor.block
            || self.sequence != record.cursor.sequence
        {
            return Err(Error::RecoveryRequired);
        }
        if scratch.len() != self.block_bytes {
            return Err(Error::Capacity);
        }
        self.failed = true;
        for (index, update) in updates.enumerate() {
            if let Err(error) = disk.write_home(update.block, update.bytes) {
                self.failed = index != 0 || !disk.write_not_submitted();
                return Err(Error::Io(error));
            }
        }
        disk.flush().map_err(Error::Io)?;
        let start = if record.next.block == self.head.block {
            0
        } else {
            record.next.block
        };
        self.set_start(disk, scratch, start, record.next.sequence)?;
        self.failed = false;
        Ok(())
    }

    /// The owner must submit the ext4 recovery flag before calling this method,
    /// with the flag already stable or covered by the first Storage flush.
    /// Updates to the ext4 superblock must preserve the flag until this call or
    /// replay succeeds. The owner must exclude concurrent home readers from
    /// observing partial checkpoint writes.
    ///
    /// Successful publication of the journal start makes the transaction
    /// durable. The call returns success after the home blocks are stable and
    /// the log is empty. On an I/O error, the owner must stop using the mount.
    pub fn commit<S: Storage>(
        &mut self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
        updates: &[Update<'_>],
    ) -> Result<(), Error<S::Error>> {
        self.commit_iter(disk, descriptor, scratch, updates.iter().copied())
    }

    /// Accept a stable traversal of fallibly staged blocks. Every clone must
    /// enumerate the same immutable images and satisfy the commit preconditions.
    pub fn commit_iter<'a, S: Storage>(
        &mut self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
        updates: impl ExactSizeIterator<Item = Update<'a>> + Clone,
    ) -> Result<(), Error<S::Error>> {
        self.workspace(descriptor, scratch)?;
        if self.failed || self.needs_replay() {
            return Err(Error::RecoveryRequired);
        }
        let count = updates.len();
        if count > self.capacity() {
            return Err(Error::Capacity);
        }
        self.validate_updates(disk, updates.clone())?;
        if count == 0 {
            return Ok(());
        }
        self.failed = true;

        header(descriptor, DESCRIPTOR, self.sequence);
        for (index, update) in updates.clone().enumerate() {
            self.encode_tag(descriptor, update, self.sequence, index, count);
            Self::copy_payload(scratch, update.bytes);
            disk.write_log(self.first + 1 + index as u32, scratch)
                .map_err(Error::Io)?;
        }
        let checksum_offset = self.block_bytes - TAIL_BYTES;
        put_checksum(self.seed, descriptor, checksum_offset);
        disk.write_log(self.first, descriptor).map_err(Error::Io)?;
        let commit_block = self.first + 1 + count as u32;
        scratch.fill(0);
        disk.write_log(commit_block + 1, scratch)
            .map_err(Error::Io)?;

        // None of these blocks are reachable while the journal start is zero.
        // Make the whole transaction stable before publishing its start.
        header(scratch, COMMIT, self.sequence);
        put_checksum(self.seed, scratch, COMMIT_CHECKSUM);
        disk.write_log(commit_block, scratch).map_err(Error::Io)?;
        disk.flush().map_err(Error::Io)?;
        self.set_start(disk, scratch, self.first, self.sequence)?;

        for update in updates {
            disk.write_home(update.block, update.bytes)
                .map_err(Error::Io)?;
        }
        self.checkpoint(disk, scratch)
    }

    fn validate_updates<'a, S: Storage>(
        &self,
        disk: &mut S,
        updates: impl Iterator<Item = Update<'a>> + Clone,
    ) -> Result<(), Error<S::Error>> {
        for (index, update) in updates.clone().enumerate() {
            if update.bytes.len() != self.block_bytes
                || !disk.is_home(update.block)
                || updates
                    .clone()
                    .take(index)
                    .any(|other| other.block == update.block)
            {
                return Err(Error::Corrupt);
            }
        }
        for update in updates.clone() {
            if !disk
                .validate_home(update.block, update.bytes)
                .map_err(Error::Io)?
            {
                return Err(Error::Corrupt);
            }
        }
        Ok(())
    }

    fn encode_tag(
        &self,
        descriptor: &mut [u8],
        update: Update<'_>,
        sequence: u32,
        index: usize,
        count: usize,
    ) {
        let escape = be32(update.bytes, 0) == MAGIC;
        let mut flags = u32::from(escape) * ESCAPE;
        if index != 0 {
            flags |= SAME_UUID;
        }
        if index + 1 == count {
            flags |= LAST_TAG;
        }
        let offset = tag_offset(index);
        let checksum = if escape {
            crc32c(self.data_checksum(sequence, &[0; 4]), &update.bytes[4..])
        } else {
            self.data_checksum(sequence, update.bytes)
        };
        put32(descriptor, offset, update.block);
        put32(descriptor, offset + 4, flags);
        put32(descriptor, offset + 12, checksum);
        if index == 0 {
            descriptor[offset + TAG_BYTES..offset + TAG_BYTES + UUID_BYTES]
                .copy_from_slice(&self.uuid);
        }
    }

    fn copy_payload(dst: &mut [u8], src: &[u8]) {
        dst.copy_from_slice(src);
        if be32(dst, 0) == MAGIC {
            dst[..4].fill(0);
        }
    }

    /// Verify the committed prefix before writing any home block. Leave the
    /// original start published until all home blocks are stable, so repeating
    /// the same replay after interruption yields the same final images.
    pub fn replay<S: Storage>(
        &mut self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
    ) -> Result<bool, Error<S::Error>> {
        self.replay_detail(disk, descriptor, scratch)
            .map_err(|(error, _)| error)
    }

    /// Replay the committed prefix and preserve the offending sequence and
    /// logical journal block on validation or replay failure.
    pub fn replay_detail<S: Storage>(
        &mut self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
    ) -> Result<bool, DetailError<S::Error>> {
        let (blocks, next_sequence) = self.scan(disk, descriptor, scratch)?;
        if blocks == 0 {
            return Ok(false);
        }
        self.failed = true;
        let mut cursor = Cursor {
            block: self.start,
            sequence: self.sequence,
        };
        let mut remaining = blocks;
        while remaining != 0 {
            let count = self
                .scan_transaction(disk, descriptor, scratch, cursor, remaining, false)?
                .ok_or((
                    Error::Corrupt,
                    Some(Fault {
                        sequence: cursor.sequence,
                        block: cursor.block,
                    }),
                ))?;
            for index in 0..count {
                let tag = self
                    .tag::<S::Error>(descriptor, tag_offset(index), index == 0)
                    .map_err(|error| {
                        (
                            error,
                            Some(Fault {
                                sequence: cursor.sequence,
                                block: cursor.block,
                            }),
                        )
                    })?;
                let payload_block = self.advance(cursor.block, 1 + index as u32);
                self.read_payload(disk, scratch, cursor, index, &tag)
                    .map_err(|error| {
                        (
                            error,
                            Some(Fault {
                                sequence: cursor.sequence,
                                block: payload_block,
                            }),
                        )
                    })?;
                if !disk.validate_home(tag.target, scratch).map_err(|error| {
                    (
                        Error::Io(error),
                        Some(Fault {
                            sequence: cursor.sequence,
                            block: payload_block,
                        }),
                    )
                })? {
                    return Err((
                        Error::Corrupt,
                        Some(Fault {
                            sequence: cursor.sequence,
                            block: payload_block,
                        }),
                    ));
                }
                disk.write_home(tag.target, scratch).map_err(|error| {
                    (
                        Error::Io(error),
                        Some(Fault {
                            sequence: cursor.sequence,
                            block: payload_block,
                        }),
                    )
                })?;
            }
            let span = count as u32 + 2;
            remaining -= span;
            cursor = self.next_transaction(cursor, span);
        }
        disk.flush().map_err(|error| (Error::Io(error), None))?;
        self.set_start(disk, scratch, 0, next_sequence)
            .map_err(|error| (error, None))?;
        self.head = Cursor {
            block: self.first,
            sequence: next_sequence,
        };
        self.failed = false;
        Ok(true)
    }

    /// Validate the committed prefix and its stopping boundary using reads only.
    pub fn validate_replay<S: Storage>(
        &self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
    ) -> Result<bool, Error<S::Error>> {
        self.validate_replay_detail(disk, descriptor, scratch)
            .map_err(|(error, _)| error)
    }

    /// Read-only validation that reports the offending sequence and logical
    /// journal block when a record is corrupt or unsupported.
    pub fn validate_replay_detail<S: Storage>(
        &self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
    ) -> Result<bool, DetailError<S::Error>> {
        self.scan(disk, descriptor, scratch)
            .map(|(blocks, _)| blocks != 0)
    }

    fn scan<S: Storage>(
        &self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
    ) -> Result<(u32, u32), DetailError<S::Error>> {
        self.workspace(descriptor, scratch)
            .map_err(|error| (error, None))?;
        if self.failed {
            return Err((Error::RecoveryRequired, None));
        }
        if !self.needs_replay() {
            return Ok((0, self.sequence));
        }
        let mut cursor = Cursor {
            block: self.start,
            sequence: self.sequence,
        };
        let mut consumed = 0;
        let usable = self.end - self.first - 1;
        loop {
            let Some(count) = self.scan_transaction(
                disk,
                descriptor,
                scratch,
                cursor,
                usable - consumed,
                consumed != 0,
            )?
            else {
                return Ok((consumed, cursor.sequence));
            };
            let span = count as u32 + 2;
            consumed += span;
            cursor = self.next_transaction(cursor, span);
        }
    }

    fn scan_transaction<S: Storage>(
        &self,
        disk: &mut S,
        descriptor: &mut [u8],
        scratch: &mut [u8],
        cursor: Cursor,
        remaining: u32,
        allow_incomplete: bool,
    ) -> Result<Option<usize>, DetailError<S::Error>> {
        let at_desc = Some(Fault {
            sequence: cursor.sequence,
            block: cursor.block,
        });
        disk.read_log(cursor.block, descriptor)
            .map_err(|error| (Error::Io(error), at_desc))?;
        if be32(descriptor, 0) == MAGIC
            && be32(descriptor, 8) == cursor.sequence
            && matches!(be32(descriptor, 4), COMMIT | REVOKE)
        {
            return Err((Error::Unsupported, at_desc));
        }
        if !matches_header(descriptor, DESCRIPTOR, cursor.sequence)
            || !checksum_matches(self.seed, descriptor, self.block_bytes - TAIL_BYTES)
        {
            if allow_incomplete {
                // A missing or torn descriptor cannot name its commit slot.
                // Escaped payloads cannot look like JBD2 headers at block start.
                let limit = remaining.min(self.capacity() as u32 + 2);
                for offset in 1..limit {
                    let probe = self.advance(cursor.block, offset);
                    disk.read_log(probe, scratch).map_err(|error| {
                        (
                            Error::Io(error),
                            Some(Fault {
                                sequence: cursor.sequence,
                                block: probe,
                            }),
                        )
                    })?;
                    if matches_header(scratch, COMMIT, cursor.sequence) {
                        return Err((Error::Corrupt, at_desc));
                    }
                }
                if descriptor.iter().all(|&byte| byte == 0)
                    || self.is_valid_stale_header(descriptor, cursor.sequence)
                    || Self::is_torn_descriptor(descriptor, cursor.sequence)
                {
                    return Ok(None);
                }
            }
            return Err((Error::Corrupt, at_desc));
        }
        let mut count = 0;
        loop {
            if count == self.capacity() || count as u32 + 3 > remaining {
                return Err((Error::Corrupt, at_desc));
            }
            let tag = self
                .tag::<S::Error>(descriptor, tag_offset(count), count == 0)
                .map_err(|error| (error, at_desc))?;
            count += 1;
            if tag.flags & LAST_TAG != 0 {
                break;
            }
        }
        let commit_block = self.advance(cursor.block, count as u32 + 1);
        let at_commit = Some(Fault {
            sequence: cursor.sequence,
            block: commit_block,
        });
        disk.read_log(commit_block, scratch)
            .map_err(|error| (Error::Io(error), at_commit))?;
        if !matches_header(scratch, COMMIT, cursor.sequence) {
            if allow_incomplete
                && (scratch.iter().all(|&byte| byte == 0)
                    || self.is_valid_stale_header(scratch, cursor.sequence))
            {
                return Ok(None);
            }
            return Err((Error::Corrupt, at_commit));
        }
        if !checksum_matches(self.seed, scratch, COMMIT_CHECKSUM) {
            return Err((Error::Corrupt, at_commit));
        }
        for index in 0..count {
            let tag = self
                .tag::<S::Error>(descriptor, tag_offset(index), index == 0)
                .map_err(|error| (error, at_desc))?;
            if !disk.is_home(tag.target)
                || (0..index).any(|i| be32(descriptor, tag_offset(i)) == tag.target)
            {
                return Err((Error::Corrupt, at_desc));
            }
            let payload_block = self.advance(cursor.block, 1 + index as u32);
            let at_payload = Some(Fault {
                sequence: cursor.sequence,
                block: payload_block,
            });
            self.read_payload(disk, scratch, cursor, index, &tag)
                .map_err(|error| (error, at_payload))?;
            if !disk
                .validate_home(tag.target, scratch)
                .map_err(|error| (Error::Io(error), at_payload))?
            {
                return Err((Error::Corrupt, at_payload));
            }
        }
        Ok(Some(count))
    }

    fn is_valid_stale_header(&self, block: &[u8], expected: u32) -> bool {
        if be32(block, 0) != MAGIC {
            return false;
        }
        let kind = be32(block, 4);
        let seq = be32(block, 8);
        if !is_older_sequence(seq, expected) {
            return false;
        }
        match kind {
            DESCRIPTOR | REVOKE => {
                checksum_matches(self.seed, block, self.block_bytes - TAIL_BYTES)
            }
            COMMIT => checksum_matches(self.seed, block, COMMIT_CHECKSUM),
            _ => false,
        }
    }

    fn is_torn_descriptor(block: &[u8], expected: u32) -> bool {
        matches_header(block, DESCRIPTOR, expected)
            || block[..SECTOR_BYTES].iter().all(|&byte| byte == 0)
    }

    fn advance(&self, block: u32, distance: u32) -> u32 {
        let until_wrap = self.end - block;
        if distance < until_wrap {
            block + distance
        } else {
            self.first + (distance - until_wrap)
        }
    }

    fn next_transaction(&self, cursor: Cursor, span: u32) -> Cursor {
        Cursor {
            block: self.advance(cursor.block, span),
            sequence: cursor.sequence.wrapping_add(1),
        }
    }

    fn workspace<E>(&self, descriptor: &[u8], scratch: &[u8]) -> Result<(), Error<E>> {
        if descriptor.len() == self.block_bytes && scratch.len() == self.block_bytes {
            Ok(())
        } else {
            Err(Error::Capacity)
        }
    }

    fn data_checksum(&self, sequence: u32, bytes: &[u8]) -> u32 {
        crc32c(crc32c(self.seed, &sequence.to_be_bytes()), bytes)
    }

    fn read_payload<S: Storage>(
        &self,
        disk: &mut S,
        scratch: &mut [u8],
        cursor: Cursor,
        index: usize,
        tag: &Tag,
    ) -> Result<(), Error<S::Error>> {
        disk.read_log(self.advance(cursor.block, 1 + index as u32), scratch)
            .map_err(Error::Io)?;
        if self.data_checksum(cursor.sequence, scratch) != tag.checksum {
            return Err(Error::Corrupt);
        }
        if tag.flags & ESCAPE != 0 {
            if be32(scratch, 0) != 0 {
                return Err(Error::Corrupt);
            }
            put32(scratch, 0, MAGIC);
        }
        Ok(())
    }

    fn tag<E>(&self, descriptor: &[u8], offset: usize, first: bool) -> Result<Tag, Error<E>> {
        let flags = be32(descriptor, offset + 4);
        if flags & !(ESCAPE | SAME_UUID | LAST_TAG) != 0
            || (flags & SAME_UUID == 0) != first
            || be32(descriptor, offset + 8) != 0
        {
            return Err(Error::Unsupported);
        }
        let uuid_offset = offset + TAG_BYTES;
        if first {
            // e2fsprogs can leave the tag UUID empty for an internal journal.
            // The checked journal superblock binds the log to this volume.
            let uuid = &descriptor[uuid_offset..uuid_offset + UUID_BYTES];
            if uuid != self.uuid && uuid != [0; UUID_BYTES] {
                return Err(Error::Corrupt);
            }
        }
        Ok(Tag {
            target: be32(descriptor, offset),
            flags,
            checksum: be32(descriptor, offset + 12),
        })
    }

    fn checkpoint<S: Storage>(
        &mut self,
        disk: &mut S,
        scratch: &mut [u8],
    ) -> Result<(), Error<S::Error>> {
        disk.flush().map_err(Error::Io)?;
        self.set_start(disk, scratch, 0, self.sequence.wrapping_add(1))?;
        self.head = Cursor {
            block: self.first,
            sequence: self.sequence,
        };
        self.failed = false;
        Ok(())
    }

    fn set_start<S: Storage>(
        &mut self,
        disk: &mut S,
        scratch: &mut [u8],
        start: u32,
        sequence: u32,
    ) -> Result<(), Error<S::Error>> {
        disk.read_log(0, scratch).map_err(Error::Io)?;
        let current = Self::open::<S::Error>(scratch, self.end, self.uuid)?;
        if current.start != self.start
            || current.sequence != self.sequence
            || current.first != self.first
            || current.incompat != self.incompat
        {
            return Err(Error::Corrupt);
        }
        put32(scratch, 24, sequence);
        put32(scratch, 28, start);
        put_checksum(
            u32::MAX,
            &mut scratch[..SUPERBLOCK_BYTES],
            SUPERBLOCK_CHECKSUM,
        );
        disk.write_log(0, scratch).map_err(Error::Io)?;
        disk.flush().map_err(Error::Io)?;
        self.start = start;
        self.sequence = sequence;
        Ok(())
    }
}

/// An immutable transaction's occupied interval and sequence. The owner
/// retains it with the exact published block images until checkpoint.
pub struct Published {
    cursor: Cursor,
    next: Cursor,
}

impl Published {
    /// True when this transaction's span crossed the end of the journal ring.
    pub fn wrapped(&self) -> bool {
        self.next.block < self.cursor.block
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    block: u32,
    sequence: u32,
}

struct Tag {
    target: u32,
    flags: u32,
    checksum: u32,
}

fn tag_offset(index: usize) -> usize {
    HEADER_BYTES + index * TAG_BYTES + if index == 0 { 0 } else { UUID_BYTES }
}

fn is_older_sequence(candidate: u32, expected: u32) -> bool {
    let diff = expected.wrapping_sub(candidate);
    diff != 0 && diff < 0x8000_0000
}

fn matches_header(block: &[u8], kind: u32, sequence: u32) -> bool {
    be32(block, 0) == MAGIC && be32(block, 4) == kind && be32(block, 8) == sequence
}

fn header(block: &mut [u8], kind: u32, sequence: u32) {
    block.fill(0);
    put32(block, 0, MAGIC);
    put32(block, 4, kind);
    put32(block, 8, sequence);
}

fn checksum_matches(seed: u32, block: &[u8], offset: usize) -> bool {
    let crc = crc32c(crc32c(seed, &block[..offset]), &[0; 4]);
    crc32c(crc, &block[offset + 4..]) == be32(block, offset)
}

fn put_checksum(seed: u32, block: &mut [u8], offset: usize) {
    put32(block, offset, 0);
    put32(block, offset, crc32c(seed, block));
}

fn be32(block: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(block[offset..offset + 4].try_into().unwrap())
}

fn put32(block: &mut [u8], offset: usize, value: u32) {
    block[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK_BYTES: usize = 1024;
    const LOG_BLOCKS: usize = 12;
    const HOME_BLOCKS: usize = 3;
    const UUID: [u8; 16] = [0x91; 16];
    type Block = [u8; BLOCK_BYTES];

    #[test]
    fn enable_checksums_preserves_clean_journal_sequence() {
        let mut block = [0; 4096];
        Journal::initialize(&mut block, LOG_BLOCKS as u32, UUID);
        put32(&mut block, 40, OPTIONAL_INCOMPAT);
        put32(&mut block, 24, 37);
        block[80] = 0;

        let mut dirty = block;
        put32(&mut dirty, 28, 1);
        let before = dirty;
        assert!(matches!(
            Journal::enable_checksums_on_clean::<()>(&mut dirty, LOG_BLOCKS as u32, UUID),
            Err(Error::RecoveryRequired)
        ));
        assert!(dirty == before);

        Journal::enable_checksums_on_clean::<()>(&mut block, LOG_BLOCKS as u32, UUID).unwrap();
        let journal = Journal::open::<()>(&block, LOG_BLOCKS as u32, UUID).unwrap();
        assert_eq!(journal.sequence, 37);
        assert_eq!(journal.incompat, OPTIONAL_INCOMPAT | CSUM_V3);
        assert!(!journal.needs_replay());
    }

    #[derive(Clone, PartialEq, Eq)]
    struct Image {
        log: [Block; LOG_BLOCKS],
        home: [Block; HOME_BLOCKS],
    }

    impl Image {
        fn clean() -> Self {
            let mut image = Self {
                log: [[0; BLOCK_BYTES]; LOG_BLOCKS],
                home: [[0x5a; BLOCK_BYTES]; HOME_BLOCKS],
            };
            let sb = &mut image.log[0];
            header(sb, SUPERBLOCK_V2, 0);
            put32(sb, 12, BLOCK_BYTES as u32);
            put32(sb, 16, LOG_BLOCKS as u32);
            put32(sb, 20, 1);
            put32(sb, 24, u32::MAX);
            put32(sb, 40, CSUM_V3);
            sb[48..64].copy_from_slice(&UUID);
            put32(sb, 64, 1);
            sb[80] = 4;
            put_checksum(u32::MAX, sb, SUPERBLOCK_CHECKSUM);
            image
        }

        fn journal(&self) -> Journal {
            Journal::open::<()>(&self.log[0], LOG_BLOCKS as u32, UUID).unwrap()
        }
    }

    struct Device {
        live: Image,
        stable: Image,
        stop_after: usize,
        operations: usize,
        mutations: usize,
        write_through: bool,
    }

    impl Device {
        fn new(stable: Image, stop_after: usize) -> Self {
            Self {
                live: stable.clone(),
                stable,
                stop_after,
                operations: 0,
                mutations: 0,
                write_through: false,
            }
        }

        // Report failure after the operation. This includes ambiguous flush
        // completion, where completion was lost after the writes reached disk.
        fn complete(&mut self) -> Result<(), ()> {
            self.operations += 1;
            if self.operations == self.stop_after {
                Err(())
            } else {
                Ok(())
            }
        }
    }

    impl Storage for Device {
        type Error = ();

        fn is_home(&self, block: u32) -> bool {
            block < HOME_BLOCKS as u32
        }

        fn validate_home(&mut self, _: u32, _: &[u8]) -> Result<bool, ()> {
            Ok(true)
        }

        fn read_log(&mut self, logical: u32, dst: &mut [u8]) -> Result<(), ()> {
            dst.copy_from_slice(&self.live.log[logical as usize]);
            self.complete()
        }

        fn write_log(&mut self, logical: u32, src: &[u8]) -> Result<(), ()> {
            self.mutations += 1;
            self.live.log[logical as usize].copy_from_slice(src);
            if self.write_through {
                self.stable.log[logical as usize].copy_from_slice(src);
            }
            self.complete()
        }

        fn write_home(&mut self, physical: u32, src: &[u8]) -> Result<(), ()> {
            self.mutations += 1;
            self.live.home[physical as usize].copy_from_slice(src);
            if self.write_through {
                self.stable.home[physical as usize].copy_from_slice(src);
            }
            self.complete()
        }

        fn flush(&mut self) -> Result<(), ()> {
            self.mutations += 1;
            self.stable = self.live.clone();
            self.complete()
        }
    }

    fn commit(disk: &mut Device) -> Result<(), Error<()>> {
        let mut descriptor = [0; BLOCK_BYTES];
        let mut scratch = [0; BLOCK_BYTES];
        let mut first = [0xec; BLOCK_BYTES];
        put32(&mut first, 0, MAGIC);
        let second = [0x85; BLOCK_BYTES];
        disk.stable.journal().commit(
            disk,
            &mut descriptor,
            &mut scratch,
            &[
                Update {
                    block: 0,
                    bytes: &first,
                },
                Update {
                    block: 2,
                    bytes: &second,
                },
            ],
        )
    }

    fn replay(disk: &mut Device) -> Result<bool, Error<()>> {
        let mut descriptor = [0; BLOCK_BYTES];
        let mut scratch = [0; BLOCK_BYTES];
        disk.stable
            .journal()
            .replay(disk, &mut descriptor, &mut scratch)
    }

    fn inspect(disk: &mut Device) -> Result<bool, Error<()>> {
        let mut descriptor = [0; BLOCK_BYTES];
        let mut scratch = [0; BLOCK_BYTES];
        disk.stable
            .journal()
            .validate_replay(disk, &mut descriptor, &mut scratch)
    }

    fn append_pair(
        journal: &mut Journal,
        disk: &mut Device,
        value: &Block,
    ) -> Result<Published, Error<()>> {
        let mut blocks = [[0; BLOCK_BYTES]; 5];
        let [a, b, c, d, e] = &mut blocks;
        journal.append(
            disk,
            &mut [0; BLOCK_BYTES],
            &mut [a, b, c, d, e],
            [
                Update {
                    block: 0,
                    bytes: value,
                },
                Update {
                    block: 2,
                    bytes: value,
                },
            ]
            .into_iter(),
        )
    }

    #[test]
    fn rolling_commit_wraps_and_replays_newest_image_after_interruption() {
        let clean = Image::clean();
        let mut disk = Device::new(clean.clone(), usize::MAX);
        let mut journal = clean.journal();
        let old = [1; BLOCK_BYTES];
        let first = append_pair(&mut journal, &mut disk, &old).unwrap();
        journal
            .retire(
                &mut disk,
                &mut [0; BLOCK_BYTES],
                &first,
                [
                    Update {
                        block: 0,
                        bytes: &old,
                    },
                    Update {
                        block: 2,
                        bytes: &old,
                    },
                ]
                .into_iter(),
            )
            .unwrap();
        let middle = [2; BLOCK_BYTES];
        let first_pending = append_pair(&mut journal, &mut disk, &middle).unwrap();
        let before_wrap = disk.stable.clone();
        let new = [3; BLOCK_BYTES];
        disk.operations = 0;
        let last = append_pair(&mut journal, &mut disk, &new).unwrap();
        assert_eq!(first_pending.cursor.sequence, 0);
        assert!(last.next.block < last.cursor.block);
        assert!(!journal.can_append(1));
        assert_eq!(disk.stable.home[0], old);

        let published = disk.stable.clone();
        let mut recovered = Device::new(published.clone(), usize::MAX);
        assert!(inspect(&mut recovered).unwrap());
        assert_eq!(recovered.mutations, 0);
        assert!(recovered.live == published);
        recovered.operations = 0;
        assert!(replay(&mut recovered).unwrap());
        assert_eq!(recovered.stable.home[0], new);
        assert_eq!(recovered.stable.home[2], new);
        assert_eq!(recovered.stable.journal().sequence, 2);

        for step in 1..=recovered.operations {
            let mut interruption = Device::new(published.clone(), step);
            interruption.write_through = true;
            assert_eq!(replay(&mut interruption), Err(Error::Io(())));
            let mut retry = Device::new(interruption.stable, usize::MAX);
            replay(&mut retry).unwrap();
            assert_eq!(retry.stable.home[0], new);
            assert_eq!(retry.stable.home[2], new);
        }

        // Keep the durable descriptor and payloads for the final transaction
        // but drop its commit record, emulating loss before publication.
        let mut incomplete = published.clone();
        incomplete.log[1].fill(0);
        let mut recovery = Device::new(incomplete, usize::MAX);
        assert!(replay(&mut recovery).unwrap());
        assert_eq!(recovery.stable.home[0], middle);

        let mut damaged = published;
        damaged.log[10][255] ^= 1;
        let mut recovery = Device::new(damaged, usize::MAX);
        assert_eq!(replay(&mut recovery), Err(Error::Corrupt));
        assert_eq!(recovery.mutations, 0);
        assert_eq!(recovery.stable.home, before_wrap.home);
    }

    #[test]
    fn interrupted_commit_and_replay() {
        for write_through in [false, true] {
            check_interrupted_commit_and_replay(write_through);
        }
    }

    fn check_interrupted_commit_and_replay(write_through: bool) {
        let clean = Image::clean();
        let mut finished = Device::new(clean.clone(), usize::MAX);
        commit(&mut finished).unwrap();
        let final_home = &finished.stable.home;
        assert_eq!(be32(&final_home[0], 0), MAGIC);
        assert_eq!(final_home[1], clean.home[1]);
        assert_eq!(final_home[2], [0x85; BLOCK_BYTES]);
        assert_eq!(finished.stable.journal().sequence, 0);

        let mut observed_pending = false;
        for phase in 1..=finished.operations {
            let mut interrupted = Device::new(clean.clone(), phase);
            interrupted.write_through = write_through;
            assert_eq!(commit(&mut interrupted), Err(Error::Io(())));
            let mut recovered = Device::new(interrupted.stable.clone(), usize::MAX);
            let pending = inspect(&mut recovered).unwrap();
            assert_eq!(
                recovered.mutations, 0,
                "inspection must issue no writes or flushes"
            );
            assert!(recovered.live == interrupted.stable);
            recovered.operations = 0;
            assert_eq!(replay(&mut recovered).unwrap(), pending);
            if pending {
                observed_pending = true;
                assert!(recovered.stable.home == *final_home);
                for step in 1..=recovered.operations {
                    let mut interrupted_replay = Device::new(interrupted.stable.clone(), step);
                    interrupted_replay.write_through = write_through;
                    assert_eq!(replay(&mut interrupted_replay), Err(Error::Io(())));
                    let mut retry = Device::new(interrupted_replay.stable, usize::MAX);
                    replay(&mut retry).unwrap();
                    assert!(retry.stable.home == *final_home);
                    assert!(!retry.stable.journal().needs_replay());
                }
            } else {
                assert!(
                    recovered.stable.home == clean.home || recovered.stable.home == *final_home
                );
            }
            assert!(!recovered.stable.journal().needs_replay());
        }
        assert!(observed_pending);
    }

    #[test]
    fn corrupt_published_payload_refuses_replay_before_home_writes() {
        let mut completed = Device::new(Image::clean(), usize::MAX);
        commit(&mut completed).unwrap();
        let clean = Image::clean();
        let mut pending = (1..=completed.operations)
            .find_map(|phase| {
                let mut interrupted = Device::new(clean.clone(), phase);
                assert_eq!(commit(&mut interrupted), Err(Error::Io(())));
                interrupted
                    .stable
                    .journal()
                    .needs_replay()
                    .then_some(interrupted.stable)
            })
            .unwrap();
        pending.log[3][29] ^= 1;
        let mut recovery = Device::new(pending.clone(), usize::MAX);
        assert_eq!(inspect(&mut recovery), Err(Error::Corrupt));
        assert_eq!(recovery.mutations, 0);
        assert_eq!(replay(&mut recovery), Err(Error::Corrupt));
        assert!(recovery.live == pending);
    }

    #[test]
    fn rolling_append_and_retire_cuts_and_unsupported_records() {
        for write_through in [false, true] {
            let clean = Image::clean();
            let old = [1; BLOCK_BYTES];
            let new = [2; BLOCK_BYTES];
            let run = |disk: &mut Device| -> Result<(), Error<()>> {
                let mut journal = disk.stable.journal();
                let first = append_pair(&mut journal, disk, &old)?;
                let second = append_pair(&mut journal, disk, &new)?;
                journal.retire(
                    disk,
                    &mut [0; BLOCK_BYTES],
                    &first,
                    [
                        Update {
                            block: 0,
                            bytes: &old,
                        },
                        Update {
                            block: 2,
                            bytes: &old,
                        },
                    ]
                    .into_iter(),
                )?;
                journal.retire(
                    disk,
                    &mut [0; BLOCK_BYTES],
                    &second,
                    [
                        Update {
                            block: 0,
                            bytes: &new,
                        },
                        Update {
                            block: 2,
                            bytes: &new,
                        },
                    ]
                    .into_iter(),
                )
            };
            let mut full = Device::new(clean.clone(), usize::MAX);
            run(&mut full).unwrap();
            assert_eq!(full.stable.home[0], new);
            assert_eq!(full.stable.home[2], new);

            for cut in 1..=full.operations {
                let mut interrupted = Device::new(clean.clone(), cut);
                interrupted.write_through = write_through;
                assert_eq!(run(&mut interrupted), Err(Error::Io(())));
                let mut recovered = Device::new(interrupted.stable.clone(), usize::MAX);
                let pending = inspect(&mut recovered).unwrap();
                assert_eq!(recovered.mutations, 0);
                assert_eq!(replay(&mut recovered).unwrap(), pending);
                assert!(
                    recovered.stable.home[0] == clean.home[0]
                        || recovered.stable.home[0] == old
                        || recovered.stable.home[0] == new
                );
                assert_eq!(recovered.stable.home[0], recovered.stable.home[2]);
            }
        }

        // Unsupported record type (commit-only transaction without descriptor)
        // must fail closed with Unsupported and zero writes.
        let clean = Image::clean();
        let mut disk = Device::new(clean.clone(), usize::MAX);
        let mut journal = clean.journal();
        let first = append_pair(&mut journal, &mut disk, &[4; BLOCK_BYTES]).unwrap();
        let mut unsupported = disk.stable.clone();
        let next_block = first.next.block as usize;
        header(
            &mut unsupported.log[next_block],
            COMMIT,
            first.next.sequence,
        );
        let mut recovery = Device::new(unsupported.clone(), usize::MAX);
        assert_eq!(inspect(&mut recovery), Err(Error::Unsupported));
        assert_eq!(recovery.mutations, 0);
        assert_eq!(replay(&mut recovery), Err(Error::Unsupported));
        assert!(recovery.live == unsupported);
    }

    #[test]
    fn interrupted_reuse_and_sector_cuts_recover_prior_committed_prefix() {
        // R42E-01 regression: retire two records leaving nonzero payload bytes
        // in the ring, wrap a committed pair, then interrupt a three-image
        // append across every operation, split batch size, and sector tear.
        for write_through in [false, true] {
            for split_buffers in [1usize, 5] {
                let clean = Image::clean();
                let mut disk = Device::new(clean.clone(), usize::MAX);
                let mut journal = clean.journal();
                let retired_a = [0x41; BLOCK_BYTES];
                let retired_b = [0x42; BLOCK_BYTES];
                for value in [&retired_a, &retired_b] {
                    let rec = append_pair(&mut journal, &mut disk, value).unwrap();
                    journal
                        .retire(
                            &mut disk,
                            &mut [0; BLOCK_BYTES],
                            &rec,
                            [
                                Update {
                                    block: 0,
                                    bytes: value,
                                },
                                Update {
                                    block: 2,
                                    bytes: value,
                                },
                            ]
                            .into_iter(),
                        )
                        .unwrap();
                }
                let committed_val = [0x63; BLOCK_BYTES];
                let pending = append_pair(&mut journal, &mut disk, &committed_val).unwrap();
                let base = disk.stable.clone();
                let base_head = journal.head;
                let base_start = journal.start;
                let base_seq = journal.sequence;

                let next_val = [0x77; BLOCK_BYTES];
                let run_third = |d: &mut Device| -> Result<Published, Error<()>> {
                    let mut j = d.stable.journal();
                    j.start = base_start;
                    j.sequence = base_seq;
                    j.head = base_head;
                    let mut blocks = [[0; BLOCK_BYTES]; 5];
                    let [a, b, c, dd, e] = &mut blocks;
                    let mut slice: [&mut [u8]; 5] = [a, b, c, dd, e];
                    j.append(
                        d,
                        &mut [0; BLOCK_BYTES],
                        &mut slice[..split_buffers],
                        [
                            Update {
                                block: 0,
                                bytes: &next_val,
                            },
                            Update {
                                block: 1,
                                bytes: &next_val,
                            },
                            Update {
                                block: 2,
                                bytes: &next_val,
                            },
                        ]
                        .into_iter(),
                    )
                };

                let mut full = Device::new(base.clone(), usize::MAX);
                let third = run_third(&mut full).unwrap();
                assert_eq!(third.cursor.sequence, pending.next.sequence);

                for cut in 1..=full.operations {
                    let mut interrupted = Device::new(base.clone(), cut);
                    interrupted.write_through = write_through;
                    assert_eq!(run_third(&mut interrupted).err(), Some(Error::Io(())));
                    let mut recovered = Device::new(interrupted.stable.clone(), usize::MAX);
                    assert!(
                        inspect(&mut recovered).unwrap(),
                        "inspect failed at cut={cut} write_through={write_through} split={split_buffers}"
                    );
                    assert_eq!(recovered.mutations, 0);
                    assert!(replay(&mut recovered).unwrap());
                    assert!(
                        recovered.stable.home[0] == committed_val
                            || recovered.stable.home[0] == next_val
                    );
                    assert_eq!(recovered.stable.home[0], recovered.stable.home[2]);
                }

                // Sector cuts of the descriptor block (512-byte sectors):
                // both sector-0-only and sector-1-only tears must recover the
                // prior committed prefix when no commit block was written.
                let desc_block = third.cursor.block as usize;
                let commit_block = journal.advance(third.cursor.block, 4) as usize;
                let mut pre_commit = full.stable.clone();
                pre_commit.log[commit_block].fill(0);
                for keep_sector in [0usize, 1] {
                    let mut torn = pre_commit.clone();
                    let clear_start = (1 - keep_sector) * SECTOR_BYTES;
                    torn.log[desc_block][clear_start..clear_start + SECTOR_BYTES].fill(0);
                    let mut recovery = Device::new(torn, usize::MAX);
                    assert!(inspect(&mut recovery).unwrap());
                    assert_eq!(recovery.mutations, 0);
                    assert!(replay(&mut recovery).unwrap());
                    assert_eq!(recovery.stable.home[0], committed_val);
                    assert_eq!(recovery.stable.home[2], committed_val);
                }
            }
        }
    }

    #[test]
    fn corrupted_commit_or_descriptor_header_fails_closed_without_mutation() {
        // R42E-02 regression: flipping a bit in a published commit's sequence
        // (e.g. changing sequence N to N-1), kind, magic, or checksum must
        // fail closed with Corrupt and zero mutations instead of discarding
        // the synced transaction as an incomplete tail.
        let clean = Image::clean();
        let mut disk = Device::new(clean.clone(), usize::MAX);
        let mut journal = clean.journal();
        let first_val = [0x11; BLOCK_BYTES];
        let second_val = [0x22; BLOCK_BYTES];
        let _first = append_pair(&mut journal, &mut disk, &first_val).unwrap();
        let second = append_pair(&mut journal, &mut disk, &second_val).unwrap();
        let published = disk.stable.clone();
        let desc_block = second.cursor.block as usize;
        let commit_block = journal.advance(second.cursor.block, 3) as usize;

        // 1. Bit flip in commit sequence (N -> N-1)
        let mut bad_seq = published.clone();
        put32(
            &mut bad_seq.log[commit_block],
            8,
            second.cursor.sequence.wrapping_sub(1),
        );
        let mut recovery = Device::new(bad_seq.clone(), usize::MAX);
        let err = recovery
            .stable
            .journal()
            .validate_replay_detail(&mut recovery, &mut [0; BLOCK_BYTES], &mut [0; BLOCK_BYTES])
            .unwrap_err();
        assert_eq!(
            err,
            (
                Error::Corrupt,
                Some(Fault {
                    sequence: second.cursor.sequence,
                    block: commit_block as u32,
                })
            )
        );
        assert_eq!(recovery.mutations, 0);
        assert_eq!(replay(&mut recovery), Err(Error::Corrupt));
        assert_eq!(recovery.mutations, 0);
        assert!(recovery.live == bad_seq);

        // 2. Bit flips in commit MAGIC, kind, and checksum
        for byte_index in [0usize, 7, COMMIT_CHECKSUM] {
            let mut damaged = published.clone();
            damaged.log[commit_block][byte_index] ^= 1;
            let mut recovery = Device::new(damaged.clone(), usize::MAX);
            assert_eq!(inspect(&mut recovery), Err(Error::Corrupt));
            assert_eq!(recovery.mutations, 0);
            assert_eq!(replay(&mut recovery), Err(Error::Corrupt));
            assert_eq!(recovery.mutations, 0);
            assert!(recovery.live == damaged);
        }

        // 3. Bit flips in descriptor MAGIC, kind, sequence, and checksum while commit is intact
        for byte_index in [0usize, 7, 11, BLOCK_BYTES - 1] {
            let mut damaged = published.clone();
            damaged.log[desc_block][byte_index] ^= 1;
            let mut recovery = Device::new(damaged.clone(), usize::MAX);
            assert_eq!(inspect(&mut recovery), Err(Error::Corrupt));
            assert_eq!(recovery.mutations, 0);
            assert_eq!(replay(&mut recovery), Err(Error::Corrupt));
            assert_eq!(recovery.mutations, 0);
            assert!(recovery.live == damaged);
        }

        // 4. Genuine stale commit block (valid CRC, older sequence) at an
        // uncommitted boundary IS accepted as an incomplete tail, whereas a
        // corrupted stale header (bad CRC) fails closed.
        let mut stale_tail = published.clone();
        let next_block = second.next.block as usize;
        header(
            &mut stale_tail.log[next_block],
            COMMIT,
            second.cursor.sequence.wrapping_sub(1),
        );
        put_checksum(
            journal.seed,
            &mut stale_tail.log[next_block],
            COMMIT_CHECKSUM,
        );
        let mut recovery = Device::new(stale_tail.clone(), usize::MAX);
        assert!(inspect(&mut recovery).unwrap());
        assert_eq!(recovery.mutations, 0);
        assert!(replay(&mut recovery).unwrap());
        assert_eq!(recovery.stable.home[0], second_val);

        stale_tail.log[next_block][COMMIT_CHECKSUM] ^= 1;
        let mut bad_stale = Device::new(stale_tail.clone(), usize::MAX);
        assert_eq!(inspect(&mut bad_stale), Err(Error::Corrupt));
        assert_eq!(bad_stale.mutations, 0);
        assert_eq!(replay(&mut bad_stale), Err(Error::Corrupt));
        assert_eq!(bad_stale.mutations, 0);
    }
}
