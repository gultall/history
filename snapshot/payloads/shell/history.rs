//! Bounded interactive recall and a per-home native filesystem record store.
use super::{
    Buffer, Handle, Result, copy, directory::Entries, extend, open, push, report, reserve, status,
};
use core::ops::Range;
use gultall_syscall as p;

const RETAIN: usize = 128;
const LOCAL_BYTES: usize = 512 * 1024;
const RECORD_BYTES: usize = 16 * 1024;
const DIRECTORY: &[u8] = b"/.gultall-history-v1";

pub(super) struct History {
    bytes: Buffer<u8>,
    items: Buffer<Range<usize>>,
    pub draft: Option<(usize, usize, Buffer<u8>)>,
    store: Option<Store>,
    warned: bool,
}

impl History {
    pub fn new() -> Self {
        Self {
            bytes: Buffer::new(),
            items: Buffer::new(),
            draft: None,
            store: None,
            warned: false,
        }
    }

    pub(super) fn load(home: Option<&[u8]>) -> Self {
        let mut history = Self::new();
        if let Some(home) = home {
            match Store::open(home) {
                Ok(store) => {
                    if let Err(code) = store.load(&mut history) {
                        history.warn(code);
                    }
                    history.store = Some(store);
                }
                Err(-2) => (),
                Err(code) => history.warn(code),
            }
        }
        history
    }

    pub(super) fn persist(&mut self, line: &[u8]) {
        if !line.trim_ascii().is_empty()
            && line.len() <= RECORD_BYTES
            && safe_text(line)
            && let Some(store) = &self.store
            && let Err(code) = store.record(line)
        {
            self.warn(code);
        }
    }

    fn warn(&mut self, code: i64) {
        if !self.warned {
            self.warned = true;
            report(
                b"shell",
                b"persistent history (session recall remains available)",
                code,
            );
        }
    }

    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    pub fn remember(&mut self, line: &[u8]) -> Result<()> {
        self.draft = None;
        if line.trim_ascii().is_empty() || line.len() > LOCAL_BYTES {
            return Ok(());
        }
        let mut evict = 0;
        let mut offset = 0;
        while self.items.len() - evict >= RETAIN
            || self.bytes.len() - offset + line.len() > LOCAL_BYTES
        {
            offset = self.items[evict].end;
            evict += 1;
        }
        // Fund the new entry before changing the retained window.
        reserve(&mut self.items, usize::from(evict == 0))?;
        reserve(&mut self.bytes, line.len().saturating_sub(offset))?;
        if evict != 0 {
            let remaining = self.bytes.len() - offset;
            self.bytes.copy_within(offset.., 0);
            self.bytes.truncate_bytes(remaining);
            self.items.rotate_left(evict);
            for _ in 0..evict {
                self.items.pop();
            }
            for item in self.items.iter_mut() {
                item.start -= offset;
                item.end -= offset;
            }
        }
        let start = self.bytes.len();
        extend(&mut self.bytes, line)?;
        self.items.push(start..self.bytes.len());
        Ok(())
    }

    pub fn recall(
        &mut self,
        older: bool,
        line: &[u8],
        cursor: usize,
    ) -> Result<Option<(Buffer<u8>, usize)>> {
        let count = self.items.len();
        let target = match (older, self.draft.as_ref()) {
            (_, _) if count == 0 => return Ok(None),
            (false, None) | (true, Some((0, ..))) => return Ok(None),
            (true, None) => count - 1,
            (true, Some((index, ..))) => index - 1,
            (false, Some((index, ..))) => index + 1,
        };
        if target == count {
            return Ok(self.draft.take().map(|(_, cursor, draft)| (draft, cursor)));
        }
        let next = copy(&self.bytes[self.items[target].clone()])?;
        if let Some((index, ..)) = &mut self.draft {
            *index = target;
        } else {
            self.draft = Some((target, cursor, copy(line)?));
        }
        let cursor = next.len();
        Ok(Some((next, cursor)))
    }

    pub fn entry(&self, index: usize) -> &[u8] {
        &self.bytes[self.items[index].clone()]
    }

    pub fn search(&self, query: &[u8], before: usize) -> Option<usize> {
        (0..before).rev().find(|&index| {
            query.is_empty()
                || self
                    .entry(index)
                    .windows(query.len())
                    .any(|part| part == query)
        })
    }
}

struct Store {
    path: Buffer<u8>,
}

