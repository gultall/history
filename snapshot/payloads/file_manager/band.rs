//! Background selection. The origin stays in folder coordinates while the
//! pointer stays in window coordinates, including during edge scrolling.
use super::{Buffer, Point, Window, view};
use crate::{desktop::*, file_ui::rect};
use gultall_syscall as p;

pub(super) struct Band {
    origin: (usize, usize),
    pub(super) start_scroll: usize,
    pointer: Point,
    active: bool,
    modifiers: u8,
    original: Buffer<usize>,
    focus: Option<usize>,
    anchor: Option<usize>,
    next_scroll: Option<u64>,
    wheel_steps: isize,
}

impl Band {
    fn area(&self, pane: PixelRect, scroll: usize) -> PixelRect {
        let x = (self.pointer.x.max(0) as usize)
            .saturating_sub(pane.x)
            .min(pane.width - 1);
        let y = (self.pointer.y.max(0) as usize)
            .saturating_sub(pane.y)
            .min(pane.height - 1)
            + scroll;
        let (a, b) = self.origin;
        rect(a.min(x), b.min(y), a.abs_diff(x) + 1, b.abs_diff(y) + 1)
    }

    fn edge(&self, pane: PixelRect) -> isize {
        let y = self.pointer.y.max(0) as usize;
        let margin = 16.min(pane.height / 3);
        if y < pane.y + margin {
            -1
        } else if y >= pane.y + pane.height - margin {
            1
        } else {
            0
        }
    }
}

impl Window {
    fn scroll_offset(&self) -> usize {
        if self.page.layout.enabled {
            self.page.layout.scroll
        } else {
            self.page.top * view::ROW
        }
    }

    pub(super) fn scroll_files(&mut self, delta: isize) {
        if self.page.layout.enabled {
            self.page.layout.step(delta, self.icon_page());
        } else {
            let end = self
                .page
                .listing
                .rows
                .len()
                .saturating_sub(view::rows(self.size, self.page.trash.is_some()));
            self.page.top = self.page.top.saturating_add_signed(delta).min(end);
        }
    }

    pub(super) fn start_band(&mut self, x: usize, y: usize) {
        self.last_click = None;
        self.page.editing = false;
        self.device_status = None;
        if self.page.work.is_none() {
            self.page.note = None;
        }
        // Trash actions operate on a single entry.
        if self.page.trash.is_some() {
            self.clear_selection();
            return;
        }
        let pane = view::selection_pane(self);
        self.band = Some(Band {
            origin: (x - pane.x, y - pane.y + self.scroll_offset()),
            start_scroll: self.scroll_offset(),
            pointer: Point {
                x: x as i32,
                y: y as i32,
            },
            active: false,
            modifiers: self.modifiers,
            original: Buffer::new(),
            focus: self.page.selected,
            anchor: self.page.selection_anchor,
            next_scroll: None,
            wheel_steps: 0,
        });
    }

    pub(super) fn cancel_band(&mut self) {
        if let Some(band) = self.band.take()
            && band.active
        {
            self.page.selection = band.original;
            self.page.selected = band.focus;
            self.page.selection_anchor = band.anchor;
            self.dirty = true;
        }
    }

    pub(super) fn band_rect(&self) -> Option<PixelRect> {
        let band = self.band.as_ref().filter(|b| b.active)?;
        let pane = view::selection_pane(self);
        let scroll = self.scroll_offset();
        let area = band.area(pane, scroll);
        let top = area.y.max(scroll);
        Some(rect(
            pane.x + area.x,
            pane.y + top - scroll,
            area.width,
            (area.y + area.height).min(scroll + pane.height) - top,
        ))
    }

    fn update_band(&mut self) {
        self.recompute_band();
        self.dirty = true;
    }

