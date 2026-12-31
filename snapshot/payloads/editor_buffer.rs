//! Fallibly grown UTF-8 gap buffer. Only the Editor event loop owns this
//! mapping. Positions count logical bytes, and the gap is at a scalar boundary.
use crate::desktop::{Handle, Mapping, Result, status};
use crate::storage::Buffer as Storage;
use core::ops::Range;
use gultall_syscall as p;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

// Limit a VFS transfer so the desktop heartbeat remains serviceable during
// large opens and saves. Positional I/O can also report a shorter prefix.
const TRANSFER_BYTES: usize = 64 * 1024;

// Bound retained bookkeeping and removed data per document. An oversized
// replacement can retain its own inverse after retiring the older records.
const HISTORY_ENTRIES: usize = 256;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Position {
    pub caret: usize,
    pub mark: Option<usize>,
    pub row: usize,
}

struct Edit {
    start: usize,
    inserted: usize,
    removed: Storage<u8>,
    position: Position,
    before: u64,
}

/// Inverse edits and save checkpoint for one document, owned by its event loop.
/// Each successful edit creates one revision. Save keeps the history and marks
/// the current revision clean. Reset the history when replacing the document.
pub(crate) struct History {
    edits: Storage<Edit>,
    mapped: usize,
    next: u64,
    current: u64,
    saved: u64,
}

impl History {
    pub const fn new() -> Self {
        Self {
            edits: Storage::new(),
            mapped: 0,
            next: 0,
            current: 0,
            saved: 0,
        }
    }

    pub fn modified(&self) -> bool {
        self.current != self.saved
    }

    pub fn saved(&mut self) {
        self.saved = self.current;
    }

    /// Fund the complete inverse before changing either the document or its
    /// retained history. On failure the caller keeps the previous selection.
    pub fn replace(
        &mut self,
        doc: &mut Buffer,
        position: Position,
        range: Range<usize>,
        text: &str,
    ) -> Result<()> {
        let next = self.next.checked_add(1).ok_or(-75)?;
        let mut removed = Storage::new();
        removed.reserve(range.len())?;
        for part in doc.range(range.start, range.end) {
            removed.append(part)?;
        }
        let edits = &mut self.edits;
        edits.reserve((edits.len() + 1).min(HISTORY_ENTRIES))?;
        doc.replace(range.start, range.end, text)?;
        let bytes = removed.mapped_bytes();
        while edits.len() == HISTORY_ENTRIES || self.mapped > HISTORY_BYTES.saturating_sub(bytes) {
            edits.rotate_left(1);
            self.mapped -= edits.pop().unwrap().removed.mapped_bytes();
        }
        if bytes > HISTORY_BYTES {
            // Insertion-only edits have zero removed bytes. Retire those too
            // when this inverse needs the oversized-entry allowance.
            edits.clear();
        }
        edits.push(Edit {
            start: range.start,
            inserted: text.len(),
            removed,
            position,
            before: self.current,
        });
        self.mapped += bytes;
        self.current = next;
        self.next = next;
        Ok(())
    }

    /// Restore the previous contents and selection. The gap has never shrunk
    /// since the original edit, so the inverse fits in existing capacity.
    pub fn undo(&mut self, doc: &mut Buffer) -> Option<(usize, Position)> {
        let edit = self.edits.pop()?;
        let text = core::str::from_utf8(&edit.removed).expect("original document bytes are UTF-8");
        doc.replace(edit.start, edit.start + edit.inserted, text)
            .expect("inverse fits in the existing document mapping");
        doc.move_to(edit.position.caret);
        self.current = edit.before;
        self.mapped -= edit.removed.mapped_bytes();
        Some((edit.start, edit.position))
    }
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
    // SAFETY: initialized descriptor and path stay resident until return.
    Handle::new(unsafe { p::fs_open(&d as *const _ as u64) })
}

fn io(file: &Handle, ptr: *const u8, size: usize, offset: usize) -> p::FsIoDesc {
    p::FsIoDesc {
        size: size_of::<p::FsIoDesc>() as u64,
        version: 1,
        flags: 0,
        handle: file.0,
        buffer: ptr as u64,
        bytes: size as u64,
        offset: offset as u64,
    }
}

pub(crate) struct Buffer {
    storage: Mapping,
    pub(crate) caret: usize,
    right: usize,
    pub(crate) lines: usize,
}

