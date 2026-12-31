//! Single-line selection and editing over a counted UTF-8 or native byte field.
use core::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) caret: usize,
    anchor: Option<usize>,
}

impl Cursor {
    pub(crate) fn selection(self) -> Range<usize> {
        let anchor = self.anchor.unwrap_or(self.caret);
        anchor.min(self.caret)..anchor.max(self.caret)
    }

    pub(crate) fn select_all(&mut self, len: usize) {
        self.caret = len;
        self.anchor = Some(0);
    }

    pub(crate) fn place(&mut self, at: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = at;
    }

    /// Return a byte replacement for an editing key. Cursor movements take
    /// effect immediately. Callers commit replacement changes after allocation.
    pub(crate) fn key(
        &mut self,
        bytes: &[u8],
        code: u64,
        shift: bool,
        ctrl: bool,
        locks: u64,
    ) -> Option<(Range<usize>, Option<u8>)> {
        if ctrl {
            if code == 30 {
                self.select_all(bytes.len());
            }
            return None;
        }
        let range = self.selection();
        let previous = || previous(bytes, self.caret);
        let next = || next(bytes, self.caret);
        let target = match code {
            102 => 0,
            107 => bytes.len(),
            105 if !shift && !range.is_empty() => range.start,
            106 if !shift && !range.is_empty() => range.end,
            105 => previous(),
            106 => next(),
            14 | 111 if !range.is_empty() => return Some((range, None)),
            14 => return Some((previous()..self.caret, None)),
            111 => return Some((self.caret..next(), None)),
            _ => {
                return crate::desktop::printable_with_locks(code, shift, locks)
                    .map(|byte| (range, Some(byte)));
            }
        };
        self.place(target, shift);
        None
    }
}

fn next(bytes: &[u8], at: usize) -> usize {
    let Some(chunk) = bytes[at..].utf8_chunks().next() else {
        return at;
    };
    // An invalid native pathname byte remains one unit.
    at + chunk.valid().chars().next().map_or(1, char::len_utf8)
}

fn previous(bytes: &[u8], at: usize) -> usize {
    (at.saturating_sub(4)..at)
        .find(|&start| next(bytes, start) == at)
        .unwrap_or(at)
}

pub(crate) fn validate_paste(text: &[u8]) -> crate::desktop::Result<()> {
    let text = core::str::from_utf8(text).map_err(|_| -84)?;
    if text
        .chars()
        .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
    {
        return Err(-22);
    }
    Ok(())
}

/// The last painted field viewport maps pixel positions to byte boundaries.
/// A drag stays captured by that field across pointer motion.
#[derive(Default)]
pub(crate) struct Pointer {
    layout: core::cell::RefCell<Option<crate::desktop::Mapping>>,
    width: core::cell::Cell<usize>,
    grabbed: bool,
}

impl Pointer {
    pub(crate) fn clear(&self) {
        self.width.set(0);
    }

    pub(crate) fn cancel(&mut self) {
        self.grabbed = false;
    }

    pub(crate) fn press(&mut self, cursor: &mut Cursor, x: i32, shift: bool) {
        self.grabbed = true;
        cursor.place(self.at(x).unwrap_or(cursor.caret), shift);
    }

    pub(crate) fn drag(&mut self, cursor: &mut Cursor, x: i32) {
        if self.grabbed
            && let Some(at) = self.at(x)
        {
            cursor.place(at, true);
        }
    }

    pub(crate) fn event(
        &mut self,
        cursor: &mut Cursor,
        area: crate::desktop::PixelRect,
        padding: usize,
        shift: bool,
        (op, a, b): (u64, u64, u64),
    ) -> bool {
        use crate::desktop::*;
        let x = a as u32 as i32;
        let y = (a >> 32) as i32;
        let offset = x.saturating_sub((area.x + padding) as i32);
        match op {
            WINDOW_BUTTON
                if b as u32 == u32::from(gultall_syscall::BTN_LEFT + 1) && b >> 32 == 1 =>
            {
                return x >= area.x as i32
                    && y >= area.y as i32
                    && x < (area.x + area.width) as i32
                    && y < (area.y + area.height) as i32;
            }
            WINDOW_BUTTON if b as u32 == u32::from(gultall_syscall::BTN_LEFT) => {
                if b >> 32 == 1 {
                    if x >= area.x as i32
                        && y >= area.y as i32
                        && x < (area.x + area.width) as i32
                        && y < (area.y + area.height) as i32
                    {
                        self.press(cursor, offset, shift);
                        return true;
                    }
                } else if self.grabbed {
                    self.drag(cursor, offset);
                    self.cancel();
                    return true;
                }
            }
            WINDOW_MOTION if self.grabbed => {
                self.drag(cursor, offset);
                return true;
            }
            WINDOW_RESET | WINDOW_CONFIGURE => self.cancel(),
            _ => {}
        }
        false
    }

    fn at(&self, x: i32) -> Option<usize> {
        let width = self.width.get();
        let layout = self.layout.borrow();
        if width == 0 {
            return None;
        }
        let at = (x.max(0) as usize).min(width - 1);
        // SAFETY: refresh initialized width entries in this private layout.
        Some(unsafe { *layout.as_ref()?.ptr.cast::<usize>().as_ptr().add(at) })
    }

    pub(crate) fn refresh(
        &self,
        font: &mut gultall_text::Font,
        px: u32,
        bytes: &[u8],
        mut skip: usize,
        width: usize,
    ) -> crate::desktop::Result<()> {
        self.clear();
        if width == 0 {
            return Ok(());
        }
        let size = width.checked_mul(size_of::<usize>()).ok_or(-75)?;
        let mut layout = self.layout.borrow_mut();
        if layout.as_ref().is_none_or(|map| map.size < size) {
            *layout = Some(crate::desktop::Mapping::new(size)?);
        }
        // SAFETY: the exclusive layout mapping is aligned and large enough.
        let hits = unsafe {
            core::slice::from_raw_parts_mut(
                layout.as_mut().unwrap().ptr.cast::<usize>().as_ptr(),
                width,
            )
        };
        let mut offset = 0;
        let mut advance = 0;
        let mut filled = 0;
        while offset < bytes.len() && filled < width {
            let end = next(bytes, offset);
            let before = advance;
            for ch in crate::desktop::path_chars(&bytes[offset..end], false) {
                if skip != 0 {
                    skip -= 1;
                } else {
                    advance += i64::from(font.advance(px, ch)?.max(0));
                }
            }
            let middle = ((before + advance + 64) / 128) as usize;
            let stop = middle.min(width);
            hits[filled..stop].fill(offset);
            filled = stop;
            offset = end;
        }
        hits[filled..].fill(offset);
        self.width.set(width);
        Ok(())
    }
}