    pub(super) fn recompute_band(&mut self) {
        let band = self.band.as_ref().unwrap();
        let area = band.area(view::selection_pane(self), self.scroll_offset());
        // Recompute from the press snapshot so reversing the drag also
        // reverses Ctrl toggles and Shift additions.
        self.page.selection.clear();
        let mut old = band.original.iter().copied().peekable();
        for index in 0..self.page.listing.rows.len() {
            let was_selected = old.next_if_eq(&index).is_some();
            let hit = view::selection_hit(self, index, area);
            let selected = if band.modifiers & 12 != 0 {
                was_selected ^ hit
            } else if band.modifiers & 3 != 0 {
                was_selected || hit
            } else {
                hit
            };
            if selected {
                self.page.selection.push(index);
            }
        }
        self.page.selected = self.page.selection.last().copied();
        self.page.selection_anchor = self.page.selected;
    }

    fn move_band(&mut self, point: Point) {
        let pane = view::selection_pane(self);
        let band = self.band.as_mut().unwrap();
        if !band.active {
            if point.near(band.pointer) {
                return;
            }
            // Ordinary background clicks never allocate. Once dragging, keep
            // the old buffer intact and reuse the new one for every motion.
            let mut selection = Buffer::new();
            if let Err(code) = selection.reserve(self.page.listing.rows.len()) {
                self.cancel_band();
                self.error = Some(code);
                return;
            }
            band.original = core::mem::replace(&mut self.page.selection, selection);
            band.active = true;
        }
        let old_edge = band.edge(pane);
        band.pointer = point;
        if old_edge != band.edge(pane) {
            band.next_scroll = None;
        }
        self.update_band();
    }

    // The compositor may deliver wheel events and release while uploading a
    // frame. Advance one row per paint so release always uses measured tiles.
    pub(super) fn advance_band_wheel(&mut self) -> bool {
        let band = self.band.as_mut().unwrap();
        let step = band.wheel_steps.signum();
        if step == 0 {
            return false;
        }
        band.wheel_steps -= step;
        let more = band.wheel_steps != 0;
        let before = self.scroll_offset();
        self.scroll_files(step);
        if self.scroll_offset() == before {
            self.band.as_mut().unwrap().wheel_steps = 0;
            return false;
        }
        self.dirty |= more;
        true
    }

    pub(super) fn band_tick(&mut self, now: u64) {
        let pane = view::selection_pane(self);
        let Some(band) = self.band.as_mut().filter(|b| b.active) else {
            return;
        };
        let direction = band.edge(pane);
        if direction == 0 || band.wheel_steps != 0 {
            return;
        }
        const STEP_NS: u64 = 150_000_000;
        let next = band
            .next_scroll
            .get_or_insert_with(|| now.saturating_add(STEP_NS));
        if now < *next {
            return;
        }
        *next = now.saturating_add(STEP_NS);
        let before = self.scroll_offset();
        self.scroll_files(direction);
        if before != self.scroll_offset() {
            self.update_band();
        }
    }

    pub(super) fn band_event(&mut self, op: u64, a: u64, b: u64) -> bool {
        match op {
            WINDOW_MOTION | WINDOW_BUTTON if op == WINDOW_MOTION || b == u64::from(p::BTN_LEFT) => {
                self.move_band(Point {
                    x: a as i32,
                    y: (a >> 32) as i32,
                });
                if op == WINDOW_BUTTON
                    && let Some(band) = self.band.take()
                {
                    if !band.active && band.modifiers & 15 == 0 {
                        self.clear_selection();
                    }
                    self.dirty = true;
                }
            }
            WINDOW_KEY => {
                self.update_modifiers(a, b);
                self.menu.track_suppressed_key(a, b);
                if a == 1 && b == 1 {
                    self.cancel_band();
                }
            }
            WINDOW_WHEEL => {
                if b as u32 == u32::from(p::REL_WHEEL) && self.band.as_ref().unwrap().active {
                    let delta = -((b >> 32) as i32 as isize);
                    if self.page.layout.enabled {
                        let band = self.band.as_mut().unwrap();
                        band.wheel_steps = band.wheel_steps.saturating_add(delta.signum());
                        band.next_scroll = None;
                        self.dirty = true;
                    } else {
                        self.scroll_files(delta);
                        self.update_band();
                    }
                }
            }
            WINDOW_BUTTON if b >> 32 == 0 => {}
            WINDOW_BUTTON | WINDOW_FILE_PRESS | WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_CLOSE
            | WINDOW_MENU_DISMISS => {
                self.cancel_band();
                return false;
            }
            _ => return false,
        }
        true
    }
}
