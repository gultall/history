//! Counted VFS access for settings snapshots and same-directory publication.
use super::{Buffer, Result, extend};
use crate::desktop::{Handle, status};
use core::fmt::{self, Write};
use gultall_syscall as p;

const PATH_MAX: usize = 4096;

fn components(path: &[u8]) -> bool {
    path.split(|&byte| byte == b'/')
        .all(|part| !matches!(part, b"" | b"." | b"..") && !part.contains(&0))
}

pub(super) fn validate_name(name: &[u8]) -> Result<()> {
    if components(name) && name.ends_with(b".jsonc") {
        Ok(())
    } else {
        Err(-22)
    }
}

pub(super) fn validate_home(home: &[u8]) -> Result<()> {
    if home.strip_prefix(b"/").is_some_and(components) {
        Ok(())
    } else {
        Err(-22)
    }
}

pub(super) fn path(first: &[u8], second: &[u8], last: &[u8]) -> Result<Buffer<u8>> {
    let size = first
        .len()
        .saturating_add(second.len())
        .saturating_add(last.len());
    if size > PATH_MAX {
        return Err(-36);
    }
    let mut path = Buffer::new();
    path.reserve(size)?;
    for part in [first, second, last] {
        extend(&mut path, part)?;
    }
    Ok(path)
}

fn open(path: &[u8], rights: u64, flags: u64) -> Result<Handle> {
    let d = p::FsOpenDesc {
        size: size_of::<p::FsOpenDesc>() as u64,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights,
    };
    // SAFETY: the descriptor and counted path are live through return.
    Handle::new(unsafe { p::fs_open(&d as *const _ as u64) })
}

fn io(file: &Handle, offset: usize, bytes: usize, address: u64) -> p::FsIoDesc {
    p::FsIoDesc {
        size: size_of::<p::FsIoDesc>() as u64,
        version: 1,
        flags: 0,
        handle: file.0,
        buffer: address,
        bytes: bytes as u64,
        offset: offset as u64,
    }
}

pub(super) fn read(path: &[u8]) -> Result<Option<Buffer<u8>>> {
    match super::native_fs::read_file(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(-2) => Ok(None),
        Err(error) => Err(error),
    }
}

fn entry(path: &[u8]) -> p::FsPathDesc {
    p::FsPathDesc {
        size: size_of::<p::FsPathDesc>() as u64,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    }
}

struct Temporary<'a, O: StageOps> {
    ops: &'a O,
    path: Buffer<u8>,
    file: O::File,
    active: bool,
}

impl<O: StageOps> Drop for Temporary<'_, O> {
    fn drop(&mut self) {
        if self.active {
            self.ops.remove_handle(&self.file);
        }
    }
}

trait StageOps {
    type File;
    fn remove_reserved(&self, path: &[u8]) -> Result<()>;
    fn tick(&self) -> u64;
    fn create(&self, path: &[u8], policy: Option<&[u8]>) -> Result<Self::File>;
    fn stat(&self, file: &Self::File) -> Result<(u64, u64)>;
    fn write(&self, file: &Self::File, offset: usize, chunk: &[u8]) -> Result<usize>;
    fn remove_handle(&self, file: &Self::File);
}

struct RealOps;

impl StageOps for RealOps {
    type File = Handle;

    fn remove_reserved(&self, path: &[u8]) -> Result<()> {
        let descriptor = entry(path);
        // SAFETY: the descriptor and immutable path stay live. The caller
        // owns this name and reserves it solely for a private staging file.
        match unsafe { p::fs_remove(&descriptor as *const _ as u64) } {
            0 | -2 => Ok(()),
            error => Err(error),
        }
    }

    fn tick(&self) -> u64 {
        p::monotonic_time()
    }

    fn create(&self, path: &[u8], policy: Option<&[u8]>) -> Result<Handle> {
        let flags = p::FS_CREATE | p::FS_STAGE;
        if let Some(policy) = policy {
            let d = p::FsOpenAclDesc {
                base: p::FsOpenDesc {
                    size: size_of::<p::FsOpenAclDesc>() as u64,
                    version: 3,
                    flags,
                    path: path.as_ptr() as u64,
                    path_bytes: path.len() as u64,
                    rights: p::FS_WRITE | p::FS_METADATA,
                },
                authority: 0,
                policy: policy.as_ptr() as u64,
                policy_bytes: policy.len() as u64,
            };
            // SAFETY: the descriptor, policy, and temporary name remain resident.
            Handle::new(unsafe { p::fs_open_acl(&d) })
        } else {
            open(path, p::FS_WRITE | p::FS_METADATA, flags)
        }
    }

