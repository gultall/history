//! Client-side theme for the Appearance form. The compositor supplies chrome.
use super::{Editor, Layout, appearance_settings::Mode, dialog, ui_font};
use crate::{
    color_picker,
    desktop::Result,
    desktop_geometry::Rect,
    dialog::{Control, Popup},
};
use gultall_text::{Font, Surface};

const FACE: u32 = 0x182434;
const INPUT: u32 = 0x141e2c;
const RIM: u32 = 0x8294ae;
const ACCENT: u32 = 0x8cb8ff;
const TEXT: u32 = 0xf0f5fd;
const MUTED: u32 = 0xb4c6dc;

struct Canvas<'a> {
    pixels: &'a mut [u32],
    bounds: Rect,
    font: &'a mut Font,
}

impl Canvas<'_> {
    fn fill(&mut self, rect: Rect, color: u32) {
        let rect = rect.intersection(self.bounds);
        if rect.empty() {
            return;
        }
        let stride = self.bounds.w as usize;
        for y in rect.y..rect.bottom() {
            let start = y as usize * stride + rect.x as usize;
            self.pixels[start..start + rect.w as usize].fill(color);
        }
    }

    fn outline(&mut self, rect: Rect, color: u32, radius: i32) {
        self.fill(
            Rect::new(rect.x + radius, rect.y, rect.w - radius * 2, 1),
            color,
        );
        self.fill(
            Rect::new(rect.x + radius, rect.bottom() - 1, rect.w - radius * 2, 1),
            color,
        );
        self.fill(
            Rect::new(rect.x, rect.y + radius, 1, rect.h - radius * 2),
            color,
        );
        self.fill(
            Rect::new(rect.right() - 1, rect.y + radius, 1, rect.h - radius * 2),
            color,
        );
        for i in 1..radius {
            let inset = radius - i;
            for x in [rect.x + inset, rect.right() - 1 - inset] {
                for y in [rect.y + i, rect.bottom() - 1 - i] {
                    self.fill(Rect::new(x, y, 1, 1), color);
                }
            }
        }
    }

    fn label(&mut self, rect: Rect, value: &str, px: u32, color: u32, center: bool) -> Result<()> {
        let rect = rect.intersection(self.bounds);
        if rect.empty() {
            return Ok(());
        }
        let px = px.min(rect.h as u32 + 3);
        let offset = if center {
            (rect.w as i64 - (self.font.measure(px, value)? + 63) / 64).max(0) as usize / 2
        } else {
            0
        };
        self.line(rect, px, color, offset, value.chars())
    }

    fn line(
        &mut self,
        rect: Rect,
        px: u32,
        color: u32,
        offset: usize,
        chars: impl Iterator<Item = char>,
    ) -> Result<()> {
        let rect = rect.intersection(self.bounds);
        if rect.empty() || offset >= rect.w as usize {
            return Ok(());
        }
        let stride = self.bounds.w as usize;
        let start = rect.y as usize * stride + rect.x as usize + offset;
        let width = rect.w as usize - offset;
        let baseline = i64::from((rect.h + px as i32) / 2 - 2);
        let mut surface = Surface::new(&mut self.pixels[start..], width, rect.h as usize, stride)?;
        Ok(ui_font::draw_clipped(
            &mut surface,
            self.font,
            px,
            baseline,
            width,
            chars,
            color,
        )?)
    }

    fn radio(&mut self, rect: Rect, title: &str, checked: bool, focused: bool) -> Result<()> {
        let center = rect.y + rect.h / 2;
        let radius = (rect.h / 2).clamp(4, 8);
        let x = rect.x + radius + 1;
        self.disc(x, center, radius, if focused { ACCENT } else { RIM });
        self.disc(
            x,
            center,
            radius - 1,
            if checked { 0x1456ac } else { INPUT },
        );
        if checked {
            self.disc(x, center, (radius - 2) / 2, TEXT);
        }
        let start = radius * 2 + 8;
        self.label(
            Rect::new(rect.x + start, rect.y, rect.w - start, rect.h),
            title,
            15,
            TEXT,
            false,
        )
    }

    fn disc(&mut self, x: i32, y: i32, radius: i32, color: u32) {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius * radius + radius {
                    self.fill(Rect::new(x + dx, y + dy, 1, 1), color);
                }
            }
        }
    }

    fn field(&mut self, layout: Layout, editor: &Editor, index: usize) -> Result<()> {
        let rect = layout.field(index);
        let focused = editor.focus == Control::Field(index);
        self.fill(rect, INPUT);
        self.outline(rect, if focused { ACCENT } else { RIM }, 0);
        let inset = Rect::new(rect.x + 6, rect.y + 1, rect.w - 12, rect.h - 2);
        let bytes = editor.field(index).bytes();
        let px = 15;
        let (skip, pen) = if focused {
            ui_font::path_caret(
                self.font,
                px,
                &bytes[..editor.cursor.caret],
                inset.w as usize,
            )?
        } else {
            (0, 0)
        };
        let _ = editor.pointers[index].refresh(self.font, px, bytes, skip, inset.w as usize);
        if focused {
            let range = editor.cursor.selection();
            let (left, right) = ui_font::path_selection(
                self.font,
                px,
                bytes,
                skip,
                range.clone(),
                inset.w as usize,
            )?;
            self.fill(
                Rect::new(
                    inset.x + left as i32,
                    inset.y,
                    (right - left) as i32,
                    inset.h,
                ),
                0x214d87,
            );
            self.line(
                inset,
                px,
                TEXT,
                0,
                crate::desktop::path_chars(bytes, false).skip(skip),
            )?;
            if range.is_empty() {
                self.fill(
                    Rect::new(inset.x + pen as i32, inset.y + 2, 1, inset.h - 4),
                    ACCENT,
                );
            }
        } else if index == 3 && !focused {
            let name = if bytes.is_empty() {
                Some("Inherited default")
            } else {
                dialog::FONTS
                    .iter()
                    .find_map(|(name, path)| (*path == bytes).then_some(*name))
            };
            if let Some(name) = name {
                self.label(
                    inset,
                    name,
                    px,
                    if bytes.is_empty() { MUTED } else { TEXT },
                    false,
                )?;
            } else {
                self.line(inset, px, TEXT, 0, crate::desktop::path_chars(bytes, false))?;
            }
        } else {
            self.line(inset, px, TEXT, 0, crate::desktop::path_chars(bytes, false))?;
        }
        Ok(())
    }

    fn desktop_preview(&mut self, rect: Rect, color: u32, wallpaper: bool) -> Result<()> {
        let caption = Rect::new(rect.x, rect.y - 17, rect.w, 16);
        self.label(
            caption,
            if wallpaper {
                "Fallback preview"
            } else {
                "Desktop preview"
            },
            13,
            MUTED,
            true,
        )?;
        self.outline(rect, RIM, 2);
        self.fill(
            Rect::new(rect.x + 2, rect.y + 2, rect.w - 4, rect.h - 4),
            color,
        );
        let taskbar = Rect::new(rect.x + 2, rect.bottom() - 10, rect.w - 4, 8);
        self.fill(taskbar, 0x263752);
        self.fill(Rect::new(taskbar.x + 2, taskbar.y + 2, 12, 5), 0x3a5d91);
        let window = Rect::new(rect.x + 27, rect.y + 12, 61, 33);
        self.fill(window, INPUT);
        self.outline(window, RIM, 2);
        self.fill(
            Rect::new(window.x + 2, window.y + 2, window.w - 4, 6),
            0x214881,
        );
        Ok(())
    }

    fn selector(&mut self, rect: Rect, value: &str, focused: bool) -> Result<()> {
        self.fill(rect, INPUT);
        let arrow = Rect::new(rect.right() - 27, rect.y, 27, rect.h);
        self.fill(arrow, 0x2b3c52);
        self.outline(rect, if focused { ACCENT } else { RIM }, 0);
        self.fill(Rect::new(arrow.x, arrow.y, 1, arrow.h), RIM);
        let center = arrow.x + arrow.w / 2;
        for row in 0..5 {
            self.fill(
                Rect::new(
                    center - 4 + row,
                    arrow.y + (arrow.h - 5) / 2 + row,
                    9 - row * 2,
                    1,
                ),
                TEXT,
            );
        }
        self.label(
            Rect::new(rect.x + 6, rect.y, rect.w - 35, rect.h),
            value,
            15,
            TEXT,
            false,
        )
    }

    fn button(&mut self, rect: Rect, title: &str, primary: bool, focused: bool) -> Result<()> {
        let rect = rect.intersection(self.bounds);
        if rect.empty() {
            return Ok(());
        }
        crate::ui_font::Button {
            primary,
            focused,
            ..Default::default()
        }
        .draw(
            self.pixels,
            (self.bounds.w as usize, self.bounds.h as usize),
            self.font,
            crate::desktop::PixelRect {
                x: rect.x as usize,
                y: rect.y as usize,
                width: rect.w as usize,
                height: rect.h as usize,
            },
            title,
        )
    }
}

