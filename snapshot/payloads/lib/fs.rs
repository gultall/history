//! Counted filesystem access shared by native payloads.
use crate::desktop::{Handle, Result, status};
use gultall_syscall as p;

pub(super) fn open(path: &[u8], flags: u64, rights: u64, authority: Option<u64>) -> Result<Handle> {
    let mut base = p::FsOpenDesc {
        size: size_of::<p::FsOpenDesc>() as u64,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights,
    };
    if let Some(authority) = authority {
        base.size = size_of::<p::FsOpenAuthorizedDesc>() as u64;
        base.version = 2;
        let d = p::FsOpenAuthorizedDesc { base, authority };
        // SAFETY: descriptor and its borrowed path remain resident.
        Handle::new(unsafe { p::fs_open(&d as *const _ as u64) })
    } else {
        // SAFETY: descriptor and its borrowed path remain resident.
        Handle::new(unsafe { p::fs_open(&base as *const _ as u64) })
    }
}

/// Compare native revisions while the first file remains pinned. Backends
/// without content revision support return None.
#[allow(dead_code)]
pub(super) fn revision(file: &Handle) -> Result<Option<p::FsContentRevision>> {
    let mut result = p::FsContentRevision {
        instance: 0,
        inode: 0,
        revision: 0,
    };
    let d = p::FsMetadataDesc {
        size: size_of::<p::FsMetadataDesc>() as u64,
        version: 6,
        flags: 0,
        handle: file.0,
        output: &mut result as *mut _ as u64,
    };
    // SAFETY: the v6 descriptor and exclusive 24-byte result live through stat.
    match unsafe { p::fs_stat(&d as *const _ as u64) } {
        0 => Ok(Some(result)),
        -95 => Ok(None),
        error => Err(error),
    }
}

pub(super) fn stat(handle: &Handle) -> Result<p::FsMetadata> {
    let mut output = p::FsMetadata {
        instance: 0,
        inode: 0,
        kind: 0,
        bytes: 0,
    };
    let d = p::FsMetadataDesc {
        size: size_of::<p::FsMetadataDesc>() as u64,
        version: 1,
        flags: 0,
        handle: handle.0,
        output: &mut output as *mut _ as u64,
    };
    // SAFETY: descriptor and exclusive output are disjoint and resident.
    status(unsafe { p::fs_stat(&d as *const _ as u64) })?;
    Ok(output)
}

#[allow(dead_code)] // Older callers deliberately request the v1 record.
pub(super) fn timed_stat(handle: &Handle) -> Result<p::FsMetadataV3> {
    let mut output = core::mem::MaybeUninit::<p::FsMetadataV3>::uninit();
    let d = p::FsMetadataDesc {
        size: size_of::<p::FsMetadataDesc>() as u64,
        version: 3,
        flags: 0,
        handle: handle.0,
        output: output.as_mut_ptr() as u64,
    };
    // SAFETY: the descriptor and exclusive result reside in disjoint ranges.
    status(unsafe { p::fs_stat(&d as *const _ as u64) })?;
    // SAFETY: successful version 3 stat writes the entire fixed-width record.
    Ok(unsafe { output.assume_init() })
}

#[allow(dead_code)] // Used by File Manager copy/move transfer paths.
pub(super) fn quarantine_query_handle(handle: &Handle) -> Result<bool> {
    let d = p::FsQuarantineDesc {
        size: size_of::<p::FsQuarantineDesc>() as u64,
        version: 1,
        flags: p::QUARANTINE_HANDLE,
        operation: p::QUARANTINE_QUERY,
        target: handle.0,
        target_bytes: 0,
    };
    // SAFETY: descriptor is resident through return; handle mode reads no path buffer.
    let result = status(unsafe { p::fs_quarantine(&d) })?;
    Ok(result != 0)
}

pub(super) fn read(handle: &Handle, offset: usize, bytes: &mut [u8]) -> Result<usize> {
    let d = p::FsIoDesc {
        size: size_of::<p::FsIoDesc>() as u64,
        version: 1,
        flags: 0,
        handle: handle.0,
        buffer: bytes.as_mut_ptr() as u64,
        bytes: bytes.len() as u64,
        offset: offset as u64,
    };
    // SAFETY: descriptor and exclusive destination are disjoint and resident.
    let count = status(unsafe { p::fs_read(&d as *const _ as u64) })? as usize;
    if count > bytes.len() {
        Err(-5)
    } else {
        Ok(count)
    }
}

pub(super) fn enumerate(
    directory: &Handle,
    cookie: u64,
    bytes: &mut [u8],
) -> Result<Option<p::FsEntry>> {
    let mut output = p::FsEntry {
        inode: 0,
        kind: 0,
        name_bytes: 0,
        next_cookie: 0,
    };
    let d = p::FsEnumerateDesc {
        size: size_of::<p::FsEnumerateDesc>() as u64,
        version: 1,
        flags: 0,
        handle: directory.0,
        cookie,
        buffer: bytes.as_mut_ptr() as u64,
        capacity: bytes.len() as u64,
        result: &mut output as *mut _ as u64,
    };
    // SAFETY: descriptor and both exclusive outputs are disjoint and resident.
    let next = status(unsafe { p::fs_enumerate(&d as *const _ as u64) })?;
    if next == 0 {
        return Ok(None);
    }
    if output.next_cookie <= cookie || output.name_bytes > bytes.len() as u64 {
        return Err(-22);
    }
    Ok(Some(output))
}

/// Read a regular file up to the extent observed at open. Report ENOENT for
/// an absent path and EIO if the file shrinks before the snapshot is read.
#[allow(dead_code)] // Init and the action runner use lower-level operations.
pub(super) fn read_file(path: &[u8]) -> Result<crate::buffer::Buffer<u8>> {
    let file = open(path, 0, p::FS_READ | p::FS_METADATA, None)?;
    read_regular_bytes(&file)
}

