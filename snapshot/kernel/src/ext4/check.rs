//! Offline inspection and conservative recovery of the native GPT ext4
//! profile. The caller holds exclusive disk administration for the source
//! span. No instance or orphan worker is published by this module.
use super::*;
use crate::{
    directory_index::{Index, Node},
    task::Task,
    vfs::{Kind, Location},
};
use core::{cell::Cell, cmp::Ordering};

const CLEAN: u64 = 0;
const PENDING: u64 = 1;
const DAMAGED: u64 = 2;
const REPAIRED: u64 = 3;
const SUPERBLOCK: u64 = 1;
const JOURNAL: u64 = 2;
const ALLOCATION: u64 = 3;
const INODE: u64 = 4;
const DIRECTORY: u64 = 5;
const REPLAY: u64 = 1;
const RESTORE: u64 = 2;
const RECOVERY_FLAG: u64 = 4;
const ORPHANS: u64 = 8;

struct Issue {
    area: u64,
    subject: u64,
    error: FsError,
}

type CheckResult<T> = Result<T, Issue>;

fn at<T>(result: FsResult<T>, area: u64, subject: u32) -> CheckResult<T> {
    result.map_err(|error| Issue {
        area,
        subject: u64::from(subject),
        error,
    })
}

/// Check reads only. Repair attempts the existing validated native replay,
/// then repeats the offline audit. Structural damage is reported and left in
/// place. A repair failure can leave recovery pending for a later retry.
pub(crate) fn inspect(span: Span, repair: bool, task: &Task) -> FsResult<[u64; 5]> {
    let mut actions = 0;
    let result = inspect_inner(span, repair, &mut actions, task);
    match result {
        Ok(status) => Ok([status, 0, 0, actions, 0]),
        Err(issue) if matches!(issue.error, FsError::NoMemory | FsError::Cancelled) => {
            Err(issue.error)
        }
        Err(issue) => Ok([
            DAMAGED,
            issue.area,
            issue.subject,
            actions,
            crate::filesystem::errno(issue.error).unsigned_abs(),
        ]),
    }
}

fn inspect_inner(span: Span, repair: bool, actions: &mut u64, task: &Task) -> CheckResult<u64> {
    let mut prepared = at(
        Volume::prepare_span(span, MountMode::SystemData),
        SUPERBLOCK,
        0,
    )?;
    let pending = prepared.recover || prepared.restore;
    let sb = prepared.superblock();
    let volume = &prepared.volume;
    let placement = at(volume.journal_placement(sb), JOURNAL, 0)?;
    let mut data = at(
        Allocation::new(volume.block_bytes, 1).map_err(FsError::from),
        JOURNAL,
        0,
    )?;
    let len = placement.end - placement.first;
    at(
        volume.read_block(placement.first, data.as_mut_slice()),
        JOURNAL,
        0,
    )?;
    let mut journal_store = JournalStorage {
        volume,
        placement: &placement,
        sb,
        not_submitted: false,
    };
    let journal = at(
        jbd2::Journal::open::<FsError>(data.as_slice(), len, sb[0x68..0x78].try_into().unwrap())
            .map_err(journal_error),
        JOURNAL,
        0,
    )?;
    at(
        require(prepared.recover || !journal.needs_replay()),
        JOURNAL,
        0,
    )?;
    let replay = if journal.needs_replay() {
        let mut descriptor = at(
            Allocation::new(volume.block_bytes, 1).map_err(FsError::from),
            JOURNAL,
            0,
        )?;
        journal
            .validate_replay_detail(
                &mut journal_store,
                descriptor.as_mut_slice(),
                data.as_mut_slice(),
            )
            .map_err(|(error, fault)| Issue {
                area: JOURNAL,
                subject: fault.map_or(0, |f| (u64::from(f.sequence) << 32) | u64::from(f.block)),
                error: journal_error(error),
            })?
    } else {
        false
    };
    if pending && !repair {
        return Ok(PENDING);
    }
    if pending {
        // Allocate the runtime owner before issuing a repair write. The
        // on-disk replay protocol remains the same as boot-time recovery.
        let mut owned = at(Owned::new(placement).map_err(FsError::from), JOURNAL, 0)?;
        *owned = at(
            prepared.volume.recover_journal(
                prepared.superblock(),
                prepared.recover,
                prepared.restore,
            ),
            JOURNAL,
            0,
        )?;
        if prepared.restore {
            *actions |= RESTORE;
        }
        if replay {
            *actions |= REPLAY;
        }
        let volume = &mut prepared.volume;
        *volume.runtime.as_mut().unwrap().placement.get_mut() = Some(owned);
        if prepared.recover {
            at(
                volume.read_block(volume.first, data.as_mut_slice()),
                JOURNAL,
                0,
            )?;
            let orphans = dword(data.as_slice(), SUPERBLOCK_OFFSET + LAST_ORPHAN) != 0;
            at(volume.recover_orphans(true), JOURNAL, 0)?;
            if orphans {
                *actions |= ORPHANS;
            }
            *actions |= RECOVERY_FLAG;
        }
        at(volume.clear_system_backup(), JOURNAL, 0)?;
        // Offline audit reads the checkpointed inodes directly.
        *volume.runtime.as_mut().unwrap().placement.get_mut() = None;
    }
    audit(&prepared.volume, data, task)?;
    Ok(if pending { REPAIRED } else { CLEAN })
}

