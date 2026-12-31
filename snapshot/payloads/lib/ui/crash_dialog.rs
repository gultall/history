//! The failed process cannot own its notice. The session observer lends
//! the diagnostic strings and can defer expensive source lookup until asked.
use super::{
    ACTIVE, Client, Context, Paint, Span, Watchdog, WindowEvents, contains, p, point, rect, style,
    ui_font,
};
use crate::{
    Icon,
    desktop::*,
    dialog_paint::{INK, MUTED},
};
use core::sync::atomic::Ordering;

#[path = "../../scrollbar.rs"]
mod scrollbar;

const COMPACT: usize = 119;
const EXPANDED: usize = 470;
const ROW: usize = 18;
type Details = extern "C" fn(Context) -> Span<u8>;

struct Notice {
    size: (usize, usize),
    expanded: bool,
    focus_details: bool,
    pressed: Option<bool>,
    scroll: scrollbar::Scrollbar,
    dirty: bool,
    closed: bool,
}

impl Notice {
    fn button(&self, details: bool) -> PixelRect {
        let w = self.size.0;
        let width = (w.saturating_sub(36) / 2).min(132);
        let x = w.saturating_sub(14 + width);
        rect(
            if details {
                x.saturating_sub(width + 8)
            } else {
                x
            },
            75,
            width,
            29,
        )
    }

    fn activate(&mut self, details: bool) {
        if details {
            self.expanded = !self.expanded;
            self.scroll = Default::default();
        } else {
            self.closed = true;
        }
    }

    fn draw(
        &mut self,
        paint: &mut Paint<'_>,
        name: &str,
        text: &str,
        mono: Option<&mut gultall_text::Font>,
    ) -> Result<()> {
        let (w, h) = self.size;
        paint.pixels.fill(style::BACK);
        style::message_icon(paint, 18, 16, Icon::Error)?;
        let available = w.saturating_sub(84);
        paint.text(rect(68, 10, available, 24), name, INK)?;
        paint.text(
            rect(68, 35, available, 22),
            "This program crashed and was closed.",
            MUTED,
        )?;
        for details in [false, true] {
            let label = if !details {
                "Close"
            } else if self.expanded {
                "Fewer details"
            } else {
                "More details"
            };
            ui_font::Button {
                pressed: self.pressed == Some(details),
                focused: self.focus_details == details,
                primary: !details,
                ..Default::default()
            }
            .draw(
                paint.pixels,
                self.size,
                paint.font,
                self.button(details),
                label,
            )?;
        }
        if !self.expanded || h <= COMPACT + 16 || w < 64 {
            return Ok(());
        }
        let mut body = Paint {
            pixels: paint.pixels,
            size: self.size,
            font: mono.unwrap_or(paint.font),
        };
        let paint = &mut body;
        let height = h - COMPACT - 12;
        let right = w - 14;
        paint.panel(rect(14, COMPACT, w - 28, height), style::WELL);
        let width = right - 24 - scrollbar::WIDTH;
        let page = height.saturating_sub(8) / ROW;
        let mut rows = 0usize;
        for line in text.split('\n') {
            let mut rest = line;
            loop {
                let mut advance = 0i64;
                let mut end = 0;
                for ch in rest.chars() {
                    advance += i64::from(paint.font.advance(14, ch)?).max(0);
                    if end > 0 && advance > (width as i64 - 2) * 64 {
                        break;
                    }
                    end += ch.len_utf8();
                }
                if let Some(row) = rows.checked_sub(self.scroll.top).filter(|&i| i < page) {
                    paint.chars_at(
                        rect(24, COMPACT + 4 + row * ROW, width, ROW),
                        rest[..end].chars(),
                        INK,
                        14,
                    )?;
                }
                rows += 1;
                rest = &rest[end..];
                if rest.is_empty() {
                    break;
                }
            }
        }
        let old = self.scroll.top;
        self.scroll.set_extent(rows, page);
        self.dirty |= old != self.scroll.top;
        if self.scroll.end() > 0 {
            self.scroll
                .draw_region(&mut paint.pixels[COMPACT * w..], w, right, height);
        }
        Ok(())
    }
}

