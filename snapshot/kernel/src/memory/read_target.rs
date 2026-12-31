//! A positioned I/O destination. Frame-backed writes borrow a CPU slot only
//! after the source bytes are available, and release it before returning.
use super::{Frame, PAGE, ResidentIo};
use core::ops::Range;

pub(crate) enum ReadTarget<'a> {
    Slice(&'a mut [u8]),
    Resident(&'a ResidentIo<'a>),
    Frame {
        frame: &'a mut Frame,
        range: Range<usize>,
    },
}

impl<'a> ReadTarget<'a> {
    pub(crate) fn frame(frame: &'a mut Frame, range: Range<usize>) -> Self {
        assert!(range.start <= range.end && range.end <= PAGE as usize);
        Self::Frame { frame, range }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Slice(bytes) => bytes.len(),
            Self::Resident(range) => range.len,
            Self::Frame { range, .. } => range.len(),
        }
    }

    pub(crate) fn write(&mut self, offset: usize, bytes: &[u8]) {
        let end = offset.checked_add(bytes.len()).unwrap();
        assert!(end <= self.len());
        match self {
            Self::Slice(dst) => dst[offset..end].copy_from_slice(bytes),
            Self::Resident(range) => range.write_bytes(offset, bytes),
            Self::Frame { frame, range } => frame.write_bytes(range.start + offset, bytes),
        }
    }

    pub(crate) fn zero(&mut self, offset: usize, length: usize) {
        static ZERO: [u8; PAGE as usize] = [0; PAGE as usize];
        match self {
            Self::Resident(range) => range.clear(offset, length),
            _ => self.write(offset, &ZERO[..length]),
        }
    }

    pub(crate) fn copy_frame(&mut self, offset: usize, source: &Frame, bytes: Range<usize>) {
        match self {
            Self::Slice(_) => source.with_bytes(|page| self.write(offset, &page[bytes])),
            Self::Resident(range) => {
                range.read_from_frame(offset, source, bytes.start, bytes.len())
            }
            Self::Frame { .. } => {
                source.with_copy_source(|page| self.write(offset, &page[bytes]));
            }
        }
    }
}
