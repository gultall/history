use super::{snapshot, world::World};
use crate::{
    desktop::{Handle, Result, status},
    fs, staged_file,
};
use gultall_syscall as p;

pub fn load(path: &[u8]) -> Result<World> {
    let file = fs::open(
        path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_METADATA,
        None,
    )?;
    let bytes = fs::read_regular_bytes_limited(&file, snapshot::SIZE as u64)
        .map_err(|error| if error == -27 { -74 } else { error })?;
    snapshot::decode(&bytes).ok_or(-74)
}

/// Pin the file named in the overwrite prompt until the save is committed.
pub fn replacement(path: &[u8]) -> Result<Handle> {
    fs::open(
        path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_WRITE | p::FS_METADATA,
        None,
    )
}

pub fn save(path: &[u8], world: &World, replace: Option<&Handle>) -> Result<()> {
    let bytes = snapshot::encode(world);
    let target = replace.map(fs::stat).transpose()?;
    let staged = match staged_file::stage(staged_file::parent(path)) {
        Ok(staged) => staged,
        Err(-95) if target.is_none() => {
            // Volumes without staging still support exclusive creation.
            let file = fs::open(path, p::FS_CREATE, p::FS_WRITE | p::FS_METADATA, None)?;
            let result = write(&file, &bytes).and_then(|()| match status(p::fsync(file.0)) {
                Ok(_) | Err(-95) => Ok(()),
                Err(error) => Err(error),
            });
            if result.is_err() {
                staged_file::remove_created(&file, path);
            }
            return result;
        }
        Err(error) => return Err(error),
    };
    let source = fs::stat(&staged.file)?;
    write(&staged.file, &bytes)?;
    status(p::fsync(staged.file.0))?;
    let rename = p::FsRenameExpectedDesc {
        size: size_of::<p::FsRenameExpectedDesc>() as u64,
        version: 2,
        flags: p::FS_RENAME_MATCH_SOURCE
            | if target.is_some() {
                p::FS_RENAME_MATCH_DEST | p::FS_RENAME_PRESERVE_DEST_ACL
            } else {
                p::FS_RENAME_NO_REPLACE
            },
        old_path: staged.path.as_ptr() as u64,
        old_path_bytes: staged.path.len() as u64,
        new_path: path.as_ptr() as u64,
        new_path_bytes: path.len() as u64,
        expected_source_instance: source.instance,
        expected_source_inode: source.inode,
        expected_dest_instance: target.as_ref().map_or(0, |metadata| metadata.instance),
        expected_dest_inode: target.as_ref().map_or(0, |metadata| metadata.inode),
    };
    // SAFETY: the descriptor, counted paths and pinned files are live through rename.
    status(unsafe { p::fs_rename(&rename as *const _ as u64) })?;
    staged.published();
    Ok(())
}

fn write(file: &Handle, bytes: &[u8]) -> Result<()> {
    let mut offset = 0;
    while offset < bytes.len() {
        let desc = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            offset: offset as u64,
            buffer: bytes[offset..].as_ptr() as u64,
            bytes: (bytes.len() - offset) as u64,
        };
        // SAFETY: the input buffer and descriptor remain live through the write.
        let count = status(unsafe { p::fs_write(&desc as *const _ as u64) })? as usize;
        if count == 0 || count > bytes.len() - offset {
            return Err(-5);
        }
        offset += count;
    }
    Ok(())
}