impl WindowEvents for Notice {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let (w, h) = self.size;
        if self.expanded
            && self.scroll.end() > 0
            && self.scroll.event(
                op,
                a.wrapping_sub((COMPACT as u64) << 32),
                b,
                w.saturating_sub(14),
                h.saturating_sub(COMPACT + 12),
            )
        {
            self.pressed = None;
            self.dirty = true;
            return Ok(());
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET | WINDOW_BUTTON_CANCEL => self.pressed = None,
            WINDOW_CONFIGURE => {
                if a == 0 || b == 0 || a.checked_mul(b).is_none_or(|n| n > 4 * 1024 * 1024) {
                    return Err(-22);
                }
                self.size = (a as usize, b as usize);
                self.pressed = None;
            }
            WINDOW_KEY if b != 0 => match a {
                1 => self.closed = true,
                15 | 105 | 106 if b == 1 => self.focus_details = !self.focus_details,
                28 | 57 | 96 if b == 1 => self.activate(self.focus_details),
                103 => self.scroll.step(-1),
                108 => self.scroll.step(1),
                102 => self.scroll.top = 0,
                107 => self.scroll.top = self.scroll.end(),
                104 | 109 => self.scroll.step(
                    (h.saturating_sub(COMPACT + 20) / ROW) as isize * if a == 104 { -1 } else { 1 },
                ),
                _ => return Ok(()),
            },
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = point(a).and_then(|(x, y)| {
                    [false, true]
                        .into_iter()
                        .find(|&id| contains(self.button(id), x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if let Some(id) = hit {
                        self.focus_details = id
                    }
                } else if let Some(id) = self.pressed.take()
                    && hit == Some(id)
                {
                    self.activate(id)
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_crash(
    name: Span<u8>,
    details: Option<Details>,
    context: Context,
) -> i64 {
    if ACTIVE.swap(true, Ordering::Acquire) {
        return -16;
    }
    let result = (|| -> Result<()> {
        // SAFETY: the caller lends both UTF-8 ranges through synchronous return.
        let name = unsafe { name.utf8()? };
        let details = details.ok_or(-22)?;
        let directory = login_directory()?;
        let mut font = ui_font::open(None, 2 * 1024 * 1024, 256 * 1024)?;
        let watchdog = Watchdog::start()?;
        let size = (510, COMPACT);
        let client = Client::connect_fitted(
            directory.0,
            Notice {
                size,
                expanded: false,
                focus_details: false,
                pressed: None,
                scroll: Default::default(),
                dirty: true,
                closed: false,
            },
        )?;
        client.open_configured(b"Application error", &[], size)?;
        let mut text = None;
        let mut mono = None;
        let mut expanded = false;
        let mut keepalive = 0;
        loop {
            watchdog.check()?;
            let now = p::monotonic_time();
            if now >= keepalive {
                client.keepalive(now)?;
                keepalive = now.saturating_add(IDLE_DEADLINE / 3)
            }
            let mut state = client.state.borrow_mut();
            if state.closed {
                return Ok(());
            }
            if expanded != state.expanded {
                expanded = state.expanded;
                drop(state);
                if expanded && text.is_none() {
                    mono =
                        ui_font::checked(ui_font::SHIPPED_MONO, 2 * 1024 * 1024, 256 * 1024).ok();
                    // SAFETY: the callback must retain its returned text until this function returns.
                    text = Some(unsafe { details(context).utf8()? });
                }
                client.request(
                    WINDOW_PREFER_HEIGHT,
                    if expanded { EXPANDED } else { COMPACT } as u64,
                    0,
                )?;
                continue;
            }
            if core::mem::take(&mut state.dirty) {
                let (w, h) = state.size;
                let frame = Mapping::new(w * h * 4)?;
                // SAFETY: the exclusive page-aligned mapping covers this checked pixel extent.
                let pixels =
                    unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
                state.draw(
                    &mut Paint {
                        pixels,
                        size: (w, h),
                        font: &mut font,
                    },
                    name,
                    text.unwrap_or(""),
                    mono.as_mut(),
                )?;
                drop(state);
                match client.present(w, h, |i| pixels[i]) {
                    Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                    result => result?,
                }
            } else {
                drop(state);
                client.wait_event()?;
            }
        }
    })();
    ACTIVE.store(false, Ordering::Release);
    result.map_or_else(|e| e, |_| 0)
}
