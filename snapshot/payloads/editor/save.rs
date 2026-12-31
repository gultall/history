//! Publish Editor saves only after the full document has been written.
use crate::{
    desktop::{Handle, Result, status},
    editor_buffer::Buffer,
    emoji_fs as fs, staged_file,
};
use gultall_syscall as p;

impl Buffer {
    pub(crate) fn save(
        &self,
        path: &[u8],
        replace: Option<bool>,
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let flags = p::FS_REGULAR | p::FS_NOFOLLOW;
        let rights = p::FS_WRITE | p::FS_METADATA;
        let destination = if replace == Some(false) {
            None
        } else {
            match fs::open(path, flags, rights, None) {
                Ok(file) => Some(file),
                Err(-2) if replace.is_none() => None,
                Err(error) => return Err(error),
            }
        };
        let Some(destination) = destination else {
            return self.create(path, &mut progress);
        };

        let target = fs::stat(&destination)?;
        if target.kind != p::FS_FILE_KIND {
            return Err(-22);
        }
        // Both handles pin the inode identities named in the rename. The
        // filesystem checks them and preserves the current target ACL in
        // the publication transaction. Other hard links retain the old inode.
        let staged = staged_file::stage(staged_file::parent(path))?;
        let source = fs::stat(&staged.file)?;
        self.write_document(&staged.file, &mut progress)?;
        status(p::fsync(staged.file.0))?;
        let rename = p::FsRenameExpectedDesc {
            size: size_of::<p::FsRenameExpectedDesc>() as u64,
            version: 2,
            flags: p::FS_RENAME_MATCH_SOURCE
                | p::FS_RENAME_MATCH_DEST
                | p::FS_RENAME_PRESERVE_DEST_ACL,
            old_path: staged.path.as_ptr() as u64,
            old_path_bytes: staged.path.len() as u64,
            new_path: path.as_ptr() as u64,
            new_path_bytes: path.len() as u64,
            expected_source_instance: source.instance,
            expected_source_inode: source.inode,
            expected_dest_instance: target.instance,
            expected_dest_inode: target.inode,
        };
        // SAFETY: the descriptor and both counted paths are resident.
        status(unsafe { p::fs_rename(&rename as *const _ as u64) })?;
        staged.published();
        Ok(())
    }

    fn create(&self, path: &[u8], progress: &mut impl FnMut() -> Result<()>) -> Result<()> {
        // Exclusive create also works on mounts without conditional
        // replacement. No existing file is opened for writing here.
        let file = fs::open(path, p::FS_CREATE, p::FS_WRITE | p::FS_METADATA, None)?;
        let result =
            self.write_document(&file, progress)
                .and_then(|()| match status(p::fsync(file.0)) {
                    Ok(_) | Err(-95) => Ok(()),
                    Err(error) => Err(error),
                });
        if result.is_err() {
            staged_file::remove_created(&file, path);
        }
        result
    }

    fn write_document(
        &self,
        file: &Handle,
        progress: &mut impl FnMut() -> Result<()>,
    ) -> Result<()> {
        let (left, right) = self.parts();
        let mut offset = 0;
        for mut bytes in [left, right] {
            while !bytes.is_empty() {
                let count = bytes.len().min(64 * 1024);
                let desc = p::FsIoDesc {
                    size: size_of::<p::FsIoDesc>() as u64,
                    version: 1,
                    flags: 0,
                    handle: file.0,
                    buffer: bytes.as_ptr() as u64,
                    bytes: count as u64,
                    offset,
                };
                // SAFETY: immutable input and initialized descriptor remain resident.
                let written = status(unsafe { p::fs_write(&desc as *const _ as u64) })? as usize;
                if !(1..=count).contains(&written) {
                    return Err(-5);
                }
                offset += written as u64;
                bytes = &bytes[written..];
                progress()?;
            }
        }
        Ok(())
    }
}