struct InodeRecord {
    number: u32,
    links: Cell<u32>,
    directory: bool,
    parent: Cell<u32>,
    connected: Cell<bool>,
    visit: Cell<u32>,
}

fn record(index: &Index<InodeRecord>, number: u32) -> FsResult<&InodeRecord> {
    index
        .find(|entry| number.cmp(&entry.number))
        .ok_or(FsError::Io)
}

fn count_free(bitmap: &[u8], valid: u32) -> u32 {
    let (whole, partial) = (valid as usize / 8, valid % 8);
    let used: u32 = bitmap[..whole].iter().map(|byte| byte.count_ones()).sum();
    let tail = if partial == 0 {
        0
    } else {
        (bitmap[whole] & ((1 << partial) - 1)).count_ones()
    };
    valid - used - tail
}

fn group_counts(
    reader: &mut Reader<'_>,
    group: Group,
    scratch: &mut [u8],
) -> FsResult<(u32, u32, u16)> {
    let volume = reader.volume;
    let (start, end) = volume.group_span(group.number);
    let (block, offset) = volume.group_descriptor(group.number);
    let desc = &reader.scratch(block)?[offset..offset + DESC_BYTES];
    let free_blocks = u32::from(word(desc, 12));
    let free_inodes = u32::from(word(desc, 14));
    let dirs = word(desc, 16);
    let unused = u32::from(word(desc, INODE_TABLE_UNUSED));
    let prefix = volume.reserved_prefix(group.number);
    require(prefix <= end - start)?;
    let allocated = if group.flags & 2 == 0 {
        volume.read_block(group.block_bitmap, scratch)?;
        let bitmap = &scratch[..volume.blocks_per_group as usize / 8];
        require(crc32c(volume.seed, bitmap) as u16 == group.block_crc)?;
        let used_metadata = (start..start + prefix)
            .chain([group.block_bitmap, group.inode_bitmap])
            .chain(group.inode_table..group.inode_table + volume.inode_table_blocks);
        for block in used_metadata {
            require(transaction::bit(bitmap, block - start))?;
        }
        count_free(bitmap, end - start)
    } else {
        require(group.number != 0)?;
        (end - start)
            .checked_sub(prefix + 2 + volume.inode_table_blocks)
            .ok_or(FsError::Io)?
    };
    require(allocated == free_blocks)?;
    let initialized = volume
        .inodes_per_group
        .checked_sub(unused)
        .ok_or(FsError::Io)?;
    if group.flags & 1 == 0 {
        volume.read_block(group.inode_bitmap, scratch)?;
        let bitmap = &scratch[..volume.inodes_per_group as usize / 8];
        require(crc32c(volume.seed, bitmap) as u16 == group.inode_crc)?;
        require(count_free(bitmap, volume.inodes_per_group) == free_inodes)?;
        // Deletion can leave free entries inside the initialized prefix.
        // Every entry in the declared unused suffix must be free.
        require(count_free(bitmap, initialized) + unused == free_inodes)?;
    } else {
        require(group.number != 0 && free_inodes == volume.inodes_per_group && initialized == 0)?;
        scratch.fill(0);
    }
    Ok((free_blocks, free_inodes, dirs))
}