impl color_picker::Painter for Canvas<'_> {
    fn fill(&mut self, rect: Rect, color: u32) {
        Canvas::fill(self, rect, color);
    }

    fn label(
        &mut self,
        rect: Rect,
        text: &str,
        size: u32,
        color: u32,
        centered: bool,
    ) -> Result<()> {
        Canvas::label(self, rect, text, size, color, centered)
    }
}

pub fn draw(layout: Layout, editor: &Editor, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    pixels.fill(FACE);
    let mut canvas = Canvas {
        pixels,
        bounds: Rect::new(0, 0, layout.width as i32, layout.height as i32),
        font,
    };
    if !layout.fits() {
        canvas.label(
            canvas.bounds,
            "Enlarge the window to edit appearance.",
            15,
            TEXT,
            true,
        )?;
        return canvas.button(layout.button(2), dialog::BUTTONS[2], false, false);
    }
    for (index, title) in dialog::TABS.into_iter().enumerate() {
        let r = layout.tab(index).intersection(canvas.bounds);
        if !r.empty() {
            crate::ui_font::tab(
                canvas.pixels,
                (canvas.bounds.w as usize, canvas.bounds.h as usize),
                canvas.font,
                crate::desktop::PixelRect {
                    x: r.x as usize,
                    y: r.y as usize,
                    width: r.w as usize,
                    height: r.h as usize,
                },
                title,
                editor.tab == index,
                editor.focus == Control::Tab(index),
            )?;
        }
    }
    match editor.tab {
        0 => {
            let wallpaper = editor.draft.mode != Mode::Solid;
            canvas.radio(
                layout.radio(false),
                "Solid color",
                !wallpaper,
                editor.focus == Control::Background,
            )?;
            canvas.radio(
                layout.radio(true),
                "Wallpaper image",
                wallpaper,
                editor.focus == Control::Wallpaper,
            )?;
            let swatch = layout.swatch();
            color_picker::draw_swatch_button(
                &mut canvas,
                swatch,
                editor.draft.color(),
                true,
                editor.focus == Control::Color,
            );
            if let Some(preview) = layout.desktop_preview() {
                canvas.desktop_preview(preview, editor.draft.color(), wallpaper)?;
            }
            let selector = layout.selector(Popup::Layout);
            canvas.label(
                Rect::new(46, selector.y, selector.x - 50, selector.h),
                "Placement",
                15,
                TEXT,
                false,
            )?;
            canvas.selector(
                selector,
                editor.wallpaper_layout.label(),
                editor.focus == Control::Select(Popup::Layout),
            )?;
        }
        1 => {
            for (index, label) in [(0, "Menu text"), (1, "Menu icon file")] {
                canvas.label(layout.field_label(index), label, 15, TEXT, false)?;
            }
        }
        2 => {
            for (index, label) in [(3, "Interface font"), (4, "Monospace font")] {
                canvas.label(layout.field_label(index), label, 15, TEXT, false)?;
                let preview = layout.preview_font(index - 3);
                let path = editor.field(index).bytes();
                #[cfg(not(test))]
                let face = if path.is_empty() && index == 3 {
                    ui_font::default(2 * 1024 * 1024, 0)
                } else {
                    Font::open(path, 8 * 1024 * 1024, 0)
                };
                #[cfg(test)]
                let face: Result<Font> = Err(-2);
                let _ = path;
                let caption = if editor.edits[index + 2] == crate::appearance_settings::Edit::Set
                    || editor.edits[index + 2] != crate::appearance_settings::Edit::Inherit
                        && editor.draft.font_overrides[index - 3]
                {
                    "Aa Bb 0123 / Personal"
                } else {
                    "Aa Bb 0123 / Inherited"
                };
                if let Ok(mut face) = face {
                    let mut sample = Canvas {
                        pixels: canvas.pixels,
                        bounds: canvas.bounds,
                        font: &mut face,
                    };
                    if sample.label(preview, caption, 15, TEXT, false).is_err() {
                        canvas.label(preview, "Preview unavailable", 14, MUTED, false)?;
                    }
                } else {
                    canvas.label(preview, "Preview unavailable", 14, MUTED, false)?;
                }
                canvas.button(
                    layout.inherit_font(index - 3),
                    "Inherit",
                    false,
                    editor.focus == Control::InheritFont(index - 3),
                )?;
            }
            canvas.selector(
                layout.selector(Popup::Font),
                "",
                editor.focus == Control::Select(Popup::Font),
            )?;
        }
        _ => {
            for (index, label) in ["Trash", "Home", "Filesystem", "Removable Volumes"]
                .into_iter()
                .enumerate()
            {
                let row = layout.desktop_icon(index);
                let square = Rect::new(row.x, row.y + (row.h - 15) / 2, 15, 15);
                let checked = if index < 3 {
                    editor.draft.desktop_icons[index]
                } else {
                    editor.draft.removable_icons
                };
                canvas.fill(square, if checked { ACCENT } else { INPUT });
                canvas.outline(
                    square,
                    if editor.focus == Control::DesktopIcon(index) {
                        ACCENT
                    } else {
                        RIM
                    },
                    1,
                );
                if checked {
                    canvas.label(square, "✓", 12, INPUT, true)?;
                }
                canvas.label(
                    Rect::new(square.right() + 6, row.y, row.w - square.w - 6, row.h),
                    label,
                    15,
                    TEXT,
                    false,
                )?;
            }
        }
    }
    for &index in dialog::tab_fields(editor.tab) {
        canvas.field(layout, editor, index)?;
        if index != 0 {
            canvas.button(
                layout.browse(index),
                "Browse…",
                false,
                editor.focus == Control::Browse(index),
            )?;
        }
    }
    let status = layout.status();
    canvas.label(status, editor.status, 13, MUTED, false)?;
    canvas.fill(Rect::new(status.x, status.bottom() + 2, status.w, 1), RIM);
    for (index, &title) in dialog::BUTTONS.iter().enumerate() {
        canvas.button(
            layout.button(index),
            title,
            index == 3,
            editor.focus == Control::Button(index),
        )?;
    }
    if let Some((popup, selected)) = editor.popup {
        for index in 0..popup.len() {
            let row = layout.choice(popup, index);
            canvas.fill(row, if selected == index { 0x214d87 } else { INPUT });
            canvas.label(
                Rect::new(row.x + 7, row.y, row.w - 14, row.h),
                popup.label(index),
                15,
                TEXT,
                false,
            )?;
        }
        let bounds = layout
            .choice(popup, 0)
            .union(layout.choice(popup, popup.len() - 1));
        canvas.outline(bounds, ACCENT, 0);
    }
    if let Some(picker) = &editor.picker {
        picker.paint(layout.bounds(), &mut canvas)?;
    }
    Ok(())
}
