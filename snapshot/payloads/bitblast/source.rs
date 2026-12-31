use crate::desktop::{Handle, Mapping, Result, status};
use gultall_syscall as p;

use super::sha256::Sha256;

pub(super) const ROOT: &[u8] = b"/gultall.install";
pub(super) const DATA: &[u8] = b"/usr/lib/bitblast/data.tar";
pub(super) const ESP: &[u8] = b"/usr/lib/bitblast/esp.img";
const SUMS: &[u8] = b"/usr/lib/bitblast/SHA256SUMS";
const ARTIFACTS: [&[u8]; 3] = [ROOT, DATA, ESP];

pub(super) fn open(path: &[u8], rights: u64, flags: u64) -> Result<Handle> {
    let descriptor = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights,
    };
    // SAFETY: the descriptor and counted path remain readable through open.
    Handle::new(unsafe { p::fs_open(&descriptor as *const _ as u64) })
}

struct OpenFile {
    handle: Handle,
    pub bytes: u64,
}

impl OpenFile {
    fn open(path: &[u8]) -> Result<Self> {
        let handle = open(path, p::FS_READ | p::FS_METADATA, 0)?;
        let mut meta = p::FsMetadata {
            instance: 0,
            inode: 0,
            kind: 0,
            bytes: 0,
        };
        let d = p::FsMetadataDesc {
            size: 40,
            version: 1,
            flags: 0,
            handle: handle.0,
            output: &mut meta as *mut _ as u64,
        };
        // SAFETY: private resident result and live file handle.
        status(unsafe { p::fs_stat(&d as *const _ as u64) })?;
        if meta.kind != p::FS_FILE_KIND {
            return Err(-74);
        }
        Ok(Self {
            handle,
            bytes: meta.bytes,
        })
    }

    fn read(&self, mut offset: u64, mut output: &mut [u8]) -> Result<()> {
        if offset
            .checked_add(output.len() as u64)
            .is_none_or(|end| end > self.bytes)
        {
            return Err(-74);
        }
        while !output.is_empty() {
            let descriptor = p::FsIoDesc {
                size: 56,
                version: 1,
                flags: 0,
                handle: self.handle.0,
                buffer: output.as_mut_ptr() as u64,
                bytes: output.len() as u64,
                offset,
            };
            // SAFETY: descriptor and exclusive resident output outlive the read.
            let n = status(unsafe { p::fs_read(&descriptor as *const _ as u64) })? as usize;
            if n == 0 || n > output.len() {
                return Err(-74);
            }
            offset += n as u64;
            output = &mut output[n..];
        }
        Ok(())
    }
}

/// Owns the exact bytes hashed before use. The backing memory never leaves
/// Bitblast, and the only writable borrow ends before the snapshot is returned.
pub(super) struct File {
    contents: Mapping,
    pub bytes: u64,
}

impl File {
    fn snapshot(
        path: &[u8],
        digest: &[u8; 64],
        pulse: &mut impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let file = OpenFile::open(path)?;
        let bytes = usize::try_from(file.bytes).map_err(|_| -75)?;
        if bytes == 0 {
            return Err(-74);
        }
        let contents = Mapping::new(bytes)?;
        // SAFETY: the new private mapping covers bytes and is exclusively
        // borrowed here. It stays owned by the snapshot after this copy.
        let output = unsafe { core::slice::from_raw_parts_mut(contents.ptr.as_ptr(), bytes) };
        let mut hash = Sha256::new();
        let mut at = 0;
        for chunk in output.chunks_mut(64 * 1024) {
            file.read(at, chunk)?;
            hash.update(chunk);
            at += chunk.len() as u64;
            pulse()?;
        }
        let hex = b"0123456789abcdef";
        if hash
            .finish()
            .into_iter()
            .zip(digest.as_chunks::<2>().0)
            .any(|(byte, pair)| *pair != [hex[usize::from(byte >> 4)], hex[usize::from(byte & 15)]])
        {
            return Err(-74);
        }
        Ok(Self {
            contents,
            bytes: file.bytes,
        })
    }