impl Buffer {
    pub(crate) fn new() -> Result<Self> {
        let storage = Mapping::new(4096)?;
        Ok(Self {
            right: storage.size,
            storage,
            caret: 0,
            lines: 1,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.caret + self.storage.size - self.right
    }

    pub(crate) fn parts(&self) -> (&[u8], &[u8]) {
        // SAFETY: only the prefix and suffix contain document bytes. The
        // mapping stays live and immutable throughout their shared borrows.
        unsafe {
            let ptr = self.storage.ptr.as_ptr();
            (
                core::slice::from_raw_parts(ptr, self.caret),
                core::slice::from_raw_parts(ptr.add(self.right), self.storage.size - self.right),
            )
        }
    }

    fn reserve(&mut self, requested: usize) -> Result<()> {
        if requested <= self.right - self.caret {
            return Ok(());
        }
        let wanted = self.len().checked_add(requested).ok_or(-75)?;
        let next = Mapping::new(wanted.max(self.storage.size.saturating_mul(2)))
            .or_else(|_| Mapping::new(wanted))?;
        let (left, right) = self.parts();
        let end = next.size - right.len();
        // SAFETY: disjoint live mappings, sized for both occupied ranges.
        unsafe {
            next.ptr
                .as_ptr()
                .copy_from_nonoverlapping(left.as_ptr(), left.len());
            next.ptr
                .as_ptr()
                .add(end)
                .copy_from_nonoverlapping(right.as_ptr(), right.len());
        }
        self.right = end;
        self.storage = next;
        Ok(())
    }

    pub(crate) fn load(path: &[u8], mut progress: impl FnMut() -> Result<()>) -> Result<Self> {
        let file = open(path, p::FS_READ | p::FS_METADATA, 0)?;
        let mut metadata = p::FsMetadata {
            instance: 0,
            inode: 0,
            kind: 0,
            bytes: 0,
        };
        let query = p::FsMetadataDesc {
            size: size_of::<p::FsMetadataDesc>() as u64,
            version: 1,
            flags: 0,
            handle: file.0,
            output: &mut metadata as *mut _ as u64,
        };
        // SAFETY: initialized, resident descriptor and exclusive output.
        status(unsafe { p::fs_stat(&query as *const _ as u64) })?;
        if metadata.kind != 1 {
            return Err(-22);
        }
        let bytes = usize::try_from(metadata.bytes).map_err(|_| -75)?;
        let storage = Mapping::new(bytes.max(1))?;
        let mut data = Self {
            right: storage.size,
            storage,
            caret: 0,
            lines: 1,
        };
        // Bound this read by the observed length even if another writer
        // appends concurrently. A concurrent truncate can produce early EOF.
        while data.caret < bytes {
            // SAFETY: the write starts and ends inside the uniquely owned gap.
            let out = unsafe { data.storage.ptr.as_ptr().add(data.caret) };
            let d = io(
                &file,
                out,
                (bytes - data.caret).min(TRANSFER_BYTES),
                data.caret,
            );
            // SAFETY: descriptor and exclusive output are live for the call.
            let count = status(unsafe { p::fs_read(&d as *const _ as u64) })? as usize;
            if count == 0 {
                break;
            }
            data.caret += count;
            progress()?;
        }
        let bytes = data.parts().0;
        core::str::from_utf8(bytes).map_err(|_| -84)?;
        data.lines = bytes.iter().filter(|&&b| b == b'\n').count() + 1;
        data.move_to(0);
        Ok(data)
    }

    pub(crate) fn byte(&self, at: usize) -> Option<u8> {
        let (left, right) = self.parts();
        if at < left.len() {
            left.get(at)
        } else {
            right.get(at - left.len())
        }
        .copied()
    }

    /// The destination is a UTF-8 scalar boundary within the document.
    pub(crate) fn move_to(&mut self, at: usize) {
        let ptr = self.storage.ptr.as_ptr();
        // SAFETY: both ranges are inside the mapping. They may overlap when
        // the span traversed is larger than the gap.
        unsafe {
            if at < self.caret {
                self.right -= self.caret - at;
                ptr.add(self.right).copy_from(ptr.add(at), self.caret - at);
            } else if at > self.caret {
                ptr.add(self.caret)
                    .copy_from(ptr.add(self.right), at - self.caret);
                self.right += at - self.caret;
            }
        }
        self.caret = at;
    }

    pub(crate) fn previous(&self, at: usize) -> usize {
        self.boundary(&mut GraphemeCursor::new(at, self.len(), true), false)
            .unwrap_or(0)
    }

    pub(crate) fn next(&self, at: usize) -> usize {
        self.boundaries(at).next().unwrap_or(self.len())
    }

    /// Retain the segmentation context during a forward visual scan, so long
    /// runs of Regional Indicators need not rescan the preceding flags.
    pub(crate) fn boundaries(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let mut cursor = GraphemeCursor::new(at, self.len(), true);
        core::iter::from_fn(move || self.boundary(&mut cursor, true))
    }

    /// An edit can join adjacent clusters across the former selection.
    pub(crate) fn snap_forward(&mut self) {
        if self.caret != 0 && self.caret != self.len() {
            self.move_to(self.next(self.previous(self.caret)));
        }
    }

    fn boundary(&self, cursor: &mut GraphemeCursor, forward: bool) -> Option<usize> {
        let (left, right) = self.parts();
        // SAFETY: loading validates UTF-8, replacement inserts only `str`,
        // and both ends of the gap always lie on scalar boundaries.
        let (left, right) = unsafe {
            (
                core::str::from_utf8_unchecked(left),
                core::str::from_utf8_unchecked(right),
            )
        };
        let split = left.len();
        let at = cursor.cur_cursor();
        let mut chunk = if at < split || (at == split && !forward) {
            (left, 0)
        } else {
            (right, split)
        };
        loop {
            let result = if forward {
                cursor.next_boundary(chunk.0, chunk.1)
            } else {
                cursor.prev_boundary(chunk.0, chunk.1)
            };
            match result {
                Ok(boundary) => return boundary,
                Err(GraphemeIncomplete::NextChunk) => chunk = (right, split),
                Err(GraphemeIncomplete::PrevChunk) => chunk = (left, 0),
                Err(GraphemeIncomplete::PreContext(end)) if end <= split => {
                    cursor.provide_context(&left[..end], 0);
                }
                Err(GraphemeIncomplete::PreContext(end)) => {
                    cursor.provide_context(&right[..end - split], split);
                }
                Err(GraphemeIncomplete::InvalidOffset) => unreachable!("document scalar boundary"),
            }
        }
    }

    fn next_scalar(&self, at: usize) -> usize {
        let mut at = (at + 1).min(self.len());
        while self.byte(at).is_some_and(continuation) {
            at += 1;
        }
        at
    }

    pub(crate) fn line_start(&self, mut at: usize) -> usize {
        while at > 0 && self.byte(at - 1) != Some(b'\n') {
            at -= 1;
        }
        at
    }

    pub(crate) fn line_end(&self, mut at: usize) -> usize {
        let start = at;
        while self.byte(at).is_some_and(|byte| byte != b'\n') {
            at += 1;
        }
        if at > start && self.byte(at) == Some(b'\n') && self.byte(at - 1) == Some(b'\r') {
            at - 1
        } else {
            at
        }
    }

    pub(crate) fn line_break(&self, at: usize) -> bool {
        self.byte(at) == Some(b'\n')
            || (self.byte(at) == Some(b'\r') && self.byte(at + 1) == Some(b'\n'))
    }

    pub(crate) fn column(&self, mut start: usize, end: usize, width: usize) -> usize {
        let mut column = 0;
        let mut boundaries = self.boundaries(start);
        while start < end {
            column = next_column(column, self.byte(start) == Some(b'\t'), width);
            start = boundaries.next().unwrap_or(end);
        }
        column
    }

    /// Return the byte position and visual column at or before the target.
    /// The viewport can begin inside a tab, so these can differ from target.
    pub(crate) fn at_column(
        &self,
        mut start: usize,
        target: usize,
        width: usize,
    ) -> (usize, usize) {
        let mut column = 0;
        let mut boundaries = self.boundaries(start);
        while column < target {
            let Some(byte) = self.byte(start).filter(|_| !self.line_break(start)) else {
                break;
            };
            let next = next_column(column, byte == b'\t', width);
            if next > target {
                break;
            }
            column = next;
            start = boundaries.next().unwrap_or(self.len());
        }
        (start, column)
    }

    pub(crate) fn nearest_column(&self, start: usize, target: usize, width: usize) -> usize {
        let (position, column) = self.at_column(start, target, width);
        if self.byte(position) == Some(b'\t')
            && target - column >= (next_column(column, true, width) - column).div_ceil(2)
        {
            self.next(position)
        } else {
            position
        }
    }

    /// Slice a valid document range into the portions before and after the gap.
    pub(crate) fn range(&self, start: usize, end: usize) -> [&[u8]; 2] {
        let (left, right) = self.parts();
        [
            &left[start.min(left.len())..end.min(left.len())],
            &right[start.saturating_sub(left.len())..end.saturating_sub(left.len())],
        ]
    }

    /// Replace a range at scalar boundaries. Allocation failure leaves the
    /// contents and caret unchanged.
    pub(crate) fn replace(&mut self, start: usize, end: usize, text: &str) -> Result<()> {
        self.reserve(text.len().saturating_sub(end - start))?;
        let removed = self
            .range(start, end)
            .iter()
            .map(|part| part.iter().filter(|&&byte| byte == b'\n').count())
            .sum::<usize>();
        self.move_to(start);
        self.right += end - start;
        // SAFETY: the entire output lies in the uniquely owned gap, which
        // was funded before changing the old document.
        unsafe {
            self.storage
                .ptr
                .as_ptr()
                .add(start)
                .copy_from_nonoverlapping(text.as_ptr(), text.len());
        }
        self.caret += text.len();
        self.lines = self.lines - removed
            + text
                .as_bytes()
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count();
        Ok(())
    }

    pub(crate) fn scalar(&self, at: usize) -> Option<(char, usize)> {
        self.byte(at)?;
        let next = self.next_scalar(at);
        let mut bytes = [0; 4];
        for (i, byte) in bytes[..next - at].iter_mut().enumerate() {
            *byte = self.byte(at + i).unwrap();
        }
        Some((
            core::str::from_utf8(&bytes[..next - at])
                .ok()?
                .chars()
                .next()?,
            next,
        ))
    }
}

fn continuation(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

pub(crate) fn next_column(column: usize, tab: bool, width: usize) -> usize {
    column.saturating_add(if tab { width - column % width } else { 1 })
}