#[allow(dead_code)]
pub(super) fn read_regular(path: &[u8]) -> Result<crate::buffer::Buffer<u8>> {
    read_regular_bytes(&open(
        path,
        p::FS_REGULAR | p::FS_NOFOLLOW,
        p::FS_READ | p::FS_METADATA,
        None,
    )?)
}

pub(super) fn read_regular_bytes(file: &Handle) -> Result<crate::buffer::Buffer<u8>> {
    read_regular_bytes_limited(file, u64::MAX)
}

pub(super) fn read_regular_bytes_limited(
    file: &Handle,
    max: u64,
) -> Result<crate::buffer::Buffer<u8>> {
    let metadata = stat(file)?;
    if metadata.bytes > max {
        return Err(-27);
    }
    if metadata.kind != p::FS_FILE_KIND {
        return Err(-22);
    }
    let size = usize::try_from(metadata.bytes).map_err(|_| -75)?;
    let mut bytes = crate::buffer::Buffer::new();
    bytes.reserve(size)?;
    for _ in 0..size {
        bytes.push(0);
    }
    let mut offset = 0;
    while offset < size {
        let end = size.min(offset.saturating_add(64 * 1024));
        let count = read(file, offset, &mut bytes[offset..end])?;
        if count == 0 {
            return Err(-5);
        }
        offset += count;
    }
    Ok(bytes)
}

/// Read the physical path of a retained directory without changing process cwd.
#[allow(dead_code)]
pub(super) fn directory_path(directory: &Handle) -> Result<crate::buffer::Buffer<u8>> {
    get_directory_path(Some(directory))
}

/// Resolve the current working directory of this process.
#[allow(dead_code)]
pub(super) fn current_directory() -> Result<crate::buffer::Buffer<u8>> {
    get_directory_path(None)
}

fn get_directory_path(directory: Option<&Handle>) -> Result<crate::buffer::Buffer<u8>> {
    let mut result = crate::buffer::Buffer::new();
    let mut extent = 256;
    loop {
        result.reserve(extent)?;
        while result.len() < extent {
            result.push(0);
        }
        let d = p::FsDirectoryPathDesc {
            base: p::FsBufferDesc {
                size: if directory.is_some() {
                    size_of::<p::FsDirectoryPathDesc>() as u64
                } else {
                    size_of::<p::FsBufferDesc>() as u64
                },
                version: if directory.is_some() { 2 } else { 1 },
                flags: 0,
                buffer: result.as_mut_ptr() as u64,
                capacity: result.len() as u64,
            },
            directory: directory.map_or(0, |handle| handle.0),
        };
        // SAFETY: the out buffer is exclusive, resident and sized by the descriptor.
        match status(unsafe { p::fs_getcwd(&d as *const _ as u64) }) {
            Ok(bytes) => {
                result.truncate_bytes(bytes as usize);
                return Ok(result);
            }
            Err(-34) => extent = extent.checked_mul(2).ok_or(-75)?,
            Err(error) => return Err(error),
        }
    }
}

#[allow(dead_code)]
pub(super) fn read_link(handle: &Handle) -> Result<crate::buffer::Buffer<u8>> {
    let mut result = crate::buffer::Buffer::new();
    let mut extent = 256;
    loop {
        result.reserve(extent)?;
        while result.len() < extent {
            result.push(0);
        }
        match status(p::fs_read_link(handle.0, &mut result)) {
            Ok(bytes) => {
                result.truncate_bytes(bytes as usize);
                return Ok(result);
            }
            Err(-34) => extent = extent.checked_mul(2).ok_or(-75)?,
            Err(error) => return Err(error),
        }
    }
}

#[allow(dead_code)]
pub(super) fn symlink(target: &[u8], link: &[u8]) -> Result<()> {
    let d = p::FsSymlinkDesc {
        size: size_of::<p::FsSymlinkDesc>() as u64,
        version: 1,
        flags: 0,
        target: target.as_ptr() as u64,
        target_bytes: target.len() as u64,
        path: link.as_ptr() as u64,
        path_bytes: link.len() as u64,
    };
    // SAFETY: descriptor and immutable counted paths remain readable.
    status(unsafe { p::fs_symlink(&d as *const _ as u64) }).map(drop)
}

#[allow(dead_code)]
pub(crate) fn write(file: &Handle, mut offset: usize, mut data: &[u8]) -> Result<()> {
    while !data.is_empty() {
        let d = p::FsIoDesc {
            size: size_of::<p::FsIoDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            buffer: data.as_ptr() as u64,
            bytes: data.len() as u64,
            offset: offset as u64,
        };
        // SAFETY: the descriptor and its immutable input are resident and disjoint.
        let count = status(unsafe { p::fs_write(&d as *const _ as u64) })? as usize;
        if count == 0 || count > data.len() {
            return Err(-5);
        }
        data = &data[count..];
        offset = offset.checked_add(count).ok_or(-75)?;
    }
    Ok(())
}

#[allow(dead_code)]
pub(crate) fn remove_expected(path: &[u8], directory: bool, expected: (u64, u64)) -> Result<()> {
    let d = p::FsRemoveExpectedDesc {
        size: size_of::<p::FsRemoveExpectedDesc>() as u64,
        version: 2,
        flags: if directory { p::FS_REMOVE_DIRECTORY } else { 0 },
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        expected_instance: expected.0,
        expected_inode: expected.1,
    };
    // SAFETY: immutable descriptor and counted path are resident through remove.
    status(unsafe { p::fs_remove(&d as *const _ as u64) }).map(drop)
}
