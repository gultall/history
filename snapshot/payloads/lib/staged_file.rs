//! Same-directory temporary files for atomic publication by editors.
use crate::{desktop::*, storage::Buffer};
use core::fmt::{self, Write};
use gultall_syscall as p;

struct Name(Buffer<u8>);

impl Write for Name {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.append(text.as_bytes()).map_err(|_| fmt::Error)
    }
}

pub(crate) struct Staged {
    pub(crate) path: Buffer<u8>,
    pub(crate) file: Handle,
    pending: bool,
}

impl Staged {
    pub(crate) fn published(mut self) {
        self.pending = false;
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.pending {
            remove_created(&self.file, &self.path);
        }
    }
}

pub(crate) fn remove_created(file: &Handle, path: &[u8]) {
    let mut desc = p::FsRemoveHandleDesc {
        size: size_of::<p::FsRemoveHandleDesc>() as u64,
        version: 3,
        flags: 0,
        path: 0,
        path_bytes: 0,
        handle: file.0,
    };
    // SAFETY: the descriptor and pinned handle are live. Native files
    // can be removed through their original parent and entry.
    if unsafe { p::fs_remove(&desc as *const _ as u64) } == -95 {
        desc.path = path.as_ptr() as u64;
        desc.path_bytes = path.len() as u64;
        // SAFETY: the pathname is also live for the conditional removal.
        unsafe { p::fs_remove(&desc as *const _ as u64) };
    }
}

pub(crate) fn stage(directory: &[u8]) -> Result<Staged> {
    let tick = p::monotonic_time();
    for nonce in 0..=usize::MAX {
        let mut name = Name(Buffer::new());
        name.0.append(directory)?;
        if !directory.ends_with(b"/") {
            name.0.append(b"/")?;
        }
        write!(name, ".gultall-save-{tick:x}-{nonce:x}").map_err(|_| -12)?;
        let policy = [11u8, 0, 0, 0]; // Owner read/write/metadata while staging.
        let desc = p::FsOpenAclDesc {
            base: p::FsOpenDesc {
                size: size_of::<p::FsOpenAclDesc>() as u64,
                version: 3,
                flags: p::FS_CREATE | p::FS_STAGE,
                path: name.0.as_ptr() as u64,
                path_bytes: name.0.len() as u64,
                rights: p::FS_WRITE | p::FS_METADATA,
            },
            authority: 0,
            policy: policy.as_ptr() as u64,
            policy_bytes: policy.len() as u64,
        };
        // SAFETY: the descriptor, temporary name and policy are resident.
        match Handle::new(unsafe { p::fs_open_acl(&desc) }) {
            Ok(file) => {
                return Ok(Staged {
                    path: name.0,
                    file,
                    pending: true,
                });
            }
            Err(-17) => {}
            Err(error) => return Err(error),
        }
    }
    Err(-75)
}

pub(crate) fn parent(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(0) => b"/",
        Some(end) => &path[..end],
        None => b".",
    }
}
