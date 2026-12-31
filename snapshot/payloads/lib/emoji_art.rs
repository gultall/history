//! Client-owned, bounded cache of the installed Unicode 17 RGBA atlas.
use core::cell::RefCell;

use crate::{desktop::Handle, emoji_catalog as catalog, emoji_fs as fs};
use gultall_syscall as p;
use gultall_text::Surface;

const BYTES: usize = catalog::SIZE * catalog::SIZE * 4;
const CACHE_ENTRIES: usize = 16;

struct Bitmap {
    id: u16,
    rgba: [u8; BYTES],
}

struct Atlas {
    file: Handle,
    entries: crate::buffer::Buffer<Bitmap>,
    replace: usize,
}

pub(crate) struct Art(Option<RefCell<Atlas>>);

impl Art {
    pub(crate) fn open() -> Self {
        let atlas = || {
            let file = fs::open(
                b"/usr/share/emoji/atlas.rgba",
                p::FS_REGULAR | p::FS_NOFOLLOW,
                p::FS_READ | p::FS_METADATA,
                None,
            )
            .ok()?;
            let bytes = catalog::HEADER.len() + BYTES * catalog::count();
            if fs::stat(&file).ok()?.bytes != bytes as u64 {
                return None;
            }
            let mut header = [0; catalog::HEADER.len()];
            read(&file, 0, &mut header)?;
            if header != catalog::HEADER {
                return None;
            }
            let mut entries = crate::buffer::Buffer::new();
            entries.reserve(CACHE_ENTRIES).ok()?;
            Some(RefCell::new(Atlas {
                file,
                entries,
                replace: 0,
            }))
        };
        Self(atlas())
    }

    /// Draw a centered glyph inside the supplied cell. False means the caller
    /// should render text. A failed read publishes no new cache entry.
    pub(crate) fn draw(
        &self,
        id: u16,
        surface: &mut Surface<'_>,
        x: i64,
        y: i64,
        width: usize,
        height: usize,
    ) -> bool {
        let Some(cache) = &self.0 else { return false };
        if id == 0 || usize::from(id) > catalog::count() {
            return false;
        }
        let mut cache = cache.borrow_mut();
        let Some(bitmap) = cache.bitmap(id) else {
            return false;
        };
        let side = width.min(height);
        surface.draw_rgba(
            (
                x + ((width - side) / 2) as i64,
                y + ((height - side) / 2) as i64,
            ),
            side,
            bitmap,
            catalog::SIZE,
        );
        true
    }
}

impl Atlas {
    fn bitmap(&mut self, id: u16) -> Option<&[u8]> {
        if let Some(slot) = self.entries.iter().position(|bitmap| bitmap.id == id) {
            return Some(&self.entries[slot].rgba);
        }
        let mut rgba = [0; BYTES];
        let offset = catalog::HEADER.len() + usize::from(id - 1) * BYTES;
        read(&self.file, offset, &mut rgba)?;
        let bitmap = Bitmap { id, rgba };
        let slot = if self.entries.len() < CACHE_ENTRIES {
            let slot = self.entries.len();
            self.entries.push(bitmap);
            slot
        } else {
            let slot = self.replace;
            self.entries[slot] = bitmap;
            self.replace = (slot + 1) % CACHE_ENTRIES;
            slot
        };
        Some(&self.entries[slot].rgba)
    }
}

fn read(file: &Handle, mut offset: usize, mut bytes: &mut [u8]) -> Option<()> {
    while !bytes.is_empty() {
        let count = fs::read(file, offset, bytes).ok()?;
        if count == 0 || count > bytes.len() {
            return None;
        }
        bytes = &mut bytes[count..];
        offset += count;
    }
    Some(())
}