impl Store {
    fn open(home: &[u8]) -> Result<Self> {
        let components = home.strip_prefix(b"/").ok_or(-22)?;
        if components
            .split(|&byte| byte == b'/')
            .any(|part| matches!(part, b"" | b"." | b"..") || part.contains(&0))
        {
            return Err(-22);
        }
        // The selected home must already exist. In recovery its mount can be absent.
        let mut path = copy(home)?;
        extend(&mut path, DIRECTORY)?;
        match open_directory(&path) {
            Err(-2) => {
                let call = path_call(&path);
                // SAFETY: immutable descriptor and counted path stay live.
                match unsafe { p::fs_mkdir(&call as *const _ as u64) } {
                    0 | -17 => open_directory(&path)?,
                    code => return Err(code),
                }
            }
            other => other?,
        };
        Ok(Self { path })
    }

    fn scan(&self, mut visit: impl FnMut(u64, u64) -> Result<()>) -> Result<()> {
        let directory = open_directory(&self.path)?;
        let mut entries = Entries::new();
        while let Some((name, kind)) = entries.next(&directory)? {
            if let Some(id) = parse_id(name) {
                visit(id, kind)?;
            }
        }
        Ok(())
    }

    fn ids(&self) -> Result<Buffer<u64>> {
        let mut ids = Buffer::new();
        self.scan(|id, kind| {
            if kind == p::FS_FILE_KIND {
                push(&mut ids, id)?;
            }
            Ok(())
        })?;
        ids.sort_unstable();
        Ok(ids)
    }

    fn load(&self, history: &mut History) -> Result<()> {
        let ids = self.ids()?;
        let oldest = ids
            .last()
            .copied()
            .unwrap_or(0)
            .saturating_sub(RETAIN as u64 - 1);
        for &id in ids.iter().skip_while(|&&id| id < oldest) {
            // An old entry can disappear while another session trims the window.
            match self.read(id) {
                Ok(Some(line)) => history.remember(&line)?,
                Ok(None) | Err(-2) => (),
                Err(code) => return Err(code),
            }
        }
        Ok(())
    }

    fn record(&self, line: &[u8]) -> Result<()> {
        let length = (line.len() as u32).to_le_bytes();
        let mut record = copy(&length)?;
        extend(&mut record, line)?;
        let mut latest = 0;
        let file = loop {
            // Every entry occupies its name. After a racing create, keep the
            // rejected ID as a floor even if enumeration misses that entry.
            self.scan(|id, _| {
                latest = latest.max(id);
                Ok(())
            })?;
            let id = latest.checked_add(1).ok_or(-75)?;
            let path = self.entry_path(id)?;
            match open(&path, p::FS_CREATE, p::FS_WRITE) {
                Ok(file) => break file,
                Err(-17) => latest = id,
                Err(code) => return Err(code),
            }
        };
        // A competing session may observe the allocated name before publication.
        // Accept a record on read only once its entire counted data is present.
        let result = transfer(&file, &mut record, true);
        drop(file);
        let trimmed = self.trim();
        result.and(trimmed)
    }

    fn trim(&self) -> Result<()> {
        // Rescan after creation, including when a stale session claimed a name
        // that had already aged out. Unlink only names outside the newest window.
        let ids = self.ids()?;
        let latest = ids.last().copied().unwrap_or(0);
        let oldest = latest.saturating_sub(RETAIN as u64 - 1);
        for &id in ids.iter().take_while(|&&id| id < oldest) {
            let path = self.entry_path(id)?;
            let call = path_call(&path);
            // SAFETY: immutable descriptor and counted path stay live.
            match unsafe { p::fs_remove(&call as *const _ as u64) } {
                0 | -2 => (),
                code => return Err(code),
            }
        }
        Ok(())
    }

    fn read(&self, id: u64) -> Result<Option<Buffer<u8>>> {
        let path = self.entry_path(id)?;
        let name = open(&path, p::FS_NOFOLLOW, p::FS_METADATA)?;
        let target = metadata(&name)?;
        if length(&target).is_none() {
            return Ok(None);
        }
        let file = open(&path, 0, p::FS_READ | p::FS_METADATA)?;
        let actual = metadata(&file)?;
        let Some(size) = length(&actual) else {
            return Ok(None);
        };
        if (actual.instance, actual.inode) != (target.instance, target.inode) {
            return Ok(None);
        }
        let mut record = Buffer::new();
        reserve(&mut record, size)?;
        for _ in 0..size {
            record.push(0);
        }
        if !transfer(&file, &mut record, false)? || !valid_record(&record) {
            return Ok(None);
        }
        record.copy_within(4.., 0);
        record.truncate_bytes(size - 4);
        Ok(Some(record))
    }

    fn entry_path(&self, id: u64) -> Result<Buffer<u8>> {
        let mut path = copy(&self.path)?;
        push(&mut path, b'/')?;
        extend(&mut path, &format_id(id))?;
        Ok(path)
    }
}

