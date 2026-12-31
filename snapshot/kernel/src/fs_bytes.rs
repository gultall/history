//! Kernel byte sequences used for unbounded paths and complete name outputs.
//! Segmented storage avoids requiring a physically/virtually contiguous allocation.
use crate::heap::Segmented;
pub trait Bytes {
    fn len(&self) -> usize;
    fn read(&self, at: usize, dst: &mut [u8]);
    fn byte(&self, at: usize) -> u8 {
        let mut byte = [0];
        self.read(at, &mut byte);
        byte[0]
    }
    fn equals(&self, other: &[u8]) -> bool {
        self.len() == other.len() && (0..other.len()).all(|i| self.byte(i) == other[i])
    }
}
pub trait Output {
    fn capacity(&self) -> usize;
    fn put(&mut self, at: usize, src: &[u8]);
}
impl Bytes for [u8] {
    fn len(&self) -> usize {
        self.len()
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        dst.copy_from_slice(&self[at..at + dst.len()]);
    }
}
impl Output for [u8] {
    fn capacity(&self) -> usize {
        self.len()
    }
    fn put(&mut self, at: usize, src: &[u8]) {
        self[at..at + src.len()].copy_from_slice(src);
    }
}
impl<const N: usize> Bytes for [u8; N] {
    fn len(&self) -> usize {
        N
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        self.as_slice().read(at, dst);
    }
}
impl<const N: usize> Output for [u8; N] {
    fn capacity(&self) -> usize {
        N
    }
    fn put(&mut self, at: usize, src: &[u8]) {
        self.as_mut_slice().put(at, src);
    }
}
impl Bytes for Segmented {
    fn len(&self) -> usize {
        self.len()
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        self.read(at, dst).unwrap();
    }
}
impl Output for Segmented {
    fn capacity(&self) -> usize {
        self.len()
    }
    fn put(&mut self, at: usize, src: &[u8]) {
        self.write(at, src).unwrap();
    }
}
pub struct View<'a, B: Bytes + ?Sized> {
    pub source: &'a B,
    pub at: usize,
    pub len: usize,
}
impl<B: Bytes + ?Sized> Bytes for View<'_, B> {
    fn len(&self) -> usize {
        self.len
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        self.source.read(self.at + at, dst);
    }
}

impl Bytes for crate::heap::Cursor<'_> {
    fn len(&self) -> usize {
        gultall_core::elf::Reader::len(self)
    }
    fn read(&self, at: usize, dst: &mut [u8]) {
        gultall_core::elf::Reader::read(self, at, dst);
    }
}
impl Output for crate::heap::Writer<'_> {
    fn capacity(&self) -> usize {
        self.len()
    }
    fn put(&mut self, at: usize, src: &[u8]) {
        self.write(at, src);
    }
}