fn claim(blocks: &mut Index<(u32, u32)>, first: u32, len: u32) -> FsResult<()> {
    let end = first + len; // Extent walker validated the range.
    let compare = |&(other_first, other_end): &(u32, u32)| {
        if end <= other_first {
            Ordering::Less
        } else if first >= other_end {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    };
    require(blocks.find(compare).is_none())?;
    blocks.insert(Node::prepare((first, end))?, |a, b| a.0.cmp(&b.0));
    Ok(())
}

fn claim_inode(
    reader: &mut Reader<'_>,
    inode: &Inode,
    blocks: &mut Index<(u32, u32)>,
) -> FsResult<u32> {
    reader.validate_acl(inode)?;
    let has_tree = match inode.file_type {
        1 | 2 => {
            if !inode.extents {
                return Err(FsError::Unsupported);
            }
            true
        }
        7 => !inode.link_inline(reader.volume.block_bytes)?,
        _ => {
            require(!inode.extents)?;
            false
        }
    };
    let mut count = 0u32;
    if inode.external_xattr != 0 {
        claim(blocks, inode.external_xattr, 1)?;
        count = 1;
    }
    if has_tree {
        extents::visit_blocks(reader, inode, &mut |first, len, _| {
            claim(blocks, first, len)?;
            count = count.checked_add(len).ok_or(FsError::Io)?;
            Ok(())
        })?;
    }
    require(u64::from(count) * reader.volume.sectors_per_block == inode.sectors)?;
    if inode.file_type == 7 {
        // Reuse link contents validation, including embedded NUL rejection.
        reader.volume.link_target(inode)?;
    }
    Ok(count)
}

fn audit(volume: &Volume, mut scratch: Allocation, task: &Task) -> CheckResult<()> {
    at(
        volume.read_block(volume.first, scratch.as_mut_slice()),
        SUPERBLOCK,
        0,
    )?;
    let sb = &scratch.as_slice()[SUPERBLOCK_OFFSET..SUPERBLOCK_OFFSET + SUPERBLOCK_BYTES];
    at(
        require(
            valid_superblock(sb) && dword(sb, 0x60) & RECOVER == 0 && dword(sb, LAST_ORPHAN) == 0,
        ),
        SUPERBLOCK,
        0,
    )?;
    let expected_free = (dword(sb, 12), dword(sb, 16));
    let mut free = (0u32, 0u32);
    let mut block_count = 0u32;
    let mut blocks = Index::new();
    let mut inodes = Index::new();
    let mut reader = at(Reader::new(volume), ALLOCATION, 0)?;
    for number in 0..volume.groups {
        at(live(task), ALLOCATION, number)?;
        let group = at(reader.group(number), ALLOCATION, number)?;
        let (free_blocks, free_inodes, expected_dirs) = at(
            group_counts(&mut reader, group, scratch.as_mut_slice()),
            ALLOCATION,
            number,
        )?;
        free.0 += free_blocks;
        free.1 += free_inodes;
        block_count += volume.reserved_prefix(number) + 2 + volume.inode_table_blocks;
        let first = number * volume.inodes_per_group + 1;
        let mut dirs = 0;
        for bit in 0..volume.inodes_per_group {
            let ino = first + bit;
            let allocated = transaction::bit(scratch.as_slice(), bit);
            if ino < volume.first_normal_inode && !matches!(ino, 2 | JOURNAL_INODE) {
                at(require(allocated), INODE, ino)?;
                continue;
            }
            if !allocated {
                at(require(!matches!(ino, 2 | JOURNAL_INODE)), INODE, ino)?;
                continue;
            }
            let inode = at(reader.inode(ino), INODE, ino)?;
            let count = at(claim_inode(&mut reader, &inode, &mut blocks), INODE, ino)?;
            block_count = at(
                block_count.checked_add(count).ok_or(FsError::Io),
                ALLOCATION,
                number,
            )?;
            if ino != JOURNAL_INODE {
                let directory = inode.file_type == 2;
                at(require(ino != 2 || directory), INODE, ino)?;
                dirs += u16::from(directory);
                let entry = at(
                    Node::prepare(InodeRecord {
                        number: ino,
                        links: Cell::new(u32::from(inode.links)),
                        directory,
                        parent: Cell::new(if ino == 2 { 2 } else { 0 }),
                        connected: Cell::new(ino == 2),
                        visit: Cell::new(0),
                    })
                    .map_err(FsError::from),
                    INODE,
                    ino,
                )?;
                inodes.insert(entry, |a, b| a.number.cmp(&b.number));
            }
        }
        at(require(dirs == expected_dirs), ALLOCATION, number)?;
    }
    at(
        require(free == expected_free && block_count == volume.blocks - volume.first - free.0),
        ALLOCATION,
        0,
    )?;
    drop(blocks);
    audit_directories(volume, &mut reader, &inodes, task)
}

fn use_link(entry: &InodeRecord) -> FsResult<()> {
    entry
        .links
        .set(entry.links.get().checked_sub(1).ok_or(FsError::Io)?);
    Ok(())
}

fn audit_directories(
    volume: &Volume,
    reader: &mut Reader<'_>,
    inodes: &Index<InodeRecord>,
    task: &Task,
) -> CheckResult<()> {
    let mut cursor = 0;
    while let Some(entry) = inodes.successor(|entry| cursor.cmp(&entry.number)) {
        cursor = entry.number;
        at(live(task), DIRECTORY, cursor)?;
        if !entry.directory {
            continue;
        }
        let dir = at(reader.inode(cursor), DIRECTORY, cursor)?;
        let (_, _, parent) = at(volume.dotdot(reader, &dir), DIRECTORY, cursor)?;
        let parent = at(record(inodes, parent), DIRECTORY, cursor)?;
        at(
            require(parent.directory && (cursor != 2 || parent.number == 2)),
            DIRECTORY,
            cursor,
        )?;
        at(
            use_link(parent).and_then(|()| use_link(entry)),
            DIRECTORY,
            cursor,
        )?;
        let mut names: Index<Allocation> = Index::new();
        at(
            volume.directory(&dir, parent.number, |name, child| {
                require(names.find(|entry| name.cmp(entry.as_slice())).is_none())?;
                let mut key = Allocation::new(name.len(), 1)?;
                key.as_mut_slice().copy_from_slice(name);
                names.insert(Node::prepare(key)?, |a, b| a.as_slice().cmp(b.as_slice()));
                let child = record(inodes, child.number)?;
                use_link(child)?;
                if child.directory {
                    require(child.parent.replace(cursor) == 0)?;
                }
                Ok(())
            }),
            DIRECTORY,
            cursor,
        )?;
    }
    cursor = 0;
    while let Some(entry) = inodes.successor(|entry| cursor.cmp(&entry.number)) {
        cursor = entry.number;
        at(live(task), DIRECTORY, cursor)?;
        at(require(entry.links.get() == 0), INODE, cursor)?;
        if entry.directory {
            let dir = at(reader.inode(cursor), DIRECTORY, cursor)?;
            let (_, _, parent) = at(volume.dotdot(reader, &dir), DIRECTORY, cursor)?;
            at(require(parent == entry.parent.get()), DIRECTORY, cursor)?;
            at(connect(inodes, entry), DIRECTORY, cursor)?;
        }
    }
    Ok(())
}

fn connect(inodes: &Index<InodeRecord>, start: &InodeRecord) -> FsResult<()> {
    let mut current = start;
    while !current.connected.get() {
        require(current.directory && current.visit.replace(start.number) != start.number)?;
        current = record(inodes, current.parent.get())?;
    }
    current = start;
    while !current.connected.replace(true) {
        current = record(inodes, current.parent.get())?;
    }
    Ok(())
}

fn live(task: &Task) -> FsResult<()> {
    if task.cancellation_requested() {
        Err(FsError::Cancelled)
    } else {
        Ok(())
    }
}

/// Inspect recoverable regular inodes even if an unrelated directory or group
/// is damaged. Results are based on the current media and do not pin a file.
pub(crate) fn next_file(span: Span, after: u32, task: &Task) -> FsResult<Option<[u64; 2]>> {
    let prepared = Volume::prepare_span(span, MountMode::SystemData)?;
    let volume = &prepared.volume;
    let mut reader = Reader::new(volume)?;
    let mut bitmap = Allocation::new(volume.block_bytes, 1)?;
    let mut data = Allocation::new(volume.block_bytes, 1)?;
    let start = after.saturating_add(1).max(volume.first_normal_inode);
    if start > volume.inodes {
        return Ok(None);
    }
    for group_number in (start - 1) / volume.inodes_per_group..volume.groups {
        live(task)?;
        let group = match recoverable(reader.group(group_number))? {
            Some(group) if group.flags & 1 == 0 => group,
            _ => continue,
        };
        let Some(()) = recoverable(volume.read_block(group.inode_bitmap, bitmap.as_mut_slice()))?
        else {
            continue;
        };
        let bits = &bitmap.as_slice()[..volume.inodes_per_group as usize / 8];
        if crc32c(volume.seed, bits) as u16 != group.inode_crc {
            continue;
        }
        let first = group_number * volume.inodes_per_group + 1;
        for bit in start.saturating_sub(first)..volume.inodes_per_group {
            if !transaction::bit(bits, bit) {
                continue;
            }
            live(task)?;
            let number = first + bit;
            let Some(inode) = recoverable(reader.inode(number))? else {
                continue;
            };
            if inode.file_type != 1 {
                continue;
            }
            if recoverable(file_data(&mut reader, &inode, &mut data, task, |_, _| {
                Ok(())
            }))?
            .is_some()
            {
                return Ok(Some([u64::from(number), inode.size]));
            }
        }
    }
    Ok(None)
}

fn recoverable<T>(result: FsResult<T>) -> FsResult<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(FsError::Io | FsError::Unsupported) => Ok(None),
        Err(error) => Err(error),
    }
}

