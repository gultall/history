//! Create the supported journaled production ext4 profile on an exclusively
//! owned 512-byte partition. No metadata from the old volume is interpreted.
use super::{
    DESC_BYTES, EXT_ATTR, EXTENT_MAGIC, EXTENTS, INODE_BYTES, INODE_TABLE_UNUSED, JOURNAL_INODE,
    crc32c, disk_error, has_backup,
    namespace::{put_entry, sign_directory},
    put_dword, put_word, set_recovery, update_inode_checksum,
};
use crate::{
    block::{Device, Span, gpt::Guid},
    heap::Allocation,
    vfs::{FsError, FsResult},
};
use gultall_core::acl::{ALL, EXECUTE, METADATA, READ, SYSTEM};
use gultall_core::block::Geometry;

const BLOCK: usize = 4096;
const GROUP: u32 = 32768; // One ext4 allocation bitmap block.
const JOURNAL: u32 = 1024; // Minimum journal supported by ext4 and this backend.
const INODES: u32 = 2048; // One inode per 64 KiB in a full group.
const INODE_TABLE: u32 = INODES / (BLOCK / INODE_BYTES) as u32;
const PER_DESC: u32 = (BLOCK / DESC_BYTES) as u32;
const TRASH_INODE: u32 = 11; // First nonreserved ext4 inode.
const INITIAL_INODES: u32 = TRASH_INODE;

struct Layout {
    blocks: u32,
    groups: u32,
    descriptors: u32,
    root: u32,
    journal: u32,
}

impl Layout {
    fn new(geometry: Geometry) -> FsResult<Self> {
        if geometry.logical_size != 512 {
            return Err(FsError::Unsupported);
        }
        let mut blocks = u32::try_from(geometry.blocks / 8).map_err(|_| FsError::Unsupported)?;
        let mut groups = blocks.div_ceil(GROUP);
        let last_group = groups.saturating_sub(1);
        if groups > 1
            && blocks % GROUP != 0
            && blocks % GROUP
                <= Self::prefix(last_group, groups.div_ceil(PER_DESC)) + 2 + INODE_TABLE
        {
            blocks -= blocks % GROUP;
            groups -= 1;
        }
        let descriptors = groups.div_ceil(PER_DESC);
        let root = 1 + descriptors + 2 + INODE_TABLE;
        let journal = root + 2;
        if blocks.min(GROUP) <= journal + JOURNAL {
            return Err(FsError::NoSpace);
        }
        Ok(Self {
            blocks,
            groups,
            descriptors,
            root,
            journal,
        })
    }

    fn prefix(group: u32, descriptors: u32) -> u32 {
        if has_backup(group) {
            1 + descriptors
        } else {
            0
        }
    }

    fn bitmap(&self, group: u32) -> u32 {
        group * GROUP + Self::prefix(group, self.descriptors)
    }

    fn used(&self, group: u32) -> u32 {
        if group == 0 {
            self.journal + JOURNAL
        } else {
            Self::prefix(group, self.descriptors) + 2 + INODE_TABLE
        }
    }

    fn size(&self, group: u32) -> u32 {
        (self.blocks - group * GROUP).min(GROUP)
    }
}

/// Report the formatted block size, block count and initial free block and
/// inode counts for a proposed geometry. No allocation or media I/O occurs.
pub(crate) fn capacity(geometry: Geometry) -> FsResult<[u64; 4]> {
    let layout = Layout::new(geometry)?;
    let free: u64 = (0..layout.groups)
        .map(|group| u64::from(layout.size(group) - layout.used(group)))
        .sum();
    Ok([
        BLOCK as u64,
        u64::from(layout.blocks),
        free,
        u64::from(layout.groups * INODES - INITIAL_INODES),
    ])
}

fn write(span: &Span, block: u32, bytes: &[u8]) -> FsResult<()> {
    span.write(u64::from(block) * 8, bytes)
        .map_err(|error| disk_error(error.cause()))
}

fn flush(span: &Span) -> FsResult<()> {
    span.flush().map_err(disk_error)
}

fn set_prefix(bytes: &mut [u8], bits: u32) {
    let full = (bits / 8) as usize;
    bytes[..full].fill(0xff);
    if !bits.is_multiple_of(8) {
        bytes[full] |= (1u8 << (bits % 8)) - 1;
    }
}

