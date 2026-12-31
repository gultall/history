//! Ext4 filesystem for the boot storage profiles. A Volume pins a boot-lifetime
//! block device. Readers own their scratch and caches, which may sleep during
//! I/O; no caller may hold a spinlock or a process VM guard.
use crate::memory::ReadTarget;
use crate::{
    block::{Device, Span, WriteError},
    heap::{Allocation, Owned, Segmented},
    sync::Lock,
    vfs::{FsError, FsResult},
};
use gultall_core::{block::BlockError, crc32c::crc32c, jbd2};

#[path = "ext4_gate.rs"]
mod gate;
use gate::CheckpointGate;
#[path = "ext4/transaction.rs"]
mod transaction;
use transaction::{PendingWrites, RollingJournal, Transaction};
#[path = "ext4/cache.rs"]
mod cache;
#[path = "ext4/extents.rs"]
mod extents;
mod features;
mod shared;

#[path = "ext4/namespace.rs"]
mod namespace;
pub(crate) use namespace::{CreateAttrs, NewEntry, RenameSource, RenameTarget};
#[path = "ext4/acl.rs"]
mod acl;
#[path = "ext4/orphans.rs"]
mod orphans;
#[cfg(not(feature = "qualification"))]
pub(crate) use orphans::DynamicOrphanWorker;

#[cfg(not(feature = "qualification"))]
pub(crate) mod check;
#[cfg(not(feature = "qualification"))]
pub(crate) mod format;

fn has_backup(group: u32) -> bool {
    group < 2 || [3, 5, 7].into_iter().any(|base| is_power(group, base))
}

/// Bound private data images and the checkpoint interval for one batch.
pub(crate) const WRITE_BATCH_BLOCKS: usize = 16;

#[derive(Clone, Copy)]
struct WriteInput<'a> {
    slices: &'a [&'a [u8]],
    within: usize,
}

impl WriteInput<'_> {
    fn copy_into(&mut self, mut dst: &mut [u8]) {
        while !dst.is_empty() {
            let source = &self.slices[0][self.within..];
            let len = source.len().min(dst.len());
            dst[..len].copy_from_slice(&source[..len]);
            dst = &mut dst[len..];
            if len == source.len() {
                self.slices = &self.slices[1..];
                self.within = 0;
            } else {
                self.within += len;
            }
        }
    }
}