fn file_data(
    reader: &mut Reader<'_>,
    inode: &Inode,
    data: &mut Allocation,
    task: &Task,
    mut deliver: impl FnMut(u64, &[u8]) -> FsResult<()>,
) -> FsResult<()> {
    require(inode.file_type == 1)?;
    let volume = reader.volume;
    let size = volume.block_bytes as u64;
    claim_inode(reader, inode, &mut Index::new())?;
    extents::visit_blocks(reader, inode, &mut |physical, len, logical| {
        if let Some(logical) = logical {
            for index in 0..len {
                let offset = (u64::from(logical) + u64::from(index)) * size;
                if offset >= inode.size {
                    break;
                }
                live(task)?;
                let bytes = data.as_mut_slice();
                volume.read_block(physical + index, bytes)?;
                let count = (inode.size - offset).min(size) as usize;
                deliver(offset, &bytes[..count])?;
            }
        }
        Ok(())
    })
}

/// Salvage one previously selected inode to a retained, empty file on another
/// native volume. Failure can leave a partial destination. The source is never
/// written and no user pointer or VM guard survives into either backend.
pub(crate) fn recover_file(
    span: Span,
    number: u32,
    destination: &Location,
    task: &Task,
) -> FsResult<()> {
    let target = destination
        .storage_instance()
        .volume()
        .ok_or(FsError::Unsupported)?;
    if target.backing().same_range(&span) {
        return Err(FsError::CrossDevice);
    }
    if !target.writable_data() {
        return Err(FsError::ReadOnly);
    }
    let access = crate::filesystem::access(task);
    let metadata = destination.metadata(&access)?;
    if metadata.kind != Kind::File || metadata.size != 0 {
        return Err(FsError::Invalid);
    }

    let prepared = Volume::prepare_span(span, MountMode::SystemData)?;
    let mut reader = Reader::new(&prepared.volume)?;
    require(number >= prepared.volume.first_normal_inode)?;
    let inode = reader.inode(number)?;
    let mut data = Allocation::new(prepared.volume.block_bytes, 1)?;
    file_data(&mut reader, &inode, &mut data, task, |offset, mut bytes| {
        let mut offset = offset;
        while !bytes.is_empty() {
            live(task)?;
            let written = destination.write(&access, offset, bytes)?;
            require(written != 0)?;
            offset += written as u64;
            bytes = &bytes[written..];
        }
        Ok(())
    })?;
    destination.truncate(&access, inode.size)
}