    fn stat(&self, file: &Handle) -> Result<(u64, u64)> {
        stat(file)
    }

    fn write(&self, file: &Handle, offset: usize, chunk: &[u8]) -> Result<usize> {
        let d = io(file, offset, chunk.len(), chunk.as_ptr() as u64);
        // SAFETY: the descriptor and immutable source stay live.
        Ok(status(unsafe { p::fs_write(&d as *const _ as u64) })? as usize)
    }

    fn remove_handle(&self, file: &Handle) {
        let d = p::FsRemoveHandleDesc {
            size: size_of::<p::FsRemoveHandleDesc>() as u64,
            version: 3,
            flags: 0,
            path: 0,
            path_bytes: 0,
            handle: file.0,
        };
        // SAFETY: the descriptor and pinned file handle remain live through
        // return. Zero-path v3 removes the entry directly from its pinned
        // parent directory inode, independent of the original pathname even
        // if the containing directory was renamed or stat failed earlier.
        unsafe { p::fs_remove(&d as *const _ as u64) };
    }
}

fn stat(file: &Handle) -> Result<(u64, u64)> {
    let mut meta = p::FsMetadata {
        instance: 0,
        inode: 0,
        kind: 0,
        bytes: 0,
    };
    let d = p::FsMetadataDesc {
        size: size_of::<p::FsMetadataDesc>() as u64,
        version: 1,
        flags: 0,
        handle: file.0,
        output: &mut meta as *mut _ as u64,
    };
    // SAFETY: the descriptor and output record remain resident through stat.
    status(unsafe { p::fs_stat(&d as *const _ as u64) })?;
    Ok((meta.instance, meta.inode))
}

pub(super) type Snapshot = (Handle, (u64, u64), Buffer<u8>);

pub(super) fn snapshot(path: &[u8]) -> Result<Option<Snapshot>> {
    let file = match open(
        path,
        p::FS_READ | p::FS_METADATA,
        p::FS_REGULAR | p::FS_NOFOLLOW,
    ) {
        Ok(file) => file,
        Err(-2) => return Ok(None),
        Err(error) => return Err(error),
    };
    let identity = stat(&file)?;
    let bytes = super::native_fs::read_regular_bytes(&file)?;
    Ok(Some((file, identity, bytes)))
}

pub(super) fn replace(
    home: &[u8],
    destination: &[u8],
    bytes: &[u8],
    expected: Option<(u64, u64)>,
) -> Result<()> {
    let directory = path(home, b"/etc", b"")?;
    let d = entry(&directory);
    // SAFETY: the descriptor and path remain live through return.
    match unsafe { p::fs_mkdir(&d as *const _ as u64) } {
        0 | -17 => {}
        error => return Err(error),
    }
    match expected {
        Some(id) => atomic_replace(
            &directory,
            destination,
            bytes,
            None,
            None,
            rename_preserve_dest_acl(id),
        ),
        None => atomic_replace(
            &directory,
            destination,
            bytes,
            None,
            None,
            rename_no_replace,
        ),
    }
}

pub(super) fn rename(descriptor: &p::FsRenameDesc, source: (u64, u64)) -> Result<()> {
    let conditional = p::FsRenameExpectedDesc {
        size: size_of::<p::FsRenameExpectedDesc>() as u64,
        version: 2,
        flags: descriptor.flags | p::FS_RENAME_MATCH_SOURCE,
        old_path: descriptor.old_path,
        old_path_bytes: descriptor.old_path_bytes,
        new_path: descriptor.new_path,
        new_path_bytes: descriptor.new_path_bytes,
        expected_source_instance: source.0,
        expected_source_inode: source.1,
        expected_dest_instance: 0,
        expected_dest_inode: 0,
    };
    // SAFETY: the descriptor and both paths remain resident through rename.
    status(unsafe { p::fs_rename((&conditional as *const _) as u64) }).map(|_| ())
}

