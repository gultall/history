//! Opaque software chrome. Rectangles are clipped before any framebuffer access.

#[cfg(any(test, m17_test))]
#[path = "../lib/ui/chrome.rs"]
#[allow(dead_code)]
mod chrome;
#[cfg(not(any(test, m17_test)))]
use crate::ui_font::chrome;

#[path = "../../core/src/font.rs"]
mod font;

#[cfg(not(desktop_shell_payload))]
use super::{
    ImageRef,
    switcher::TITLE_HEIGHT,
    window::{BORDER, Chrome, Control, Snapshot, TITLE_BAR},
};
#[cfg(desktop_shell_payload)]
use super::{
    access_dialog::{self, Layout},
    appearance::{self, Appearance},
    decimal,
    desktop_shell::{
        BATTERY_ICON_SLOT, Item, LOG_OUT, Notice, ShellView, TASKBAR, Taskbar, actions,
    },
    launcher_catalog::{Catalog, Icon},
    run_as,
};
use crate::desktop_geometry::Rect;
use crate::shell_protocol::ICON_SIDE;
#[cfg(desktop_shell_payload)]
use crate::{
    Task,
    desktop_items::{artwork_bounds, label_bounds},
    image::Image,
};

#[cfg(desktop_shell_payload)]
#[derive(Clone, Copy)]
enum MenuSymbol {
    Search,
    Settings,
    Lock,
    LogOut,
    Shutdown,
    Restart,
}

const TEXT: u32 = 0x00edf1f5;
const CHARCOAL: u32 = 0x001d2839;
#[cfg(desktop_shell_payload)]
const BLUE: u32 = 0x001e4d99;
#[cfg(desktop_shell_payload)]
const CLOSE_RED: u32 = 0x00a82e3b;
#[cfg(not(desktop_shell_payload))]
const CONTROL_GLYPH: u32 = 0x00ffffff;
const HIGHLIGHT: u32 = 0x0065768e;
const SHADE: u32 = 0x000b111d;
#[cfg(desktop_shell_payload)]
pub(super) const BATTERY_ATLAS_SIZE: (usize, usize) = (32, 32 * 7);

#[cfg(not(any(test, m17_test)))]
const CHROME_PX: u32 = 13;
#[cfg(not(any(test, m17_test)))]
pub(super) const FONT_WORK: usize = 2 * 1024 * 1024;
#[cfg(not(any(test, m17_test)))]
pub(super) const FONT_CACHE: usize = 512 * 1024;

pub(super) struct ChromeFont {
    #[cfg(not(any(test, m17_test)))]
    font: Option<gultall_text::Font>,
}

impl ChromeFont {
    pub const fn bitmap() -> Self {
        Self {
            #[cfg(not(any(test, m17_test)))]
            font: None,
        }
    }

    #[cfg(not(any(test, m17_test)))]
    pub fn from_font(mut font: gultall_text::Font) -> gultall_text::Result<Self> {
        // Warm printable ASCII and the em dash at the default chrome size so
        // ordinary labels hit the cache immediately. Other admitted Unicode
        // scalars rasterize on demand within the font's work and LRU cache
        // budgets.
        for ch in (' '..='~').chain(['—']) {
            let glyph = font.glyph(CHROME_PX, ch)?;
            if glyph.missing() || glyph.mask_bytes() > 2048 {
                return Err(-74);
            }
        }
        Ok(Self { font: Some(font) })
    }

    #[cfg(desktop_shell_payload)]
    fn desktop_advance(&mut self, ch: char) -> i32 {
        #[cfg(not(any(test, m17_test)))]
        if let Some(font) = &mut self.font {
            return font
                .advance(CHROME_PX, ch)
                .map_or(8, |units| (units + 63) / 64);
        }
        let _ = ch;
        12
    }

    #[cfg(desktop_shell_payload)]
    pub fn desktop_label<'a>(&mut self, cell: Rect, text: &'a [u8]) -> (Rect, &'a [u8], bool) {
        let limit = cell.w.saturating_sub(6);
        let text = core::str::from_utf8(text).unwrap_or("?");
        let dots = self.desktop_advance('.') * 3;
        let mut width = 0;
        let mut prefix = (0, 0);
        for (at, ch) in text.char_indices() {
            let next = width + self.desktop_advance(ch);
            if next > limit {
                return (
                    label_bounds(cell, prefix.1 + dots),
                    &text.as_bytes()[..prefix.0],
                    true,
                );
            }
            if next + dots <= limit {
                prefix = (at + ch.len_utf8(), next);
            }
            width = next;
        }
        (label_bounds(cell, width), text.as_bytes(), false)
    }
}

#[cfg(desktop_shell_payload)]
#[derive(Clone, Copy)]
pub(super) enum DesktopArtwork<'a> {
    Stock(&'a Image),
    Application(&'a Icon),
    Action(u64),
    Missing,
}

pub(super) struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
    height: usize,
    work_height: i32,
    clip: Rect,
    #[cfg(not(any(test, m17_test)))]
    chrome_font: &'a mut ChromeFont,
}

// The top-left pixel is the hot spot. Damage includes the one-pixel shadow.
#[cfg(not(desktop_shell_payload))]
const ARROW: [&[u8; 14]; 20] = [
    b"#             ",
    b"##            ",
    b"#+#           ",
    b"#++#          ",
    b"#+++#         ",
    b"#++++#        ",
    b"#+++++#       ",
    b"#++++++#      ",
    b"#+++++++#     ",
    b"#++++++++#    ",
    b"#+++++++++#   ",
    b"#++++++++++#  ",
    b"#+++++++++++# ",
    b"#+++++++######",
    b"#++++#++#     ",
    b"#+++# #++#    ",
    b"#++#  #++#    ",
    b"#+#    #++#   ",
    b"##     #++#   ",
    b"        ##    ",
];

#[cfg(not(desktop_shell_payload))]
fn arrow(x: usize, y: usize) -> u8 {
    ARROW
        .get(y)
        .and_then(|row| row.get(x))
        .copied()
        .unwrap_or(b' ')
}
#[cfg(not(desktop_shell_payload))]
pub(super) fn pointer_bounds(x: usize, y: usize) -> Rect {
    Rect::new(
        x as i32,
        y as i32,
        ARROW[0].len() as i32 + 1,
        ARROW.len() as i32 + 1,
    )
}

impl<'a> Canvas<'a> {
    #[cfg(desktop_shell_payload)]
    pub fn over_existing(
        pixels: &'a mut [u32],
        width: usize,
        height: usize,
        work_height: i32,
        chrome_font: &'a mut ChromeFont,
    ) -> Self {
        let mut canvas = Self::new(
            pixels,
            width,
            height,
            work_height,
            0,
            chrome_font,
            Rect::new(0, 0, 0, 0),
        );
        canvas.clip = Rect::new(0, 0, width as i32, height as i32);
        canvas
    }

    #[cfg(desktop_shell_payload)]
    pub fn desktop_icon(
        &mut self,
        cell: Rect,
        label: &[u8],
        artwork: DesktopArtwork<'_>,
        selected: bool,
        shortcut: bool,
    ) {
        let bottom = self.work_height;
        let art = artwork_bounds(cell);
        match artwork {
            DesktopArtwork::Stock(image) => {
                self.desktop_artwork(art, image.pixels(), image.size(), true, selected);
            }
            DesktopArtwork::Application(icon) => {
                self.desktop_artwork(art, &icon.0, (ICON_SIDE, ICON_SIDE), false, selected);
            }
            DesktopArtwork::Action(_) | DesktopArtwork::Missing => {
                let face = Rect::new(art.x + 6, art.y + 6, 32, 32);
                let (first, last) = match (artwork, selected) {
                    (_, true) => (0x478ed7, 0x234f9a),
                    (DesktopArtwork::Action(_), false) => (0xb85e5e, 0x7c3140),
                    _ => (0x8296ab, 0x374d66),
                };
                self.rounded_gradient(face, 6, first, last, bottom);
                match artwork {
                    DesktopArtwork::Action(action) => {
                        let symbol = if action == gultall_syscall::POWER_SHUTDOWN {
                            MenuSymbol::Shutdown
                        } else {
                            MenuSymbol::Restart
                        };
                        self.menu_symbol(symbol, face.x + 8, face.y + 8, bottom);
                    }
                    _ => self.text(face.x + 10, face.y + 8, 16, b"?", bottom),
                }
            }
        }
        if shortcut {
            let badge = Rect::new(art.x + 3, art.bottom() - 12, 12, 12);
            self.fill(badge, 0xeaf2fb, bottom);
            self.outline_color(badge, 0x3c597b, bottom);
            self.fill(Rect::new(badge.x + 3, badge.y + 6, 6, 2), 0x1b4a82, bottom);
            for step in 0..3 {
                self.fill(
                    Rect::new(badge.x + 6 + step, badge.y + 3 + step, 1, 2),
                    0x1b4a82,
                    bottom,
                );
            }
        }

        #[cfg(not(any(test, m17_test)))]
        let (area, text, truncated) = self.chrome_font.desktop_label(cell, label);
        #[cfg(any(test, m17_test))]
        let (area, text, truncated) = ChromeFont::bitmap().desktop_label(cell, label);

        if selected {
            self.fill(area, BLUE, bottom);
        }
        let x = area.x + 3;
        let y = area.y + 2;
        let width = area.w - 6;
        if !selected {
            self.text_color(x + 1, y + 1, width, text, bottom, 0x101720);
        }
        self.text_color(x, y, width, text, bottom, 0xffffff);
        if truncated {
            #[cfg(not(any(test, m17_test)))]
            let dots = self.chrome_font.desktop_advance('.') * 3;
            #[cfg(any(test, m17_test))]
            let dots = 36;
            if !selected {
                self.text_color(x + width - dots + 1, y + 1, dots, b"...", bottom, 0x101720);
            }
            self.text_color(x + width - dots, y, dots, b"...", bottom, 0xffffff);
        }
    }

