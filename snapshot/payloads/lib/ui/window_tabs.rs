//! Closable application tabs. The active page stays in the application's
//! ordinary content fields. Inactive pages are stored in display order.
use crate::{app_menu, buffer::Buffer, desktop::*};
use gultall_syscall as p;
use gultall_text::Font;

#[path = "tabs.rs"]
#[allow(dead_code)]
mod strip;
pub use strip::HEIGHT;
#[cfg(test)]
#[allow(unused_imports)]
pub use strip::NewTabGesture;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    Select(usize),
    Close(usize),
    Consumed,
}

#[derive(Clone, Copy)]
pub struct Bar {
    gesture: strip::NewTabGesture,
    interval: u64,
    handled: u8,
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            gesture: Default::default(),
            interval: DEFAULT_DOUBLE_CLICK_NS,
            handled: 0,
        }
    }
}

struct Layout {
    first: usize,
    visible: usize,
    left: usize,
    extent: usize,
    plus: usize,
}

impl Layout {
    fn new(width: usize, active: usize, count: usize) -> Self {
        let plus = width.saturating_sub(HEIGHT);
        let overflow = count > (plus / 96).max(1);
        let left = if overflow { HEIGHT.min(plus / 3) } else { 0 };
        let extent = plus - 2 * left;
        let visible = (extent / 96).max(1).min(count);
        let first = active.saturating_sub(visible / 2).min(count - visible);
        Self {
            first,
            visible,
            left,
            extent,
            plus,
        }
    }
    fn edge(&self, i: usize) -> usize {
        self.left + strip::edge(self.extent, self.visible, i)
    }
    fn action(&self, x: usize, active: usize, count: usize) -> Option<Action> {
        if x >= self.plus {
            return Some(Action::New);
        }
        if x < self.left {
            return Some(Action::Select((active + count - 1) % count));
        }
        if x >= self.left + self.extent {
            return Some(Action::Select((active + 1) % count));
        }
        let i = strip::hit(self.extent, self.visible, x - self.left, 0)?;
        let close = self.edge(i + 1) - x <= self.close_width(i);
        Some(if close {
            Action::Close(self.first + i)
        } else {
            Action::Select(self.first + i)
        })
    }
    fn close_width(&self, i: usize) -> usize {
        ((self.edge(i + 1) - self.edge(i)) / 3).min(22)
    }
}

impl Bar {
    /// Feed even consumed menu events to invalidate an incomplete gesture.
    pub fn observe(&mut self, op: u64, a: u64, b: u64) {
        if op == WINDOW_RESET {
            self.handled = 0;
        }
        if op == WINDOW_CLICK_INTERVAL && self.interval != a {
            self.interval = a;
            self.gesture.cancel();
        }
        if matches!(
            op,
            WINDOW_KEY | WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_WHEEL
        ) || (op == WINDOW_BUTTON && b >> 32 == 1 && b as u32 != u32::from(p::BTN_LEFT))
        {
            self.gesture.cancel();
        }
    }
    pub fn cancel(&mut self) {
        self.gesture.cancel();
    }

    pub fn event(
        &mut self,
        (width, top): (usize, usize),
        (active, count): (usize, usize),
        ctrl: bool,
        (op, a, b): (u64, u64, u64),
    ) -> Option<Action> {
        if op == WINDOW_KEY && matches!(a, 104 | 109) {
            let bit = if a == 104 { 1 } else { 2 };
            if self.handled & bit != 0 {
                if b == 0 {
                    self.handled &= !bit;
                }
                return Some(Action::Consumed);
            }
            if ctrl && b == 1 {
                self.handled |= bit;
                return Some(Action::Select(
                    (active + if a == 104 { count - 1 } else { 1 }) % count,
                ));
            }
        }
        if op != WINDOW_BUTTON || b >> 32 != 1 || b as u32 != u32::from(p::BTN_LEFT) {
            return None;
        }
        let Some((x, y)) =
            app_menu::point(a).filter(|&(x, y)| x < width && (top..top + HEIGHT).contains(&y))
        else {
            self.cancel();
            return None;
        };
        let layout = Layout::new(width, active, count);
        if let Some(action) = layout.action(x, active, count) {
            self.cancel();
            return Some(action);
        }
        let new = self.gesture.press(
            layout.extent,
            layout.visible,
            (x - layout.left, y - top),
            p::monotonic_time(),
            self.interval,
        );
        Some(if new { Action::New } else { Action::Consumed })
    }
}