const INODE_BYTES: usize = 256;
const INODE_DATA_BYTES: usize = 60;
const MAX_BLOCK_BYTES: usize = 4096;
const DESC_BYTES: usize = 32;
const INODE_TABLE_UNUSED: usize = 28;
const EXTENT_MAGIC: u16 = 0xf30a;
const IMMUTABLE: u32 = 0x10;
const APPEND_ONLY: u32 = 0x20;
const SET_ID_BITS: u16 = 0o6000;
const EXTENTS: u32 = 0x0008_0000;
const EXT_ATTR: u32 = 8;
const EA_INODE: u32 = 0x0020_0000;
const RECOVER: u32 = 4;
const LAST_ORPHAN: usize = 0xe8;
const OVERHEAD_CLUSTERS: usize = 0x248;
const JOURNAL_INODE: u32 = 8;
const SUPERBLOCK_OFFSET: usize = 1024;
const SUPERBLOCK_BYTES: usize = 1024;
// Ext4's on-disk extent depth limit.
const MAX_EXTENT_DEPTH: u16 = 5;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn dword(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn put_word(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_dword(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn set_recovery(sb: &mut [u8], pending: bool) {
    let features = (dword(sb, 0x60) & !RECOVER) | (u32::from(pending) * RECOVER);
    put_dword(sb, 0x60, features);
    let checksum = crc32c(u32::MAX, &sb[..1020]);
    put_dword(sb, 1020, checksum);
}

fn valid_superblock(sb: &[u8]) -> bool {
    word(sb, 0x38) == 0xef53 && sb[0x175] == 1 && crc32c(u32::MAX, &sb[..1020]) == dword(sb, 1020)
}

/// Compare two ext4 superblock images across all immutable geometry, feature,
/// identity, journal-ownership, and reserved fields, allowing only runtime-
/// mutable free counts, mount/write timestamps, mount count, last mount path,
/// orphan head, lifetime write count, and cached overhead clusters to differ.
fn same_superblock_fields(a: &[u8], b: &[u8], allow_recover: bool) -> bool {
    a[..0xc] == b[..0xc]
        && a[0x14..0x2c] == b[0x14..0x2c]
        && a[0x36..0x5c] == b[0x36..0x5c]
        && (dword(a, 0x5c) ^ dword(b, 0x5c)) & !EXT_ATTR == 0
        && (dword(a, 0x60) ^ dword(b, 0x60)) & !(u32::from(allow_recover) * RECOVER) == 0
        && a[0x64..0x88] == b[0x64..0x88]
        && a[0xc8..LAST_ORPHAN] == b[0xc8..LAST_ORPHAN]
        && a[LAST_ORPHAN + 4..0x178] == b[LAST_ORPHAN + 4..0x178]
        && a[0x180..OVERHEAD_CLUSTERS] == b[0x180..OVERHEAD_CLUSTERS]
        && a[OVERHEAD_CLUSTERS + 4..0x274] == b[OVERHEAD_CLUSTERS + 4..0x274]
        && a[0x276..1020] == b[0x276..1020]
}

fn same_superblock(a: &[u8], b: &[u8]) -> bool {
    same_superblock_fields(a, b, true)
}

fn update_inode_checksum(raw: &mut [u8], seed: u32) {
    let high = word(raw, 128) >= 4;
    put_word(raw, 124, 0);
    if high {
        put_word(raw, 130, 0);
    }
    let crc = crc32c(seed, raw);
    put_word(raw, 124, crc as u16);
    if high {
        put_word(raw, 130, (crc >> 16) as u16);
    }
}

fn require(condition: bool) -> FsResult<()> {
    if condition { Ok(()) } else { Err(FsError::Io) }
}

fn disk_error(error: BlockError) -> FsError {
    match error {
        BlockError::Exhausted => FsError::NoMemory,
        BlockError::Cancelled => FsError::Cancelled,
        BlockError::ReadOnly => FsError::ReadOnly,
        BlockError::Unsupported => FsError::Unsupported,
        _ => FsError::Io,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Profile {
    ReadOnly,
    Journaled,
    /// Boot selector for the GPT production layout. Volume mode is separate.
    System,
}

#[derive(Clone, Copy)]
enum MountMode {
    #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
    ReadOnly,
    #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
    Journaled,
    #[cfg(not(feature = "qualification"))]
    SystemRoot,
    #[cfg(not(feature = "qualification"))]
    Inspection,
    #[cfg(not(feature = "qualification"))]
    RemovableData,
    SystemData,
}

impl MountMode {
    fn is_system(self) -> bool {
        match self {
            #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
            Self::ReadOnly => false,
            #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
            Self::Journaled => false,
            #[cfg(not(feature = "qualification"))]
            Self::SystemRoot | Self::Inspection | Self::RemovableData => true,
            Self::SystemData => true,
        }
    }

    fn allows_linux_features(self) -> bool {
        match self {
            #[cfg(not(feature = "qualification"))]
            Self::Inspection | Self::RemovableData => true,
            _ => false,
        }
    }

    fn starts_writable(self) -> bool {
        match self {
            #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
            Self::ReadOnly => false,
            #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
            Self::Journaled => true,
            #[cfg(not(feature = "qualification"))]
            Self::SystemRoot | Self::Inspection => false,
            #[cfg(not(feature = "qualification"))]
            Self::RemovableData => true,
            Self::SystemData => true,
        }
    }
}

/// Holds the writer checkpoint through a power transition. After explicit
/// force, an I/O error can coexist with the fence. A volume that already
/// failed its gate needs no additional fence.
pub(crate) struct PowerFlush<'a> {
    checkpoint: Option<gate::Guard<'a>>,
    volume: &'a Volume,
    pub(crate) lost: bool,
}

impl PowerFlush<'_> {
    /// Called after userspace is retired, with the original checkpoint held.
    /// CPU stores can bypass the gate until their translations are quiescent.
    pub(crate) fn finish_mapped(&self) -> FsResult<()> {
        let Some(guard) = self.checkpoint.as_ref().filter(|_| !self.lost) else {
            return Ok(());
        };
        let volume = self.volume;
        if volume.runtime.as_ref().unwrap().mapped.lock().is_empty() {
            return Ok(());
        }
        volume.flush_mapped(guard, None)?;
        volume.drain_checkpoint(guard)?;
        volume.disk.flush().map_err(disk_error)
    }
}

pub(crate) struct Volume {
    disk: Span,
    sectors_per_block: u64,
    pub block_bytes: usize,
    blocks: u32,
    first: u32,
    blocks_per_group: u32,
    inodes: u32,
    inodes_per_group: u32,
    groups: u32,
    descriptor_blocks: u32,
    linux: Option<LinuxLayout>,
    inode_table_blocks: u32,
    first_normal_inode: u32,
    seed: u32,
    runtime: Option<Owned<JournalRuntime>>,
    cache: Option<Owned<cache::Cache>>,
    executable_paging: bool,
}

struct LinuxLayout {
    desc_bytes: core::num::NonZeroU8,
    reserved_gdt: u16,
    flex_shift: u8,
    inode_features: u8,
}

impl LinuxLayout {
    fn desc_bytes(&self) -> usize {
        usize::from(self.desc_bytes.get())
    }

    fn flex_groups(&self) -> u32 {
        1 << self.flex_shift
    }
    fn indexed_dirs(&self) -> bool {
        self.inode_features & 1 != 0
    }

    fn huge_files(&self) -> bool {
        self.inode_features & 2 != 0
    }

    fn dir_nlink(&self) -> bool {
        self.inode_features & 4 != 0
    }
}

// Linux-default ext4 features supported for clean, read-only inspection.
const RESIZE_INODE: u32 = 0x10;
const DIR_INDEX: u32 = 0x20;
const ORPHAN_FILE: u32 = 0x1000;
const DESC_64BIT: u32 = 0x80;
const FLEX_BG: u32 = 0x200;
const CSUM_SEED: u32 = 0x2000;
const HUGE_FILE: u32 = 0x8;
const DIR_NLINK: u32 = 0x20;
const ORPHAN_PRESENT: u32 = 0x10000;

/// Exists before a remountable root's first inode is published. Its reader
/// gate and orphan registry cover handles opened while the root is read-only.
struct JournalRuntime {
    placement: Lock<Option<Owned<JournalPlacement>>>,
    checkpoint: CheckpointGate,
    writes: Lock<PendingWrites>,
    mapped: shared::Pages,
    mapped_count: core::sync::atomic::AtomicU64,
    mapped_cursor: Lock<Option<shared::Key>>,
    eviction_cursor: Lock<Option<shared::Key>>,
    // Readers and the owner of the checkpoint writer gate may inspect this
    // state. Only the writer can take it out across sleeping disk operations.
    rolling: Lock<Option<RollingJournal>>,
    orphans: orphans::Orphans,
    namespace: crate::vfs::Sleeping<()>,
    orphan_retry: crate::process::TaskDeadline,
}

struct PreparedVolume {
    volume: Volume,
    superblock: Allocation,
    offset: usize,
    restore: bool,
    recover: bool,
}

enum SuperblockBackup {
    Previous,
    Checkpoint,
}

impl PreparedVolume {
    fn superblock(&self) -> &[u8] {
        &self.superblock.as_slice()[self.offset..self.offset + SUPERBLOCK_BYTES]
    }
}

pub(crate) enum AcceptedExecutable {
    Pinned(Inode),
    Staged(Segmented),
}

impl Volume {
    pub(crate) const MAX_LINK_TARGET: usize = MAX_BLOCK_BYTES - 1;

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn backing(&self) -> &Span {
        &self.disk
    }

    /// Read the native free-block counter at a stable checkpoint.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn space(&self) -> FsResult<(u64, u64)> {
        let _stable = self.read_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let block = reader.scratch(self.first)?;
        let offset = SUPERBLOCK_OFFSET % self.block_bytes;
        let sb = &block[offset..offset + SUPERBLOCK_BYTES];
        require(valid_superblock(sb) && dword(sb, 4) == self.blocks)?;
        let free = dword(sb, 12);
        require(free <= self.blocks - self.first)?;
        let unit = self.block_bytes as u64;
        Ok((
            u64::from(self.blocks - self.first) * unit,
            u64::from(free) * unit,
        ))
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn allocated_bytes(&self, inode: &Inode) -> FsResult<u64> {
        let _stable = self.read_checkpoint()?;
        let sectors = if self.journal().is_some() {
            Reader::new(self)?.open_inode(inode.number)?.sectors
        } else {
            inode.sectors
        };
        Ok(sectors * 512)
    }

    #[cfg(all(feature = "disk-fixtures", not(feature = "qualification")))]
    pub fn probe(disk: &'static dyn Device, profile: Profile) -> FsResult<Self> {
        let mode = match profile {
            Profile::ReadOnly => MountMode::ReadOnly,
            Profile::Journaled => MountMode::Journaled,
            Profile::System => return Err(FsError::Unsupported),
        };
        Self::probe_span(
            Span::whole_device(crate::block::DeviceRef::Boot(disk)),
            mode,
        )
    }

    #[cfg(feature = "disk-fixtures")]
    pub(crate) fn probe_fixture(disk: Span) -> FsResult<Self> {
        let mut volume = Self::probe_span(disk, MountMode::SystemData)?;
        // The historical disk-fixture suite executes already constructed
        // control processes at zero free frames. Keep their instructions
        // resident so the tests isolate the operations that exhaust memory.
        if cfg!(feature = "qualification") {
            volume.executable_paging = false;
        }
        if cfg!(feature = "qualification") {
            // Qualification fixtures measure exact frame recovery across task
            // construction, rollback, and exit. A persistent clean block cache
            // would retain newly read ELF blocks across raw free_count() checks.
            volume.cache = None;
            crate::memory::kernel_va::drain();
        }
        Ok(volume)
    }

    #[cfg(feature = "qualification")]
    pub(crate) fn cache_stats(&self) -> (u64, u64) {
        self.cache.as_deref().map_or((0, 0), cache::Cache::stats)
    }

    /// Production volumes share the ext4 format and 512-byte recovery
    /// layout. Complete any pending recovery before publishing a mount.
    /// A clean system root boots without issuing a write or flush.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn probe_partition(disk: Span, writable: bool) -> FsResult<Self> {
        let mode = if writable {
            MountMode::SystemData
        } else {
            MountMode::SystemRoot
        };
        Self::probe_span(disk, mode)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn probe_removable(disk: Span) -> FsResult<Self> {
        Self::probe_span(disk, MountMode::RemovableData)
    }

    /// Open an exclusively reserved, offline partition for inspection. The
    /// caller retains exclusive disk access for the returned volume's lifetime.
    /// Refuse a pending restore or replay without issuing writes or flushes.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn inspect_partition(disk: Span) -> FsResult<Self> {
        Self::inspect(disk, MountMode::SystemRoot)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn inspect_removable(disk: Span) -> FsResult<Self> {
        Self::inspect(disk, MountMode::Inspection).inspect_err(|error| {
            crate::klog::public!("ext4: read-only volume inspection failed ({error:?})");
        })
    }

    #[cfg(not(feature = "qualification"))]
    fn inspect(disk: Span, mode: MountMode) -> FsResult<Self> {
        let prepared = Self::prepare_span(disk.read_only(), mode)?;
        if prepared.restore || prepared.recover {
            return Err(FsError::Busy);
        }
        let volume = &prepared.volume;
        let sb = prepared.superblock();
        if volume.linux.is_some() {
            let mut reader = Reader::new(volume)?;
            let inode = reader.inode(JOURNAL_INODE)?;
            require(
                inode.file_type == 1 && inode.extents && inode.size >= volume.block_bytes as u64,
            )?;
            let Mapping::Data(block) = reader.map(&inode, 0)? else {
                return Err(FsError::Io);
            };
            let journal = reader.scratch(block)?;
            require(
                journal[..8] == [0xc0, 0x3b, 0x39, 0x98, 0, 0, 0, 4]
                    && journal[12..16] == (volume.block_bytes as u32).to_be_bytes(),
            )?;
            if journal[28..32] != [0; 4] {
                return Err(FsError::Busy);
            }
            return Ok(prepared.volume);
        }
        let placement = volume.journal_placement(sb)?;
        let mut scratch = Allocation::new(volume.block_bytes, 1)?;
        let journal = volume.open_journal(sb, &placement, scratch.as_mut_slice())?;
        // A dirty journal without the ext4 recovery flag is inconsistent.
        require(!journal.needs_replay())?;
        let mut reader = Reader::new(volume)?;
        reader.inode(JOURNAL_INODE)?;
        for block in placement.first..placement.end {
            reader.data_block(block)?;
        }
        Ok(prepared.volume)
    }

    fn probe_span(disk: Span, mode: MountMode) -> FsResult<Self> {
        let mut prepared = Self::prepare_span(disk, mode).inspect_err(|error| {
            if mode.is_system() {
                crate::klog::public!("ext4: volume superblock validation failed: {error:?}");
            }
        })?;
        #[cfg(not(feature = "qualification"))]
        if matches!(mode, MountMode::SystemRoot)
            && let Some(cache) = prepared.volume.cache.as_deref_mut()
        {
            cache.size_for_root();
        }
        let writable = mode.starts_writable();
        if writable || prepared.recover || prepared.restore {
            let placement = Owned::new(
                prepared
                    .volume
                    .recover_journal(prepared.superblock(), prepared.recover, prepared.restore)
                    .inspect_err(|error| {
                        if mode.is_system() {
                            crate::klog::public!(
                                "ext4: system volume journal setup failed: {error:?}"
                            );
                        }
                    })?,
            )?;
            let volume = &mut prepared.volume;
            *volume.runtime.as_mut().unwrap().placement.get_mut() = Some(placement);
            if prepared.recover {
                volume.recover_orphans(true)?;
            }
            volume.clear_system_backup().inspect_err(|error| {
                if mode.is_system() {
                    crate::klog::public!(
                        "ext4: system volume checkpoint cleanup failed: {error:?}"
                    );
                }
            })?;
            if !writable {
                // The volume is still exclusively owned. Runtime publication
                // is a separate step that always starts with a read-only root.
                *volume.runtime.as_mut().unwrap().placement.get_mut() = None;
                crate::klog::public!("ext4: recovered system root before read-only mount");
            }
        }
        Ok(prepared.volume)
    }

    /// Decode geometry without replay, flushes, or publication.
    fn prepare_span(disk: Span, mode: MountMode) -> FsResult<PreparedVolume> {
        let geometry = disk.geometry();
        let sector = u64::from(geometry.logical_size);
        let system = mode.is_system();
        let writable = mode.starts_writable();
        let journaled = system || writable;
        // Keep the primary ext4 superblock and its CRC in one aligned
        // device request, including recovery flag and checkpoint updates.
        if (system && sector != 512) || (!system && writable && sector != 4096) {
            return Err(FsError::Unsupported);
        }
        require(matches!(sector, 512 | 1024 | 2048 | 4096))?;
        let start = 1024 / sector;
        let end = 2048u64.div_ceil(sector);
        let mut scratch = Allocation::new(((end - start) * sector) as usize, 1)?;
        disk.read(start, scratch.as_mut_slice())
            .map_err(disk_error)?;
        let offset = (1024 % sector) as usize;
        let primary = &scratch.as_slice()[offset..offset + SUPERBLOCK_BYTES];
        if word(primary, 0x38) == 0xef53 && dword(primary, 0x64) & 0x400 == 0 {
            crate::klog::public!(
                "ext4: primary superblock does not advertise required metadata_csum"
            );
        }
        let mut previous = None;
        if system && !valid_superblock(primary) {
            let mut backup = Allocation::new(SUPERBLOCK_BYTES, 1)?;
            disk.read(0, backup.as_mut_slice()).map_err(disk_error)?;
            require(
                valid_superblock(backup.as_slice()) && same_superblock(primary, backup.as_slice()),
            )?;
            let (first, second) = primary.split_at(512);
            let (old_first, old_second) = backup.as_slice().split_at(512);
            require((first == old_first) ^ (second == old_second))?;
            previous = Some(backup);
        }
        let sb = previous
            .as_ref()
            .map_or(primary, |backup| backup.as_slice());
        require(valid_superblock(sb))?;
        let compat = dword(sb, 0x5c);
        let incompat = dword(sb, 0x60);
        let ro_compat = dword(sb, 0x64);
        let recover = journaled && incompat & RECOVER != 0;
        let enabled = [compat, incompat, ro_compat];
        let required = [if journaled { 4 } else { 0 }, 0x42, 0x443];
        let native = [
            required[0] | EXT_ATTR,
            required[1] | if journaled { RECOVER } else { 0 },
            required[2],
        ];
        let allowed = if mode.allows_linux_features() {
            [
                native[0] | RESIZE_INODE | DIR_INDEX | ORPHAN_FILE,
                native[1] | DESC_64BIT | FLEX_BG | CSUM_SEED,
                native[2] | HUGE_FILE | DIR_NLINK | ORPHAN_PRESENT,
            ]
        } else {
            native
        };
        let fits = |profile: [u32; 3]| {
            (0..3).all(|i| enabled[i] & required[i] == required[i] && enabled[i] & !profile[i] == 0)
        };
        let linux = if fits(native) {
            None
        } else if fits(allowed) {
            if ro_compat & ORPHAN_PRESENT != 0
                || !writable && (recover || dword(sb, LAST_ORPHAN) != 0)
            {
                crate::klog::public!(
                    "ext4: mount blocked by pending recovery (needs_recovery={}, orphan_present={}, legacy_orphans={})",
                    recover,
                    ro_compat & ORPHAN_PRESENT != 0,
                    dword(sb, LAST_ORPHAN) != 0,
                );
                return Err(FsError::Busy);
            }
            // Clean internal Linux journals use inode 8. No journal replay is
            // performed for the Linux layout.
            require(
                dword(sb, 0xe0) == JOURNAL_INODE
                    && dword(sb, 0xe4) == 0
                    && sb[0xd0..0xe0].iter().all(|&byte| byte == 0),
            )?;
            let desc_bytes = if incompat & DESC_64BIT != 0 {
                require(word(sb, 0xfe) == 64 && dword(sb, 0x150) == 0)?;
                64
            } else {
                require(matches!(word(sb, 0xfe), 0 | 32))?;
                DESC_BYTES
            };
            let flex_shift = if incompat & FLEX_BG != 0 {
                sb[0x174]
            } else {
                0
            };
            require(flex_shift < 32)?;
            Some(LinuxLayout {
                desc_bytes: core::num::NonZeroU8::new(desc_bytes as u8).unwrap(),
                reserved_gdt: if compat & RESIZE_INODE != 0 {
                    word(sb, 0xce)
                } else {
                    0
                },
                flex_shift,
                inode_features: u8::from(compat & DIR_INDEX != 0)
                    | (u8::from(ro_compat & HUGE_FILE != 0) << 1)
                    | (u8::from(ro_compat & DIR_NLINK != 0) << 2),
            })
        } else {
            crate::klog::public!("ext4: mount rejected by superblock feature checks");
            features::log_rejection(enabled, required, allowed);
            return Err(FsError::Unsupported);
        };
        require(
            word(sb, 0x3a) == 1
                && (recover || dword(sb, LAST_ORPHAN) == 0)
                && dword(sb, 0x194) == 0,
        )?;
        let log = dword(sb, 0x18);
        require(log == dword(sb, 0x1c) && log <= MAX_BLOCK_BYTES.ilog2() - 10)?;
        let block_bytes = 1024usize << log;
        if !(block_bytes as u64).is_multiple_of(sector) {
            return Err(FsError::Unsupported);
        }
        let sectors_per_block = block_bytes as u64 / sector;
        if linux.is_some() && writable {
            let mut reserved = [0; SUPERBLOCK_BYTES];
            disk.read(0, &mut reserved).map_err(disk_error)?;
            // Leave existing boot code alone when reserving the recovery area.
            if recover || previous.is_some() {
                if !valid_superblock(&reserved) || !same_superblock(sb, &reserved) {
                    return Err(FsError::Busy);
                }
            } else if reserved.iter().any(|&byte| byte != 0)
                && (!valid_superblock(&reserved) || !same_superblock(sb, &reserved))
            {
                return Err(FsError::Unsupported);
            }
        }
        let first = dword(sb, 0x14);
        let blocks = dword(sb, 4);
        require(first == u32::from(block_bytes == 1024) && blocks > first + 1)?;
        require(u64::from(blocks) * sectors_per_block <= geometry.blocks)?;
        require(dword(sb, 0x48) == 0 && dword(sb, 0x4c) == 1 && word(sb, 0x58) == 256)?;
        if linux.is_none() {
            require(matches!(word(sb, 0xfe), 0 | 32) && word(sb, 0xce) == 0)?;
        }
        let blocks_per_group = dword(sb, 0x20);
        let inodes_per_group = dword(sb, 0x28);
        let bitmap_bits = (block_bytes * 8) as u32;
        let inodes_per_block = (block_bytes / INODE_BYTES) as u32;
        require(
            (8..=bitmap_bits).contains(&blocks_per_group)
                && blocks_per_group.is_multiple_of(8)
                && blocks_per_group == dword(sb, 0x24)
                && (8..=bitmap_bits).contains(&inodes_per_group)
                && inodes_per_group.is_multiple_of(8)
                && inodes_per_group.is_multiple_of(inodes_per_block),
        )?;
        let groups = (blocks - first).div_ceil(blocks_per_group);
        let inodes = dword(sb, 0);
        let first_normal_inode = dword(sb, 0x54);
        require(
            u64::from(inodes) == u64::from(groups) * u64::from(inodes_per_group)
                && (11..=inodes).contains(&first_normal_inode),
        )?;
        let desc_bytes = linux.as_ref().map_or(DESC_BYTES, LinuxLayout::desc_bytes);
        let descriptor_blocks = groups.div_ceil((block_bytes / desc_bytes) as u32);
        require(descriptor_blocks < blocks - first)?;
        let mut volume = Self {
            executable_paging: true,
            disk,
            sectors_per_block,
            block_bytes,
            blocks,
            first,
            blocks_per_group,
            inodes,
            inodes_per_group,
            groups,
            descriptor_blocks,
            inode_table_blocks: inodes_per_group / inodes_per_block,
            first_normal_inode,
            seed: if incompat & CSUM_SEED != 0 {
                dword(sb, 0x270)
            } else {
                crc32c(u32::MAX, &sb[0x68..0x78])
            },
            runtime: None,
            linux,
            cache: if system {
                Owned::new(cache::Cache::new()).ok()
            } else {
                None
            },
        };
        if journaled && (volume.linux.is_none() || writable) {
            volume.runtime = Some(Owned::new(JournalRuntime {
                placement: Lock::new(None),
                checkpoint: CheckpointGate::new(),
                writes: Lock::new(PendingWrites::default()),
                mapped: Lock::new(crate::directory_index::Index::new()),
                mapped_cursor: Lock::new(None),
                eviction_cursor: Lock::new(None),
                mapped_count: core::sync::atomic::AtomicU64::new(0),
                rolling: Lock::new(None),
                orphans: orphans::Orphans::new(),
                namespace: crate::vfs::Sleeping::new(()),
                orphan_retry: crate::process::TaskDeadline::new()?,
            })?);
        }
        let restore = previous.is_some();
        Ok(PreparedVolume {
            volume,
            superblock: previous.unwrap_or(scratch),
            offset: if restore { 0 } else { offset },
            restore,
            recover,
        })
    }

    fn journal(&self) -> Option<&JournalPlacement> {
        let placement = self.runtime.as_ref()?.placement.lock();
        let ptr = core::ptr::from_ref(placement.as_deref()?);
        // SAFETY: after a Volume is shared its placement is installed once,
        // never removed or modified. The allocation is owned by this Volume.
        Some(unsafe { &*ptr })
    }

    /// Initialize the rolling cursor from the clean journal under the writer
    /// gate. Mount-time replay always finishes before the first plan.
    fn journal_capacity(&self, sb: &[u8]) -> FsResult<usize> {
        let runtime = self.writable_runtime()?;
        if let Some(rolling) = runtime.rolling.lock().as_ref() {
            return Ok(rolling.capacity());
        }
        let mut scratch = Allocation::new(self.block_bytes, 1)?;
        let journal = self.open_journal(sb, self.journal().unwrap(), scratch.as_mut_slice())?;
        require(!journal.needs_replay())?;
        let capacity = journal.capacity();
        *runtime.rolling.lock() = Some(RollingJournal::new(journal));
        Ok(capacity)
    }

    /// Called by the boot-volume owner with remount and power attempts
    /// serialized. Keep the existing mount and publish writes only once the
    /// journal and its worker are ready. All fallible steps precede publication.
    pub(crate) fn remount_root(&'static self) -> FsResult<()> {
        let runtime = self.runtime.as_ref().ok_or(FsError::Unsupported)?;
        let _checkpoint = runtime.checkpoint.write()?;
        if self.writable_data() {
            return Ok(());
        }
        let mut primary = Allocation::new(SUPERBLOCK_BYTES, 1)?;
        self.disk
            .read(2, primary.as_mut_slice())
            .map_err(disk_error)?;
        let sb = primary.as_slice();
        require(
            valid_superblock(sb) && dword(sb, 0x60) & RECOVER == 0 && dword(sb, LAST_ORPHAN) == 0,
        )?;
        let placement = Owned::new(self.recover_journal(sb, false, false)?)?;
        // The clean primary and journal are stable. The reserved recovery
        // area is safe to invalidate, and the write checks media writability.
        self.clear_system_backup()?;
        let worker = self.construct_orphan_worker()?;
        *runtime.placement.lock() = Some(placement);
        // SAFETY: the boot namespace permanently pins this volume. The
        // private worker has exactly one owner and its journal is installed.
        unsafe { crate::task::publish_worker(worker) };
        Ok(())
    }

    fn read_block(&self, block: u32, dst: &mut [u8]) -> FsResult<()> {
        if self.read_pending(block, dst) {
            return Ok(());
        }
        self.read_home_block(block, dst)
    }

    fn read_pending(&self, block: u32, dst: &mut [u8]) -> bool {
        self.runtime.as_ref().is_some_and(|runtime| {
            runtime.writes.lock().read(block, dst)
                || runtime
                    .rolling
                    .lock()
                    .as_ref()
                    .is_some_and(|rolling| rolling.read(block, dst))
        })
    }

    fn read_home_block(&self, block: u32, dst: &mut [u8]) -> FsResult<()> {
        require(block < self.blocks)?;
        debug_assert_eq!(dst.len(), self.block_bytes);
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::visit(crate::m23_tests::Work::DiskRead);
        self.disk
            .read(u64::from(block) * self.sectors_per_block, dst)
            .map_err(disk_error)
    }

    fn write_block(&self, block: u32, src: &[u8]) -> Result<(), WriteError> {
        if block >= self.blocks || src.len() != self.block_bytes {
            return Err(WriteError::NotSubmitted(BlockError::InvalidRange));
        }
        if let Some(cache) = &self.cache {
            cache.invalidate(block);
        }
        self.disk
            .write(u64::from(block) * self.sectors_per_block, src)
    }

    pub(crate) fn reclaim_cache(&self, target: u64) {
        if let Some(cache) = &self.cache {
            cache.reclaim(target);
        }
    }

    fn read_cached(&self, block: u32, dst: &mut [u8]) -> FsResult<()> {
        if self.read_pending(block, dst) {
            return Ok(());
        }
        // Recovery flag updates use sector writes to the primary superblock.
        let Some(cache) = self.cache.as_ref().filter(|_| block != self.first) else {
            return self.read_home_block(block, dst);
        };
        if !cache.get(block, dst) {
            self.read_home_block(block, dst)?;
            cache.insert(block, dst);
        }
        Ok(())
    }

    /// Replace the primary superblock on a 512-byte system volume. The boot
    /// area belongs to the backup protocol. A checkpoint never overwrites it.
    fn write_system_superblock(
        &self,
        previous: &[u8],
        next: &[u8],
        backup: SuperblockBackup,
    ) -> Result<(), WriteError> {
        debug_assert_eq!((self.sectors_per_block, self.block_bytes), (8, 4096));
        let save = match backup {
            SuperblockBackup::Previous => previous,
            SuperblockBackup::Checkpoint => next,
        };
        self.disk.write(0, save)?;
        self.disk.flush().map_err(WriteError::MayHaveWritten)?;
        #[cfg(feature = "m23-tests")]
        {
            let old_pending = dword(previous, 0x60) & RECOVER != 0;
            let new_pending = dword(next, 0x60) & RECOVER != 0;
            let phase = match (old_pending, new_pending) {
                (false, true) => 0,
                (true, true) if previous != next => 1,
                (true, false) => 2,
                _ => 3,
            };
            if let Some(half) = crate::m23_tests::m25_cut_sector(phase) {
                self.disk
                    .write(2 + half as u64, &next[half * 512..(half + 1) * 512])?;
                self.disk.flush().map_err(WriteError::MayHaveWritten)?;
                crate::log!(
                    "M25a superblock phase={} sector={} stable; awaiting power cut\n",
                    phase,
                    half
                );
                crate::arch::halt();
            }
        }
        self.disk
            .write(2, next)
            .map_err(|error| WriteError::MayHaveWritten(error.cause()))
    }

    /// Invalidate the backup after the complete primary is durable.
    fn clear_system_backup(&self) -> FsResult<()> {
        if self.sectors_per_block == 8 {
            let zero = [0; SUPERBLOCK_BYTES];
            let bytes = if self.linux.is_some() {
                &zero[..]
            } else {
                &zero[..512]
            };
            self.disk
                .write(0, bytes)
                .map_err(|error| disk_error(error.cause()))?;
            self.disk.flush().map_err(disk_error)?;
        }
        Ok(())
    }

    fn journal_placement(&self, sb: &[u8]) -> FsResult<JournalPlacement> {
        if self.block_bytes != 4096
            || dword(sb, 0xe0) != JOURNAL_INODE
            || dword(sb, 0xe4) != 0
            || sb[0xd0..0xe0].iter().any(|&byte| byte != 0)
            || sb[0xfd] != 1
        {
            return Err(FsError::Unsupported);
        }
        if self.linux.is_some() {
            return self.linux_journal_placement(sb);
        }
        let root = &sb[0x10c..0x148];
        // The bootstrap map is entirely within the checksummed superblock.
        // It is therefore readable while a checkpoint is partway complete.
        if word(root, 0) != EXTENT_MAGIC
            || word(root, 2) != 1
            || word(root, 4) != 4
            || word(root, 6) != 0
            || dword(root, 12) != 0
            || word(root, 18) != 0
        {
            return Err(FsError::Unsupported);
        }
        let len = u32::from(word(root, 16));
        let first = dword(root, 20);
        let end = first.checked_add(len).ok_or(FsError::Io)?;
        require(
            (1024..=32768).contains(&len)
                && dword(sb, 0x148) == 0
                && dword(sb, 0x14c) == len * self.block_bytes as u32
                && first >= self.first
                && end <= self.blocks,
        )?;
        let mut reader = Reader::new(self)?;
        let group = reader.group((first - self.first) / self.blocks_per_group)?;
        let (group_start, group_end) = self.group_span(group.number);
        let table_end = group.inode_table + self.inode_table_blocks;
        // A contiguous journal in one group can be checked without depending
        // on that group's free-space counters or allocation bitmap during replay.
        require(
            first - group_start >= self.reserved_prefix(group.number)
                && end <= group_end
                && !(first..end).contains(&group.block_bitmap)
                && !(first..end).contains(&group.inode_bitmap)
                && (end <= group.inode_table || first >= table_end),
        )?;
        let inode_group = reader.group(0)?;
        let inodes = inode_group.inode_table;
        let idx = (JOURNAL_INODE - 1) as usize * INODE_BYTES;
        let inode_block = inodes + (idx / self.block_bytes) as u32;
        let inode_offset = idx % self.block_bytes;
        let raw: [u8; INODE_BYTES] = reader.scratch(inode_block)?
            [inode_offset..inode_offset + INODE_BYTES]
            .try_into()
            .unwrap();
        let inode = self.decode_inode(JOURNAL_INODE, raw)?;
        require(
            inode.file_type == 1
                && inode.links == 1
                && inode.orphan_next == 0
                && inode.extents
                && inode.root == root
                && inode.size == len as u64 * self.block_bytes as u64,
        )?;
        drop(reader);

        Ok(JournalPlacement {
            first,
            end,
            inode_block,
            inode_offset,
            inode: raw,
            groups: [group, inode_group],
            extent_leaf: None,
        })
    }

    fn linux_journal_placement(&self, sb: &[u8]) -> FsResult<JournalPlacement> {
        let mut reader = Reader::new(self)?;
        let inode_group = reader.group(0)?;
        let (inode_block, inode_offset) = self.inode_address(inode_group, JOURNAL_INODE);
        let raw: [u8; INODE_BYTES] = reader.scratch(inode_block)?
            [inode_offset..inode_offset + INODE_BYTES]
            .try_into()
            .unwrap();
        let inode = self.decode_inode(JOURNAL_INODE, raw)?;
        require(
            inode.file_type == 1
                && inode.links == 1
                && inode.orphan_next == 0
                && inode.extents
                && inode.root == sb[0x10c..0x148]
                && inode.size == (u64::from(dword(sb, 0x148)) << 32 | u64::from(dword(sb, 0x14c)))
                && inode.size.is_multiple_of(self.block_bytes as u64),
        )?;
        let capacity = u32::try_from(inode.size / self.block_bytes as u64)
            .map_err(|_| FsError::Unsupported)?;
        require((1024..self.blocks).contains(&capacity))?;
        let root = &inode.root;
        require(word(root, 0) == EXTENT_MAGIC && word(root, 4) == 4)?;
        let leaf = match word(root, 6) {
            0 => None,
            1 if word(root, 2) == 1 => {
                require(dword(root, 12) == 0 && word(root, 20) == 0)?;
                Some(dword(root, 16))
            }
            _ => return Err(FsError::Unsupported),
        };
        let extents = if let Some(block) = leaf {
            require((self.first..self.blocks).contains(&block))?;
            let group = reader.group((block - self.first) / self.blocks_per_group)?;
            require(self.is_data_address(group, block))?;
            let index = (block - self.group_span(group.number).0) as usize;
            require(
                reader
                    .flex_metadata(group.number)?
                    .is_none_or(|bits| bits[index / 8] & (1 << (index % 8)) == 0),
            )?;
            reader.scratch(block)?
        } else {
            root
        };
        let slots = usize::from(word(extents, 4));
        let count = usize::from(word(extents, 2));
        let tail = 12 + slots * 12;
        require(
            word(extents, 0) == EXTENT_MAGIC
                && word(extents, 6) == 0
                && (1..=slots).contains(&count)
                && tail <= extents.len() - if leaf.is_some() { 4 } else { 0 },
        )?;
        if leaf.is_some() {
            require(crc32c(inode.seed, &extents[..tail]) == dword(extents, tail))?;
        }
        let first = dword(extents, 20);
        let end = first.checked_add(capacity).ok_or(FsError::Overflow)?;
        require(first > self.first && end <= self.blocks)?;
        let mut logical = 0u32;
        for extent in extents[12..12 + count * 12].as_chunks::<12>().0 {
            let len = u32::from(word(extent, 4));
            require(
                (1..=32768).contains(&len)
                    && dword(extent, 0) == logical
                    && word(extent, 6) == 0
                    && dword(extent, 8) == first + logical,
            )?;
            logical = logical.checked_add(len).ok_or(FsError::Overflow)?;
            require(logical <= capacity)?;
        }
        require(logical == capacity && leaf.is_none_or(|block| !(first..end).contains(&block)))?;
        let group = reader.group((first - self.first) / self.blocks_per_group)?;
        let last_group = (end - 1 - self.first) / self.blocks_per_group;
        for number in group.number..=last_group {
            let (group_start, group_end) = self.group_span(number);
            let layout = reader.group(number)?;
            let from = first.max(group_start);
            let to = end.min(group_end);
            require(
                from - group_start >= self.reserved_prefix(number)
                    && !(from..to).contains(&layout.block_bitmap)
                    && !(from..to).contains(&layout.inode_bitmap)
                    && (to <= layout.inode_table
                        || from >= layout.inode_table + self.inode_table_blocks),
            )?;
            if let Some(bits) = reader.flex_metadata(number)? {
                require(
                    (from - group_start..to - group_start)
                        .all(|index| bits[index as usize / 8] & (1 << (index % 8)) == 0),
                )?;
            }
        }
        Ok(JournalPlacement {
            first,
            end,
            inode_block,
            inode_offset,
            inode: raw,
            groups: [group, inode_group],
            extent_leaf: leaf,
        })
    }

    fn open_journal(
        &self,
        sb: &[u8],
        placement: &JournalPlacement,
        scratch: &mut [u8],
    ) -> FsResult<jbd2::Journal> {
        self.read_block(placement.first, scratch)?;
        jbd2::Journal::open::<FsError>(
            scratch,
            placement.end - placement.first,
            sb[0x68..0x78].try_into().unwrap(),
        )
        .map_err(journal_error)
    }

    fn recover_journal(
        &self,
        sb: &[u8],
        recover: bool,
        restore: bool,
    ) -> FsResult<JournalPlacement> {
        let placement = self.journal_placement(sb).inspect_err(|error| {
            crate::klog::public!("ext4: journal inode or extent validation failed ({error:?})");
        })?;
        let first = placement.first;
        let end = placement.end;
        let mut storage = JournalStorage {
            volume: self,
            placement: &placement,
            sb,
            not_submitted: false,
        };
        let mut scratch = Allocation::new(self.block_bytes, 1)?;
        let mut journal = match self.open_journal(sb, &placement, scratch.as_mut_slice()) {
            Err(FsError::Unsupported) if self.linux.is_some() && !recover && !restore => {
                self.validate_journal_allocation(&placement)?;
                let uuid = sb[0x68..0x78].try_into().unwrap();
                jbd2::Journal::enable_checksums_on_clean::<FsError>(
                    scratch.as_mut_slice(),
                    end - first,
                    uuid,
                )
                .map_err(journal_error)?;
                // All journal superblock fields changed by the conversion fit
                // within its first logical sector.
                let journal = jbd2::Journal::open::<FsError>(scratch.as_slice(), end - first, uuid)
                    .map_err(journal_error)?;
                self.disk
                    .write(
                        u64::from(first) * self.sectors_per_block,
                        &scratch.as_slice()[..512],
                    )
                    .map_err(|error| disk_error(error.cause()))?;
                self.disk.flush().map_err(disk_error)?;
                journal
            }
            result => result.inspect_err(|error| {
                crate::klog::public!("ext4: journal superblock validation failed ({error:?})");
            })?,
        };
        require(recover || !journal.needs_replay())?;
        let mut descriptor = journal
            .needs_replay()
            .then(|| Allocation::new(self.block_bytes, 1))
            .transpose()?;
        if restore {
            if let Some(descriptor) = &mut descriptor {
                journal
                    .validate_replay_detail(
                        &mut storage,
                        descriptor.as_mut_slice(),
                        scratch.as_mut_slice(),
                    )
                    .map_err(|(error, fault)| {
                        if let Some(fault) = fault {
                            crate::klog::public!(
                                "ext4: journal validation failed at sequence {} block {}",
                                fault.sequence,
                                fault.block
                            );
                        }
                        journal_error(error)
                    })?;
            }
            // Retain the durable backup until both primary sectors are stable.
            self.disk
                .write(2, sb)
                .map_err(|error| disk_error(error.cause()))?;
            self.disk.flush().map_err(disk_error)?;
            crate::klog::public!("ext4: restored primary superblock");
        }
        if let Some(mut descriptor) = descriptor {
            journal
                .replay_detail(
                    &mut storage,
                    descriptor.as_mut_slice(),
                    scratch.as_mut_slice(),
                )
                .map_err(|(error, fault)| {
                    if let Some(fault) = fault {
                        crate::klog::public!(
                            "ext4: journal replay failed at sequence {} block {}",
                            fault.sequence,
                            fault.block
                        );
                    }
                    journal_error(error)
                })?;
            if restore {
                crate::klog::public!("ext4: replayed committed transactions");
            } else {
                crate::klog::event(format_args!("ext4: replayed committed transactions"));
            }
        }

        // Validate the live allocation bitmap after completing any checkpoint.
        // Only now can it be expected to match the descriptor checksum.
        self.validate_journal_allocation(&placement)?;
        if recover {
            self.read_block(self.first, scratch.as_mut_slice())?;
            if dword(scratch.as_slice(), 1024 + LAST_ORPHAN) == 0 {
                let mut may_have_written = false;
                self.stage_recovery_flag(
                    scratch.as_mut_slice(),
                    false,
                    SuperblockBackup::Previous,
                    &mut may_have_written,
                )?;
                self.disk.flush().map_err(disk_error)?;
            }
        } else {
            self.disk.flush().map_err(disk_error)?;
        }
        Ok(placement)
    }

    fn validate_journal_allocation(&self, placement: &JournalPlacement) -> FsResult<()> {
        let mut reader = Reader::new(self)?;
        reader.inode(JOURNAL_INODE).inspect_err(|error| {
            crate::klog::public!("ext4: journal inode allocation check failed ({error:?})");
        })?;
        if let Some(block) = placement.extent_leaf {
            reader.data_block(block).inspect_err(|error| {
                crate::klog::public!(
                    "ext4: journal extent tree block {block} failed allocation check ({error:?})"
                );
            })?;
        }
        for block in placement.first..placement.end {
            reader.data_block(block).inspect_err(|error| {
                crate::klog::public!(
                    "ext4: journal data block {block} failed allocation check ({error:?})"
                );
            })?;
        }
        Ok(())
    }

    /// Updates the caller's publication flag as soon as a write may have
    /// reached the device. The caller makes the new primary flag stable.
    fn stage_recovery_flag(
        &self,
        block: &mut [u8],
        pending: bool,
        backup: SuperblockBackup,
        may_have_written: &mut bool,
    ) -> FsResult<()> {
        debug_assert_eq!((self.first, block.len()), (0, 4096));
        let (boot, rest) = block.split_at_mut(SUPERBLOCK_OFFSET);
        let sb = &mut rest[..SUPERBLOCK_BYTES];
        require(valid_superblock(sb))?;
        if self.sectors_per_block == 8 {
            boot.copy_from_slice(sb);
        }
        set_recovery(sb, pending);
        let write = if self.sectors_per_block == 8 {
            self.write_system_superblock(boot, sb, backup)
        } else {
            self.disk.write(0, block)
        };
        match write {
            Ok(()) => *may_have_written = true,
            Err(WriteError::MayHaveWritten(error)) => {
                *may_have_written = true;
                return Err(disk_error(error));
            }
            Err(WriteError::NotSubmitted(error)) => return Err(disk_error(error)),
        }
        #[cfg(feature = "m23-tests")]
        if pending {
            crate::m23_tests::fs007_pause(crate::m23_tests::Fs007Phase::RecoveryFlush);
        }
        Ok(())
    }

    /// Wait for the active checkpoint, issue a hardware flush, then retain
    /// the gate so no transaction can dirty native storage after success.
    pub(crate) fn power_flush(&self, force: bool) -> FsResult<PowerFlush<'_>> {
        let runtime = self.writable_runtime()?;
        let checkpoint = match runtime.checkpoint.write() {
            Err(FsError::Io) if force => {
                return Ok(PowerFlush {
                    checkpoint: None,
                    volume: self,
                    lost: true,
                });
            }
            result => result?,
        };
        let flushed = self
            .flush_pending(runtime, &checkpoint)
            .and_then(|()| self.flush_mapped(&checkpoint, None))
            .and_then(|()| self.drain_checkpoint(&checkpoint))
            .and_then(|()| self.disk.flush().map_err(disk_error));
        let lost = force && flushed == Err(FsError::Io);
        if !lost {
            flushed?;
        }
        Ok(PowerFlush {
            checkpoint: Some(checkpoint),
            volume: self,
            lost,
        })
    }

    pub(crate) fn linux_mode_permissions(&self) -> bool {
        self.linux.is_some()
    }

    pub fn writable_data(&self) -> bool {
        self.journal().is_some()
    }

    fn write_checkpoint(&self) -> FsResult<gate::Guard<'_>> {
        let runtime = self.writable_runtime()?;
        let guard = runtime.checkpoint.write()?;
        self.flush_pending(runtime, &guard)?;
        Ok(guard)
    }

    fn flush_pending(&self, runtime: &JournalRuntime, guard: &gate::Guard<'_>) -> FsResult<()> {
        if runtime.writes.lock().is_empty() {
            return Ok(());
        }
        let tx = Transaction::on_disk(self).inspect_err(|error| {
            if !matches!(error, FsError::NoMemory | FsError::Cancelled) {
                guard.fail();
            }
        })?;
        let admitted = guard.admit_commit()?;
        tx.commit_pending(&admitted, &runtime.writes)?;
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::visit(crate::m23_tests::Work::WriteCommit);
        Ok(())
    }

    /// Checkpoint the oldest transaction, or drain all committed transactions.
    /// The writer gate excludes both competing commits and home readers.
    fn checkpoint_committed(&self, guard: &gate::Guard<'_>, drain: bool) -> FsResult<()> {
        let runtime = self.writable_runtime()?;
        if runtime
            .rolling
            .lock()
            .as_ref()
            .is_none_or(RollingJournal::is_empty)
        {
            return Ok(());
        }
        let admitted = guard.admit_commit()?;
        let mut scratch = Allocation::new(self.block_bytes, 1)?;
        let mut storage = JournalStorage {
            volume: self,
            placement: self.journal().unwrap(),
            sb: &[],
            not_submitted: false,
        };
        let mut rolling = runtime.rolling.lock().take().unwrap();
        #[cfg(feature = "m23-tests")]
        let _failure = crate::m23_tests::writeback_checkpoint();
        let result = (|| {
            loop {
                rolling.checkpoint(&mut storage, scratch.as_mut_slice())?;
                if rolling.is_empty() || !drain {
                    return Ok(());
                }
            }
        })();
        let outstanding = !rolling.is_empty();
        let failed = rolling.failed();
        *runtime.rolling.lock() = Some(rolling);
        if failed
            || result
                .as_ref()
                .is_err_and(|error| !matches!(error, FsError::NoMemory | FsError::Cancelled))
        {
            admitted.fail();
        } else if outstanding {
            runtime.orphans.schedule();
        }
        result
    }

    /// Finish native writeback while retaining exclusive mutation admission.
    fn drain_checkpoint(&self, guard: &gate::Guard<'_>) -> FsResult<()> {
        self.checkpoint_committed(guard, true)?;
        let mut primary = Allocation::new(self.block_bytes, 1)?;
        self.read_home_block(self.first, primary.as_mut_slice())?;
        let sb = &primary.as_slice()[SUPERBLOCK_OFFSET..2 * SUPERBLOCK_OFFSET];
        if dword(sb, 0x60) & RECOVER == 0 || dword(sb, LAST_ORPHAN) != 0 {
            return Ok(());
        }
        let admitted = guard.admit_commit()?;
        let mut may_have_written = false;
        let result = (|| {
            #[cfg(feature = "m23-tests")]
            crate::m23_tests::cut_m24_marker(true);
            #[cfg(feature = "m23-tests")]
            crate::m23_tests::fs007_pause(crate::m23_tests::Fs007Phase::Clear);
            self.stage_recovery_flag(
                primary.as_mut_slice(),
                false,
                SuperblockBackup::Previous,
                &mut may_have_written,
            )?;
            self.disk.flush().map_err(disk_error)?;
            self.clear_system_backup()
        })();
        if result.is_err() && may_have_written {
            admitted.fail();
        }
        result
    }

    pub(crate) fn fsync(&self) -> FsResult<()> {
        if !self.writable_data() {
            return self.check_checkpoint();
        }
        let guard = self.write_checkpoint()?;
        self.flush_mapped(&guard, None)
    }

    fn writable_runtime(&self) -> FsResult<&JournalRuntime> {
        if !self.writable_data() {
            return Err(FsError::ReadOnly);
        }
        Ok(self.runtime.as_deref().unwrap())
    }

    fn read_checkpoint(&self) -> FsResult<Option<gate::Guard<'_>>> {
        self.runtime
            .as_ref()
            .map(|runtime| runtime.checkpoint.read())
            .transpose()
    }

    pub(crate) fn namespace_lock(&self) -> FsResult<Option<crate::vfs::Guard<'_, ()>>> {
        self.runtime
            .as_ref()
            .map(|runtime| runtime.namespace.lock())
            .transpose()
    }

    pub(crate) fn check_checkpoint(&self) -> FsResult<()> {
        match &self.runtime {
            Some(runtime) => runtime.checkpoint.check(),
            None => Ok(()),
        }
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn removable_attachment(&self) -> bool {
        self.disk.removable_attachment()
    }

    /// Transport retirement has already made all new device I/O fail.
    /// Close cache admission and release workers even if open locations
    /// still retain this volume after the namespace detaches it.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn device_lost(&self) {
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.checkpoint.device_lost();
            runtime.orphans.stop();
        }
    }

    pub fn write(&self, inode: &Inode, offset: u64, src: &[u8]) -> FsResult<usize> {
        self.write_vectored(inode, Some(offset), &[src], false)
    }

    pub(crate) fn append(&self, inode: &Inode, src: &[u8]) -> FsResult<usize> {
        self.write_vectored(inode, None, &[src], false)
    }

    pub(crate) fn write_vectored(
        &self,
        inode: &Inode,
        offset: Option<u64>,
        slices: &[&[u8]],
        buffered: bool,
    ) -> FsResult<usize> {
        let runtime = self.writable_runtime()?;
        let length = slices.iter().try_fold(0usize, |length, slice| {
            length.checked_add(slice.len()).ok_or(FsError::Overflow)
        })?;
        let limit = (1u64 << 32) * self.block_bytes as u64;
        let check_offset = |offset: u64| {
            if offset.checked_add(length as u64).ok_or(FsError::Overflow)? > limit {
                return Err(FsError::Overflow);
            }
            Ok(offset)
        };
        let offset = offset.map(check_offset).transpose()?;
        if length == 0 {
            return Ok(0);
        }
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::arm_fs007();
        let buffered = buffered && self.cache.is_some();
        #[cfg(feature = "m23-tests")]
        let buffered = buffered && !crate::m23_tests::force_durable_write();
        let (guard, size) = self.resize_checkpoint(inode.number, buffered, |size| {
            Ok(size.max(check_offset(offset.unwrap_or(size))? + length as u64))
        })?;
        let offset = match (offset, size) {
            (Some(at), _) | (None, Some(at)) => at,
            (None, None) => check_offset(Reader::new(self)?.open_inode(inode.number)?.size)?,
        };
        let _change = runtime.orphans.change_content(inode.number)?;
        let mut input = WriteInput { slices, within: 0 };
        let mut written = 0;
        while written < length {
            if written != 0 && guard.cancelled() {
                return Ok(written);
            }
            let at = offset + written as u64;
            let lead = (at % self.block_bytes as u64) as usize;
            let blocks = (lead + length - written).div_ceil(self.block_bytes);
            let mut blocks = blocks.min(WRITE_BATCH_BLOCKS);
            let result = loop {
                let len = (blocks * self.block_bytes - lead).min(length - written);
                let mut pending = input;
                match self.prepare_write(inode, at, len, &mut pending) {
                    Err(FsError::TransactionTooLarge | FsError::NoSpace | FsError::NoMemory)
                        if blocks > 1 =>
                    {
                        blocks /= 2;
                    }
                    Ok(mut tx) if buffered => {
                        if guard.cancelled() {
                            break Err(FsError::Cancelled);
                        }
                        let idle = runtime.writes.lock().is_empty();
                        if tx.enqueue(&runtime.writes) {
                            if idle {
                                runtime.orphans.schedule();
                            }
                            break Ok((len, pending));
                        }
                        if idle {
                            // Unusually large metadata edits can fit the on-disk
                            // journal without fitting the bounded dirty cache.
                            break Self::commit_write(tx, &guard).map(|()| (len, pending));
                        }
                        drop(tx);
                        if let Err(error) = self.flush_pending(runtime, &guard) {
                            break Err(error);
                        }
                    }
                    Ok(tx) => break Self::commit_write(tx, &guard).map(|()| (len, pending)),
                    Err(error) => break Err(error),
                }
            };
            match result {
                Ok((len, next)) => {
                    if written == 0
                        && let Some(size) = size
                        && offset + length as u64 > size
                    {
                        self.finish_mapped_resize(runtime, inode.number, size);
                    }
                    self.update_mapped(inode.number, at, len, input);
                    written += len;
                    input = next;
                }
                Err(error) if written == 0 => return Err(error),
                Err(_) => return Ok(written),
            }
        }
        Ok(written)
    }

    fn commit_write(tx: Transaction<'_>, guard: &gate::Guard<'_>) -> FsResult<()> {
        tx.commit(guard)?;
        #[cfg(feature = "m23-tests")]
        crate::m23_tests::visit(crate::m23_tests::Work::WriteCommit);
        Ok(())
    }

    fn prepare_write(
        &self,
        inode: &Inode,
        mut at: u64,
        mut remaining: usize,
        input: &mut WriteInput<'_>,
    ) -> FsResult<Transaction<'_>> {
        let mut tx = Transaction::new(self)?;
        let mut reader = Reader::new(self)?;
        let mut current = reader.open_inode(inode.number)?;
        if !current.extents || current.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let old_root = current.root;
        let old_size = current.size;
        let end = at + remaining as u64;
        if end > old_size {
            self.clear_tail(&mut reader, &mut tx, &current, old_size)?;
        }
        let mut sectors = 0;
        while remaining != 0 {
            let within = (at % self.block_bytes as u64) as usize;
            let len = (self.block_bytes - within).min(remaining);
            let logical = (at / self.block_bytes as u64) as u32;
            let data = extents::materialize(&mut reader, &mut tx, &mut current, logical)?;
            input.copy_into(&mut tx.edit(data.block, data.clear)?[within..within + len]);
            sectors += i64::from(data.sectors);
            at += len as u64;
            remaining -= len;
        }
        if end > old_size || current.root != old_root || sectors != 0 {
            current.size = end.max(old_size);
            self.stage_inode(&mut reader, &mut tx, &current, sectors)?;
        }
        self.clear_set_id(&mut reader, &mut tx, &current)?;
        self.touch(&mut reader, &mut tx, &current, false, current_time())?;
        Ok(tx)
    }

    /// Clear S_ISUID and S_ISGID durably in the same transaction as regular-file
    /// content changes so privilege metadata cannot survive on modified data.
    fn clear_set_id(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        inode: &Inode,
    ) -> FsResult<()> {
        if inode.file_type != 1 || inode.permissions & SET_ID_BITS == 0 {
            return Ok(());
        }
        let group = reader.group((inode.number - 1) / self.inodes_per_group)?;
        let (block, at) = self.inode_address(group, inode.number);
        let raw = &mut tx.edit(block, false)?[at..at + INODE_BYTES];
        put_word(raw, 0, word(raw, 0) & !SET_ID_BITS);
        update_inode_checksum(raw, inode.seed);
        Ok(())
    }

    fn adjust_inode_blocks(&self, raw: &mut [u8], sectors: i64) -> FsResult<()> {
        let extended = self.linux.as_ref().is_some_and(LinuxLayout::huge_files);
        let unit = if dword(raw, 32) & 0x40000 != 0 {
            require(extended)?;
            self.block_bytes as i64 / 512
        } else {
            1
        };
        require(sectors % unit == 0)?;
        let high = word(raw, 116);
        require(extended || high == 0)?;
        let before = i64::from(dword(raw, 28)) | (i64::from(high) << 32);
        let after = before
            .checked_add(sectors / unit)
            .ok_or(FsError::Overflow)?;
        let limit = if extended {
            (1_i64 << 48) - 1
        } else {
            i64::from(u32::MAX)
        };
        if !(0..=limit).contains(&after) {
            return Err(FsError::Overflow);
        }
        put_dword(raw, 28, after as u32);
        put_word(raw, 116, (after >> 32) as u16);
        Ok(())
    }

    fn stage_inode(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        inode: &Inode,
        sectors: i64,
    ) -> FsResult<()> {
        let group = reader.group((inode.number - 1) / self.inodes_per_group)?;
        let (block, at) = self.inode_address(group, inode.number);
        let raw = &mut tx.edit(block, false)?[at..at + INODE_BYTES];
        self.adjust_inode_blocks(raw, sectors)?;
        put_dword(raw, 4, inode.size as u32);
        put_dword(raw, 108, (inode.size >> 32) as u32);
        raw[40..100].copy_from_slice(&inode.root);
        update_inode_checksum(raw, inode.seed);
        Ok(())
    }

    /// Size and timestamps come from one verified inode checkpoint.
    pub(super) fn inode_status(&self, inode: &Inode) -> FsResult<(u64, [crate::vfs::FileTime; 3])> {
        let _stable = self.read_checkpoint()?;
        if self.journal().is_some() {
            let fresh = Reader::new(self)?.open_inode(inode.number)?;
            Ok((fresh.size, fresh.times))
        } else {
            Ok((inode.size, inode.times))
        }
    }

    fn touch(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        inode: &Inode,
        access: bool,
        seconds: i64,
    ) -> FsResult<()> {
        if seconds == i64::MIN {
            return Ok(());
        }
        let group = reader.group((inode.number - 1) / self.inodes_per_group)?;
        let (block, at) = self.inode_address(group, inode.number);
        let raw = &mut tx.edit(block, false)?[at..at + INODE_BYTES];
        let extra = word(raw, 128);
        if access {
            store_time(raw, 8, 140, extra >= 16, seconds);
        } else {
            store_time(raw, 16, 136, extra >= 12, seconds);
            store_time(raw, 12, 132, extra >= 8, seconds);
        }
        update_inode_checksum(raw, inode.seed);
        Ok(())
    }

    pub(crate) fn set_times(
        &self,
        inode: &Inode,
        access: Option<crate::vfs::FileTime>,
        modification: Option<crate::vfs::FileTime>,
    ) -> FsResult<()> {
        let guard = self.write_checkpoint()?;
        let mut tx = Transaction::new(self)?;
        let mut reader = Reader::new(self)?;
        let current = reader.open_inode(inode.number)?;
        if current.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let group = reader.group((inode.number - 1) / self.inodes_per_group)?;
        let (block, at) = self.inode_address(group, inode.number);
        let raw = &mut tx.edit(block, false)?[at..at + INODE_BYTES];
        let extra = word(raw, 128);
        for (time, low, high, extended) in [
            (access, 8, 140, extra >= 16),
            (modification, 16, 136, extra >= 12),
        ] {
            if let Some(time) = time {
                let lo = time.seconds as i32;
                let epoch = time
                    .seconds
                    .checked_sub(i64::from(lo))
                    .ok_or(FsError::Overflow)?
                    >> 32;
                if !(0..=if extended { 3 } else { 0 }).contains(&epoch) {
                    return Err(FsError::Overflow);
                }
                put_dword(raw, low, lo as u32);
                if extended {
                    put_dword(raw, high, (time.nanos << 2) | epoch as u32);
                }
            }
        }
        let now = current_time();
        if now != i64::MIN {
            store_time(raw, 12, 132, extra >= 8, now);
        }
        update_inode_checksum(raw, inode.seed);
        tx.commit(&guard)
    }

    /// Materialize a protected file prefix without changing its existing
    /// bytes. Release the checkpoint writer between batches so other volume
    /// operations can run. An error can leave a valid partially funded prefix.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn reserve_prefix(&self, inode: &Inode, size: u64) -> FsResult<()> {
        let bytes = self.block_bytes as u64;
        if !size.is_multiple_of(bytes) || size > (1u64 << 32) * bytes {
            return Err(FsError::Invalid);
        }
        // Limit staged images and checkpoint hold time to 128 KiB of file
        // data plus metadata. A smaller native journal can force a retry.
        const BATCH: usize = 32;
        let mut mappings = [Mapping::Zero; BATCH];
        let mut first = 0;
        while first < size / bytes {
            let mut count = (size / bytes - first).min(BATCH as u64) as usize;
            loop {
                match self.reserve_batch(inode, first, &mut mappings[..count]) {
                    Err(FsError::NoSpace | FsError::TransactionTooLarge) if count > 1 => {
                        count /= 2;
                    }
                    result => {
                        result?;
                        first += count as u64;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "qualification"))]
    fn reserve_batch(&self, inode: &Inode, first: u64, mappings: &mut [Mapping]) -> FsResult<()> {
        let runtime = self.writable_runtime()?;
        let bytes = self.block_bytes as u64;
        let end = (first + mappings.len() as u64) * bytes;
        let (guard, _) = self.resize_checkpoint(inode.number, false, |size| Ok(size.max(end)))?;
        let mut reader = Reader::new(self)?;
        let mut current = reader.open_inode(inode.number)?;
        if !current.extents || current.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let _change = runtime.orphans.change_content(inode.number)?;
        // Map the committed inode first. Subsequent edits to the extent
        // tree may refer to blocks that exist only in the transaction.
        for (index, mapping) in mappings.iter_mut().enumerate() {
            *mapping = reader.map(&current, (first + index as u64) as u32)?;
        }
        let old_size = current.size;
        if end <= old_size && mappings.iter().all(|m| matches!(m, Mapping::Data(_))) {
            return Ok(());
        }
        let mut tx = Transaction::new(self)?;
        if end > old_size {
            self.clear_tail(&mut reader, &mut tx, &current, old_size)?;
        }
        let mut sectors = 0;
        for (index, &mapping) in mappings.iter().enumerate() {
            let logical = first + index as u64;
            match mapping {
                Mapping::Zero => {
                    let data =
                        extents::materialize(&mut reader, &mut tx, &mut current, logical as u32)?;
                    tx.edit(data.block, data.clear)?.fill(0);
                    sectors += i64::from(data.sectors);
                }
                Mapping::Data(block) if old_size <= logical * bytes => {
                    tx.edit(block, false)?.fill(0);
                }
                Mapping::Data(_) => (),
            }
        }
        current.size = old_size.max(end);
        self.stage_inode(&mut reader, &mut tx, &current, sectors)?;
        self.clear_set_id(&mut reader, &mut tx, &current)?;
        tx.commit(&guard)?;
        if end > old_size {
            self.finish_mapped_resize(runtime, inode.number, old_size);
        }
        Ok(())
    }

    pub fn truncate(&self, inode: &Inode, size: u64) -> FsResult<()> {
        let runtime = self.writable_runtime()?;
        let block_bytes = self.block_bytes as u64;
        if size > (1u64 << 32) * block_bytes {
            return Err(FsError::Overflow);
        }
        let (guard, mapped_size) = self.resize_checkpoint(inode.number, false, |_| Ok(size))?;
        let mut reader = Reader::new(self)?;
        let mut current = reader.open_inode(inode.number)?;
        if !current.extents || current.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let shrinking = size < current.size;
        let _change = runtime.orphans.change_content(inode.number)?;
        if size == current.size
            && (current.file_type != 1 || current.permissions & SET_ID_BITS == 0)
        {
            return Ok(());
        }
        let mut tx = Transaction::new(self)?;
        let boundary = size.min(current.size);
        self.clear_tail(&mut reader, &mut tx, &current, boundary)?;
        self.stage_inode(&mut reader, &mut tx, &current, 0)?;
        let released = if shrinking {
            extents::trim(
                &mut reader,
                &mut tx,
                &mut current,
                size.div_ceil(block_bytes),
            )
        } else {
            Ok(0)
        };
        if released == Err(FsError::TransactionTooLarge) {
            // Publish the new size and persistent reclamation intent before
            // freeing batches. A reboot can resume at the committed size.
            tx = Transaction::new(self)?;
            current = reader.open_inode(inode.number)?;
            self.clear_tail(&mut reader, &mut tx, &current, boundary)?;
            current.size = size;
            self.stage_inode(&mut reader, &mut tx, &current, 0)?;
            self.clear_set_id(&mut reader, &mut tx, &current)?;
            self.touch(&mut reader, &mut tx, &current, false, current_time())?;
            if current.links != 0 {
                let old_head = tx.last_orphan();
                self.stage_orphan_fields(&mut reader, &mut tx, &current, current.links, old_head)?;
                tx.set_last_orphan(current.number)?;
            }
            let admitted = guard.admit_commit()?;
            #[cfg(feature = "m39e-mapping-tests")]
            crate::mapping_tests::before_shrink_commit(size)?;
            tx.commit_admitted(&admitted)?;
            self.finish_mapped_resize(runtime, inode.number, size);
            if self
                .finish_truncate(&guard, &admitted, inode.number)
                .is_err()
            {
                admitted.fail();
                return Err(FsError::Io);
            }
            return Ok(());
        }
        current.size = size;
        self.stage_inode(&mut reader, &mut tx, &current, -released?)?;
        self.clear_set_id(&mut reader, &mut tx, &current)?;
        self.touch(&mut reader, &mut tx, &current, false, current_time())?;
        #[cfg(feature = "m39e-mapping-tests")]
        if shrinking {
            crate::mapping_tests::before_shrink_commit(size)?;
        }
        tx.commit(&guard)?;
        if mapped_size.is_some_and(|old| size != old) {
            self.finish_mapped_resize(runtime, inode.number, boundary);
        }
        Ok(())
    }

    fn clear_tail(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        inode: &Inode,
        size: u64,
    ) -> FsResult<()> {
        let bytes = self.block_bytes as u64;
        if !size.is_multiple_of(bytes)
            && let Mapping::Data(block) = reader.map(inode, (size / bytes) as u32)?
        {
            tx.edit(block, false)?[(size % bytes) as usize..].fill(0);
        }
        Ok(())
    }

    fn group_span(&self, group: u32) -> (u32, u32) {
        let start = self.first + group * self.blocks_per_group;
        (
            start,
            start + (self.blocks - start).min(self.blocks_per_group),
        )
    }

    fn reserved_prefix(&self, group: u32) -> u32 {
        if has_backup(group) {
            1 + self.descriptor_blocks
                + self
                    .linux
                    .as_ref()
                    .map_or(0, |layout| u32::from(layout.reserved_gdt))
        } else {
            0
        }
    }

    fn descriptor_bytes(&self) -> usize {
        self.linux
            .as_ref()
            .map_or(DESC_BYTES, LinuxLayout::desc_bytes)
    }

    fn group_descriptor(&self, group: u32) -> (u32, usize) {
        let desc_bytes = self.descriptor_bytes();
        let per_block = (self.block_bytes / desc_bytes) as u32;
        (
            self.first + 1 + group / per_block,
            (group % per_block) as usize * desc_bytes,
        )
    }

    fn is_data_address(&self, group: Group, block: u32) -> bool {
        let (start, end) = self.group_span(group.number);
        (start..end).contains(&block)
            && block - start >= self.reserved_prefix(group.number)
            && block != group.inode_bitmap
            && block != group.block_bitmap
            && !(group.inode_table..group.inode_table + self.inode_table_blocks).contains(&block)
            && self.journal().is_none_or(|journal| {
                journal.extent_leaf != Some(block) && !(journal.first..journal.end).contains(&block)
            })
    }

    /// The native reader serves extent-based regular files. This storage
    /// representation cannot change through the mounted VFS.
    pub(crate) fn supports_file_pages(inode: &Inode) -> bool {
        inode.extents
    }

    pub fn read(&self, inode: &Inode, offset: u64, dst: &mut [u8]) -> FsResult<usize> {
        self.read_into(inode, offset, ReadTarget::Slice(dst))
    }

    pub(crate) fn read_into(
        &self,
        inode: &Inode,
        offset: u64,
        mut dst: ReadTarget<'_>,
    ) -> FsResult<usize> {
        let stable = self.read_checkpoint()?;
        let mut reader = self.journal().map(|_| Reader::new(self)).transpose()?;
        let current = reader
            .as_mut()
            .map(|reader| reader.open_inode(inode.number))
            .transpose()?;
        let inode = current.as_ref().unwrap_or(inode);
        if !Self::supports_file_pages(inode) {
            return Err(FsError::Unsupported);
        }
        let count = dst.len().min(inode.size.saturating_sub(offset) as usize);
        if count != 0 {
            let mut reader = reader.map_or_else(|| Reader::new(self), Ok)?;
            self.read_mapped(&mut reader, inode, offset, count, &mut dst)?;
        }
        drop(stable);
        if count != 0 && self.writable_data() {
            let seconds = current_time();
            if access_due(inode, seconds) {
                // Reads have already succeeded. This best-effort metadata
                // update reacquires the writer and revalidates under it.
                let _ = self.record_access(inode.number, seconds);
            }
        }
        Ok(count)
    }

    fn record_access(&self, number: u32, seconds: i64) -> FsResult<()> {
        let guard = self.write_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let inode = reader.open_inode(number)?;
        if inode.flags & (IMMUTABLE | 0x80) != 0 || !access_due(&inode, seconds) {
            return Ok(());
        }
        let mut tx = Transaction::new(self)?;
        self.touch(&mut reader, &mut tx, &inode, true, seconds)?;
        tx.commit(&guard)
    }

    /// The caller pins the inode through the orphan registry. Link contents
    /// are immutable and the checkpoint read gate excludes journal recovery.
    pub(crate) fn link_target(&self, inode: &Inode) -> FsResult<Allocation> {
        let _stable = self.read_checkpoint()?;
        let inline = inode.link_inline(self.block_bytes)?;
        let mut target = Allocation::new(inode.size as usize, 1)?;
        let bytes = target.as_mut_slice();
        if inline {
            bytes.copy_from_slice(&inode.root[..bytes.len()]);
        } else {
            Reader::new(self)?.read(inode, 0, bytes)?;
        }
        require(!bytes.contains(&0))?;
        Ok(target)
    }

    pub(crate) fn unpin_executable(&self, inode: &Inode) {
        self.runtime
            .as_ref()
            .unwrap()
            .orphans
            .unpin_executable(inode.number);
    }

    /// The pinned extent tree and length are stable across namespace changes.
    /// Take the reader checkpoint for media serialization, with no VM guard.
    pub(crate) fn read_executable(
        &self,
        inode: &Inode,
        verified: &Lock<Option<VerifiedRun>>,
        offset: usize,
        mut dst: ReadTarget<'_>,
    ) -> FsResult<()> {
        require(
            offset
                .checked_add(dst.len())
                .is_some_and(|end| end <= inode.size as usize),
        )?;
        let _stable = self.read_checkpoint()?;
        // The checkpoint excludes a remount. On a read-only volume no
        // journal overlay or allocation changes can supersede this proof.
        if offset.is_multiple_of(self.block_bytes)
            && dst.len() == self.block_bytes
            && let ReadTarget::Frame { frame, .. } = &mut dst
            && self.block_bytes == 4096
            && let Some(cache) = &self.cache
            && !self.writable_data()
        {
            let logical =
                u32::try_from(offset / self.block_bytes).map_err(|_| FsError::Overflow)?;
            let run = *verified.lock();
            if let Some(run) = run
                && let Some(delta) = logical.checked_sub(run.logical)
                && delta < run.count
                && frame.with_bytes_mut(|bytes| cache.get(run.physical + delta, bytes))
            {
                return Ok(());
            }
            let mut reader = Reader::new(self)?;
            let (mapping, remaining) = reader.map_run(inode, logical)?;
            let Mapping::Data(first) = mapping else {
                frame.with_bytes_mut(|bytes| bytes.fill(0));
                return Ok(());
            };
            reader.prefetch(inode, logical, first, remaining);
            frame.write_bytes(0, reader.scratch(first)?);
            // Reuse the reader's verified bitmap for adjacent warm pages.
            // Stop on any missing or invalid block, leaving faults there
            // to report their own errors through the ordinary path.
            let mut count = 1;
            while count < remaining.min(32)
                && count < self.blocks_per_group - (first - self.first) % self.blocks_per_group
                && u64::from(logical) + u64::from(count) < inode.size / self.block_bytes as u64
                && cache.contains(first + count)
                && reader.data_block(first + count).is_ok()
            {
                count += 1;
            }
            *verified.lock() = Some(VerifiedRun {
                logical,
                physical: first,
                count,
            });
            return Ok(());
        }
        Reader::new(self)?.read_into(inode, offset as u64, dst.len(), &mut dst)
    }

    fn current_inode_locked(&self, reader: &mut Reader<'_>, inode: &Inode) -> FsResult<Inode> {
        if self.journal().is_some() {
            reader.open_inode(inode.number)
        } else {
            Ok(inode.clone())
        }
    }

    fn read_snapshot_locked(&self, reader: &mut Reader<'_>, inode: &Inode) -> FsResult<Segmented> {
        if !inode.extents {
            return Err(FsError::Unsupported);
        }
        let len = usize::try_from(inode.size).map_err(|_| FsError::Overflow)?;
        if len > isize::MAX as usize {
            return Err(FsError::Overflow);
        }
        let mut bytes = Segmented::new(len)?;
        if len != 0 {
            let mut offset = 0;
            for dst in bytes.segments_mut() {
                let count = dst.len();
                self.read_mapped(reader, inode, offset, count, &mut ReadTarget::Slice(dst))?;
                offset += count as u64;
            }
        }
        Ok(bytes)
    }

    fn check_not_quarantined_locked(&self, inode: &Inode) -> FsResult<()> {
        let mut reader = Reader::new(self)?;
        let current = self.current_inode_locked(&mut reader, inode)?;
        if reader.quarantined(&current)? {
            return Err(FsError::AccessDenied);
        }
        Ok(())
    }

    /// Verify `inode` is not quarantined and either lease its byte version for
    /// lazy paging or eagerly stage a private copy under the caller's read
    /// checkpoint.
    fn accept_executable_locked(&self, inode: &Inode) -> FsResult<AcceptedExecutable> {
        let mut reader = Reader::new(self)?;
        let current = self.current_inode_locked(&mut reader, inode)?;
        if reader.quarantined(&current)? {
            return Err(FsError::AccessDenied);
        }
        self.reject_writable_image(inode.number)?;
        // A sparse file can be enlarged cheaply. Keep crash-digest work
        // proportional to backed storage, as with the RAM snapshot path.
        #[cfg(feature = "qualification")]
        let executable_paging = self.executable_paging || crate::vm_tests::image_fill_paging();
        #[cfg(not(feature = "qualification"))]
        let executable_paging = self.executable_paging;
        if executable_paging
            && let Some(runtime) = &self.runtime
            && current.file_type == 1
            && current.extents
            && current.size <= current.sectors.saturating_mul(512)
        {
            if current.size > isize::MAX as u64 {
                return Err(FsError::Overflow);
            }
            runtime.orphans.pin_executable(inode.number)?;
            return Ok(AcceptedExecutable::Pinned(current));
        }
        self.read_snapshot_locked(&mut reader, &current)
            .map(AcceptedExecutable::Staged)
    }

    /// Verify `inode` is not quarantined and acquire either a lazy executable
    /// lease or a private eager copy under one read checkpoint.
    pub(crate) fn accept_executable(&self, inode: &Inode) -> FsResult<AcceptedExecutable> {
        let _stable = self.read_checkpoint()?;
        self.accept_executable_locked(inode)
    }

    /// Run the executable admission operation at one checkpoint instant with
    /// up to two retained objects checked for quarantine: a shebang script and
    /// an action directory. Acquire each participating volume once in address
    /// order. The operation must use locked helpers for these volumes.
    pub(crate) fn launch_checkpoint<T>(
        executable: Option<&Volume>,
        script: Option<(&Volume, &Inode)>,
        directory: Option<(&Volume, &Inode)>,
        admit: impl FnOnce() -> FsResult<T>,
    ) -> FsResult<T> {
        let mut volumes = [
            executable,
            script.map(|(v, _)| v),
            directory.map(|(v, _)| v),
        ];
        volumes.sort_unstable_by_key(|v| v.map(|v| v as *const Volume as usize));
        let mut guards = [None, None, None];
        let mut previous = None;
        for (guard, volume) in guards.iter_mut().zip(volumes.into_iter().flatten()) {
            let address = volume as *const Volume;
            if previous != Some(address) {
                *guard = volume.read_checkpoint()?;
                previous = Some(address);
            }
        }
        for (volume, inode) in script.into_iter().chain(directory) {
            volume.check_not_quarantined_locked(inode)?;
        }
        admit()
    }

    pub(crate) fn accept_executable_with(
        &self,
        inode: &Inode,
        script: Option<(&Volume, &Inode)>,
        directory: Option<(&Volume, &Inode)>,
    ) -> FsResult<AcceptedExecutable> {
        Self::launch_checkpoint(Some(self), script, directory, || {
            self.accept_executable_locked(inode)
        })
    }

    /// Stage a private executable image under the read checkpoint after
    /// verifying `inode` is not quarantined.
    pub(crate) fn stage_executable(&self, inode: &Inode) -> FsResult<Segmented> {
        let _stable = self.read_checkpoint()?;
        self.stage_executable_locked(inode)
    }

    #[cfg(not(feature = "qualification"))]
    pub(crate) fn stage_executable_with_directory(
        &self,
        inode: &Inode,
        directory: (&Volume, &Inode),
    ) -> FsResult<Segmented> {
        Self::launch_checkpoint(Some(self), None, Some(directory), || {
            self.stage_executable_locked(inode)
        })
    }

    fn stage_executable_locked(&self, inode: &Inode) -> FsResult<Segmented> {
        let mut reader = Reader::new(self)?;
        let current = self.current_inode_locked(&mut reader, inode)?;
        if reader.quarantined(&current)? {
            return Err(FsError::AccessDenied);
        }
        self.reject_writable_image(inode.number)?;
        self.read_snapshot_locked(&mut reader, &current)
    }

    /// Capture private data while excluding ordinary filesystem mutations.
    /// Shared mappings can still change their live pages during capture.
    /// A failed read discards the entire snapshot.
    pub fn snapshot(&self, inode: &Inode) -> FsResult<Segmented> {
        let _stable = self.read_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let current = self.current_inode_locked(&mut reader, inode)?;
        self.read_snapshot_locked(&mut reader, &current)
    }

    pub fn directory(
        &self,
        inode: &Inode,
        mut parent: u32,
        mut visit: impl FnMut(&[u8], Inode) -> FsResult<()>,
    ) -> FsResult<()> {
        let _stable = self.read_checkpoint()?;
        let mut reader = self.journal().map(|_| Reader::new(self)).transpose()?;
        let current = reader
            .as_mut()
            .map(|reader| reader.inode(inode.number))
            .transpose()?;
        let inode = current.as_ref().unwrap_or(inode);
        if !inode.extents {
            return Err(FsError::Unsupported);
        }
        require(inode.file_type == 2)?;
        require(
            inode.size != 0
                && inode.size <= u64::from(self.blocks) * self.block_bytes as u64
                && inode.size.is_multiple_of(self.block_bytes as u64),
        )?;
        let mut data = Allocation::new(self.block_bytes, 1)?;
        let mut reader = reader.map_or_else(|| Reader::new(self), Ok)?;
        let mut dots = 0;
        for ordinal in 0..inode.size / self.block_bytes as u64 {
            let mapping = reader.map(inode, ordinal as u32).inspect_err(|error| {
                crate::klog::public!(
                    "ext4: directory inode {} block {ordinal} mapping failed ({error:?})",
                    inode.number
                );
            })?;
            let Mapping::Data(physical) = mapping else {
                crate::klog::public!(
                    "ext4: directory inode {} has no data at block {ordinal}",
                    inode.number
                );
                return Err(FsError::Io);
            };
            self.read_cached(physical, data.as_mut_slice())?;
            let mut entries = if inode.flags & 0x1000 != 0 {
                namespace::Records::indexed(data.as_slice(), inode.seed, ordinal == 0)
            } else {
                namespace::Records::new(data.as_slice(), inode.seed)
            }.inspect_err(|error| {
                crate::klog::public!(
                    "ext4: directory inode {} block {ordinal} failed directory block validation ({error:?})",
                    inode.number
                );
            })?;
            while let Some(entry) = entries.next().inspect_err(|error| {
                crate::klog::public!(
                    "ext4: directory inode {} block {ordinal} has an invalid directory entry ({error:?})",
                    inode.number
                );
            })? {
                let (number, name, file_type) = (entry.number, entry.name, entry.kind);
                if number == 0 {
                    continue;
                }
                #[cfg(feature = "m23-tests")]
                crate::m23_tests::visit(crate::m23_tests::Work::Decode);
                if name == b"." || name == b".." {
                    let dot = usize::from(name == b"..");
                    if dot == 1 && self.writable_data() {
                        require(
                            (inode.number == 2 && number == 2)
                                || (inode.number != 2
                                    && number != inode.number
                                    && (number == 2 || number >= self.first_normal_inode)
                                    && reader.inode(number)?.file_type == 2),
                        )?;
                        parent = number;
                    }
                    require(
                        ordinal == 0
                            && dots == dot
                            && (file_type == 0 || file_type == 2)
                            && number == [inode.number, parent][dot],
                    )?;
                    dots += 1;
                } else {
                    require(
                        dots == 2
                            && number >= self.first_normal_inode
                            && number != inode.number
                            && number != parent,
                    )?;
                    let child = reader.inode(number).inspect_err(|error| {
                        crate::klog::public!(
                            "ext4: directory inode {} block {ordinal} references unreadable inode {number} ({error:?})",
                            inode.number
                        );
                    })?;
                    require(file_type == 0 || file_type == child.file_type)?;
                    visit(name, child)?;
                }
            }
        }
        require(dots == 2)
    }
}