    #[cfg(desktop_shell_payload)]
    fn desktop_artwork(
        &mut self,
        area: Rect,
        pixels: &[u32],
        (w, h): (usize, usize),
        premultiplied: bool,
        selected: bool,
    ) {
        let scale = w.max(h);
        let width = (area.w * w as i32 / scale as i32).max(1);
        let height = (area.h * h as i32 / scale as i32).max(1);
        let r = Rect::new(
            area.x + (area.w - width) / 2,
            area.y + (area.h - height) / 2,
            width,
            height,
        );
        let (left, top, right, bottom) = self.clipped(r, self.work_height);
        for y in top..bottom {
            for x in left..right {
                let sy = (y as i32 - r.y) as usize * h / height as usize;
                let sx = (x as i32 - r.x) as usize * w / width as usize;
                let src = pixels[sy * w + sx];
                let alpha = src >> 24;
                if alpha == 0 {
                    continue;
                }
                let dst = &mut self.pixels[y * self.width + x];
                let channel = |shift: u32| {
                    let mut from = (src >> shift) & 255;
                    if !premultiplied {
                        from = (from * alpha + 127) / 255;
                    }
                    if selected {
                        let tint = (0x2684f0u32 >> shift) & 255;
                        from = (from * 3 + (tint * alpha + 127) / 255 * 2 + 2) / 5;
                    }
                    (from + (((*dst >> shift) & 255) * (255 - alpha) + 127) / 255) << shift
                };
                *dst = channel(16) | channel(8) | channel(0);
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    fn command_icon(
        &mut self,
        row: Rect,
        icon: crate::desktop::menu_icon::MenuIcon<'_>,
        enabled: bool,
        bottom: i32,
    ) {
        if row.w < 30 || row.h < 14 {
            return;
        }
        crate::desktop::menu_icon::draw(icon, enabled, |x, y, w, h, c| {
            self.fill(
                Rect::new(
                    row.x + 5 + x as i32,
                    row.y + (row.h - 14) / 2 + y as i32,
                    w as i32,
                    h as i32,
                ),
                c,
                bottom,
            );
        });
    }

    #[cfg(desktop_shell_payload)]
    pub fn desktop_popup(
        &mut self,
        area: Rect,
        labels: &[(&[u8], crate::desktop::menu_icon::MenuIcon<'_>)],
        pressed: Option<usize>,
    ) {
        let bottom = self.work_height;
        self.fill(area, 0x213248, bottom);
        self.outline_color(area, 0x5c7492, bottom);
        for (index, &(label, icon)) in labels.iter().enumerate() {
            let row = Rect::new(area.x + 2, area.y + 2 + index as i32 * 26, area.w - 4, 26);
            if pressed == Some(index) {
                self.fill(row, 0x245789, bottom);
            }
            self.command_icon(row, icon, true, bottom);
            self.text(row.x + 26, row.y + 6, row.w - 30, label, bottom);
        }
    }

    pub fn new(
        pixels: &'a mut [u32],
        width: usize,
        height: usize,
        work_height: i32,
        background: u32,
        chrome_font: &'a mut ChromeFont,
        clip: Rect,
    ) -> Self {
        #[cfg(any(test, m17_test))]
        let _ = chrome_font;
        let mut canvas = Self {
            pixels,
            width,
            height,
            work_height,
            clip,
            #[cfg(not(any(test, m17_test)))]
            chrome_font,
        };
        canvas.fill(clip, background, height as i32);
        canvas
    }

    fn clipped(&self, r: Rect, bottom: i32) -> (usize, usize, usize, usize) {
        let clip =
            r.intersection(self.clip)
                .intersection(Rect::new(0, 0, self.width as i32, bottom));
        (
            clip.x as usize,
            clip.y as usize,
            clip.right() as usize,
            clip.bottom() as usize,
        )
    }

    fn fill(&mut self, r: Rect, color: u32, bottom: i32) {
        let (left, top, right, bottom) = self.clipped(r, bottom);
        if left >= right || top >= bottom {
            return;
        }
        for row in top..bottom {
            let offset = row * self.width;
            self.pixels[offset + left..offset + right].fill(color);
        }
    }

    fn bevel(&mut self, r: Rect, color: u32, bottom: i32) {
        self.fill(r, SHADE, bottom);
        self.fill(Rect::new(r.x, r.y, r.w - 1, r.h - 1), HIGHLIGHT, bottom);
        self.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2), color, bottom);
    }

    fn gradient(&mut self, rect: Rect, first: u32, last: u32, bottom: i32) {
        self.rounded_gradient(rect, 0, first, last, bottom);
    }

    fn rounded_gradient(&mut self, rect: Rect, radius: i32, first: u32, last: u32, bottom: i32) {
        if rect.empty() {
            return;
        }
        let radius = radius.min(rect.w.min(rect.h) / 2);
        let (_, top, _, end) = self.clipped(rect, bottom);
        let steps = (rect.h - 1).max(1) as u32;
        for y in top..end {
            let index = (y as i32 - rect.y) as u32;
            let channel = |shift| {
                let a = (first >> shift) & 255u32;
                let b = (last >> shift) & 255u32;
                (a * (steps - index) + b * index + steps / 2) / steps
            };
            let color = if first == last {
                first
            } else {
                channel(16) << 16 | channel(8) << 8 | channel(0)
            };
            let dy = (index as i32).min(rect.h - 1 - index as i32);
            let mut inset = 0;
            if dy < radius {
                let edge = radius - 1;
                let distance = edge - dy;
                while (edge - inset).pow(2) + distance.pow(2) > edge.pow(2) {
                    inset += 1;
                }
            }
            self.fill(
                Rect::new(rect.x + inset, y as i32, rect.w - 2 * inset, 1),
                color,
                bottom,
            );
        }
    }

    #[cfg(not(m17_test))]
    fn paint_chrome_line(
        origin_x: i64,
        text: &str,
        mut paint_glyph: impl FnMut(i64, char) -> Result<i32, i32>,
    ) {
        let mut advance = 0i64;
        // Traverse every scalar in these bounded chrome labels so glyphs with
        // negative left bearings (such as combining marks) still contribute
        // visible ink inside a partial damage clip whose right edge precedes
        // the glyph's pen origin.
        for ch in text.chars() {
            let pen = origin_x.saturating_add(advance / 64);
            let step = match paint_glyph(pen, ch) {
                Ok(step) => step,
                Err(_) => match paint_glyph(pen, '?') {
                    Ok(step) => step,
                    Err(_) => continue,
                },
            };
            advance = advance.saturating_add(i64::from(step));
        }
    }

    #[cfg(not(any(test, m17_test)))]
    fn draw_chrome_line(
        surface: &mut gultall_text::Surface<'_>,
        font: &mut gultall_text::Font,
        px: u32,
        origin: (i64, i64),
        text: &str,
        color: u32,
    ) {
        Self::paint_chrome_line(origin.0, text, |pen, ch| {
            let glyph = font.glyph(px, ch)?;
            surface.draw_glyph(pen, origin.1, &glyph, color);
            Ok(glyph.advance())
        });
    }

    fn text(&mut self, x: i32, y: i32, width: i32, text: &[u8], bottom: i32) {
        self.text_color(x, y, width, text, bottom, TEXT);
    }

    fn text_color(&mut self, x: i32, y: i32, width: i32, text: &[u8], bottom: i32, color: u32) {
        #[cfg(not(any(test, m17_test)))]
        {
            let (left, top, right, end) = self.clipped(Rect::new(x, y, width, 14), bottom);
            if left >= right || top >= end {
                return;
            }
            if let Some(font) = &mut self.chrome_font.font
                && let Ok(text) = core::str::from_utf8(text)
            {
                let start = top * self.width + left;
                let mut surface = gultall_text::Surface::new(
                    &mut self.pixels[start..],
                    right - left,
                    end - top,
                    self.width,
                )
                .expect("clip within framebuffer");
                let origin = (i64::from(x) - left as i64, i64::from(y) + 11 - top as i64);
                // Render UTF-8 scalars with bounded LRU cache and label-rectangle clipping.
                Self::draw_chrome_line(&mut surface, font, CHROME_PX, origin, text, color);
                return;
            }
        }
        if let Ok(text) = core::str::from_utf8(text) {
            for (i, ch) in text.chars().take((width.max(0) / 12) as usize).enumerate() {
                let b = if ch == '—' {
                    b'-'
                } else {
                    u8::try_from(ch).unwrap_or(b'?')
                };
                self.glyph(x + i as i32 * 12, y, b, color, bottom);
            }
        }
    }

    fn glyph(&mut self, x: i32, y: i32, b: u8, color: u32, bottom: i32) {
        for (row, bits) in font::glyph(b).into_iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) != 0 {
                    self.fill(
                        Rect::new(x + col * 2, y + row as i32 * 2, 2, 2),
                        color,
                        bottom,
                    );
                }
            }
        }
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn window(
        &mut self,
        chrome: Chrome,
        active: bool,
        maximized: bool,
        surface: &ImageRef,
        icon: Option<&ImageRef>,
    ) {
        let bottom = self.work_height;
        let r = chrome.bounds;
        if r.intersection(self.clip).empty() {
            return;
        }
        let client = r.content();
        let (rim, shade) = if active {
            (0x00839aba, 0x004a5e7b)
        } else {
            (0x006b7a90, 0x00424d60)
        };
        let radius: i32 = if maximized { 0 } else { 8 };
        self.rounded_gradient(r, radius, rim, shade, bottom);
        self.rounded_gradient(
            Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
            (radius - 1).max(0),
            SHADE,
            SHADE,
            bottom,
        );
        self.rounded_gradient(
            Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4),
            (radius - 2).max(0),
            chrome::PANEL.0,
            chrome::PANEL.1,
            bottom,
        );
        let (first, last) = if active {
            chrome::ACTIVE
        } else {
            chrome::INACTIVE
        };
        self.gradient(
            Rect::new(client.x, r.y + BORDER, client.w, TITLE_BAR),
            first,
            last,
            bottom,
        );
        let controls = chrome.controls();
        let title_end = controls
            .first()
            .map_or(client.right(), |control| control.bounds(r).x);
        let mut title_x = client.x + 5;
        if let Some(icon) = icon.filter(|_| title_end - client.x >= 42) {
            self.icon_pixels(
                Rect::new(title_x, r.y + BORDER, 16, TITLE_BAR),
                icon.pixels(),
                bottom,
            );
            title_x += 22;
        }
        self.text(
            title_x,
            r.y + BORDER + 5,
            title_end - title_x - 3,
            chrome.title.text(),
            bottom,
        );
        for &control in controls {
            self.title_control(control, control.bounds(r), active, maximized, bottom);
        }

        self.fill(client, SHADE, bottom);
        let size = surface.info();
        self.surface(client, surface.pixels(), size.width, size.height);
    }