pub fn draw<'a>(
    pixels: &mut [u32],
    size: (usize, usize),
    top: usize,
    font: &mut Font,
    (active, count): (usize, usize),
    label: impl Fn(usize) -> (&'a [u8], bool),
) -> Result<()> {
    use core::fmt::Write;
    let width = size.0;
    let layout = Layout::new(width, active, count);
    app_menu::fill(pixels, width, (0, top, width, HEIGHT), 0x172333);
    let mut button = |font: &mut Font, x, w: usize, label: &str, selected| {
        crate::ui_font::tab(
            pixels,
            size,
            font,
            PixelRect {
                x: x + 1,
                y: top + 1,
                width: w.saturating_sub(2),
                height: HEIGHT - 1,
            },
            label,
            selected,
            false,
        )
    };
    if layout.left > 0 {
        button(font, 0, layout.left, "<", false)?;
        button(font, layout.plus - layout.left, layout.left, ">", false)?;
    }
    button(font, layout.plus, width - layout.plus, "+", false)?;
    for i in 0..layout.visible {
        let index = i + layout.first;
        let (path, modified) = label(index);
        let name = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
        let mut text = Caption::default();
        let _ = write!(text, "{}{} ", if modified { "*" } else { "" }, index + 1);
        let x = layout.edge(i);
        let end = layout.edge(i + 1);
        let close = layout.close_width(i);
        let w = end - x - close;
        for c in core::str::from_utf8(name).unwrap_or("?").chars().take(24) {
            let len = text.len;
            if text
                .write_char(if c.is_control() { '?' } else { c })
                .is_err()
            {
                break;
            }
            if (font.measure(14, text.as_str())?.max(0) as usize).div_ceil(64) + 10 > w {
                text.len = len;
                break;
            }
        }
        button(font, x, w, text.as_str(), index == active)?;
        button(font, end - close, close, "×", index == active)?;
    }
    Ok(())
}

pub struct Caption {
    bytes: [u8; 128],
    len: usize,
}
impl Default for Caption {
    fn default() -> Self {
        Self {
            bytes: [0; 128],
            len: 0,
        }
    }
}
impl Caption {
    #[allow(dead_code)] // Used by clients with unsaved work.
    pub fn discard(index: usize) -> Self {
        use core::fmt::Write;
        let mut text = Self::default();
        let _ = write!(text, "Discard unsaved changes in tab {}?", index + 1);
        text
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}
impl core::fmt::Write for Caption {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.bytes
            .get_mut(self.len..self.len + s.len())
            .ok_or(core::fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}

#[allow(dead_code)]
pub struct Pages<T> {
    pub bar: Bar,
    pub active: usize,
    others: Buffer<T>,
}

impl<T> Default for Pages<T> {
    fn default() -> Self {
        Self {
            bar: Bar::default(),
            active: 0,
            others: Buffer::new(),
        }
    }
}

#[allow(dead_code)]
impl<T> Pages<T> {
    pub fn position(&self) -> (usize, usize) {
        (self.active, self.others.len() + 1)
    }
    pub fn other(&self, index: usize) -> Option<&T> {
        if index == self.active {
            None
        } else {
            self.others.get(index - usize::from(index > self.active))
        }
    }
    pub fn reserve(&mut self) -> Result<()> {
        self.others.reserve_additional(1)
    }
    /// Caller must reserve before moving the previous page into the stack.
    pub fn append(&mut self, old: T) {
        self.others.push(old);
        self.others[self.active..].rotate_right(1);
        self.active = self.others.len();
    }
    pub fn select(&mut self, index: usize, old: &mut T) {
        if self.active < index {
            core::mem::swap(old, &mut self.others[index - 1]);
            self.others[self.active..index].rotate_right(1);
        } else if self.active > index {
            core::mem::swap(old, &mut self.others[index]);
            self.others[index..self.active].rotate_left(1);
        }
        self.active = index;
    }
    pub fn remove_other(&mut self, index: usize) {
        assert_ne!(index, self.active);
        let i = index - usize::from(index > self.active);
        self.others[i..].rotate_left(1);
        self.others.pop();
        self.active -= usize::from(index < self.active);
    }
    pub fn remove_active(&mut self) -> Option<T> {
        self.active = self.active.min(self.others.len().saturating_sub(1));
        self.others[self.active..].rotate_left(1);
        self.others.pop()
    }
}

#[cfg(test)]
#[test]
fn tab_order_and_access_survive_overflow_resize_and_close() {
    let mut pages = Pages::default();
    for i in 0..15 {
        pages.reserve().unwrap();
        pages.append(i);
    }
    let mut active = 15;
    for index in [2, 5, 15, 0, 9] {
        pages.select(index, &mut active);
        for i in 0..16 {
            assert_eq!(pages.other(i).copied().unwrap_or(active), i);
        }
        for width in [90, 256, 500, 4096] {
            let layout = Layout::new(width, index, 16);
            let start = layout.edge(index - layout.first);
            let end = layout.edge(index - layout.first + 1);
            assert_eq!(layout.action(start, index, 16), Some(Action::Select(index)));
            assert_eq!(
                layout.action(end - 1, index, 16),
                Some(Action::Close(index))
            );
        }
    }
    pages.remove_other(0);
    assert_eq!(pages.active, 8);
    assert_eq!(pages.remove_active(), Some(10));
}

#[cfg(test)]
#[test]
fn repeated_interval_reports_preserve_a_pending_click() {
    let mut bar = Bar::default();
    let mut press = |interval, time| {
        bar.observe(WINDOW_CLICK_INTERVAL, interval, 0);
        bar.gesture.press(400, 1, (210, 10), time, bar.interval)
    };
    assert!(!press(100, 0));
    assert!(press(100, 50));
    assert!(!press(100, 60));
    assert!(!press(200, 80));
}