    pub(super) fn read(&self, offset: u64, output: &mut [u8]) -> Result<()> {
        let offset = usize::try_from(offset).map_err(|_| -74)?;
        let end = offset.checked_add(output.len()).ok_or(-74)?;
        if end as u64 > self.bytes {
            return Err(-74);
        }
        // SAFETY: the snapshot owns bytes initialized by snapshot(), and no
        // code can take a writable borrow of its mapping after construction.
        let contents =
            unsafe { core::slice::from_raw_parts(self.contents.ptr.as_ptr(), self.bytes as usize) };
        output.copy_from_slice(&contents[offset..end]);
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Manifest {
    digests: [[u8; 64]; 3],
}

impl Manifest {
    pub(super) fn read() -> Result<Self> {
        let manifest = OpenFile::open(SUMS)?;
        let mut sums = [0; 384];
        let sums = sums
            .get_mut(..usize::try_from(manifest.bytes).map_err(|_| -74)?)
            .ok_or(-74)?;
        manifest.read(0, sums)?;
        let mut digests = [[0; 64]; 3];
        for (path, digest) in ARTIFACTS.into_iter().zip(&mut digests) {
            let mut matching = sums
                .split(|&byte| byte == b'\n')
                .filter(|line| line.get(64..66) == Some(b"  ") && line.get(66..) == Some(path));
            digest.copy_from_slice(&matching.next().ok_or(-74)?[..64]);
            if matching.next().is_some() {
                return Err(-74);
            }
        }
        Ok(Self { digests })
    }
}

pub(super) struct Release {
    pub root: File,
    pub data: File,
    pub esp: File,
}

impl Release {
    pub(super) fn snapshot(
        manifest: &Manifest,
        pulse: &mut impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let [root, data, esp] = &manifest.digests;
        Ok(Self {
            root: File::snapshot(ROOT, root, pulse)?,
            data: File::snapshot(DATA, data, pulse)?,
            esp: File::snapshot(ESP, esp, pulse)?,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    pub path: &'a [u8],
    pub link: &'a [u8],
    pub kind: u64,
    pub mode: u64,
    pub offset: u64,
    pub bytes: u64,
}

fn octal(field: &[u8]) -> Result<u64> {
    let mut value = 0u64;
    for &byte in field
        .iter()
        .skip_while(|&&byte| byte == b' ')
        .take_while(|&&byte| !matches!(byte, 0 | b' '))
    {
        if !matches!(byte, b'0'..=b'7') {
            return Err(-74);
        }
        value = value
            .checked_mul(8)
            .and_then(|n| n.checked_add(u64::from(byte - b'0')))
            .ok_or(-75)?;
    }
    Ok(value)
}

fn field(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len())]
}

pub(super) fn archive(file: &File, mut entry: impl FnMut(Entry<'_>) -> Result<()>) -> Result<()> {
    let mut block = [0; 512];
    let mut path = [0; 256];
    let mut previous = [0; 256];
    let mut previous_len = 0;
    let mut parents = [0; 128];
    let mut depth = 0;
    let mut at = 0u64;
    let mut empty = 0;
    while at < file.bytes {
        file.read(at, &mut block)?;
        at += 512;
        if block.iter().all(|&byte| byte == 0) {
            empty += 1;
            continue;
        }
        let checksum: u64 = block[..148]
            .iter()
            .chain(&block[156..])
            .map(|&n| u64::from(n))
            .sum();
        if empty != 0
            || &block[257..265] != b"ustar\x0000"
            || octal(&block[148..156])? != checksum + 8 * u64::from(b' ')
        {
            return Err(-74);
        }
        let kind = match block[156] {
            b'5' => p::INSTALL_MKDIR,
            b'0' | 0 => p::INSTALL_CREATE,
            b'2' => p::INSTALL_SYMLINK,
            _ => return Err(-74),
        };
        let name = field(&block[..100]);
        let name = if kind == p::INSTALL_MKDIR {
            name.strip_suffix(b"/").unwrap_or(name)
        } else {
            name
        };
        let prefix = field(&block[345..500]);
        let prefix_len = if prefix.is_empty() {
            0
        } else {
            path[..prefix.len()].copy_from_slice(prefix);
            path[prefix.len()] = b'/';
            prefix.len() + 1
        };
        path[prefix_len..prefix_len + name.len()].copy_from_slice(name);
        let name = &path[..prefix_len + name.len()];
        let components = |&byte: &u8| byte == b'/';
        if name
            .split(components)
            .any(|part| part.is_empty() || part == b"." || part == b"..")
            || (previous_len != 0
                && name
                    .split(components)
                    .cmp(previous[..previous_len].split(components))
                    .is_le())
        {
            return Err(-74);
        }
        while depth != 0 {
            let end = parents[depth - 1];
            if name.get(..end) == Some(&previous[..end]) && name.get(end) == Some(&b'/') {
                break;
            }
            depth -= 1;
        }
        if name.iter().rposition(|&byte| byte == b'/') != depth.checked_sub(1).map(|i| parents[i]) {
            return Err(-74);
        }
        if kind == p::INSTALL_MKDIR {
            *parents.get_mut(depth).ok_or(-74)? = name.len();
            depth += 1;
        }
        previous_len = name.len();
        previous[..previous_len].copy_from_slice(name);
        let mode = octal(&block[100..108])?;
        let bytes = octal(&block[124..136])?;
        let link = field(&block[157..257]);
        let end = at
            .checked_add(bytes.checked_next_multiple_of(512).ok_or(-75)?)
            .ok_or(-75)?;
        if end > file.bytes
            || mode > 0o777
            || (kind != p::INSTALL_CREATE && bytes != 0)
            || (kind == p::INSTALL_SYMLINK && (link.is_empty() || mode != 0o777))
        {
            return Err(-74);
        }
        entry(Entry {
            path: name,
            link,
            kind,
            mode,
            offset: at,
            bytes,
        })?;
        at = end;
    }
    if empty < 2 || previous_len == 0 {
        return Err(-74);
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
pub(super) struct Inventory {
    pub blocks: u64,
    pub inodes: u64,
}

impl Inventory {
    pub(super) fn scan(file: &File, pulse: &mut impl FnMut() -> Result<()>) -> Result<Self> {
        let mut count = Self::default();
        archive(file, |entry| {
            let payload = match entry.kind {
                p::INSTALL_MKDIR => 1,
                p::INSTALL_SYMLINK => u64::from(entry.link.len() >= 60),
                _ => entry.bytes.div_ceil(4096),
            };
            // One additional block per entry bounds directory spill in the
            // fresh filesystem. Large contiguous files can cross group
            // boundaries and need extent-tree blocks as well.
            count.blocks = count
                .blocks
                .checked_add(1 + payload + payload / 16384)
                .ok_or(-75)?;
            count.inodes = count.inodes.checked_add(1).ok_or(-75)?;
            pulse()
        })?;
        Ok(count)
    }
}