fn metadata(
    span: &Span,
    layout: &Layout,
    scratch: &mut [u8; BLOCK],
    descriptors: &mut [u8; BLOCK],
    seed: u32,
) -> FsResult<u32> {
    let mut free_blocks = 0;
    for group in 0..layout.groups {
        let offset = (group % PER_DESC) as usize * DESC_BYTES;
        let desc = &mut descriptors[offset..offset + DESC_BYTES];
        let bitmap = layout.bitmap(group);
        let free = layout.size(group) - layout.used(group);
        free_blocks += free;
        for (offset, value) in [(0, bitmap), (4, bitmap + 1), (8, bitmap + 2)] {
            put_dword(desc, offset, value);
        }
        let used_inodes = if group == 0 { INITIAL_INODES } else { 0 };
        for (offset, value) in [
            (12, free as u16),
            (14, (INODES - used_inodes) as u16),
            (16, if group == 0 { 2 } else { 0 }),
            // Only group 0 has populated inodes. Other tables start
            // uninitialized and the allocation path writes each live inode.
            (18, if group == 0 { 4 } else { 1 }),
            (INODE_TABLE_UNUSED, (INODES - used_inodes) as u16),
        ] {
            put_word(desc, offset, value);
        }
        scratch.fill(0);
        set_prefix(scratch, layout.used(group));
        let size = layout.size(group);
        if size < GROUP {
            let trailing = (size / 8) as usize;
            scratch[trailing] |= 0xff << (size % 8);
            scratch[trailing + 1..].fill(0xff);
        }
        put_word(desc, 24, crc32c(seed, scratch) as u16);
        write(span, bitmap, scratch)?;
        if group == 0 {
            scratch.fill(0);
            set_prefix(scratch, used_inodes);
            scratch[INODES as usize / 8..].fill(0xff);
            put_word(
                desc,
                26,
                crc32c(seed, &scratch[..INODES as usize / 8]) as u16,
            );
            write(span, bitmap + 1, scratch)?;
        }
        let crc = crc32c(crc32c(seed, &group.to_le_bytes()), desc);
        put_word(desc, 30, crc as u16);
        if group % PER_DESC == PER_DESC - 1 || group == layout.groups - 1 {
            let index = 1 + group / PER_DESC;
            for backup in (0..layout.groups).filter(|&group| has_backup(group)) {
                write(span, backup * GROUP + index, descriptors)?;
            }
            descriptors.fill(0);
        }
    }
    Ok(free_blocks)
}

fn inode(
    scratch: &mut [u8],
    seed: u32,
    number: u32,
    blocks: u32,
    start: u32,
    mode: u16,
    links: u16,
) {
    let inode = &mut scratch[(number as usize - 1) * INODE_BYTES..][..INODE_BYTES];
    put_word(inode, 0, mode);
    put_word(inode, 26, links);
    put_dword(inode, 4, blocks * BLOCK as u32);
    put_dword(inode, 28, blocks * 8);
    put_dword(inode, 32, EXTENTS);
    put_word(inode, 40, EXTENT_MAGIC);
    put_word(inode, 42, 1);
    put_word(inode, 44, 4);
    put_word(inode, 56, blocks as u16);
    put_dword(inode, 60, start);
    put_word(inode, 128, 32);
    super::initialize_times(inode);
    let seed = crc32c(crc32c(seed, &number.to_le_bytes()), &[0; 4]);
    update_inode_checksum(inode, seed);
}

fn superblock(
    layout: &Layout,
    free_blocks: u32,
    journal_root: &[u8; 60],
    uuid: [u8; 16],
) -> [u8; 1024] {
    let mut sb = [0; 1024];
    let inodes = layout.groups * INODES;
    for (offset, value) in [
        (0, inodes),
        (4, layout.blocks),
        (12, free_blocks),
        (16, inodes - INITIAL_INODES),
        (24, 2),
        (28, 2),
        (32, GROUP),
        (36, GROUP),
        (40, INODES),
        (76, 1),
        (84, 11),
        (0x5c, 4 | EXT_ATTR),
        (0x60, 0x42),
        (0x64, 0x443),
        (0xe0, JOURNAL_INODE),
        (0x14c, JOURNAL * BLOCK as u32),
    ] {
        put_dword(&mut sb, offset, value);
    }
    for (offset, value) in [
        (0x36, u16::MAX),
        (0x38, 0xef53),
        (0x3a, 1),
        (0x3c, 1),
        (0x58, 256),
        (0x15c, 32),
        (0x15e, 32),
    ] {
        put_word(&mut sb, offset, value);
    }
    sb[0x68..0x78].copy_from_slice(&uuid);
    sb[0xfd] = 1; // Journal inode extent map lives in the superblock.
    sb[0x10c..0x148].copy_from_slice(journal_root);
    sb[0x175] = 1; // CRC32C.
    set_recovery(&mut sb, false);
    sb
}