struct JournalPlacement {
    first: u32,
    end: u32,
    inode_block: u32,
    inode_offset: usize,
    inode: [u8; INODE_BYTES],
    groups: [Group; 2],
    extent_leaf: Option<u32>,
}

struct JournalStorage<'a> {
    volume: &'a Volume,
    placement: &'a JournalPlacement,
    sb: &'a [u8],
    not_submitted: bool,
}

impl JournalStorage<'_> {
    fn write_result(&mut self, result: Result<(), WriteError>) -> FsResult<()> {
        self.not_submitted = matches!(result, Err(WriteError::NotSubmitted(_)));
        result.map_err(|error| disk_error(error.cause()))
    }
}

impl jbd2::Storage for JournalStorage<'_> {
    type Error = FsError;

    fn is_home(&self, block: u32) -> bool {
        block < self.volume.blocks
            && self.placement.extent_leaf != Some(block)
            && !(self.placement.first..self.placement.end).contains(&block)
    }

    fn validate_home(&mut self, block: u32, bytes: &[u8]) -> FsResult<bool> {
        let placement = self.placement;
        if block == placement.inode_block
            && bytes[placement.inode_offset..placement.inode_offset + INODE_BYTES]
                != placement.inode
        {
            return Ok(false);
        }
        if block == self.volume.first {
            let image = &bytes[1024..2048];
            let orphan = dword(image, LAST_ORPHAN);
            return Ok(same_superblock_fields(image, self.sb, false)
                && (orphan == 0
                    || (self.volume.first_normal_inode..=self.volume.inodes).contains(&orphan))
                && dword(image, OVERHEAD_CLUSTERS) < self.volume.blocks
                && dword(image, 1020) == crc32c(u32::MAX, &image[..1020]));
        }
        let desc_bytes = self.volume.descriptor_bytes();
        let first_desc = self.volume.first + 1;
        if self.volume.linux.is_some()
            && (first_desc..first_desc + self.volume.descriptor_blocks).contains(&block)
        {
            let per_block = self.volume.block_bytes / desc_bytes;
            let group = (block - first_desc) as usize * per_block;
            let count = per_block.min(self.volume.groups as usize - group);
            let mut old = Allocation::new(self.volume.block_bytes, 1)?;
            self.volume.read_home_block(block, old.as_mut_slice())?;
            for index in 0..count {
                let start = index * desc_bytes;
                let desc = &bytes[start..start + desc_bytes];
                let previous = &old.as_slice()[start..start + desc_bytes];
                if !self
                    .volume
                    .valid_group_checksum((group + index) as u32, desc)
                    || desc[..12] != previous[..12]
                    || (word(desc, 18) ^ word(previous, 18)) & !3 != 0
                    || desc_bytes == 64 && desc[32..44] != previous[32..44]
                {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        for group in placement.groups {
            let (descriptor, at) = self.volume.group_descriptor(group.number);
            if block == descriptor {
                let desc = &bytes[at..at + desc_bytes];
                if !self.volume.valid_group_checksum(group.number, desc)
                    || dword(desc, 0) != group.block_bitmap
                    || dword(desc, 4) != group.inode_bitmap
                    || dword(desc, 8) != group.inode_table
                    || (word(desc, 18) ^ group.flags) & !3 != 0
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn read_log(&mut self, logical: u32, dst: &mut [u8]) -> FsResult<()> {
        self.volume
            .read_home_block(self.placement.first + logical, dst)
    }

    fn write_log(&mut self, logical: u32, src: &[u8]) -> FsResult<()> {
        #[cfg(feature = "m23-tests")]
        {
            crate::m23_tests::record_m42e_stat(2);
            if crate::m23_tests::take_log_write_error() {
                self.not_submitted = false;
                return Err(FsError::Io);
            }
        }
        self.not_submitted = true;
        let block = self
            .placement
            .first
            .checked_add(logical)
            .ok_or(FsError::Overflow)?;
        require(block < self.placement.end && src.len() == self.volume.block_bytes)?;
        let result = self
            .volume
            .disk
            .write(u64::from(block) * self.volume.sectors_per_block, src);
        self.write_result(result)
    }

    fn write_not_submitted(&self) -> bool {
        self.not_submitted
    }

    fn write_log_batch(&mut self, logical: u32, blocks: &[&mut [u8]]) -> FsResult<()> {
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::disable_log_batch() {
            for (index, block) in blocks.iter().enumerate() {
                self.write_log(logical + index as u32, block)?;
            }
            return Ok(());
        }
        #[cfg(feature = "m23-tests")]
        {
            crate::m23_tests::record_m42e_stat(2);
            if crate::m23_tests::take_log_write_error() {
                self.not_submitted = false;
                return Err(FsError::Io);
            }
        }
        self.not_submitted = true;
        let first = self
            .placement
            .first
            .checked_add(logical)
            .ok_or(FsError::Overflow)?;
        require(
            first < self.placement.end
                && blocks.len() <= (self.placement.end - first) as usize
                && blocks
                    .iter()
                    .all(|block| block.len() == self.volume.block_bytes),
        )?;
        let result = self
            .volume
            .disk
            .write_batch(u64::from(first) * self.volume.sectors_per_block, blocks);
        self.write_result(result)
    }

    fn write_home(&mut self, physical: u32, src: &[u8]) -> FsResult<()> {
        #[cfg(feature = "m23-tests")]
        {
            crate::m23_tests::fs007_pause(crate::m23_tests::Fs007Phase::Checkpoint);
            crate::m23_tests::fs007_inject_checkpoint_error();
            crate::m23_tests::inject_writeback_checkpoint_error();
        }
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::fail_m24_checkpoint() {
            return Err(FsError::Io);
        }
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::cut_m24_after_publish() {
            crate::log!("M24 native journal start stable; awaiting power cut\n");
            crate::arch::halt();
        }
        self.not_submitted = true;
        if physical == self.volume.first && self.volume.sectors_per_block == 8 {
            let mut previous = [0; SUPERBLOCK_BYTES];
            self.volume
                .disk
                .read(2, &mut previous)
                .map_err(disk_error)?;
            require(valid_superblock(&previous))?;
            // The journal is already durable and published. Retain its new
            // superblock as the backup so flag cleanup can reuse it.
            let result = self.volume.write_system_superblock(
                &previous,
                &src[SUPERBLOCK_OFFSET..SUPERBLOCK_OFFSET + SUPERBLOCK_BYTES],
                SuperblockBackup::Checkpoint,
            );
            self.write_result(result)?;
        } else {
            let result = self.volume.write_block(physical, src);
            self.write_result(result)?;
        }
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::cut_m24_replay() {
            self.flush()?;
            crate::log!("M24 replay first home block stable; awaiting power cut\n");
            crate::arch::halt();
        }
        Ok(())
    }

    fn flush(&mut self) -> FsResult<()> {
        #[cfg(feature = "m23-tests")]
        {
            crate::m23_tests::record_m42e_stat(3);
            if crate::m23_tests::take_log_flush_error() {
                return Err(FsError::Io);
            }
        }
        self.volume.disk.flush().map_err(disk_error)?;
        #[cfg(feature = "m23-tests")]
        if crate::m23_tests::should_cut_retirement() {
            crate::klog::public!("M42e retirement cut stable; awaiting power cut");
            crate::arch::halt();
        }
        Ok(())
    }
}

fn journal_error(error: jbd2::Error<FsError>) -> FsError {
    match error {
        jbd2::Error::Io(error) => error,
        jbd2::Error::Unsupported => FsError::Unsupported,
        _ => FsError::Io,
    }
}

fn is_power(mut n: u32, base: u32) -> bool {
    while n > 1 && n.is_multiple_of(base) {
        n /= base;
    }
    n == 1
}

/// Verified inode-table contents. Namespace membership supplies the directory
/// parent separately. Multiple wrappers can share the same public inode number.
#[derive(Clone)]
pub(crate) struct Inode {
    pub number: u32,
    pub size: u64,
    pub file_type: u8,
    pub(super) times: [crate::vfs::FileTime; 3],
    pub(crate) executable_hint: bool,
    pub(crate) permissions: u16,
    #[cfg(not(feature = "qualification"))]
    pub(crate) owner: u32,
    #[cfg(not(feature = "qualification"))]
    pub(crate) generation: u32,
    flags: u32,
    links: u16,
    orphan_next: u32,
    external_xattr: u32,
    extents: bool,
    sectors: u64,
    seed: u32,
    root: [u8; INODE_DATA_BYTES],
}

fn disk_time(
    raw: &[u8],
    low: usize,
    high: usize,
    extended: bool,
    optional: bool,
) -> FsResult<crate::vfs::FileTime> {
    use crate::vfs::FileTime;
    if optional && !extended {
        return Ok(FileTime::from_seconds(i64::MIN));
    }
    let lo = dword(raw, low);
    let hi = if extended { dword(raw, high) } else { 0 };
    if optional && (lo | hi) == 0 {
        return Ok(FileTime::from_seconds(i64::MIN));
    }
    require(hi >> 2 < 1_000_000_000)?;
    Ok(FileTime {
        seconds: i64::from(lo as i32) + (i64::from(hi & 3) << 32),
        nanos: hi >> 2,
    })
}

fn store_time(raw: &mut [u8], low: usize, high: usize, extended: bool, seconds: i64) {
    let lo = seconds as i32;
    let Some(epoch) = seconds.checked_sub(i64::from(lo)).map(|delta| delta >> 32) else {
        return;
    };
    if (0..=if extended { 3 } else { 0 }).contains(&epoch) {
        put_dword(raw, low, lo as u32);
        if extended {
            put_dword(raw, high, epoch as u32);
        }
    }
}

pub(super) fn current_time() -> i64 {
    crate::wall_clock::now()
        .ok()
        .and_then(|now| i64::try_from(now).ok())
        .unwrap_or(i64::MIN)
}

fn initialize_times(raw: &mut [u8]) {
    let now = current_time();
    if now != i64::MIN {
        for (low, high) in [(144, 148), (16, 136), (8, 140), (12, 132)] {
            store_time(raw, low, high, true, now);
        }
    }
}

fn access_due(inode: &Inode, now: i64) -> bool {
    let [_, modified, accessed] = inode.times.map(|time| time.seconds);
    now != i64::MIN
        && now > accessed
        && (accessed < modified || now.saturating_sub(accessed) >= 86_400)
}

impl Inode {
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn has_single_link(&self) -> bool {
        self.links == 1
    }

    // Fast symlinks have no data sectors. An external xattr block, when
    // present, counts toward i_blocks even for a fast symlink.
    fn link_inline(&self, block_bytes: usize) -> FsResult<bool> {
        require(self.file_type == 7 && (1..block_bytes as u64).contains(&self.size))?;
        let xattr_sectors = if self.external_xattr != 0 {
            block_bytes / 512
        } else {
            0
        };
        require(self.sectors >= xattr_sectors as u64)?;
        if self.sectors == xattr_sectors as u64 {
            require(!self.extents && self.size < INODE_DATA_BYTES as u64)?;
            Ok(true)
        } else if self.extents {
            Ok(false)
        } else {
            Err(FsError::Unsupported)
        }
    }
}

#[derive(Clone, Copy)]
struct Group {
    number: u32,
    block_bitmap: u32,
    inode_bitmap: u32,
    inode_table: u32,
    flags: u16,
    block_crc: u16,
    inode_crc: u16,
    block_crc_hi: u16,
    inode_crc_hi: u16,
}

#[derive(Clone, Copy)]
enum Mapping {
    Zero,
    Data(u32),
}

/// A contiguous range checked against both the extent tree and the
/// allocation bitmap. Owned by one executable lease, never shared by path.
#[derive(Clone, Copy)]
pub(crate) struct VerifiedRun {
    logical: u32,
    physical: u32,
    count: u32,
}

struct Bitmap {
    group: u32,
    storage: Allocation,
}

pub(crate) struct Reader<'a> {
    volume: &'a Volume,
    buffer: Allocation,
    cached_block: Option<u32>,
    descriptors: Option<Group>,
    inode_bits: Option<Bitmap>,
    block_bits: Option<Bitmap>,
    flex_metadata: Option<Bitmap>,
}

impl<'a> Reader<'a> {
    pub fn new(volume: &'a Volume) -> FsResult<Self> {
        Ok(Self {
            volume,
            buffer: Allocation::new(volume.block_bytes, 1)?,
            cached_block: None,
            descriptors: None,
            inode_bits: None,
            block_bits: None,
            flex_metadata: None,
        })
    }

    fn read(&mut self, inode: &Inode, at: u64, dst: &mut [u8]) -> FsResult<()> {
        self.read_into(inode, at, dst.len(), &mut ReadTarget::Slice(dst))
    }

    fn read_into(
        &mut self,
        inode: &Inode,
        at: u64,
        count: usize,
        dst: &mut ReadTarget<'_>,
    ) -> FsResult<()> {
        self.read_into_at(inode, at, count, dst, 0)
    }

    fn read_into_at(
        &mut self,
        inode: &Inode,
        mut at: u64,
        count: usize,
        dst: &mut ReadTarget<'_>,
        start: usize,
    ) -> FsResult<()> {
        let block_bytes = self.volume.block_bytes;
        let mut done = 0;
        while done < count {
            let within = at as usize % block_bytes;
            let n = (count - done).min(block_bytes - within);
            let logical = (at / block_bytes as u64) as u32;
            let (mapping, remaining) = self.map_run(inode, logical)?;
            match mapping {
                Mapping::Data(block) => {
                    if n == block_bytes {
                        self.prefetch(inode, logical, block, remaining);
                    }
                    let bytes = self.scratch(block)?;
                    dst.write(start + done, &bytes[within..within + n]);
                }
                Mapping::Zero => dst.zero(start + done, n),
            }
            at += n as u64;
            done += n;
        }
        Ok(())
    }

    /// Read ahead only through verified initialized blocks belonging to the
    /// same extent run. Allocation or speculative I/O failure falls back to
    /// the requested block, preserving ordinary read error boundaries.
    fn prefetch(&mut self, inode: &Inode, logical: u32, first: u32, remaining: u32) {
        const PAGES: usize = crate::virtio_blk::READ_BATCH_PAGES;
        let volume = self.volume;
        let Some(cache) = &volume.cache else { return };
        if volume.runtime.as_ref().is_some_and(|runtime| {
            !runtime.writes.lock().is_empty()
                || runtime
                    .rolling
                    .lock()
                    .as_ref()
                    .is_some_and(|rolling| !rolling.is_empty())
        }) {
            return;
        }
        if self.cached_block == Some(first) || cache.contains(first) {
            return;
        }
        let end = inode.size.div_ceil(volume.block_bytes as u64);
        let mut extra = [const { None }; PAGES - 1];
        let mut count = 0;
        for (index, page) in extra.iter_mut().enumerate() {
            let delta = (index + 1) as u32;
            let Some(next) = logical.checked_add(delta) else {
                break;
            };
            let Some(block) = first.checked_add(delta) else {
                break;
            };
            // The extent tree was checked once for the entire run. Verify
            // each speculative block's allocation and metadata exclusions.
            if delta >= remaining
                || u64::from(next) >= end
                || cache.contains(block)
                || self.data_block(block).is_err()
            {
                break;
            }
            let Ok(bytes) = Allocation::new(volume.block_bytes, 1) else {
                break;
            };
            *page = Some(bytes);
            count += 1;
        }
        if count == 0 {
            return;
        }
        let mut buffers: [&mut [u8]; PAGES] = core::array::from_fn(|_| &mut [][..]);
        self.cached_block = None;
        buffers[0] = self.buffer.as_mut_slice();
        for (buffer, page) in buffers[1..].iter_mut().zip(&mut extra[..count]) {
            *buffer = page.as_mut().unwrap().as_mut_slice();
        }
        if volume
            .disk
            .read_batch(
                u64::from(first) * volume.sectors_per_block,
                &mut buffers[..count + 1],
            )
            .is_ok()
        {
            self.cached_block = Some(first);
            cache.insert(first, self.buffer.as_slice());
            for (index, page) in extra.into_iter().take(count).enumerate() {
                cache.insert_owned(first + (index + 1) as u32, page.unwrap());
            }
        }
    }

    fn scratch(&mut self, block: u32) -> FsResult<&[u8]> {
        if self.cached_block != Some(block) {
            self.cached_block = None;
            self.volume.read_cached(block, self.buffer.as_mut_slice())?;
            self.cached_block = Some(block);
        }
        Ok(self.buffer.as_slice())
    }

    fn group(&mut self, number: u32) -> FsResult<Group> {
        if let Some(group) = self.descriptors
            && group.number == number
        {
            return Ok(group);
        }
        let volume = self.volume;
        require(number < volume.groups)?;
        let (block, at) = volume.group_descriptor(number);
        let source = self.scratch(block)?;
        let desc_bytes = volume.descriptor_bytes();
        let desc = &source[at..at + desc_bytes];
        require(volume.valid_group_checksum(number, desc))?;
        let wide = desc_bytes == 64;
        // This profile bounds each group's addresses and counters to the low halves.
        require(!wide || desc[32..52] == [0; 20])?;
        let group = Group {
            number,
            block_bitmap: dword(desc, 0),
            inode_bitmap: dword(desc, 4),
            inode_table: dword(desc, 8),
            flags: word(desc, 18),
            block_crc: word(desc, 24),
            inode_crc: word(desc, 26),
            block_crc_hi: if wide { word(desc, 56) } else { 0 },
            inode_crc_hi: if wide { word(desc, 58) } else { 0 },
        };
        let flex_size = volume.linux.as_ref().map_or(1, LinuxLayout::flex_groups);
        let first_group = number / flex_size * flex_size;
        let last_group = first_group
            .saturating_add(flex_size - 1)
            .min(volume.groups - 1);
        let (first, _) = volume.group_span(first_group);
        let (_, end) = volume.group_span(last_group);
        let table_end = group
            .inode_table
            .checked_add(volume.inode_table_blocks)
            .ok_or(FsError::Io)?;
        require(
            group.flags & !7 == 0
                && (first..end).contains(&group.block_bitmap)
                && (first..end).contains(&group.inode_bitmap)
                && group.block_bitmap != group.inode_bitmap
                && group.inode_table >= first
                && table_end <= end
                && !(group.inode_table..table_end).contains(&group.block_bitmap)
                && !(group.inode_table..table_end).contains(&group.inode_bitmap),
        )?;
        for (at, len) in [
            (group.block_bitmap, 1),
            (group.inode_bitmap, 1),
            (group.inode_table, volume.inode_table_blocks),
        ] {
            let first = (at - volume.first) / volume.blocks_per_group;
            let last = (at + len - 1 - volume.first) / volume.blocks_per_group;
            for number in first..=last {
                let (start, _) = volume.group_span(number);
                require(at.max(start) - start >= volume.reserved_prefix(number))?;
            }
        }
        self.descriptors = Some(group);
        Ok(group)
    }

    pub fn inode(&mut self, number: u32) -> FsResult<Inode> {
        let inode = self.open_inode(number)?;
        require(inode.links != 0 && inode.orphan_next == 0)?;
        Ok(inode)
    }

    fn open_inode(&mut self, number: u32) -> FsResult<Inode> {
        let volume = self.volume;
        require(number != 0 && number <= volume.inodes)?;
        let group = self.group((number - 1) / volume.inodes_per_group)?;
        let index = (number - 1) % volume.inodes_per_group;
        require(group.flags & 1 == 0)?;
        self.validate_flex_metadata(group.inode_bitmap)?;
        Self::allocated(
            volume,
            &mut self.inode_bits,
            group.number,
            group.inode_bitmap,
            volume.inodes_per_group,
            u32::from(group.inode_crc) | (u32::from(group.inode_crc_hi) << 16),
            index,
        )?;
        let (block, within) = volume.inode_address(group, number);
        self.validate_flex_metadata(block)?;
        let block = self.scratch(block)?;
        volume.decode_inode(
            number,
            block[within..within + INODE_BYTES].try_into().unwrap(),
        )
    }
}

impl Volume {
    fn inode_address(&self, group: Group, number: u32) -> (u32, usize) {
        let at = ((number - 1) % self.inodes_per_group) as usize * INODE_BYTES;
        (
            group.inode_table + (at / self.block_bytes) as u32,
            at % self.block_bytes,
        )
    }

    fn group_checksum(&self, number: u32, desc: &[u8]) -> u16 {
        let crc = crc32c(self.seed, &number.to_le_bytes());
        let crc = crc32c(crc32c(crc, &desc[..30]), &[0, 0]);
        crc32c(crc, &desc[32..]) as u16
    }

    fn valid_group_checksum(&self, number: u32, desc: &[u8]) -> bool {
        self.group_checksum(number, desc) == word(desc, 30)
    }

    fn update_group_checksum(&self, number: u32, desc: &mut [u8]) {
        let checksum = self.group_checksum(number, desc);
        put_word(desc, 30, checksum);
    }

    fn decode_inode(&self, number: u32, mut bytes: [u8; INODE_BYTES]) -> FsResult<Inode> {
        let extra = usize::from(word(&bytes, 128));
        require(extra <= INODE_BYTES - 128 && extra.is_multiple_of(4))?;
        let provided_lo = u32::from(word(&bytes, 124));
        bytes[124..126].fill(0);
        let (provided, mask) = if extra >= 4 {
            let hi = u32::from(word(&bytes, 130));
            bytes[130..132].fill(0);
            (provided_lo | (hi << 16), u32::MAX)
        } else {
            (provided_lo, 0xffff)
        };
        let seed = crc32c(crc32c(self.seed, &number.to_le_bytes()), &bytes[100..104]);
        require(crc32c(seed, &bytes) & mask == provided)?;
        let mode = word(&bytes, 0);
        let file_type = match mode & 0xf000 {
            0x8000 => 1,
            0x4000 => 2,
            0x2000 => 3,
            0x6000 => 4,
            0x1000 => 5,
            0xc000 => 6,
            0xa000 => 7,
            _ => return Err(FsError::Io),
        };
        let links = word(&bytes, 26);
        let orphan_next = dword(&bytes, 20);
        require(
            orphan_next == 0
                || ((self.first_normal_inode..=self.inodes).contains(&orphan_next)
                    && orphan_next != number),
        )?;
        let flags = dword(&bytes, 32);
        let indexed = self.linux.as_ref().is_some_and(LinuxLayout::indexed_dirs) && file_type == 2;
        require(indexed || flags & 0x1000 == 0)?;
        let huge = flags & 0x40000 != 0;
        require(!huge || self.linux.as_ref().is_some_and(LinuxLayout::huge_files))?;
        // These inode layouts require features outside the approved profile.
        // An EA value inode is also invalid as an ordinary directory member.
        require(flags & (0x4 | 0x800 | 0x100000 | EA_INODE | 0x10000000 | 0x40000000) == 0)?;
        let size = u64::from(dword(&bytes, 4)) | (u64::from(dword(&bytes, 108)) << 32);
        if matches!(file_type, 1 | 2) {
            require(size <= (1u64 << 32) * self.block_bytes as u64)?;
        }
        if word(&bytes, 118) != 0 {
            return Err(FsError::Unsupported);
        }
        Ok(Inode {
            number,
            size,
            file_type,
            times: [
                disk_time(&bytes, 144, 148, extra >= 24, true)?,
                disk_time(&bytes, 16, 136, extra >= 12, false)?,
                disk_time(&bytes, 8, 140, extra >= 16, false)?,
            ],
            executable_hint: file_type == 1 && mode & 0o111 != 0,
            permissions: mode & 0o7777,
            #[cfg(not(feature = "qualification"))]
            owner: u32::from(word(&bytes, 2)) | (u32::from(word(&bytes, 120)) << 16),
            #[cfg(not(feature = "qualification"))]
            generation: dword(&bytes, 100),
            flags,
            links,
            orphan_next,
            external_xattr: dword(&bytes, 104),
            extents: flags & EXTENTS != 0,
            sectors: (u64::from(dword(&bytes, 28)) | (u64::from(word(&bytes, 116)) << 32))
                * if huge {
                    self.block_bytes as u64 / 512
                } else {
                    1
                },
            seed,
            root: bytes[40..100].try_into().unwrap(),
        })
    }
}

impl Reader<'_> {
    fn allocated(
        volume: &Volume,
        cache: &mut Option<Bitmap>,
        group: u32,
        physical: u32,
        bits: u32,
        checksum: u32,
        index: u32,
    ) -> FsResult<()> {
        if cache.as_ref().is_none_or(|bitmap| bitmap.group != group) {
            let mut storage = match cache.take() {
                Some(bitmap) => bitmap.storage,
                None => Allocation::new(volume.block_bytes, 1)?,
            };
            volume.read_cached(physical, storage.as_mut_slice())?;
            require(
                crc32c(volume.seed, &storage.as_slice()[..(bits / 8) as usize])
                    & if volume
                        .linux
                        .as_ref()
                        .is_some_and(|layout| layout.desc_bytes() == 64)
                    {
                        u32::MAX
                    } else {
                        0xffff
                    }
                    == checksum,
            )?;
            *cache = Some(Bitmap { group, storage });
        }
        require(
            cache.as_ref().unwrap().storage.as_slice()[(index / 8) as usize] & (1 << (index % 8))
                != 0,
        )
    }

    fn data_block(&mut self, block: u32) -> FsResult<()> {
        let volume = self.volume;
        require((volume.first..volume.blocks).contains(&block))?;
        let number = (block - volume.first) / volume.blocks_per_group;
        let group = self.group(number)?;
        let (start, _) = volume.group_span(number);
        let index = block - start;
        require(volume.is_data_address(group, block) && group.flags & 2 == 0)?;
        let metadata = self.flex_metadata(number)?;
        require(metadata.is_none_or(|bits| bits[(index / 8) as usize] & (1 << (index % 8)) == 0))?;
        Self::allocated(
            volume,
            &mut self.block_bits,
            number,
            group.block_bitmap,
            volume.blocks_per_group,
            u32::from(group.block_crc) | (u32::from(group.block_crc_hi) << 16),
            index,
        )
    }

    fn validate_flex_metadata(&mut self, block: u32) -> FsResult<()> {
        let volume = self.volume;
        let group = (block - volume.first) / volume.blocks_per_group;
        let (first, _) = volume.group_span(group);
        let index = (block - first) as usize;
        require(
            self.flex_metadata(group)?
                .is_none_or(|bits| bits[index / 8] & (1 << (index % 8)) != 0),
        )
    }

    // Each group's bitmap may mark another flex member's metadata allocated.
    // Cache the metadata addresses that intersect this physical group.
    fn flex_metadata(&mut self, group: u32) -> FsResult<Option<&[u8]>> {
        let Some(layout) = &self.volume.linux else {
            return Ok(None);
        };
        let flex_groups = layout.flex_groups();
        if flex_groups == 1 {
            return Ok(None);
        }
        if self
            .flex_metadata
            .as_ref()
            .is_none_or(|bits| bits.group != group)
        {
            let volume = self.volume;
            let (first, end) = volume.group_span(group);
            let mut storage = match self.flex_metadata.take() {
                Some(bitmap) => bitmap.storage,
                None => Allocation::new(volume.block_bytes, 1)?,
            };
            let bits = storage.as_mut_slice();
            bits.fill(0);
            let first_member = group / flex_groups * flex_groups;
            let end_member = first_member.saturating_add(flex_groups).min(volume.groups);
            for member in first_member..end_member {
                let desc = self.group(member)?;
                for (start, count) in [
                    (desc.block_bitmap, 1),
                    (desc.inode_bitmap, 1),
                    (desc.inode_table, volume.inode_table_blocks),
                ] {
                    for block in start.max(first)..(start + count).min(end) {
                        let bit = (block - first) as usize;
                        require(bits[bit / 8] & (1 << (bit % 8)) == 0)?;
                        bits[bit / 8] |= 1 << (bit % 8);
                    }
                }
            }
            self.flex_metadata = Some(Bitmap { group, storage });
        }
        Ok(self
            .flex_metadata
            .as_ref()
            .map(|bitmap| bitmap.storage.as_slice()))
    }

    fn map(&mut self, inode: &Inode, logical: u32) -> FsResult<Mapping> {
        self.map_run(inode, logical).map(|(mapping, _)| mapping)
    }

    /// Return the mapping and the initialized contiguous run length,
    /// including this block. Only the first block's allocation is checked.
    fn map_run(&mut self, inode: &Inode, logical: u32) -> FsResult<(Mapping, u32)> {
        let mut physical = None;
        let mut depth = word(&inode.root, 6);
        require(depth <= MAX_EXTENT_DEPTH)?;
        let mut lower = None;
        let mut upper = 1u64 << 32;
        let first = self.volume.first.max(1);
        let blocks = self.volume.blocks;
        loop {
            let bytes = match physical {
                None => &inode.root,
                Some(block) => {
                    self.data_block(block)?;
                    self.scratch(block)?
                }
            };
            require(word(bytes, 0) == EXTENT_MAGIC && word(bytes, 6) == depth)?;
            let entries = usize::from(word(bytes, 2));
            let maximum = usize::from(word(bytes, 4));
            let tail = 12 + maximum * 12;
            require(
                maximum != 0
                    && tail <= bytes.len() - if physical.is_some() { 4 } else { 0 }
                    && entries <= maximum
                    && (entries != 0 || (physical.is_none() && depth == 0)),
            )?;
            if physical.is_some() {
                require(crc32c(inode.seed, &bytes[..tail]) == dword(bytes, tail))?;
            }
            let mut choice = None;
            let mut previous_end = u64::from(lower.unwrap_or(0));
            let mut next_upper = upper;
            for (i, entry) in bytes[12..12 + entries * 12]
                .as_chunks::<12>()
                .0
                .iter()
                .enumerate()
            {
                let key = dword(entry, 0);
                require(u64::from(key) >= previous_end && u64::from(key) < upper)?;
                if i == 0
                    && let Some(lower) = lower
                {
                    require(key == lower)?;
                }
                if depth != 0 {
                    let block = dword(entry, 4);
                    require(word(entry, 8) == 0 && (first..blocks).contains(&block))?;
                    previous_end = u64::from(key) + 1;
                    if key <= logical {
                        choice = Some((key, block, 0));
                    } else {
                        next_upper = next_upper.min(u64::from(key));
                    }
                } else {
                    let length = u32::from(word(entry, 4));
                    let unwritten = length > 32768;
                    let length = if unwritten { length - 32768 } else { length };
                    let block = dword(entry, 8);
                    require(
                        length != 0
                            && word(entry, 6) == 0
                            && block >= first
                            && block.checked_add(length).is_some_and(|end| end <= blocks),
                    )?;
                    previous_end = u64::from(key) + u64::from(length);
                    require(previous_end <= upper)?;
                    if key <= logical && u64::from(logical) < previous_end {
                        let offset = logical - key;
                        choice = Some((
                            key,
                            block + offset,
                            if unwritten { 0 } else { length - offset },
                        ));
                    }
                }
            }
            let Some((key, block, remaining)) = choice else {
                return Ok((Mapping::Zero, 0));
            };
            if depth == 0 {
                self.data_block(block)?;
                return Ok(if remaining != 0 {
                    (Mapping::Data(block), remaining)
                } else {
                    (Mapping::Zero, 0)
                });
            }
            lower = Some(key);
            upper = next_upper;
            physical = Some(block);
            depth -= 1;
        }
    }
}