pub(super) fn rename_no_replace(descriptor: &p::FsRenameDesc, source: (u64, u64)) -> Result<()> {
    let exclusive = p::FsRenameExpectedDesc {
        size: size_of::<p::FsRenameExpectedDesc>() as u64,
        version: 2,
        flags: descriptor.flags | p::FS_RENAME_NO_REPLACE | p::FS_RENAME_MATCH_SOURCE,
        old_path: descriptor.old_path,
        old_path_bytes: descriptor.old_path_bytes,
        new_path: descriptor.new_path,
        new_path_bytes: descriptor.new_path_bytes,
        expected_source_instance: source.0,
        expected_source_inode: source.1,
        expected_dest_instance: 0,
        expected_dest_inode: 0,
    };
    // SAFETY: the descriptor and both paths remain resident through rename.
    status(unsafe { p::fs_rename((&exclusive as *const _) as u64) }).map(|_| ())
}

pub(super) fn rename_preserve_dest_acl(
    expected_dest: (u64, u64),
) -> impl FnOnce(&p::FsRenameDesc, (u64, u64)) -> Result<()> {
    move |descriptor, source| {
        let conditional = p::FsRenameExpectedDesc {
            size: size_of::<p::FsRenameExpectedDesc>() as u64,
            version: 2,
            flags: descriptor.flags
                | p::FS_RENAME_MATCH_SOURCE
                | p::FS_RENAME_MATCH_DEST
                | p::FS_RENAME_PRESERVE_DEST_ACL,
            old_path: descriptor.old_path,
            old_path_bytes: descriptor.old_path_bytes,
            new_path: descriptor.new_path,
            new_path_bytes: descriptor.new_path_bytes,
            expected_source_instance: source.0,
            expected_source_inode: source.1,
            expected_dest_instance: expected_dest.0,
            expected_dest_inode: expected_dest.1,
        };
        // SAFETY: the descriptor and both paths remain resident through rename.
        status(unsafe { p::fs_rename((&conditional as *const _) as u64) }).map(|_| ())
    }
}

pub(super) fn atomic_replace(
    directory: &[u8],
    destination: &[u8],
    bytes: &[u8],
    policy: Option<&[u8]>,
    staging: Option<&[u8]>,
    publish: impl FnOnce(&p::FsRenameDesc, (u64, u64)) -> Result<()>,
) -> Result<()> {
    stage_with(
        &RealOps,
        directory,
        destination,
        bytes,
        policy,
        staging,
        publish,
    )
}

