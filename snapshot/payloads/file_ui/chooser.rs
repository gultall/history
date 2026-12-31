//! Owned modal chooser shared by the two file browsers. The retained
//! association snapshot remains authoritative for opening and saving.
use super::{
    FACE, INK, INSET, Input, MUTED, OVERLAY, Paint, SELECTED, bevel, contains, document, inset,
    modal::Dialog, point, rect,
};
use crate::{
    desktop::{
        PixelRect, Result, WINDOW_BUTTON, WINDOW_CONFIGURE, WINDOW_KEY, WINDOW_RESET, WINDOW_WHEEL,
        path_chars,
    },
    file_actions::{Chooser, basename},
    image::Image,
    scrollbar::{self, Scrollbar},
};

use gultall_syscall as p;

const ROW: usize = 25;
const ICON: usize = 17;
const SIZE: (usize, usize) = (516, 366);
const ART: [&[u8]; 6] = [
    include_bytes!("../../config/icons/editor.png"),
    include_bytes!("../../config/icons/font-viewer.png"),
    include_bytes!("../../config/icons/image-viewer.png"),
    include_bytes!("../../config/icons/json-editor.png"),
    include_bytes!("../../config/icons/hex-editor.png"),
    include_bytes!("../../config/icons/pdf-viewer.png"),
];

fn thumbnail(png: &[u8]) -> Option<[u32; ICON * ICON]> {
    let image = Image::first_frame_bounded(png, 256).ok()?;
    let (w, h) = image.size();
    let scale = w.max(h);
    let tw = (w * ICON / scale).max(1);
    let th = (h * ICON / scale).max(1);
    let mut result = [0; ICON * ICON];
    for y in 0..th {
        for x in 0..tw {
            result[((ICON - th) / 2 + y) * ICON + (ICON - tw) / 2 + x] =
                image.pixels()[y * h / th * w + x * w / tw];
        }
    }
    Some(result)
}