    #[cfg(not(desktop_shell_payload))]
    fn title_control(
        &mut self,
        control: Control,
        r: Rect,
        active: bool,
        maximized: bool,
        bottom: i32,
    ) {
        if r.w < 4 {
            return;
        }
        let (edge, highlight, top, base) = match (control, active) {
            (Control::Close, true) => (0x722237, 0xcf5864, 0xb93d50, 0x9c2c3d),
            (Control::Close, false) => (0x56313b, 0x9d5963, 0x894451, 0x713540),
            (_, true) => (0x112c59, 0x3b69ab, 0x265496, 0x1a3f79),
            (_, false) => (0x222c3b, 0x526078, 0x414e62, 0x313d50),
        };

        // Thin rim and stepped corners sit within the title bar.
        self.fill(Rect::new(r.x + 2, r.y, r.w - 4, r.h), edge, bottom);
        self.fill(Rect::new(r.x, r.y + 2, r.w, r.h - 4), edge, bottom);
        self.gradient(
            Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
            top,
            base,
            bottom,
        );
        self.fill(Rect::new(r.x + 2, r.y, r.w - 4, 1), highlight, bottom);

        if r.w < 12 {
            return;
        }
        let x = r.x + r.w / 2;
        let y = r.y + r.h / 2;
        let glyph = if active { CONTROL_GLYPH } else { TEXT };
        match control {
            Control::Minimize => self.fill(Rect::new(x - 5, y, 10, 2), glyph, bottom),
            Control::MaximizeRestore if maximized => {
                self.fill(Rect::new(x - 2, y - 5, 7, 1), glyph, bottom);
                self.fill(Rect::new(x + 4, y - 4, 1, 6), glyph, bottom);
                self.outline_color(Rect::new(x - 5, y - 2, 8, 7), glyph, bottom);
            }
            Control::MaximizeRestore => {
                self.outline_color(Rect::new(x - 5, y - 4, 10, 9), glyph, bottom);
            }
            Control::Close => {
                for step in 0..9 {
                    self.fill(Rect::new(x - 5 + step, y - 4 + step, 2, 1), glyph, bottom);
                    self.fill(Rect::new(x + 3 - step, y - 4 + step, 2, 1), glyph, bottom);
                }
            }
        }
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn surface(&mut self, area: Rect, pixels: &[u32], w: usize, h: usize) {
        let content = Rect::new(area.x, area.y, area.w.min(w as i32), area.h.min(h as i32));
        let (left, top, right, bottom) = self.clipped(content, self.work_height);
        if left < right {
            for y in top..bottom {
                let dst = y * self.width + left;
                let src = (y as i32 - area.y) as usize * w + (left as i32 - area.x) as usize;
                self.pixels[dst..dst + right - left]
                    .copy_from_slice(&pixels[src..src + right - left]);
            }
        }
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn overlay(&mut self, pixels: &[u32], bounds: Rect) {
        let (left, top, right, bottom) = self.clipped(bounds, self.height as i32);
        if right <= left {
            return;
        }
        for y in top..bottom {
            let start = y * self.width + left;
            let end = start + right - left;
            for (dst, &src) in self.pixels[start..end].iter_mut().zip(&pixels[start..end]) {
                if src != crate::shell_protocol::TRANSPARENT {
                    *dst = src;
                }
            }
        }
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn pointer(&mut self, x: usize, y: usize, alternate: bool) {
        let cursor = pointer_bounds(x, y);
        let (left, top, right, bottom) = self.clipped(cursor, self.height as i32);
        let face = if alternate { 0xf0a241 } else { 0xffffff };
        for row in top..bottom {
            for col in left..right {
                let (dx, dy) = (col - x, row - y);
                let pixel = &mut self.pixels[row * self.width + col];
                *pixel = match arrow(dx, dy) {
                    b'#' => 0x0c1520,
                    b'+' => face,
                    _ if dx > 0 && dy > 0 && arrow(dx - 1, dy - 1) != b' ' => {
                        (*pixel & 0xfefefe) >> 1
                    }
                    _ => continue,
                };
            }
        }
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn task_preview(
        &mut self,
        preview: super::hover::Preview,
        windows: &Snapshot,
        images: &[Option<ImageRef>],
        icons: &[Option<ImageRef>],
    ) {
        let bottom = self.work_height;
        let card = preview.bounds(self.width as i32, bottom);
        let clip = self.clip;
        if clip.intersection(card).empty() {
            return;
        }
        self.clip = clip.intersection(card);
        self.bevel(card, 0x00343840, bottom);
        let index = preview.index;
        if let Some(image) = &images[index] {
            self.preview(
                Rect::new(card.x + 8, card.y + 8, card.w - 16, card.h - 54),
                image,
                bottom,
            );
        }
        let label = Rect::new(card.x + 8, card.bottom() - 35, card.w - 16, 24);
        if let Some(icon) = &icons[index] {
            self.icon_pixels(label, icon.pixels(), bottom);
        } else {
            self.outline_color(Rect::new(label.x + 3, label.y + 5, 17, 14), TEXT, bottom);
        }
        let text = core::str::from_utf8(windows.switch_chrome(index).title.text()).unwrap();
        let width = label.w - 30;
        let x = label.x + 30;
        // A managed title can contain 36 bytes. Wrap long labels at a
        // scalar boundary instead of clipping them as on a task button.
        let bitmap_width = 12 * text.chars().count() as i32;
        #[cfg(not(any(test, m17_test)))]
        let measured = self
            .chrome_font
            .font
            .as_mut()
            .and_then(|font| font.measure(CHROME_PX, text).ok())
            .map_or(bitmap_width, |n| ((n + 63) / 64) as i32);
        #[cfg(any(test, m17_test))]
        let measured = bitmap_width;
        if measured > width - 2 {
            let split = text
                .char_indices()
                .nth(text.chars().count() / 2)
                .map_or(0, |(i, _)| i);
            let (first, second) = text.as_bytes().split_at(split);
            self.text(x, label.y - 3, width, first, bottom);
            self.text(x, label.y + 13, width, second, bottom);
        } else {
            self.text(x, label.y + 5, width, text.as_bytes(), bottom);
        }
        self.clip = clip;
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn switcher(
        &mut self,
        windows: &Snapshot,
        images: &[Option<ImageRef>],
        icons: &[Option<ImageRef>],
    ) {
        let bottom = self.work_height;
        let Some(layout) = windows.switch_layout(self.width as i32, bottom) else {
            return;
        };
        let r = layout.bounds;
        if r.intersection(self.clip).empty() {
            return;
        }
        // Clip every card and label to the overlay on small modes.
        let clip = self.clip;
        self.clip = clip.intersection(r);
        self.bevel(r, CHARCOAL, bottom);
        self.bevel(
            Rect::new(r.x + 1, r.y + 1, r.w - 2, TITLE_HEIGHT),
            0x00152d67,
            bottom,
        );
        self.text(r.x + 12, r.y + 7, r.w - 24, b"Switch windows", bottom);
        for at in layout.first..layout.end {
            let index = windows.switch_order[at];
            let icon = &icons[index];
            let card = layout.card(at);
            self.clip = clip.intersection(card);
            let selected = windows.switch_selected == at;
            self.bevel(card, if selected { 0x001c4ba0 } else { 0x00343840 }, bottom);
            if selected {
                self.outline_color(card, 0x007ebdff, bottom);
            }
            let label = Rect::new(card.x + 8, card.bottom() - 27, card.w - 16, 24);
            if let Some(image) = &images[index] {
                let preview = Rect::new(card.x + 8, card.y + 8, card.w - 16, card.h - 38);
                self.preview(preview, image, bottom);
            }
            if let Some(icon) = icon {
                self.icon_pixels(label, icon.pixels(), bottom);
            } else {
                self.outline_color(Rect::new(label.x + 3, label.y + 5, 17, 14), TEXT, bottom);
            }
            self.text(
                label.x + 27,
                label.y + 5,
                label.w - 27,
                windows.switch_chrome(index).title.text(),
                bottom,
            );
        }
        self.clip = clip.intersection(r);
        let footer = r.bottom() - 23;
        if footer > r.y + TITLE_HEIGHT {
            self.fill(Rect::new(r.x + 12, footer, r.w - 24, 1), HIGHLIGHT, bottom);
            self.text(
                r.x + 12,
                footer + 5,
                r.w - 24,
                b"Tab to cycle   |   Release Alt to switch",
                bottom,
            );
        }
        self.clip = clip;
    }

    fn outline_color(&mut self, r: Rect, color: u32, bottom: i32) {
        self.fill(Rect::new(r.x, r.y, r.w, 1), color, bottom);
        self.fill(Rect::new(r.x, r.bottom() - 1, r.w, 1), color, bottom);
        self.fill(Rect::new(r.x, r.y, 1, r.h), color, bottom);
        self.fill(Rect::new(r.right() - 1, r.y, 1, r.h), color, bottom);
    }

    #[cfg(not(desktop_shell_payload))]
    fn preview(&mut self, available: Rect, image: &ImageRef, bottom: i32) {
        if available.empty() {
            return;
        }
        let (w, h) = (image.info().width, image.info().height);
        let (limit_w, limit_h) = (available.w as usize, available.h as usize);
        let (width, height) = if w * limit_h > h * limit_w {
            (limit_w, (h * limit_w / w).max(1))
        } else {
            ((w * limit_h / h).max(1), limit_h)
        };
        // At most one sample per damaged destination pixel.
        let r = Rect::new(
            available.x + (available.w - width as i32) / 2,
            available.y + (available.h - height as i32) / 2,
            width as i32,
            height as i32,
        );
        let (left, top, right, end) = self.clipped(r, bottom);
        let pixels = image.pixels();
        for y in top..end {
            let src_row = (y as i32 - r.y) as usize * h / height * w;
            for x in left..right {
                let src_x = (x as i32 - r.x) as usize * w / width;
                self.pixels[y * self.width + x] = pixels[src_row + src_x];
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    fn icon(&mut self, rect: Rect, icon: &Icon, bottom: i32) {
        self.icon_pixels(rect, &icon.0, bottom);
    }

    fn icon_pixels(&mut self, rect: Rect, pixels: &[u32], bottom: i32) {
        self.straight_icon(rect, pixels, ICON_SIDE, bottom);
    }

    fn straight_icon(&mut self, rect: Rect, pixels: &[u32], side: usize, bottom: i32) {
        self.paint_icon_pixels(rect, pixels, side, bottom, |src, dst| {
            let alpha = src >> 24;
            let blend = |shift: u32| {
                let from = (src >> shift) & 255;
                let to = (dst >> shift) & 255;
                ((from * alpha + to * (255 - alpha) + 127) / 255) << shift
            };
            blend(16) | blend(8) | blend(0)
        });
    }

    fn paint_icon_pixels(
        &mut self,
        rect: Rect,
        pixels: &[u32],
        source_side: usize,
        bottom: i32,
        blend: impl Fn(u32, u32) -> u32,
    ) {
        let side = (source_side as i32).min(rect.h).min(rect.w);
        if side <= 0 {
            return;
        }
        let r = Rect::new(rect.x, rect.y + (rect.h - side) / 2, side, side);
        let (left, top, right, end) = self.clipped(r, bottom);
        for y in top..end {
            for x in left..right {
                let sy = (y as i32 - r.y) as usize * source_side / side as usize;
                let sx = (x as i32 - r.x) as usize * source_side / side as usize;
                let src = pixels[sy * source_side + sx];
                let pixel = &mut self.pixels[y * self.width + x];
                *pixel = blend(src, *pixel);
            }
        }
    }

    /// Map trusted, embedded RGB or RGBA artwork into the current damage clip.
    #[cfg(desktop_shell_payload)]
    fn access_art<const BPP: usize>(
        &mut self,
        target: Rect,
        source: &[u8],
        (width, height): (usize, usize),
    ) {
        let (left, top, right, bottom) = self.clipped(target, self.height as i32);
        for y in top..bottom {
            let row = (y as i32 - target.y) as usize * height / target.h as usize * width;
            for x in left..right {
                let column = (x as i32 - target.x) as usize * width / target.w as usize;
                let from = (row + column) * BPP;
                let rgb = &source[from..from + BPP];
                let pixel = &mut self.pixels[y * self.width + x];
                if BPP == 3 || rgb[3] == 255 {
                    *pixel = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
                } else if rgb[3] != 0 {
                    let alpha = u32::from(rgb[3]);
                    let blend = |channel: usize, shift: u32| {
                        let background = (*pixel >> shift) & 255;
                        (u32::from(rgb[channel]) * alpha + background * (255 - alpha) + 127) / 255
                    };
                    *pixel = blend(0, 16) << 16 | blend(1, 8) << 8 | blend(2, 0);
                }
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    fn access_label(&mut self, r: Rect, px: u32, text: &[u8], color: u32, centered: bool) {
        let bottom = self.height as i32;
        #[cfg(not(any(test, m17_test)))]
        {
            let (left, top, right, end) = self.clipped(r, bottom);
            if left >= right || top >= end {
                return;
            }
            if let Some(font) = &mut self.chrome_font.font
                && let Ok(text) = core::str::from_utf8(text)
            {
                let center = if centered {
                    let advance = font.measure(px, text).unwrap_or(i64::from(r.w) * 64);
                    (i64::from(r.w) - advance / 64).max(0) / 2
                } else {
                    0
                };
                let mut surface = gultall_text::Surface::new(
                    &mut self.pixels[top * self.width + left..],
                    right - left,
                    end - top,
                    self.width,
                )
                .expect("clip within framebuffer");
                let baseline = i64::from(r.y + r.h / 2) + i64::from(px) / 3;
                let origin = (i64::from(r.x) + center - left as i64, baseline - top as i64);
                Self::draw_chrome_line(&mut surface, font, px, origin, text, color);
                return;
            }
        }
        let _ = px;
        if let Ok(text) = core::str::from_utf8(text) {
            let count = text.chars().count() as i32;
            let x = if centered {
                r.x + ((r.w - 12 * count) / 2).max(0)
            } else {
                r.x
            };
            for (i, ch) in text
                .chars()
                .take(((r.right() - x) / 12).max(0) as usize)
                .enumerate()
            {
                let byte = if ch == '—' {
                    b'-'
                } else {
                    u8::try_from(ch).unwrap_or(b'?')
                };
                self.glyph(x + i as i32 * 12, r.y + (r.h - 14) / 2, byte, color, bottom);
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn access_dialog(&mut self, dialog: super::Dialog, account: Option<&super::Title>) {
        const WALLPAPER: &[u8; 600 * 350 * 3] = include_bytes!("art/sas-wallpaper.rgb");
        const PANEL: &[u8; Layout::WIDTH * Layout::HEIGHT * 4] =
            include_bytes!("art/sas-panel.rgba");
        let (width, height) = (self.width as i32, self.height as i32);
        let layout = Layout::new(width, height);
        self.access_art::<3>(Rect::new(0, 0, width, height), WALLPAPER, (600, 350));
        self.access_art::<4>(layout.panel, PANEL, (Layout::WIDTH, Layout::HEIGHT));

        const PREFIX: &[u8] = b"You are signed in as ";
        let mut line = [0; PREFIX.len() + super::WINDOW_TITLE_MAX + 1];
        let subtitle = account.map_or(&[][..], |account| {
            let name = account.text();
            let end = PREFIX.len() + name.len();
            line[..PREFIX.len()].copy_from_slice(PREFIX);
            line[PREFIX.len()..end].copy_from_slice(name);
            line[end] = b'.';
            &line[..=end]
        });
        for (r, size, text, color, centered) in [
            (
                layout.rect(143, 33, 320, 30),
                13,
                b"Gultall Security".as_slice(),
                0xffffff,
                false,
            ),
            (
                layout.rect(181, 73, 292, 24),
                18,
                b"Session options".as_slice(),
                0xf0f4f8,
                false,
            ),
            (layout.rect(181, 96, 292, 17), 12, subtitle, 0xbdcbd9, false),
        ] {
            self.access_label(r, layout.px(size).max(1) as u32, text, color, centered);
        }
        for (index, label) in access_dialog::LABELS.into_iter().enumerate() {
            let button = layout.button(index);
            let cancel = index == access_dialog::CANCEL;
            let label_bounds = if cancel {
                button
            } else {
                let inset = layout.px(44);
                Rect::new(
                    button.x + inset,
                    button.y,
                    button.w - inset - layout.px(6),
                    button.h,
                )
            };
            self.access_label(
                label_bounds,
                layout.px(13).max(1) as u32,
                label,
                0xf0f4f8,
                cancel,
            );
        }
        let selected = layout.button(dialog.selected);
        let corner = layout.px(3).max(1);
        let stroke = layout.px(2).max(1);
        for edge in [
            Rect::new(
                selected.x + corner,
                selected.y,
                selected.w - 2 * corner,
                stroke,
            ),
            Rect::new(
                selected.x + corner,
                selected.bottom() - stroke,
                selected.w - 2 * corner,
                stroke,
            ),
            Rect::new(
                selected.x,
                selected.y + corner,
                stroke,
                selected.h - 2 * corner,
            ),
            Rect::new(
                selected.right() - stroke,
                selected.y + corner,
                stroke,
                selected.h - 2 * corner,
            ),
        ] {
            self.fill(edge, 0x5ac5ff, height);
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn shell<'b>(
        &mut self,
        shell: ShellView,
        taskbar: Taskbar,
        catalog: Option<&Catalog>,
        tasks: impl Iterator<Item = Task<'b>>,
        active: Option<usize>,
        appearance: &Appearance,
    ) {
        let top = self.work_height;
        let bottom = self.height as i32;
        let panel = Rect::new(0, top, self.width as i32, TASKBAR);
        self.bevel(panel, CHARCOAL, bottom);
        self.gradient(
            Rect::new(1, top + 1, panel.w - 2, panel.h - 2),
            chrome::PANEL.0,
            chrome::PANEL.1,
            bottom,
        );
        let menu = Rect::new(4, top + 4, taskbar.menu_width - 8, TASKBAR - 8);
        self.rounded_control(
            menu,
            6,
            0x657995,
            if shell.menu.open {
                chrome::ACTIVE
            } else {
                chrome::INACTIVE
            },
            bottom,
        );
        let icon = Rect::new(menu.x + 5, menu.y + 3, 24, menu.h - 6);
        if let Some(image) = &appearance.icon {
            self.paint_icon_pixels(icon, image, ICON_SIDE, bottom, appearance::composite);
        } else {
            self.pine(icon, bottom);
        }
        self.text(
            menu.x + 35,
            menu.y + (menu.h - 14) / 2,
            menu.w - 52,
            appearance.options.label(),
            bottom,
        );
        for row in 0..4 {
            self.fill(
                Rect::new(
                    menu.right() - 13 + row,
                    menu.y + menu.h / 2 - 1 + row,
                    7 - 2 * row,
                    1,
                ),
                TEXT,
                bottom,
            );
        }
        let separators = [taskbar.menu_width + 1, taskbar.task_start() - 3];
        for &x in &separators[..if taskbar.quick_count == 0 { 1 } else { 2 }] {
            self.fill(Rect::new(x, top + 8, 1, TASKBAR - 16), HIGHLIGHT, bottom);
        }
        if let Some(catalog) = catalog {
            for (ordinal, &index) in catalog.pins.iter().take(taskbar.quick_count).enumerate() {
                let rect = taskbar.quick(ordinal);
                self.bevel(rect, 0x00233043, bottom);
                let image = catalog.apps[index]
                    .icon
                    .as_ref()
                    .unwrap_or(&catalog.generic);
                self.icon(
                    Rect::new(rect.x + 2, rect.y, rect.w - 4, rect.h),
                    image,
                    bottom,
                );
            }
        }
        for task in tasks {
            let r = task.bounds;
            let (rim, face) = if active == Some(task.index) {
                (0x004675c1, chrome::ACTIVE)
            } else if task.minimized {
                (0x00384558, (0x001b2638, 0x00111b2a))
            } else {
                (0x005a6c87, chrome::INACTIVE)
            };
            self.rounded_control(r, 6, rim, face, bottom);
            let icon = task
                .icon
                .or_else(|| catalog.map(|apps| &apps.generic.0[..]));
            let text_x = if let Some(icon) = icon {
                let size = (r.w - 8).clamp(0, 22);
                self.icon_pixels(Rect::new(r.x + 4, r.y + 2, size, r.h - 4), icon, bottom);
                r.x + size + 7
            } else {
                r.x + 7
            };
            self.text(
                text_x,
                r.y + (r.h - 14) / 2,
                r.right() - text_x - 5,
                task.title.text(),
                bottom,
            );
        }
        let status = taskbar.clock();
        if let Some(x) = taskbar.status_divider() {
            self.fill(Rect::new(x, top + 8, 1, TASKBAR - 16), HIGHLIGHT, bottom);
        }
        if !status.empty() {
            self.fill(
                Rect::new(status.x, top + 8, 1, TASKBAR - 16),
                HIGHLIGHT,
                bottom,
            );
            let line = |row| Rect::new(status.x + 4, row, status.w - 8, 15);
            let labels = shell.clock_options.labels(shell.clock);
            let start =
                if shell.clock.is_some() && shell.clock_options.date && shell.clock_options.time {
                    status.y + 1
                } else {
                    status.y + (status.h - 15) / 2
                };
            for (index, label) in labels.enumerate() {
                self.access_label(
                    line(start + index as i32 * 15),
                    shell.clock_options.label_pixels(shell.clock, index),
                    label.as_str().as_bytes(),
                    TEXT,
                    true,
                );
            }
        }
        if let Some(notice) = shell.notice {
            self.notice(notice);
        }
        if shell.menu.open {
            self.menu(shell, catalog, top);
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn clock_flyout(
        &mut self,
        flyout: crate::clock_flyout::Flyout,
        local: Option<crate::local_clock::Local>,
        style: crate::local_clock::Options,
    ) {
        use crate::{
            clock_flyout::{Action, Flyout},
            local_clock as clock,
        };
        use core::fmt::Write;
        let bottom = self.work_height;
        let r = Flyout::layout(self.width as i32, bottom);
        self.menu_panel(r, bottom);
        let top = Rect::new(r.x + 3, r.y + 3, r.w - 6, 27);
        self.gradient(top, 0x234f9e, 0x0c2d64, bottom);
        self.access_label(
            Rect::new(top.x + 8, top.y, top.w - 16, top.h),
            15,
            local.map_or(b"Date and Time".as_slice(), |t| {
                clock::DAYS[t.weekday as usize].as_bytes()
            }),
            TEXT,
            true,
        );
        for (action, label) in [
            (Action::Previous, &b"<"[..]),
            (Action::Next, &b">"[..]),
            (Action::Close, &b"X"[..]),
            (Action::Settings, &b"Change date and time settings..."[..]),
        ] {
            let button = Flyout::control(r, action);
            if action == Action::Close {
                self.bevel(button, CLOSE_RED, bottom);
            } else {
                let (rim, top, end) = if flyout.focused(action) {
                    chrome::PRIMARY_BUTTON
                } else {
                    chrome::BUTTON
                };
                self.rounded_gradient(button, 4, rim, 0x536980, bottom);
                self.rounded_gradient(
                    Rect::new(button.x + 1, button.y + 1, button.w - 2, button.h - 2),
                    3,
                    top,
                    end,
                    bottom,
                );
            }
            self.access_label(
                button,
                if action == Action::Settings { 15 } else { 13 },
                label,
                TEXT,
                true,
            );
        }
        let mut month = clock::Text::<24>::new();
        write!(
            month,
            "{} {}",
            clock::MONTHS[flyout.month as usize - 1],
            flyout.year
        )
        .unwrap();
        self.access_label(
            Rect::new(r.x + 39, r.y + 40, 140, 24),
            14,
            month.as_str().as_bytes(),
            TEXT,
            true,
        );
        for (column, day) in [b"Su", b"Mo", b"Tu", b"We", b"Th", b"Fr", b"Sa"]
            .iter()
            .enumerate()
        {
            let cell = Rect::new(r.x + 11 + column as i32 * 28, r.y + 69, 28, 21);
            self.access_label(cell, 13, *day, TEXT, true);
        }
        let first = clock::first_weekday(flyout.year, flyout.month);
        for day in 1..=clock::days(flyout.year, flyout.month) {
            let index = (day + first - 1) as i32;
            let cell = Rect::new(
                r.x + 11 + (index % 7) * 28,
                r.y + 90 + (index / 7) * 19,
                28,
                19,
            );
            if local.is_some_and(|t| (t.year, t.month, t.day) == (flyout.year, flyout.month, day)) {
                self.bevel(cell, BLUE, bottom);
            }
            let mut label = clock::Text::<2>::new();
            write!(label, "{day}").unwrap();
            self.access_label(cell, 13, label.as_str().as_bytes(), TEXT, true);
        }
        if r.w >= 330 && r.h >= 212 {
            let center = (r.x + (220 + r.w) / 2, r.y + 104);
            let side = clock::FACE_SIDE as i32;
            self.access_art::<4>(
                Rect::new(center.0 - side / 2, center.1 - side / 2, side, side),
                clock::FACE,
                (clock::FACE_SIDE, clock::FACE_SIDE),
            );
            clock::hands(local, |x, y, color| {
                self.fill(Rect::new(center.0 + x, center.1 + y, 1, 1), color, bottom)
            });
            let clock_area = Rect::new(r.x + 215, r.y + 164, r.w - 215, 20);
            if let Some(local) = local {
                self.access_label(
                    clock_area,
                    15,
                    local.time(style).as_str().as_bytes(),
                    TEXT,
                    true,
                );
                self.access_label(
                    Rect::new(clock_area.x, clock_area.y + 22, clock_area.w, 17),
                    12,
                    local.zone().as_str().as_bytes(),
                    0x00b0c5dc,
                    true,
                );
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn battery_status(&mut self, slot: Rect, power: crate::PowerStatus, atlas: Option<&Image>) {
        use core::fmt::Write;
        if slot.empty() {
            return;
        }
        let x = slot.x + 4;
        let low = power.low();
        if let Some(atlas) = atlas {
            let side = BATTERY_ATLAS_SIZE.0;
            let tile = side * side;
            let artwork = Rect::new(
                x,
                slot.y + (slot.h - side as i32) / 2,
                side as i32,
                side as i32,
            );
            let gauge = if low {
                5
            } else {
                usize::from(power.charge.unwrap_or(0)).div_ceil(25)
            };
            let pixels = atlas.pixels();
            self.paint_icon_pixels(
                artwork,
                &pixels[gauge * tile..][..tile],
                side,
                self.height as i32,
                appearance::composite,
            );
            if power.ac == Some(true) {
                self.paint_icon_pixels(
                    artwork,
                    &pixels[6 * tile..][..tile],
                    side,
                    self.height as i32,
                    appearance::composite,
                );
            }
        }
        if slot.w > BATTERY_ICON_SLOT {
            let mut label = crate::local_clock::Text::<4>::new();
            if let Some(charge) = power.charge {
                write!(label, "{charge}%").unwrap();
            }
            let text = if power.charge.is_some() {
                label.as_str()
            } else {
                "—"
            };
            let color = if low { 0x00ffc077 } else { TEXT };
            self.access_label(
                Rect::new(x + 32, slot.y, slot.w - 36, slot.h),
                12,
                text.as_bytes(),
                color,
                true,
            );
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn tray_icon(&mut self, slot: Rect, icon: &crate::tray_wire::Icon) {
        let side = crate::tray_wire::SIDE;
        let artwork = Rect::new(
            slot.x + (slot.w - side as i32) / 2,
            slot.y,
            side as i32,
            slot.h,
        );
        self.straight_icon(artwork, &icon.pixels, side, self.height as i32);
    }

    #[cfg(desktop_shell_payload)]
    pub fn menu_rule(&mut self, row: Rect, gap: i32) {
        self.fill(
            Rect::new(row.x, row.y - gap / 2 - 1, row.w, 1),
            HIGHLIGHT,
            self.work_height,
        );
    }

    #[cfg(desktop_shell_payload)]
    pub fn window_command(&mut self, row: Rect, label: &[u8], enabled: bool, selected: bool) {
        if selected && enabled {
            self.menu_selection(row, self.work_height);
        }
        self.access_label(
            Rect::new(row.x + 12, row.y, row.w - 20, row.h),
            14,
            label,
            if enabled { TEXT } else { 0x008794a6 },
            false,
        );
    }

    #[cfg(desktop_shell_payload)]
    pub fn tray_menu(&mut self, menu: crate::tray_menu::Menu, icon: &crate::tray_wire::Icon) {
        let count = icon.items().len();
        let bottom = self.work_height;
        let panel = menu.panel(self.width as i32, bottom, count);
        self.menu_panel(panel, bottom);
        for (index, item) in icon.items().enumerate() {
            let row = crate::tray_menu::Menu::row(panel, count, index);
            if menu.selected() == Some(index) {
                self.menu_selection(row, bottom);
            }
            self.command_icon(row, item.icon, item.enabled, bottom);
            self.access_label(
                Rect::new(row.x + 26, row.y, row.w - 30, row.h),
                14,
                item.label.text(),
                if item.enabled { TEXT } else { 0x008794a6 },
                false,
            );
        }
    }

    #[cfg(desktop_shell_payload)]
    fn pine(&mut self, rect: Rect, bottom: i32) {
        let x = rect.x + rect.w / 2;
        let y = rect.y + (rect.h - 24) / 2;
        self.fill(Rect::new(x - 2, y + 15, 5, 9), 0x00905b31, bottom);
        for (top, height, color) in [
            (10, 10, 0x002d8e3d),
            (5, 10, 0x0044a449),
            (0, 10, 0x0066ba52),
        ] {
            for row in 0..height {
                self.fill(
                    Rect::new(x - row, y + top + row, row * 2 + 1, 1),
                    color,
                    bottom,
                );
                self.fill(Rect::new(x + 1, y + top + row, row, 1), 0x002b7836, bottom);
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    fn session_symbol(action: u64) -> MenuSymbol {
        match action {
            crate::shell_protocol::MENU_LOCK => MenuSymbol::Lock,
            LOG_OUT => MenuSymbol::LogOut,
            gultall_syscall::POWER_REBOOT => MenuSymbol::Restart,
            _ => MenuSymbol::Shutdown,
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn shutdown(&mut self, layout: super::shutdown::Layout, dialog: super::shutdown::Dialog) {
        use super::shutdown::*;
        let Rect { x, y, w, .. } = layout.0;
        let bottom = self.work_height;
        self.bevel(layout.0, CHARCOAL, bottom);
        self.fill(Rect::new(x + 2, y + 2, w - 4, 24), BLUE, bottom);
        self.text(x + 12, y + 7, w - 44, b"Shut Down Gultall", bottom);
        self.text(
            x + 18,
            y + 39,
            w - 30,
            b"What would you like to do?",
            bottom,
        );
        for (index, (label, action)) in OPTIONS.into_iter().enumerate() {
            let r = layout.control(index);
            if dialog.focus == index {
                self.fill(r, BLUE, bottom);
            }
            self.menu_symbol(Self::session_symbol(action), r.x + 6, r.y + 5, bottom);
            self.text(r.x + 32, r.y + 6, r.w - 58, label, bottom);
            self.bevel(Rect::new(r.right() - 22, r.y + 6, 15, 15), CHARCOAL, bottom);
            if dialog.choice == index {
                self.fill(Rect::new(r.right() - 18, r.y + 10, 7, 7), TEXT, bottom);
            }
        }
        for (index, label) in [(OK, b"OK".as_slice()), (CANCEL, b"Cancel"), (CLOSE, b"X")] {
            let r = layout.control(index);
            self.bevel(
                r,
                if index == CLOSE {
                    CLOSE_RED
                } else if dialog.focus == index || dialog.pressed == Some(index) {
                    BLUE
                } else {
                    CHARCOAL
                },
                bottom,
            );
            self.access_label(r, 14, label, TEXT, true);
        }
    }

    #[cfg(desktop_shell_payload)]
    pub fn run_as(&mut self, layout: run_as::Layout, selection: &run_as::Selection) {
        let Rect { x, y, w, .. } = layout.panel;
        let bottom = self.work_height;
        self.bevel(layout.panel, CHARCOAL, bottom);
        self.fill(Rect::new(x + 2, y + 2, w - 4, 24), BLUE, bottom);
        self.text(x + 12, y + 7, w - 24, run_as::LABEL, bottom);
        self.text(x + 12, y + 34, w - 24, selection.label(), bottom);
        self.text(x + 12, y + 59, w - 24, b"Account name", bottom);
        let field = layout.control(0);
        self.bevel(
            field,
            if selection.focused(0) { BLUE } else { CHARCOAL },
            bottom,
        );
        self.fill(
            Rect::new(field.x + 2, field.y + 2, field.w - 4, field.h - 4),
            0x00141e2c,
            bottom,
        );
        self.text(
            field.x + 7,
            field.y + 5,
            field.w - 14,
            selection.name(),
            bottom,
        );
        for (index, label) in [(1, b"Run".as_slice()), (2, b"Cancel")] {
            let button = layout.control(index);
            self.bevel(
                button,
                if selection.focused(index) {
                    BLUE
                } else {
                    CHARCOAL
                },
                bottom,
            );
            let color = if index == 1 && selection.name().is_empty() {
                0x00a1a9b3
            } else {
                TEXT
            };
            self.access_label(button, 14, label, color, true);
        }
    }

    #[cfg(desktop_shell_payload)]
    fn notice(&mut self, notice: Notice) {
        let top = self.work_height;
        let rect = Notice::bounds(self.width as i32, top);
        self.bevel(rect, CHARCOAL, top);
        self.fill(
            Rect::new(rect.x + 1, rect.y + 1, 3, rect.h - 2),
            if notice.error == 0 { BLUE } else { CLOSE_RED },
            top,
        );
        let mut digits = [0; 20];
        let mut unknown = *b"Error                     ";
        let reason: &[u8] = match notice.error {
            0 => b"",
            -2 => b"File not found",
            -5 => b"I/O error",
            -7 => b"Too many arguments",
            -8 => b"Unsupported executable",
            -11 => b"Resources unavailable",
            -12 => b"Out of memory",
            -13 | -1 => b"Permission denied",
            -16 => b"Resource busy",
            -20 => b"Not a directory",
            -21 => b"Is a directory",
            -22 => b"Invalid data",
            -28 => b"No space left",
            -30 => b"Read-only filesystem",
            -40 => b"Symbolic link loop",
            -110 => b"Operation timed out",
            -116 => b"Selection changed",
            -125 => b"Operation canceled",
            _ => {
                let value = decimal(notice.error.unsigned_abs(), &mut digits);
                unknown[6..6 + value.len()].copy_from_slice(value);
                &unknown[..6 + value.len()]
            }
        };
        let gap = 8;
        let y = rect.y + 21;
        let prefix_width = notice.message.len() as i32 * 8;
        self.text(
            rect.x + gap,
            rect.y + 4,
            rect.w - 2 * gap,
            notice.label(),
            top,
        );
        self.text(rect.x + gap, y, prefix_width, notice.message, top);
        self.text(
            rect.x + 2 * gap + prefix_width,
            y,
            rect.w - 3 * gap - prefix_width,
            reason,
            top,
        );
    }

    #[cfg(desktop_shell_payload)]
    fn rounded_control(&mut self, r: Rect, radius: i32, rim: u32, face: (u32, u32), bottom: i32) {
        self.rounded_gradient(r, radius, rim, rim, bottom);
        self.rounded_gradient(
            Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
            (radius - 1).max(0),
            face.0,
            face.1,
            bottom,
        );
    }

    #[cfg(desktop_shell_payload)]
    pub fn menu_panel(&mut self, r: Rect, bottom: i32) {
        self.rounded_gradient(
            Rect::new(r.x + 2, r.y + 3, r.w, r.h),
            8,
            SHADE,
            SHADE,
            bottom,
        );
        self.rounded_control(r, 8, 0x00657995, chrome::PANEL, bottom);
    }

    #[cfg(desktop_shell_payload)]
    fn menu_selection(&mut self, r: Rect, bottom: i32) {
        self.rounded_control(
            Rect::new(r.x, r.y + 1, r.w, r.h - 2),
            4,
            0x003569ad,
            chrome::ACTIVE,
            bottom,
        );
    }

    #[cfg(desktop_shell_payload)]
    fn menu_caption(&mut self, row: Rect, label: &[u8], arrow: bool, bottom: i32) {
        self.access_label(
            Rect::new(
                row.x + 39,
                row.y,
                row.w - 39 - if arrow { 22 } else { 8 },
                row.h,
            ),
            14,
            label,
            TEXT,
            false,
        );
        if arrow && row.w >= 22 && row.h >= 9 {
            for column in 0..5 {
                self.fill(
                    Rect::new(
                        row.right() - 15 + column,
                        row.y + row.h / 2 - 4 + column,
                        1,
                        9 - 2 * column,
                    ),
                    TEXT,
                    bottom,
                );
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    fn menu_symbol(&mut self, symbol: MenuSymbol, x: i32, y: i32, bottom: i32) {
        // Native-size masks keep strokes aligned to individual framebuffer pixels.
        let (color, rows) = match symbol {
            MenuSymbol::Search => (
                0xedeef6,
                [
                    b"................",
                    b"....#####.......",
                    b"...#######......",
                    b"..##.....##.....",
                    b"..#.......#.....",
                    b"..#.......#.....",
                    b"..#.......#.....",
                    b"..#.......#.....",
                    b"..##.....##.....",
                    b"...#######......",
                    b"....#####.#.....",
                    b"..........###...",
                    b"...........###..",
                    b"............###.",
                    b".............##.",
                    b"................",
                ],
            ),
            MenuSymbol::Settings => (
                0xd6e2f2,
                [
                    b"................",
                    b".......##.......",
                    b"...##..##..##...",
                    b"..####.##.####..",
                    b"...##########...",
                    b"...##########...",
                    b"..#####..#####..",
                    b".#####....#####.",
                    b".#####....#####.",
                    b"..#####..#####..",
                    b"...##########...",
                    b"...##########...",
                    b"..####.##.####..",
                    b"...##..##..##...",
                    b".......##.......",
                    b"................",
                ],
            ),
            MenuSymbol::Lock => (
                0xd6e2f2,
                [
                    b"................",
                    b"......####......",
                    b".....##..##.....",
                    b"....##....##....",
                    b"....##....##....",
                    b"....##....##....",
                    b"...##########...",
                    b"...##########...",
                    b"...####..####...",
                    b"...####..####...",
                    b"...####..####...",
                    b"...##########...",
                    b"...##########...",
                    b"...##########...",
                    b"................",
                    b"................",
                ],
            ),
            MenuSymbol::LogOut => (
                0xd6e2f2,
                [
                    b"................",
                    b"..#######.......",
                    b"..##............",
                    b"..##......#.....",
                    b"..##......##....",
                    b"..##.......##...",
                    b"..##..########..",
                    b"..##..#########.",
                    b"..##..########..",
                    b"..##.......##...",
                    b"..##......##....",
                    b"..##......#.....",
                    b"..##............",
                    b"..#######.......",
                    b"................",
                    b"................",
                ],
            ),
            MenuSymbol::Shutdown => (
                0xff505f,
                [
                    b".......##.......",
                    b".......##.......",
                    b".......##.......",
                    b"...##..##..##...",
                    b"..##...##...##..",
                    b".##....##....##.",
                    b".##....##....##.",
                    b".##..........##.",
                    b".##..........##.",
                    b".##..........##.",
                    b"..##........##..",
                    b"..###......###..",
                    b"...####..####...",
                    b".....######.....",
                    b"................",
                    b"................",
                ],
            ),
            MenuSymbol::Restart => (
                0x53a5ff,
                [
                    b"............##..",
                    b"......####..##..",
                    b"....##########..",
                    b"...###....####..",
                    b"..##.....#####..",
                    b".##......#####..",
                    b".##.............",
                    b".##..........##.",
                    b".##..........##.",
                    b".##..........##.",
                    b"..##........##..",
                    b"..###......###..",
                    b"...####..####...",
                    b".....######.....",
                    b"................",
                    b"................",
                ],
            ),
        };
        for (dy, row) in rows.into_iter().enumerate() {
            for (dx, &pixel) in row.iter().enumerate() {
                if pixel == b'#' {
                    self.fill(Rect::new(x + dx as i32, y + dy as i32, 1, 1), color, bottom);
                }
            }
        }
    }

    #[cfg(desktop_shell_payload)]
    fn folder_icon(&mut self, x: i32, y: i32, bottom: i32) {
        self.fill(Rect::new(x + 1, y, 9, 1), 0xffedaa, bottom);
        self.fill(Rect::new(x, y + 1, 11, 5), 0xb87b22, bottom);
        self.gradient(Rect::new(x + 1, y + 1, 9, 4), 0xffe28a, 0xf9af35, bottom);
        self.rounded_control(
            Rect::new(x, y + 4, 19, 12),
            2,
            0x9d6316,
            (0xffd95c, 0xffbd33),
            bottom,
        );
        self.fill(Rect::new(x + 2, y + 4, 15, 1), 0xffedaa, bottom);
    }

    #[cfg(desktop_shell_payload)]
    pub fn search_context(&mut self, context: &crate::textbox_menu::Menu) {
        #[cfg(not(any(test, m17_test)))]
        if let Some(font) = &mut self.chrome_font.font {
            let _ = context.draw(self.pixels, (self.width, self.height), font);
        }
        #[cfg(any(test, m17_test))]
        let _ = context;
    }

    #[cfg(desktop_shell_payload)]
    fn menu(&mut self, shell: ShellView, catalog: Option<&Catalog>, bottom: i32) {
        let menu = shell.menu;
        let layout = menu.layout(self.width as i32, bottom, catalog);
        self.menu_panel(layout.main, bottom);

        let search = layout.search();
        let input = Rect::new(search.x + 4, search.y, search.w - 8, search.h);
        let focused = menu.selected.is_none() || menu.selected == Some(Item::Search);
        self.rounded_control(
            input,
            6,
            if focused { 0x008c9fbb } else { 0x006d809e },
            (0x00263145, 0x0029364c),
            bottom,
        );
        if input.h >= 16 && input.w >= 24 {
            self.menu_symbol(
                MenuSymbol::Search,
                input.x + 9,
                input.y + (input.h - 16) / 2,
                bottom,
            );
        }
        let query = menu.query();
        let width = (input.w - 40).max(0) as usize;
        let origin = input.x + 31;
        let mut label = query;
        #[cfg(not(any(test, m17_test)))]
        if let Some(font) = &mut self.chrome_font.font {
            let field = &menu.field;
            let (skip, caret) =
                crate::ui_font::path_caret(font, 14, &query[..field.cursor.caret], width)
                    .unwrap_or_default();
            let (start, end) =
                crate::ui_font::path_selection(font, 14, query, skip, field.selection(), width)
                    .unwrap_or_default();
            let _ = field.pointer.refresh(font, 14, query, skip, width);
            if let Ok(text) = core::str::from_utf8(query) {
                label = &query[text
                    .char_indices()
                    .nth(skip)
                    .map_or(query.len(), |(i, _)| i)..];
            }
            if focused {
                self.fill(
                    Rect::new(
                        origin + start as i32,
                        input.y + 4,
                        (end - start) as i32,
                        input.h - 8,
                    ),
                    0x22549b,
                    bottom,
                );
                self.fill(
                    Rect::new(origin + caret as i32, input.y + 4, 1, input.h - 8),
                    TEXT,
                    bottom,
                );
            }
        }
        if query.is_empty() {
            label = b"Search programs...";
        }
        self.access_label(
            Rect::new(origin, input.y, width as i32, input.h),
            14,
            label,
            if query.is_empty() { 0xaebbd0 } else { TEXT },
            false,
        );

        for (item, row, label, expanded) in [
            (
                Item::Programs,
                layout.programs(),
                b"Programs".as_slice(),
                menu.programs,
            ),
            (
                Item::Settings,
                layout.settings(),
                b"Settings".as_slice(),
                menu.settings,
            ),
            (Item::Find, layout.find(), b"Find".as_slice(), menu.find),
        ] {
            if expanded || menu.selected == Some(item) {
                self.menu_selection(row, bottom);
            }
            if row.h >= 16 && row.w >= 39 {
                let x = row.x + 12;
                let y = row.y + (row.h - 16) / 2;
                match item {
                    Item::Programs => self.folder_icon(x, y, bottom),
                    Item::Settings => self.menu_symbol(MenuSymbol::Settings, x, y, bottom),
                    _ => self.menu_symbol(MenuSymbol::Search, x, y, bottom),
                }
            }
            self.menu_caption(row, label, true, bottom);
        }

        let first_action = layout.action(0);
        let separator = (layout.find().bottom() + first_action.y) / 2;
        self.fill(
            Rect::new(first_action.x + 10, separator, first_action.w - 20, 1),
            0x00586780,
            bottom,
        );
        for (index, &(label, action)) in actions().iter().enumerate() {
            let row = layout.action(index);
            if menu.selected == Some(Item::Action(index)) {
                self.menu_selection(row, bottom);
            }
            if row.h >= 16 && row.w >= 39 {
                let x = row.x + 12;
                let y = row.y + (row.h - 16) / 2;
                let symbol = Self::session_symbol(action);
                self.menu_symbol(symbol, x, y, bottom);
            }
            self.menu_caption(row, label, false, bottom);
        }

        let Some(list) = layout.list else { return };
        self.menu_panel(list, bottom);
        if menu.settings {
            for (index, (item, label)) in
                crate::desktop_shell::SETTINGS_ITEMS.into_iter().enumerate()
            {
                let row = layout.app(index);
                if menu.selected == Some(item) {
                    self.menu_selection(row, bottom);
                }
                if row.h >= 16 && row.w >= 39 {
                    self.menu_symbol(
                        MenuSymbol::Settings,
                        row.x + 12,
                        row.y + (row.h - 16) / 2,
                        bottom,
                    );
                }
                self.menu_caption(row, label, false, bottom);
            }
            return;
        }
        if menu.find {
            let row = layout.app(0);
            if menu.selected == Some(Item::FindFiles) {
                self.menu_selection(row, bottom);
            }
            if row.h >= 16 && row.w >= 39 {
                self.menu_symbol(
                    MenuSymbol::Search,
                    row.x + 12,
                    row.y + (row.h - 16) / 2,
                    bottom,
                );
            }
            self.menu_caption(row, super::desktop_shell::FIND_LABEL, false, bottom);
            return;
        }
        if layout.total == 0 {
            let label: &[u8] = if shell.updating {
                b"Loading programs..."
            } else if query.is_empty() {
                b"No programs"
            } else {
                b"No matching programs"
            };
            self.text(list.x + 8, list.y + 8, list.w - 16, label, list.bottom());
            return;
        }
        let Some(catalog) = catalog else { return };
        if layout.total > layout.visible() && list.h >= 21 {
            let track = Rect::new(list.right() - 8, list.y + 8, 3, list.h - 16);
            let height = (track.h as usize * layout.visible() / layout.total).max(5);
            let position = (track.h as usize - height)
                * menu.scroll.min(layout.total - layout.visible())
                / (layout.total - layout.visible());
            self.rounded_gradient(track, 1, SHADE, SHADE, bottom);
            self.rounded_gradient(
                Rect::new(track.x, track.y + position as i32, track.w, height as i32),
                1,
                0x647a9a,
                0x42536f,
                bottom,
            );
        }
        for (index, app) in menu
            .apps(Some(catalog))
            .skip(menu.scroll)
            .take(layout.visible())
            .enumerate()
        {
            let row = layout.app(index);
            if matches!(menu.selected, Some(Item::App(selected) | Item::Pin(selected, _)) if selected == app)
            {
                self.menu_selection(row, bottom);
            }
            let application = &catalog.apps[app];
            let image = application.icon.as_ref().unwrap_or(&catalog.generic);
            self.icon(
                Rect::new(row.x + 5, row.y, ICON_SIDE as i32, row.h),
                image,
                bottom,
            );
            self.access_label(
                Rect::new(row.x + 32, row.y, row.w - 43, row.h),
                13,
                application.descriptor.label(),
                TEXT,
                false,
            );
        }
    }
}

#[cfg(all(test, not(desktop_shell_payload)))]
mod tests {
    use super::*;
    use crate::desktop_geometry::Title;

    #[test]
    fn arrow_shadow_and_stem_stay_inside_pointer_damage() {
        let mut pixels = [0u32; 32 * 32];
        let mut font = ChromeFont::bitmap();
        let bg = 0x808080;
        let clip = Rect::new(0, 0, 32, 32);
        Canvas::new(&mut pixels, 32, 32, 32, bg, &mut font, clip).pointer(3, 4, false);
        let at = |x: usize, y: usize| pixels[(4 + y) * 32 + 3 + x];
        assert_eq!(at(0, 0), 0x0c1520);
        assert_eq!(at(1, 4), 0xffffff);
        assert_eq!(at(8, 18), 0xffffff);
        assert_eq!(at(14, 14), 0x404040);
        assert_eq!(at(10, 20), 0x404040);
        let r = pointer_bounds(3, 4);
        for (at, &color) in pixels.iter().enumerate() {
            if color != bg {
                assert!(
                    !r.intersection(Rect::new((at % 32) as i32, (at / 32) as i32, 1, 1))
                        .empty()
                );
            }
        }
        Canvas::new(&mut pixels, 32, 32, 32, bg, &mut font, clip).pointer(31, 31, true);
        assert_eq!(pixels[1023], 0x0c1520);
    }

    #[test]
    fn window_corners_expose_the_scene_and_keep_a_distinct_resize_rim() {
        let frame = Rect::new(10, 10, 140, 80);
        let screen = Rect::new(0, 0, 160, 100);
        let background = 0x008080;
        let mut pixels = vec![0; (screen.w * screen.h) as usize];
        let mut font = ChromeFont::bitmap();
        let image = ImageRef::new(1, 1).unwrap();
        Canvas::new(&mut pixels, 160, 100, 100, background, &mut font, screen).window(
            Chrome {
                bounds: frame,
                title: Title::new(b"Test").unwrap(),
                controls: &crate::window::Control::ALL,
            },
            true,
            false,
            &image,
            None,
        );
        let pixel = |x, y| pixels[(y * screen.w + x) as usize];
        assert_eq!(pixel(frame.x, frame.y), background);
        assert_eq!(pixel(frame.right() - 1, frame.y), background);
        assert_eq!(pixel(frame.x, frame.bottom() - 1), background);
        assert_eq!(pixel(frame.right() - 1, frame.bottom() - 1), background);
        assert_eq!(pixel(80, frame.y), 0x839aba);
        assert_eq!(pixel(frame.x + 1, 60), SHADE);
        assert_ne!(pixel(frame.x, 60), SHADE);
    }

    #[test]
    fn partial_chrome_damage_preserves_left_overhanging_glyph_ink() {
        // Model a combining mark (U+0301) and a left-overhanging glyph ('j')
        // whose visible ink extends left of their pen origin.
        fn render_clipped(label_x: i64, clip_left: i64, clip_right: i64, text: &str) -> Vec<u8> {
            let width = (clip_right - clip_left).max(0) as usize;
            let mut row = vec![0u8; width];
            let origin_x = label_x - clip_left;
            Canvas::paint_chrome_line(origin_x, text, |pen, ch| {
                let (left_bearing, glyph_width, advance, ink): (i64, i64, i32, u8) = match ch {
                    'e' => (0, 6, 7 * 64, 1),
                    '\u{0301}' => (-5, 4, 0, 2),
                    'j' => (-2, 5, 4 * 64, 4),
                    '-' => (1, 3, 5 * 64, 8),
                    '?' => (0, 5, 6 * 64, 16),
                    _ => (0, 5, 6 * 64, 32),
                };
                let start = (pen + left_bearing).max(0);
                let end = (pen + left_bearing + glyph_width).min(width as i64);
                for x in start..end {
                    row[x as usize] |= ink;
                }
                Ok(advance)
            });
            row
        }

        let text = "e\u{0301}-j-overwidth";
        let label_x = 10;
        let label_right = 34;
        let full = render_clipped(label_x, label_x, label_right, text);
        // Combining acute ink sits over 'e' at label-relative columns 2..6.
        assert_eq!(full[2] & 2, 2);
        assert_eq!(full[5] & 2, 2);
        // 'j' overhang sits left of its pen at label-relative columns 10..12.
        assert_eq!(full[10] & 4, 4);

        // Every partial damage clip inside the label rectangle—including clips
        // whose right edge ends before the combining mark's pen (column 7)—must
        // produce pixels identical to the full paint.
        for clip_left in label_x..label_right {
            for clip_right in (clip_left + 1)..=label_right {
                let partial = render_clipped(label_x, clip_left, clip_right, text);
                let expected =
                    &full[(clip_left - label_x) as usize..(clip_right - label_x) as usize];
                assert_eq!(
                    partial, expected,
                    "mismatch for clip [{clip_left}, {clip_right})"
                );
            }
        }
    }

    #[test]
    fn chrome_line_falls_back_to_question_mark_without_losing_neighbors() {
        let mut painted = Vec::new();
        Canvas::paint_chrome_line(0, "A\u{10fffd}Z", |pen, ch| {
            if ch == '\u{10fffd}' {
                return Err(-74);
            }
            painted.push((pen, ch));
            Ok(6 * 64)
        });
        assert_eq!(painted, vec![(0, 'A'), (6, '?'), (12, 'Z')]);
    }
}
