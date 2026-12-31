//! Atomic native-file publication using ordinary VFS authorization.
use crate::{Result, desktop::*, fs, staged_file};
use gultall_syscall as p;

fn acl(path: &[u8], op: u64, bytes: &mut [u8]) -> Result<usize> {
    let desc = p::FsAclDesc {
        size: size_of::<p::FsAclDesc>() as u64,
        version: 1,
        flags: p::ACL_NOFOLLOW | p::ACL_TYPED,
        operation: op,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        buffer: bytes.as_mut_ptr() as u64,
        bytes: bytes.len() as u64,
    };
    // SAFETY: the descriptor, counted name and writable or readable ACL
    // buffer (according to op) remain resident through return.
    Ok(status(unsafe { p::fs_acl(&desc) })? as usize)
}

fn write(file: &Handle, bytes: &[u8]) -> Result<()> {
    let mut offset = 0;
    while offset < bytes.len() {
        let chunk = &bytes[offset..bytes.len().min(offset.saturating_add(64 * 1024))];
        let desc = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            buffer: chunk.as_ptr() as u64,
            bytes: chunk.len() as u64,
            offset: offset as u64,
        };
        // SAFETY: the descriptor and immutable source are resident.
        let count = status(unsafe { p::fs_write(&desc as *const _ as u64) })? as usize;
        if count == 0 || count > chunk.len() {
            return Err(-5);
        }
        offset += count;
    }
    Ok(())
}

fn inspect(path: &[u8], bytes: &mut [u8; p::ACL_MAX_BYTES]) -> Result<usize> {
    let count = acl(path, p::ACL_INSPECT, bytes)?;
    if (24..=bytes.len()).contains(&count) && matches!(bytes[0], 1 | 2) && bytes[1..4] == [0, 0, 0]
    {
        Ok(count)
    } else {
        Err(-22)
    }
}

fn target(path: &[u8]) -> Result<p::FsMetadata> {
    let entry = fs::open(path, p::FS_NOFOLLOW, p::FS_METADATA, None)?;
    let id = fs::stat(&entry)?;
    if id.kind != p::FS_FILE_KIND {
        return Err(-22);
    }
    let writable = fs::open(path, p::FS_REGULAR, p::FS_WRITE | p::FS_METADATA, None)?;
    let selected = fs::stat(&writable)?;
    if id.instance != selected.instance || id.inode != selected.inode {
        return Err(-116);
    }
    Ok(id)
}

pub(super) fn replace(path: &[u8], original: &[u8], bytes: &[u8]) -> Result<()> {
    // Require ordinary file write permission in addition to the directory
    // mutation delegated to rename. Check the entry kind without following
    // a final symlink before creating any temporary file.
    let id = target(path)?;
    let mut policy = [0; p::ACL_MAX_BYTES];
    let count = inspect(path, &mut policy)?;
    let staged = staged_file::stage(staged_file::parent(path))?;
    let mut current = [0; p::ACL_MAX_BYTES];
    inspect(&staged.path, &mut current)?;
    if current[4..20] != policy[4..20] {
        return Err(-13);
    }
    write(&staged.file, bytes)?;
    acl(&staged.path, p::ACL_SET_ACCESS, &mut policy[20..count])?;
    let now = target(path)?;
    if now.instance != id.instance
        || now.inode != id.inode
        || inspect(path, &mut current)? != count
        || current[..count] != policy[..count]
        || &*fs::read_file(path)? != original
    {
        return Err(-116);
    }
    let desc = p::FsRenameDesc {
        size: size_of::<p::FsRenameDesc>() as u64,
        version: 1,
        flags: 0,
        old_path: staged.path.as_ptr() as u64,
        old_path_bytes: staged.path.len() as u64,
        new_path: path.as_ptr() as u64,
        new_path_bytes: path.len() as u64,
    };
    // SAFETY: both counted paths and the descriptor remain resident.
    status(unsafe { p::fs_rename(&desc as *const _ as u64) })?;
    staged.published();
    Ok(())
}

/// Publish a new name with exclusive creation. Existing entries, including
/// symbolic links, are never opened for writing through this path.
pub(super) fn create(path: &[u8], bytes: &[u8]) -> Result<()> {
    let policy = [11u8, 0, 0, 0];
    let desc = p::FsOpenAclDesc {
        base: p::FsOpenDesc {
            size: size_of::<p::FsOpenAclDesc>() as u64,
            version: 3,
            flags: p::FS_CREATE,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            rights: p::FS_WRITE | p::FS_METADATA,
        },
        authority: 0,
        policy: policy.as_ptr() as u64,
        policy_bytes: 4,
    };
    // SAFETY: the descriptor, counted path and owner-only policy are resident.
    let file = Handle::new(unsafe { p::fs_open_acl(&desc) })?;
    if let Err(error) = write(&file, bytes) {
        staged_file::remove_created(&file, path);
        return Err(error);
    }
    Ok(())
}
