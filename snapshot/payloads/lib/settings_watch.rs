//! Track file contents and path replacements without reading file data.
use crate::{Settings, desktop::Handle, native_fs as fs};
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use gultall_syscall as p;

static PROFILE: AtomicU8 = AtomicU8::new(0);
const USE_REVISIONS: u8 = 1;
const LEGACY_POLL: u8 = 2;

fn legacy_poll() -> bool {
    let profile = PROFILE.load(Relaxed);
    if profile != 0 {
        return profile == LEGACY_POLL;
    }
    let legacy = match fs::open(b"/sys/m44c-power-profile", 0, p::FS_READ, None) {
        Ok(file) => {
            let mut bytes = [0; 256];
            let Ok(count) = fs::read(&file, 0, &mut bytes) else {
                return false;
            };
            let Ok(report) = Settings::from_jsonc(&bytes[..count]) else {
                return false;
            };
            report.boolean("desktop_settings_cache") == Ok(Some(false))
        }
        Err(-2) => false,
        Err(_) => return false,
    };
    PROFILE.store(if legacy { LEGACY_POLL } else { USE_REVISIONS }, Relaxed);
    legacy
}

enum File {
    Missing,
    Native {
        _handle: Handle,
        revision: p::FsContentRevision,
    },
    Untracked,
}

impl File {
    fn sample(path: &[u8]) -> Result<Self, i64> {
        if path.is_empty() {
            return Ok(Self::Missing);
        }
        let handle = match fs::open(path, p::FS_REGULAR, p::FS_METADATA, None) {
            Ok(handle) => handle,
            Err(-2) => return Ok(Self::Missing),
            Err(-16) => return Err(-16),
            Err(_) => return Ok(Self::Untracked),
        };
        let mut output = core::mem::MaybeUninit::<p::FsContentRevision>::uninit();
        let descriptor = p::FsMetadataDesc {
            size: size_of::<p::FsMetadataDesc>() as u64,
            version: 6,
            flags: 0,
            handle: handle.0,
            output: output.as_mut_ptr() as u64,
        };
        // SAFETY: the descriptor and exclusive result remain resident through stat.
        match unsafe { p::fs_stat(&descriptor as *const _ as u64) } {
            0 => Ok(Self::Native {
                _handle: handle,
                // SAFETY: success initialized the full revision record.
                revision: unsafe { output.assume_init() },
            }),
            -16 => Err(-16),
            _ => Ok(Self::Untracked),
        }
    }

    fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            // The old handle pins the original inode through comparison.
            (Self::Native { revision: a, .. }, Self::Native { revision: b, .. }) => a == b,
            (Self::Missing, Self::Missing) => true,
            _ => false,
        }
    }
}

/// Watch a fixed list of settings paths. Pass an empty path for an unused
/// slot. An inaccessible path or backend without revisions gets a fresh load
/// at the caller's polling cadence. Busy native files defer the whole sample.
pub struct FileChanges<const N: usize> {
    files: Option<[File; N]>,
}

impl<const N: usize> FileChanges<N> {
    pub const fn new() -> Self {
        Self { files: None }
    }

    /// Sample before loading to ensure an edit concurrent with loading is
    /// visible at the next check. On a failed load, call `retry` as needed.
    pub fn changed(&mut self, paths: [&[u8]; N]) -> Result<bool, i64> {
        if legacy_poll() {
            return Ok(true);
        }
        let mut next = core::array::from_fn(|_| File::Missing);
        for (file, path) in next.iter_mut().zip(paths) {
            *file = File::sample(path)?;
        }
        let changed = self.files.as_ref().is_none_or(|previous| {
            previous
                .iter()
                .zip(&next)
                .any(|(old, new)| !old.same_as(new))
        });
        if changed {
            self.files = Some(next);
        }
        Ok(changed)
    }

    pub fn retry(&mut self) {
        self.files = None;
    }
}

impl<const N: usize> Default for FileChanges<N> {
    fn default() -> Self {
        Self::new()
    }
}