/// Failure after the initial invalidation may leave an incomplete filesystem.
/// The partition lock excludes mount and other preparation until completion.
pub(crate) fn create(span: &Span, owner: gultall_core::acl::Uuid) -> FsResult<()> {
    create_labeled(span, owner, &[0; 16])
}

pub(crate) fn create_labeled(
    span: &Span,
    owner: gultall_core::acl::Uuid,
    label: &[u8; 16],
) -> FsResult<()> {
    let layout = Layout::new(span.geometry())?;
    let uuid = Guid::random().map_err(disk_error)?.bytes();
    let seed = crc32c(u32::MAX, &uuid);
    let mut scratch = Allocation::new(BLOCK, 1)?;
    let mut descriptors = Allocation::new(BLOCK, 1)?;
    let scratch: &mut [u8; BLOCK] = scratch.as_mut_slice().try_into().unwrap();
    let descriptors: &mut [u8; BLOCK] = descriptors.as_mut_slice().try_into().unwrap();
    scratch.fill(0);
    descriptors.fill(0);
    // Invalidate the old primary and Gultall's reserved superblock backup.
    write(span, 0, scratch)?;
    flush(span)?;
    let free_blocks = metadata(span, &layout, scratch, descriptors, seed)?;
    scratch.fill(0);
    inode(scratch, seed, 2, 1, layout.root, 0o40755, 3);
    let root_seed = crc32c(crc32c(seed, &2u32.to_le_bytes()), &[0; 4]);
    super::acl::format_directory(
        &mut scratch[INODE_BYTES..2 * INODE_BYTES],
        owner,
        READ | EXECUTE | METADATA,
        root_seed,
    )?;
    inode(
        scratch,
        seed,
        JOURNAL_INODE,
        JOURNAL,
        layout.journal,
        0o100600,
        1,
    );
    let trash_block = layout.root + 1;
    inode(scratch, seed, TRASH_INODE, 1, trash_block, 0o41777, 2);
    let trash_seed = crc32c(crc32c(seed, &TRASH_INODE.to_le_bytes()), &[0; 4]);
    let trash_offset = (TRASH_INODE as usize - 1) * INODE_BYTES;
    super::acl::format_directory(
        &mut scratch[trash_offset..trash_offset + INODE_BYTES],
        SYSTEM,
        ALL,
        trash_seed,
    )?;
    let journal_offset = (JOURNAL_INODE as usize - 1) * INODE_BYTES;
    let journal_root: [u8; 60] = scratch[journal_offset + 40..journal_offset + 100]
        .try_into()
        .unwrap();
    let table = layout.bitmap(0) + 2;
    write(span, table, scratch)?;
    scratch.fill(0);
    for block in table + 1..table + INODE_TABLE {
        write(span, block, scratch)?;
    }
    put_entry(scratch, 0, 12, 2, 2, b".");
    put_entry(scratch, 12, 12, 2, 2, b"..");
    put_entry(scratch, 24, BLOCK - 36, TRASH_INODE, 2, b".trash");
    sign_directory(root_seed, scratch);
    write(span, layout.root, scratch)?;
    scratch.fill(0);
    put_entry(scratch, 0, 12, TRASH_INODE, 2, b".");
    put_entry(scratch, 12, BLOCK - 24, 2, 2, b"..");
    sign_directory(trash_seed, scratch);
    write(span, trash_block, scratch)?;
    scratch.fill(0);
    for block in layout.journal + 1..layout.journal + JOURNAL {
        write(span, block, scratch)?;
    }
    gultall_core::jbd2::Journal::initialize(scratch, JOURNAL, uuid);
    write(span, layout.journal, scratch)?;
    let mut sb = superblock(&layout, free_blocks, &journal_root, uuid);
    sb[0x78..0x88].copy_from_slice(label);
    set_recovery(&mut sb, false);
    for group in (1..layout.groups).filter(|&group| has_backup(group)) {
        scratch.fill(0);
        scratch[..1024].copy_from_slice(&sb);
        put_word(scratch, 0x5a, group as u16);
        set_recovery(&mut scratch[..1024], false);
        write(span, group * GROUP, scratch)?;
    }
    flush(span)?;
    scratch.fill(0);
    scratch[1024..2048].copy_from_slice(&sb);
    write(span, 0, scratch)?;
    flush(span)
}