fn open_directory(path: &[u8]) -> Result<Handle> {
    open(
        path,
        p::FS_DIRECTORY | p::FS_NOFOLLOW,
        p::FS_ENUMERATE | p::FS_METADATA,
    )
}

fn format_id(mut id: u64) -> [u8; 16] {
    let mut bytes = [0; 16];
    for byte in bytes.iter_mut().rev() {
        *byte = b"0123456789abcdef"[(id & 15) as usize];
        id >>= 4;
    }
    bytes
}

fn parse_id(name: &[u8]) -> Option<u64> {
    if name.len() != 16 {
        return None;
    }
    let mut id = 0;
    for &byte in name {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => return None,
        };
        id = (id << 4) | u64::from(digit);
    }
    (id != 0).then_some(id)
}

fn path_call(path: &[u8]) -> p::FsPathDesc {
    p::FsPathDesc {
        size: 40,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    }
}

fn metadata(file: &Handle) -> Result<p::FsMetadata> {
    let mut metadata = p::FsMetadata {
        instance: 0,
        inode: 0,
        kind: 0,
        bytes: 0,
    };
    let call = p::FsMetadataDesc {
        size: 40,
        version: 1,
        flags: 0,
        handle: file.0,
        output: &mut metadata as *mut _ as u64,
    };
    // SAFETY: descriptor and unique writable output remain live.
    status(unsafe { p::fs_stat(&call as *const _ as u64) })?;
    Ok(metadata)
}

fn length(metadata: &p::FsMetadata) -> Option<usize> {
    (metadata.kind == p::FS_FILE_KIND && (5..=RECORD_BYTES as u64 + 4).contains(&metadata.bytes))
        .then_some(metadata.bytes as usize)
}

fn safe_text(line: &[u8]) -> bool {
    line.iter()
        .all(|b| (b' '..=b'~').contains(b) || *b == b'\n')
}

fn valid_record(record: &[u8]) -> bool {
    let Some((header, line)) = record.split_first_chunk::<4>() else {
        return false;
    };
    (1..=RECORD_BYTES).contains(&line.len())
        && u32::from_le_bytes(*header) as usize == line.len()
        && !line.trim_ascii().is_empty()
        && safe_text(line)
}

// EOF before completion denotes a record that has not been published in full.
fn transfer(file: &Handle, bytes: &mut [u8], writing: bool) -> Result<bool> {
    let mut done = 0;
    while done < bytes.len() {
        let call = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: file.0,
            buffer: bytes[done..].as_mut_ptr() as u64,
            bytes: (bytes.len() - done) as u64,
            offset: done as u64,
        };
        // SAFETY: descriptor and the private writable buffer stay live.
        let count = status(unsafe {
            if writing {
                p::fs_write(&call as *const _ as u64)
            } else {
                p::fs_read(&call as *const _ as u64)
            }
        })? as usize;
        if count == 0 {
            return if writing { Err(-5) } else { Ok(false) };
        }
        if count > bytes.len() - done {
            return Err(-5);
        }
        done += count;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_bounds_counts_and_preserves_entries_on_failed_growth() {
        let mut history = History::new();
        for id in 1..=RETAIN as u64 + 1 {
            history.remember(&format_id(id)).unwrap();
        }
        assert_eq!(history.len(), RETAIN);
        assert_eq!(history.entry(0), format_id(2));
        assert_eq!(history.entry(RETAIN - 1), format_id(RETAIN as u64 + 1));

        let large = std::vec![b'x'; LOCAL_BYTES];
        assert_eq!(
            super::super::growth_budget(0, || history.remember(&large)),
            Err(-12)
        );
        assert_eq!(history.len(), RETAIN);
        assert_eq!(history.entry(0), format_id(2));
        history.remember(&large).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history.entry(0), large);
        history.remember(b"echo latest").unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history.entry(0), b"echo latest");
    }

    #[test]
    fn incomplete_and_unsafe_history_records_stay_hidden() {
        assert!(valid_record(b"\x03\0\0\0a\nb"));
        assert!(!valid_record(b"\x03\0\0\0a\n"));
        assert!(!valid_record(b"\x03\0\0\0a\nbc"));
        assert!(!valid_record(b"\x03\0\0\0\x1b[A"));
        assert!(!valid_record(b"\x02\0\0\0 \n"));
        assert_eq!(parse_id(&format_id(u64::MAX)), Some(u64::MAX));
        assert_eq!(parse_id(&format_id(0)), None);
        assert_eq!(parse_id(b"000000000000000g"), None);
    }
}