fn blit(paint: &mut Paint<'_>, x: usize, y: usize, icon: &[u32; ICON * ICON]) {
    for (i, &src) in icon.iter().enumerate() {
        let (x, y) = (x + i % ICON, y + i / ICON);
        let alpha = src >> 24;
        if alpha == 0 || x >= paint.size.0 || y >= paint.size.1 {
            continue;
        }
        let pixel = &mut paint.pixels[y * paint.size.0 + x];
        let dst = *pixel;
        let channel = |shift: u32| {
            let a = (src >> shift) & 255;
            let b = (dst >> shift) & 255;
            (a + (b * (255 - alpha) + 127) / 255).min(255) << shift
        };
        *pixel = channel(16) | channel(8) | channel(0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Row(usize),
    Once,
    Default,
    Close,
}

struct Layout {
    area: PixelRect,
    list: PixelRect,
    help: Option<PixelRect>,
    buttons: [(Target, PixelRect); 3],
    row: usize,
}

impl Layout {
    fn new((w, h): (usize, usize)) -> Self {
        let (width, height) = (w, h);
        let (x, y) = (0, 0);
        let area = rect(x, y, width, height);
        let body = width.saturating_sub(24);
        let wide = width >= 275;
        let help = (height >= 257 && wide).then(|| rect(x + 12, y + height - 91, body, 47));
        let footer = height.saturating_sub(if height >= 104 { 38 } else { 25 });
        let start = if height >= 257 {
            85
        } else if height >= 136 {
            49
        } else {
            6
        };
        let end = help.map_or(footer.saturating_sub(6), |r| r.y - y - 7);
        let list = rect(x + 12, y + start, body, end.saturating_sub(start));
        let button_w = body.saturating_sub(16) / 3;
        let buttons = [Target::Once, Target::Default, Target::Close].map(|target| {
            let i = match target {
                Target::Once => 0,
                Target::Default => 1,
                _ => 2,
            };
            (
                target,
                rect(
                    x + 12 + i * (button_w + 8),
                    y + footer,
                    button_w,
                    if height >= 104 { 28 } else { 21 },
                ),
            )
        });
        let row = ROW.min(list.height.saturating_sub(4)).max(1);
        Self {
            area,
            list,
            help,
            buttons,
            row,
        }
    }

    fn list_body(&self) -> PixelRect {
        inset(self.list, 2)
    }

    fn page(&self) -> usize {
        self.list_body().height / self.row
    }

    fn rows(&self, scrolling: bool) -> PixelRect {
        let body = self.list_body();
        let side = if scrolling {
            scrollbar::WIDTH.min(body.width)
        } else {
            0
        };
        rect(body.x, body.y, body.width - side, self.page() * self.row)
    }

    fn hit(&self, x: usize, y: usize, top: usize, len: usize, scroll: bool) -> Option<Target> {
        for (target, button) in self.buttons {
            if contains(button, x, y) {
                return Some(target);
            }
        }
        let rows = self.rows(scroll);
        if contains(rows, x, y) {
            let index = top + (y - rows.y) / self.row;
            return (index < len).then_some(Target::Row(index));
        }
        None
    }
}

pub(crate) struct OpenWith {
    pub chooser: Chooser,
    artwork: [Option<[u32; ICON * ICON]>; ART.len()],
    scroll: Scrollbar,
    armed: Option<Target>,
    error: Option<i64>,
    can_save: bool,
}

impl OpenWith {
    pub fn new(chooser: Chooser, env: &p::Environment) -> Self {
        let can_save = chooser.can_save(env);
        let mut scroll = Scrollbar::default();
        scroll.top = chooser.selected;
        Self {
            chooser,
            artwork: ART.map(thumbnail),
            scroll,
            armed: None,
            error: None,
            can_save,
        }
    }

    pub fn reset_input(&mut self) {
        self.armed = None;
        self.scroll.event(WINDOW_RESET, 0, 0, 0, 0);
    }

    pub fn configure(&mut self, size: (usize, usize)) {
        self.reset_input();
        let layout = Layout::new(size);
        self.scroll = self.extent(&layout);
        self.reveal(&layout);
    }

    fn reveal(&mut self, layout: &Layout) {
        let index = self.chooser.selected;
        self.scroll.top = self
            .scroll
            .top
            .clamp((index + 1).saturating_sub(layout.page().max(1)), index);
    }

    fn extent(&self, layout: &Layout) -> Scrollbar {
        let mut scroll = self.scroll;
        scroll.set_extent(self.chooser.len(), layout.page());
        scroll
    }

    fn heading(&self, paint: &mut Paint<'_>, layout: &Layout) -> Result<()> {
        let area = layout.area;
        if area.height < 136 {
            return Ok(());
        }
        let full = area.height >= 257;
        let show_icon = full && area.width >= 240;
        if show_icon {
            document(paint, area.x + 16, area.y + 16, 3);
        }
        let margin = if show_icon { 58 } else { 13 };
        let line = |y, h| {
            rect(
                area.x + margin,
                area.y + y,
                area.width.saturating_sub(margin + 12),
                h,
            )
        };
        paint.chars(
            line(7, 22),
            "Choose an application to open “"
                .chars()
                .chain(path_chars(basename(self.chooser.path()), true))
                .chain(core::iter::once('”')),
            INK,
        )?;
        if full {
            paint.path(line(28, 18), self.chooser.path(), MUTED)?;
            if let Some(kind) = self.chooser.file_type() {
                paint.path(line(46, 18), &kind.name, MUTED)?;
            } else if let Some(kind) = self.chooser.extension() {
                paint.chars(
                    line(46, 18),
                    "File type: .".chars().chain(path_chars(kind, true)),
                    MUTED,
                )?;
            } else {
                paint.text(line(46, 18), "File type: no extension", MUTED)?;
            }
        }
        let y = if full { 63 } else { 29 };
        if let Some(label) = self.chooser.current() {
            paint.chars(
                line(y, 19),
                "Current default: ".chars().chain(path_chars(label, true)),
                MUTED,
            )?;
        } else {
            paint.text(line(y, 19), "Current default: none", MUTED)?;
        }
        Ok(())
    }

    fn list(&self, paint: &mut Paint<'_>, layout: &Layout) -> Result<()> {
        bevel(paint, layout.list, 0x657b96, INSET, 0x101a27);
        let scroll = self.extent(layout);
        let rows = layout.rows(scroll.end() != 0);
        for (slot, index) in (scroll.top..self.chooser.len())
            .take(layout.page())
            .enumerate()
        {
            let row = rect(rows.x, rows.y + slot * layout.row, rows.width, layout.row);
            if index == self.chooser.selected {
                bevel(paint, row, 0x3273bf, SELECTED, 0x245b9b);
            }
            if row.height >= ICON + 2 && row.width >= 26 {
                if let Some(icon) = self
                    .chooser
                    .stock_artwork(index)
                    .and_then(|at| self.artwork[at].as_ref())
                {
                    blit(paint, row.x + 8, row.y + (row.height - ICON) / 2, icon);
                } else {
                    document(paint, row.x + 12, row.y + (row.height - 13) / 2, 1);
                }
            }
            paint.path(
                rect(row.x + 34, row.y, row.width.saturating_sub(40), row.height),
                self.chooser.label(index),
                INK,
            )?;
        }
        if self.chooser.len() == 0 {
            paint.text(
                rect(
                    rows.x + 8,
                    rows.y,
                    rows.width.saturating_sub(16),
                    layout.row,
                ),
                "No registered applications are available.",
                MUTED,
            )?;
        }
        if scroll.end() != 0 {
            let r = layout.list_body();
            let start = r.y * paint.size.0 + r.x;
            if r.width > 0 && r.height > 0 {
                scroll.draw_region(&mut paint.pixels[start..], paint.size.0, r.width, r.height);
            }
        }
        Ok(())
    }

    fn footer(&self, paint: &mut Paint<'_>, layout: &Layout, can_save: bool) -> Result<()> {
        if let Some(help) = layout.help {
            bevel(paint, help, 0x596d87, 0x25364c, 0x354961);
            paint.panel(rect(help.x + 9, help.y + 12, 17, 17), 0x25364c);
            paint.text(rect(help.x + 15, help.y + 11, 11, 18), "i", INK)?;
            let line = |y| rect(help.x + 34, help.y + y, help.width.saturating_sub(42), 19);
            paint.text(
                line(4),
                "Open Once uses the selected application this time.",
                INK,
            )?;
            paint.text(
                line(23),
                if can_save && self.chooser.saves_extension_exception() {
                    "Set as Default updates this extension exception."
                } else if can_save {
                    "Set as Default saves this file type for your account."
                } else {
                    "A default cannot be saved for this file."
                },
                MUTED,
            )?;
        }
        for (target, r) in layout.buttons {
            let available = self.chooser.len() != 0;
            let (label, enabled, primary) = match target {
                Target::Once => ("Open Once", available, true),
                Target::Default => ("Set as Default", can_save && available, true),
                _ => ("Cancel", true, false),
            };
            let (rim, body, light) = if !enabled {
                (0x46566b, INSET, 0x28394f)
            } else if self.armed == Some(target) {
                (0x5487bd, 0x17365b, 0x1f456c)
            } else if primary {
                (0x608ebd, SELECTED, 0x3068a7)
            } else {
                (0x758aa4, FACE, 0x354962)
            };
            bevel(paint, r, rim, body, light);
            let px = 15.min(r.height.saturating_sub(4));
            let width = label.chars().try_fold(0_i64, |sum, ch| {
                paint
                    .font
                    .advance(px as u32, ch)
                    .map(|advance| sum + i64::from(advance).max(0))
            })? as usize
                / 64;
            let dx = (r.width.saturating_sub(width) / 2).max(3);
            paint.text(
                rect(r.x + dx, r.y, r.width.saturating_sub(dx + 3), r.height),
                label,
                if enabled { INK } else { MUTED },
            )?;
        }
        Ok(())
    }
}

impl Dialog for OpenWith {
    type Action = bool;

    fn size(&self) -> (usize, usize) {
        SIZE
    }

    fn title(&self) -> &[u8] {
        b"Open With"
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let layout = Layout::new(paint.size);
        paint.fill(layout.area, OVERLAY);
        self.heading(paint, &layout)?;
        self.list(paint, &layout)?;
        self.footer(paint, &layout, self.can_save)
    }

    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        self.error.take().map(|error| {
            (
                "Open With",
                match error {
                    -13 => "Permission denied.",
                    -2 => "The selected application or file was not found.",
                    _ => "Could not open the file with the selected application.",
                },
            )
        })
    }

    fn error(&mut self, error: i64) {
        self.error = Some(error);
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<bool> {
        match op {
            WINDOW_CONFIGURE => self.configure(size),
            WINDOW_RESET => self.reset_input(),
            _ => {}
        }
        let layout = Layout::new(size);
        self.scroll = self.extent(&layout);
        let len = self.chooser.len();
        if self.scroll.end() != 0 {
            let r = layout.list_body();
            let x = (a as u32 as i32).saturating_sub(r.x as i32);
            let y = ((a >> 32) as i32).saturating_sub(r.y as i32);
            let at = u64::from(x as u32) | (u64::from(y as u32) << 32);
            if (op != WINDOW_WHEEL || point(a).is_some_and(|(x, y)| contains(r, x, y)))
                && self.scroll.event(op, at, b, r.width, r.height)
            {
                self.armed = None;
                return Input::None;
            }
        }
        match (op, a, b) {
            (WINDOW_KEY, 1, 1) => return Input::Cancel,
            (WINDOW_KEY, 28, 1) if len != 0 => return Input::Choose(false),
            (WINDOW_KEY, code @ (103 | 108), 1 | 2) => {
                let step = if code == 103 { -1 } else { 1 };
                let index = self
                    .chooser
                    .selected
                    .saturating_add_signed(step)
                    .min(len.saturating_sub(1));
                self.chooser.selected = index;
                self.reveal(&layout);
            }
            (WINDOW_BUTTON, _, _) if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = point(a).and_then(|(x, y)| {
                    layout.hit(x, y, self.scroll.top, len, self.scroll.end() != 0)
                });
                if b >> 32 == 1 {
                    self.armed = hit;
                } else if hit == self.armed.take() {
                    match hit {
                        Some(Target::Once) if len != 0 => return Input::Choose(false),
                        Some(Target::Default) if len != 0 && self.can_save => {
                            return Input::Choose(true);
                        }
                        Some(Target::Close) => return Input::Cancel,
                        Some(Target::Row(index)) => self.chooser.selected = index,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Input::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooser_rows_and_dismissal_targets_fit_resized_windows() {
        for size in [(104, 64), (308, 156), (688, 346), (704, 424)] {
            let layout = Layout::new(size);
            let rows = layout.rows(true);
            let row = layout.hit(rows.x + 1, rows.y, 2, 10, true);
            assert!(matches!(row, Some(Target::Row(2))));
            assert!(
                layout
                    .buttons
                    .iter()
                    .all(|(_, r)| r.y >= rows.y + rows.height)
            );
        }
    }
}
