//! Physically funded owner settings and maintenance history. Init funds the
//! file before installed sign-in. The account worker is its sole writer.

use super::{Budget, Handle, Result, Storage, abi, login, p, status};

const LOG_ROOT: &[u8] = b"/data/log";
const ROOT: &[u8] = b"/data/log/runas";
const NAME: &[u8] = b"owner";
const STAGING: &[u8] = b".owner-staging";
const PATH: &[u8] = b"/data/log/runas/owner";
const CELL_BYTES: usize = 512;
const CELLS: usize = 128;
const LIMIT: usize = CELLS * CELL_BYTES;
const MAGIC: &[u8; 8] = b"PNGUAST2";
const PENDING: i64 = i64::MIN;

#[repr(u64)]
pub(super) enum Event {
    EnableAdministrator = 1,
    DisableAdministrator = 2,
    ReplacePolicy = 3,
    InspectJournal = 4,
    FundJournal = 5,
    ExportPolicy = 6,
}

fn open() -> Result<Handle> {
    let checked = abi::open(PATH, p::FS_NOFOLLOW, p::FS_METADATA, None)?;
    let checked = abi::stat(&checked)?;
    if checked.kind != p::FS_FILE_KIND || checked.bytes != LIMIT as u64 {
        return Err(-74);
    }
    let file = abi::open(
        PATH,
        p::FS_REGULAR | p::FS_SYNC,
        p::FS_READ | p::FS_WRITE | p::FS_METADATA,
        None,
    )?;
    let metadata = abi::stat(&file)?;
    if (checked.instance, checked.inode, checked.bytes)
        != (metadata.instance, metadata.inode, metadata.bytes)
    {
        return Err(-116);
    }
    Ok(file)
}

/// Write the whole initial file sequentially, including its zero cells, so
/// native ext4 materializes all its blocks before the name becomes visible.
/// An interrupted staging write is discarded on retry. Subsequent events
/// update aligned cells in place, each in a single native transaction.
/// Historical sign-in records remain at their previous pathname.
pub(super) fn fund() -> Result<()> {
    match open() {
        Ok(_) => return Ok(()),
        Err(-2) => (),
        Err(error) => return Err(error),
    }
    abi::open(
        LOG_ROOT,
        p::FS_NOFOLLOW | p::FS_DIRECTORY,
        p::FS_METADATA,
        None,
    )?;
    match abi::change_path(ROOT, 0, true) {
        -17 | 0 => (),
        error => {
            status(error)?;
        }
    }
    abi::open(ROOT, p::FS_NOFOLLOW | p::FS_DIRECTORY, p::FS_METADATA, None)?;
    let mut zeros = Storage::new();
    zeros.resize(LIMIT, &mut Budget::default())?;
    gultall_settings::replace_reserved_machine_file(ROOT, NAME, STAGING, &zeros)
}

/// A pending event occupies its own durable cell. Dropping it after an
/// uncertain operation preserves that record until normal rotation.
pub(super) struct Attempt {
    file: Handle,
    slot: usize,
    cell: [u8; CELL_BYTES],
}

impl Attempt {
    pub(super) fn record(
        event: Event,
        sender: &p::MessageSender,
        target: [u8; 16],
    ) -> Result<Self> {
        // Retry funding if the volume had no room at startup.
        fund()?;
        let file = open()?;
        let mut bytes = Storage::new();
        bytes.resize(LIMIT, &mut Budget::default())?;
        login::read_exact(&file, 0, &mut bytes)?;
        let mut latest = 0;
        for (slot, cell) in bytes.as_chunks::<CELL_BYTES>().0.iter().enumerate() {
            if cell.iter().all(|&byte| byte == 0) {
                continue;
            }
            let sequence = u64::from_le_bytes(cell[88..96].try_into().unwrap());
            if sequence == 0 || index(sequence) != slot || !valid(cell) {
                return Err(-74);
            }
            latest = latest.max(sequence);
        }
        let sequence = latest.checked_add(1).ok_or(-75)?;
        let mut cell = [0; CELL_BYTES];
        cell[..8].copy_from_slice(MAGIC);
        cell[8..16].copy_from_slice(&(event as u64).to_le_bytes());
        cell[16..24].copy_from_slice(&PENDING.to_le_bytes());
        // SAFETY: pointer-free time query in native userspace.
        let utc = unsafe { p::wall_time() };
        cell[24..32].copy_from_slice(&utc.to_le_bytes());
        cell[32..40].copy_from_slice(&p::monotonic_time().to_le_bytes());
        cell[40..48].copy_from_slice(&sender.session.to_le_bytes());
        cell[48..56].copy_from_slice(&sender.process.to_le_bytes());
        cell[56..72].copy_from_slice(&sender.effective);
        cell[72..88].copy_from_slice(&target);
        cell[88..96].copy_from_slice(&sequence.to_le_bytes());
        cell[96..112].copy_from_slice(&sender.origin);
        cell[112..120].copy_from_slice(&sender.transition.to_le_bytes());
        let mut attempt = Self {
            file,
            slot: index(sequence),
            cell,
        };
        attempt.commit()?;
        Ok(attempt)
    }

    pub(super) fn finish(mut self, result: Result<()>) -> Result<()> {
        self.cell[16..24].copy_from_slice(&result.err().unwrap_or(0).to_le_bytes());
        self.commit()?;
        result
    }

    fn commit(&mut self) -> Result<()> {
        let sum = checksum(&self.cell);
        self.cell[CELL_BYTES - 4..].copy_from_slice(&sum);
        let descriptor = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: self.file.0,
            buffer: self.cell.as_ptr() as u64,
            bytes: CELL_BYTES as u64,
            offset: (self.slot * CELL_BYTES) as u64,
        };
        // SAFETY: the descriptor and immutable cell stay resident through the write.
        let count = status(unsafe { p::fs_write((&descriptor as *const p::FsIoDesc) as u64) })?;
        if count != CELL_BYTES as u64 {
            return Err(-5);
        }
        Ok(())
    }
}

fn index(sequence: u64) -> usize {
    ((sequence - 1) % CELLS as u64) as usize
}

fn valid(cell: &[u8; CELL_BYTES]) -> bool {
    &cell[..8] == MAGIC && cell[CELL_BYTES - 4..] == checksum(cell)
}

fn checksum(cell: &[u8; CELL_BYTES]) -> [u8; 4] {
    (!super::crc32c::crc32c(u32::MAX, &cell[..CELL_BYTES - 4])).to_le_bytes()
}