fn stage_with<O: StageOps>(
    ops: &O,
    directory: &[u8],
    destination: &[u8],
    bytes: &[u8],
    policy: Option<&[u8]>,
    staging: Option<&[u8]>,
    publish: impl FnOnce(&p::FsRenameDesc, (u64, u64)) -> Result<()>,
) -> Result<()> {
    if let Some(staging) = staging {
        ops.remove_reserved(staging)?;
    }
    // Create-exclusive with FS_STAGE is the authority for uniqueness and
    // writable-ext4 admission on the exact parent directory used for creation.
    let tick = ops.tick();
    let mut sequence = 0usize;
    let mut temporary = loop {
        struct Name([u8; 64], usize);
        impl Write for Name {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                let end = self.1 + text.len();
                self.0
                    .get_mut(self.1..end)
                    .ok_or(fmt::Error)?
                    .copy_from_slice(text.as_bytes());
                self.1 = end;
                Ok(())
            }
        }
        let temporary = if let Some(staging) = staging {
            path(staging, b"", b"")?
        } else {
            let mut name = Name([0; 64], 0);
            write!(name, "/.gultall-settings-{tick:x}-{sequence:x}").map_err(|_| -75)?;
            path(directory, &name.0[..name.1], b"")?
        };
        match ops.create(&temporary, policy) {
            Ok(file) => {
                // Establish handle-pinned rollback ownership immediately upon
                // creation so any subsequent failure (including stat) removes
                // only this staged inode while leaving replacement entries safe.
                break Temporary {
                    ops,
                    path: temporary,
                    file,
                    active: true,
                };
            }
            Err(-17) if staging.is_none() => {
                sequence = sequence.checked_add(1).ok_or(-75)?;
            }
            Err(error) => return Err(error),
        }
    };
    let identity = ops.stat(&temporary.file)?;
    let mut written = 0;
    while written < bytes.len() {
        let chunk = &bytes[written..bytes.len().min(written.saturating_add(64 * 1024))];
        let count = ops.write(&temporary.file, written, chunk)?;
        if count == 0 || count > chunk.len() {
            return Err(-5);
        }
        written += count;
    }
    let d = p::FsRenameDesc {
        size: size_of::<p::FsRenameDesc>() as u64,
        version: 1,
        flags: 0,
        old_path: temporary.path.as_ptr() as u64,
        old_path_bytes: temporary.path.len() as u64,
        new_path: destination.as_ptr() as u64,
        new_path_bytes: destination.len() as u64,
    };
    // Keep temporary.file pinned through publication (and through Drop's
    // handle-pinned fs_remove v3 if publication fails) so ext4 cannot reclaim
    // and reuse the staged inode number in the interim.
    publish(&d, identity)?;
    // Disarm cleanup after rename, since another save can now claim the name.
    temporary.active = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeOps {
        create_result: Option<Result<u64>>,
        stat_result: Result<(u64, u64)>,
        write_result: Option<Result<usize>>,
        created: RefCell<Vec<u64>>,
        removed: RefCell<Vec<u64>>,
        writes: RefCell<usize>,
    }

    impl FakeOps {
        fn new() -> Self {
            Self {
                create_result: None,
                stat_result: Ok((7, 42)),
                write_result: None,
                created: RefCell::new(Vec::new()),
                removed: RefCell::new(Vec::new()),
                writes: RefCell::new(0),
            }
        }
    }

    impl StageOps for FakeOps {
        type File = u64;

        fn remove_reserved(&self, _path: &[u8]) -> Result<()> {
            Ok(())
        }

        fn tick(&self) -> u64 {
            0x1234
        }

        fn create(&self, _path: &[u8], _policy: Option<&[u8]>) -> Result<u64> {
            if let Some(result) = self.create_result {
                return result;
            }
            let handle = 100 + self.created.borrow().len() as u64;
            self.created.borrow_mut().push(handle);
            Ok(handle)
        }

        fn stat(&self, _file: &u64) -> Result<(u64, u64)> {
            self.stat_result
        }

        fn write(&self, _file: &u64, _offset: usize, chunk: &[u8]) -> Result<usize> {
            *self.writes.borrow_mut() += 1;
            self.write_result.unwrap_or(Ok(chunk.len()))
        }

        fn remove_handle(&self, file: &u64) {
            self.removed.borrow_mut().push(*file);
        }
    }

    #[test]
    fn unsupported_backend_fails_at_create_without_rollback() {
        let mut ops = FakeOps::new();
        ops.create_result = Some(Err(-95));
        let result = stage_with(
            &ops,
            b"/mnt/host",
            b"/mnt/host/.folder.jsonc",
            b"{}",
            None,
            None,
            |_, _| panic!("publish must not run on unsupported backend"),
        );
        assert_eq!(result, Err(-95));
        assert!(ops.created.borrow().is_empty());
        assert!(ops.removed.borrow().is_empty());
    }

    #[test]
    fn stat_failure_before_identity_acquisition_rolls_back_created_handle() {
        let mut ops = FakeOps::new();
        ops.stat_result = Err(-12);
        let result = stage_with(
            &ops,
            b"/data/dir",
            b"/data/dir/.folder.jsonc",
            b"{}",
            None,
            None,
            |_, _| panic!("publish must not run after stat failure"),
        );
        assert_eq!(result, Err(-12));
        assert_eq!(ops.created.borrow().len(), 1);
        assert_eq!(*ops.writes.borrow(), 0);
        assert_eq!(*ops.removed.borrow(), *ops.created.borrow());
    }

    #[test]
    fn publish_failure_rolls_back_and_success_disarms_cleanup() {
        let ops = FakeOps::new();
        let failed = stage_with(
            &ops,
            b"/data/dir",
            b"/data/dir/.folder.jsonc",
            b"{}",
            None,
            None,
            |_, id| {
                assert_eq!(id, (7, 42));
                Err(-116)
            },
        );
        assert_eq!(failed, Err(-116));
        assert_eq!(*ops.removed.borrow(), *ops.created.borrow());

        let ops = FakeOps::new();
        let succeeded = stage_with(
            &ops,
            b"/data/dir",
            b"/data/dir/.folder.jsonc",
            b"{}",
            None,
            None,
            |_, id| {
                assert_eq!(id, (7, 42));
                Ok(())
            },
        );
        assert_eq!(succeeded, Ok(()));
        assert_eq!(ops.created.borrow().len(), 1);
        assert!(ops.removed.borrow().is_empty());
    }
}
