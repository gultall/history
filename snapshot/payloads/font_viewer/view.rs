//! Shared drawing and hit geometry for the Font Viewer window.
use crate::{
    BLOCKS, CODE_POINTS, COLUMNS, Field, Focus, MENUS, Pane, SIZES, Window,
    app_menu::BAR_HEIGHT,
    desktop::{Mapping, PixelRect, Result, frame_damage, path_chars},
    desktop_client::Client,
    scrollbar,
};
use core::fmt::{self, Write};
use gultall_text::{Font, Surface};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Field(Focus),
    Cell(Pane, usize),
    Open,
    Smaller,
    Larger,
    Go,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) width: usize,
    pub(super) height: usize,
}

const MARGIN: usize = 8;
const PATH_Y: usize = 5;
const SAMPLE_Y: usize = 31;
const PREVIEW_Y: usize = 57;
const PREVIEW_HEIGHT: usize = 72;
const PANELS_Y: usize = 137;
const JUMP_Y: usize = PANELS_Y + 23;
const LIST_ROW: usize = 22;
const GLYPH_ROW: usize = 20;

fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

pub(super) fn contains(r: PixelRect, x: i32, y: i32) -> bool {
    x >= 0
        && y >= 0
        && (r.x..r.x + r.width).contains(&(x as usize))
        && (r.y..r.y + r.height).contains(&(y as usize))
}

impl Layout {
    fn document(self) -> usize {
        self.height.saturating_sub(BAR_HEIGHT)
    }

    fn available(self) -> usize {
        self.width.saturating_sub(2 * MARGIN)
    }

    fn button(self) -> usize {
        (self.available() / 5).min(66)
    }

    fn panel(self, pane: Pane) -> PixelRect {
        let gap = (self.available() / 8).min(6);
        let width = self.available() - 2 * gap;
        let left = width * 29 / 100;
        let middle = width * 27 / 100;
        let (x, w) = match pane {
            Pane::Fonts => (MARGIN, left),
            Pane::Blocks => (MARGIN + left + gap, middle),
            Pane::Glyphs => (MARGIN + left + middle + 2 * gap, width - left - middle),
        };
        rect(x, PANELS_Y, w, self.status().saturating_sub(PANELS_Y))
    }

    pub(super) fn body(self, pane: Pane) -> PixelRect {
        let panel = self.panel(pane);
        let y = if pane == Pane::Glyphs {
            JUMP_Y + 26
        } else {
            PANELS_Y + 23
        };
        rect(panel.x, y, panel.width, self.status().saturating_sub(y))
    }

    pub(super) fn scrollbar(self, pane: Pane) -> PixelRect {
        let area = self.body(pane);
        let bar = area.width.min(scrollbar::WIDTH);
        rect(area.x + area.width - bar, area.y, bar, area.height)
    }

    pub(super) fn rows(self, pane: Pane) -> usize {
        self.body(pane).height
            / if pane == Pane::Glyphs {
                GLYPH_ROW
            } else {
                LIST_ROW
            }
    }

    pub(super) fn control(self, hit: Hit) -> PixelRect {
        let width = self.available();
        let right = MARGIN + width;
        let button = self.button();
        let start = MARGIN + (width / 6).min(62);
        let arrow = (width / 8).min(33);
        let glyphs = self.panel(Pane::Glyphs);
        let go = (glyphs.width / 4).min(48);
        match hit {
            Hit::Open => rect(right - button, PATH_Y, button, 23),
            Hit::Field(Focus::Sample) => rect(
                start,
                SAMPLE_Y,
                right.saturating_sub(2 * arrow + button + start + 4),
                23,
            ),
            Hit::Smaller => rect(right - 2 * arrow - button, SAMPLE_Y, arrow, 23),
            Hit::Larger => rect(right - arrow, SAMPLE_Y, arrow, 23),
            Hit::Field(Focus::Unicode) => {
                rect(glyphs.x, JUMP_Y, glyphs.width.saturating_sub(go + 4), 23)
            }
            Hit::Go => rect(glyphs.x + glyphs.width - go, JUMP_Y, go, 23),
            Hit::Field(Focus::Pane(pane)) => self.body(pane),
            Hit::Cell(pane, index) => {
                let area = self.body(pane);
                let width = area.width.saturating_sub(scrollbar::WIDTH);
                let columns = pane.columns();
                let column = index % columns;
                let row_height = if pane == Pane::Glyphs {
                    GLYPH_ROW
                } else {
                    LIST_ROW
                };
                let x = column * width / columns;
                let end = (column + 1) * width / columns;
                rect(
                    area.x + x,
                    area.y + index / columns * row_height,
                    end - x,
                    row_height,
                )
            }
        }
    }

    pub(super) fn hit(self, x: i32, y: i32, files: usize) -> Option<Hit> {
        if !contains(rect(0, 0, self.width, self.document()), x, y) {
            return None;
        }
        [
            Hit::Open,
            Hit::Field(Focus::Sample),
            Hit::Smaller,
            Hit::Larger,
            Hit::Field(Focus::Unicode),
            Hit::Go,
        ]
        .into_iter()
        .find(|&hit| contains(self.control(hit), x, y))
        .or_else(|| {
            for pane in Pane::ALL {
                let count = match pane {
                    Pane::Fonts => files,
                    Pane::Blocks => BLOCKS.len(),
                    Pane::Glyphs => CODE_POINTS,
                };
                let visible = (self.rows(pane) * pane.columns()).min(count);
                if let Some(hit) = (0..visible)
                    .map(|index| Hit::Cell(pane, index))
                    .find(|&hit| contains(self.control(hit), x, y))
                {
                    return Some(hit);
                }
            }
            None
        })
    }

    fn status(self) -> usize {
        self.document().saturating_sub(27).max(PANELS_Y)
    }
}

const BG: u32 = 0x00161d28;
const PANEL: u32 = 0x00242e3d;
const FIELD: u32 = 0x000f1722;
const SELECTED: u32 = 0x002f5796;
const TEXT: u32 = 0x00edf1f5;
const MUTED: u32 = 0x009ba9bb;
const ACCENT: u32 = 0x009ac8ff;

pub(super) struct Line {
    bytes: [u8; 64],
    len: usize,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl Line {
    fn chars(&self) -> core::str::Chars<'_> {
        self.text().chars()
    }

    pub(super) fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

struct Painter<'a> {
    pixels: &'a mut [u32],
    layout: Layout,
    document: usize,
    ui: &'a mut Font,
}

impl Painter<'_> {
    fn clip(&self, mut area: PixelRect) -> PixelRect {
        area.width = area.width.min(self.layout.width.saturating_sub(area.x));
        area.height = area.height.min(self.document.saturating_sub(area.y));
        area
    }

    fn fill(&mut self, area: PixelRect, color: u32) {
        let area = self.clip(area);
        if area.width == 0 {
            return;
        }
        for y in area.y..area.y + area.height {
            let start = y * self.layout.width + area.x;
            self.pixels[start..start + area.width].fill(color);
        }
    }

    fn label(
        &mut self,
        area: PixelRect,
        text: impl Iterator<Item = char>,
        color: u32,
    ) -> Result<()> {
        let area = self.clip(area);
        if area.width > 8 && area.height > 0 {
            let width = self.layout.width;
            let start = area.y * width + area.x;
            let mut surface =
                Surface::new(&mut self.pixels[start..], area.width, area.height, width)?;
            let baseline = (area.height as i64 / 2 + 5).max(13);
            draw_text(
                &mut surface,
                self.ui,
                13,
                5 * 64,
                baseline,
                area.width - 2,
                text,
                color,
            )?;
        }
        Ok(())
    }

    fn button(&mut self, hit: Hit, label: &str) -> Result<()> {
        let r = self.layout.control(hit);
        let face = rect(r.x, r.y, r.width.saturating_sub(2), r.height);
        crate::ui_font::Button::default().draw(
            self.pixels,
            (self.layout.width, self.document),
            self.ui,
            face,
            label,
        )
    }

    fn field(&mut self, focus: Focus, field: &Field, active: bool) -> Result<()> {
        let area = self.clip(self.layout.control(Hit::Field(focus)));
        self.fill(area, FIELD);
        if active {
            self.fill(
                rect(
                    area.x,
                    area.y + area.height.saturating_sub(1),
                    area.width,
                    1,
                ),
                ACCENT,
            );
        }
        if area.width <= 8 || area.height == 0 {
            return Ok(());
        }
        let width = area.width - 8;
        let px = 13;
        let (skip, caret) = if active {
            crate::ui_font::path_caret(self.ui, px, &field.bytes[..field.cursor.caret], width)?
        } else {
            (0, 0)
        };
        let _ = field
            .pointer
            .refresh(self.ui, px, &field.bytes, skip, width);
        if active {
            let (left, right) = crate::ui_font::path_selection(
                self.ui,
                px,
                &field.bytes,
                skip,
                field.selection(),
                width,
            )?;
            self.fill(
                rect(
                    area.x + 5 + left,
                    area.y + 2,
                    right - left,
                    area.height.saturating_sub(4),
                ),
                SELECTED,
            );
        }
        let stride = self.layout.width;
        let start = area.y * stride + area.x;
        let mut surface = Surface::new(&mut self.pixels[start..], area.width, area.height, stride)?;
        draw_text(
            &mut surface,
            self.ui,
            px,
            5 * 64,
            area.height as i64 / 2 + 5,
            area.width - 2,
            path_chars(&field.bytes, false).skip(skip),
            TEXT,
        )?;
        if active && field.selection().is_empty() {
            self.fill(rect(area.x + 5 + caret, area.y + 4, 1, 15), ACCENT);
        }
        Ok(())
    }

    fn preview(&mut self, state: &mut Window) -> Result<()> {
        let area = self.clip(rect(
            MARGIN,
            PREVIEW_Y,
            self.layout.available(),
            PREVIEW_HEIGHT,
        ));
        self.fill(area, PANEL);
        let Some(current) = state.current.as_mut() else {
            return self.label(area, "Open a TrueType font to preview".chars(), MUTED);
        };
        let name = current
            .path
            .rsplit(|&b| b == b'/')
            .next()
            .unwrap_or_default();
        self.label(
            rect(area.x, area.y, area.width, 19),
            path_chars(name, true),
            ACCENT,
        )?;
        let px = SIZES[state.size];
        if area.width > 12 && area.height > 20 {
            let width = self.layout.width;
            let start = (area.y + 19) * width + area.x;
            let mut surface = Surface::new(
                &mut self.pixels[start..],
                area.width,
                area.height - 19,
                width,
            )?;
            let sample = core::str::from_utf8(&state.sample.bytes).unwrap_or_default();
            let draw = current
                .face
                .metrics(px)
                .map_err(i64::from)
                .and_then(|metrics| {
                    let ascent = (i64::from(metrics.ascender).max(0) + 63) / 64;
                    let descent = (-i64::from(metrics.descender).min(0) + 63) / 64;
                    let spare = ((area.height - 19) as i64 - ascent - descent).max(0);
                    let baseline = ascent + spare / 2;
                    draw_text(
                        &mut surface,
                        &mut current.face,
                        px,
                        8 * 64,
                        baseline,
                        area.width - 2,
                        sample.chars(),
                        TEXT,
                    )
                });
            if let Err(error) = draw {
                state.error.get_or_insert(("Cannot render specimen", error));
            }
        }
        Ok(())
    }

    fn glyphs(&mut self, state: &mut Window) -> Result<()> {
        let panel = &state.panels[Pane::Glyphs as usize];
        let start = panel.scroll.top * COLUMNS;
        let selected = panel.selected;
        let count = self.layout.rows(Pane::Glyphs) * COLUMNS;
        let area = self.layout.panel(Pane::Glyphs);
        let mut label = Line::default();
        let end = (start + count.saturating_sub(1)).min(CODE_POINTS - 1);
        let _ = write!(label, "Glyphs   U+{start:04X}–U+{end:04X}");
        self.label(rect(area.x, area.y, area.width, 22), label.chars(), ACCENT)?;
        self.field(
            Focus::Unicode,
            &state.unicode,
            state.focused && state.focus == Focus::Unicode,
        )?;
        self.button(Hit::Go, "Go")?;
        if let Some(current) = &mut state.current {
            for index in 0..count.min(CODE_POINTS - start) {
                let area = self.clip(self.layout.control(Hit::Cell(Pane::Glyphs, index)));
                if area.width < 4 || area.height < 4 {
                    continue;
                }
                let point = start + index;
                let scalar = char::from_u32(point as u32);
                let area = rect(area.x, area.y, area.width - 1, area.height - 1);
                self.fill(area, if point == selected { SELECTED } else { PANEL });
                match scalar {
                    Some(scalar) if current.face.covers(scalar) => {
                        if let Err(error) = self.cell(area, &mut current.face, scalar) {
                            state
                                .error
                                .get_or_insert(("Cannot render coverage glyph", error));
                        }
                    }
                    _ => {
                        let mark = if scalar.is_some() { "·" } else { "-" };
                        self.label(area, mark.chars(), MUTED)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn status(&mut self, state: &mut Window) -> Result<()> {
        let mut status = Line::default();
        let point = state.panels[Pane::Glyphs as usize].selected as u32;
        if state.focused && state.focus == Focus::Pane(Pane::Blocks) {
            let (_, block) = BLOCKS[state.panels[Pane::Blocks as usize].selected];
            self.label(
                rect(MARGIN, self.layout.status(), self.layout.available(), 23),
                block.chars(),
                ACCENT,
            )?;
            return Ok(());
        } else if let Some(current) = &mut state.current {
            let selected = match char::from_u32(point) {
                Some(scalar) if current.face.covers(scalar) => "Mapped",
                Some(_) => "Missing",
                None => "Surrogate",
            };
            let sample = core::str::from_utf8(&state.sample.bytes).unwrap_or_default();
            let missing = sample
                .chars()
                .filter(|&scalar| !current.face.covers(scalar))
                .count();
            let _ = write!(
                status,
                "U+{point:04X}  {selected}   /   Missing in sample: {missing}"
            );
        } else {
            let _ = write!(status, "U+{point:04X}   Open a TrueType font");
        }
        self.label(
            rect(MARGIN, self.layout.status(), self.layout.available(), 23),
            status.chars(),
            ACCENT,
        )
    }

    fn cell(&mut self, area: PixelRect, font: &mut Font, scalar: char) -> Result<()> {
        let width = self.layout.width;
        let start = area.y * width + area.x;
        let mut surface = Surface::new(&mut self.pixels[start..], area.width, area.height, width)?;
        let px = area.height.saturating_sub(2).clamp(6, 18) as u32;
        let glyph = font.glyph(px, scalar).map_err(i64::from)?;
        let advance = i64::from(glyph.advance()) / 64;
        let x = ((area.width as i64 - advance) / 2).max(1);
        let baseline = (area.height * 4 / 5) as i64;
        surface.draw_glyph(x, baseline, &glyph, TEXT);
        Ok(())
    }

    fn list(&mut self, state: &Window, pane: Pane, title: &str) -> Result<()> {
        let area = self.layout.panel(pane);
        let panel = &state.panels[pane as usize];
        self.fill(area, PANEL);
        self.label(rect(area.x, area.y, area.width, 22), title.chars(), ACCENT)?;
        for index in 0..self.layout.rows(pane) {
            let absolute = panel.scroll.top + index;
            let (name, chosen) = match pane {
                Pane::Fonts => {
                    let Some(path) = state.font_path(absolute) else {
                        break;
                    };
                    let name = path.rsplit(|&byte| byte == b'/').next().unwrap_or(path);
                    let chosen = state
                        .current
                        .as_ref()
                        .is_some_and(|font| &*font.path == path);
                    (name.strip_suffix(b".ttf").unwrap_or(name), chosen)
                }
                Pane::Blocks => {
                    let Some(&(_, name)) = BLOCKS.get(absolute) else {
                        break;
                    };
                    (name.as_bytes(), false)
                }
                Pane::Glyphs => unreachable!(),
            };
            let area = self.layout.control(Hit::Cell(pane, index));
            if chosen
                || (state.focused && state.focus == Focus::Pane(pane) && panel.selected == absolute)
            {
                self.fill(area, SELECTED);
            }
            self.label(area, path_chars(name, true), TEXT)?;
        }
        Ok(())
    }

    fn draw(&mut self, state: &mut Window) -> Result<()> {
        let label_width = self.layout.control(Hit::Field(Focus::Sample)).x - MARGIN;
        if let Some(font) = &state.current {
            let width = self.layout.control(Hit::Open).x.saturating_sub(MARGIN + 4);
            self.label(
                rect(MARGIN, PATH_Y, width, 23),
                path_chars(&font.path, true),
                MUTED,
            )?;
        }
        self.label(
            rect(MARGIN, SAMPLE_Y, label_width, 23),
            "Sample".chars(),
            MUTED,
        )?;
        self.field(
            Focus::Sample,
            &state.sample,
            state.focused && state.focus == Focus::Sample,
        )?;
        self.button(Hit::Open, "Open")?;
        self.button(Hit::Smaller, "−")?;
        self.button(Hit::Larger, "+")?;
        let mut size = Line::default();
        let _ = write!(size, "{} px", SIZES[state.size]);
        let size_x = self.layout.control(Hit::Smaller);
        self.label(
            rect(
                size_x.x + size_x.width,
                size_x.y,
                self.layout.button(),
                size_x.height,
            ),
            size.chars(),
            TEXT,
        )?;
        self.preview(state)?;
        self.list(state, Pane::Fonts, "Installed fonts")?;
        self.list(state, Pane::Blocks, "Unicode blocks")?;
        self.glyphs(state)?;
        for pane in Pane::ALL {
            let area = self.clip(self.layout.body(pane));
            if area.width == 0 || area.height == 0 {
                continue;
            }
            if state.focused && state.focus == Focus::Pane(pane) {
                self.fill(rect(area.x, area.y - 1, area.width, 1), ACCENT);
            }
            let stride = self.layout.width;
            let start = area.y * stride + area.x;
            state.panels[pane as usize].scroll.draw_region(
                &mut self.pixels[start..],
                stride,
                area.width,
                area.height,
            );
        }
        self.status(state)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    surface: &mut Surface<'_>,
    font: &mut Font,
    px: u32,
    mut pen: i64,
    baseline: i64,
    right: usize,
    chars: impl Iterator<Item = char>,
    color: u32,
) -> Result<i64> {
    for scalar in chars {
        if pen / 64 >= right as i64 {
            break;
        }
        let glyph = font.glyph(px, scalar).map_err(i64::from)?;
        surface.draw_glyph(pen / 64, baseline, &glyph, color);
        pen += i64::from(glyph.advance());
    }
    Ok(pen)
}

pub(super) struct Frame {
    pub(super) layout: Layout,
    front: Mapping,
    next: Mapping,
    first: bool,
}

impl Frame {
    pub(super) fn new(layout: Layout) -> Result<Self> {
        let size = layout
            .width
            .checked_mul(layout.height)
            .and_then(|pixels| pixels.checked_mul(size_of::<u32>()))
            .ok_or(-75)?;
        Ok(Self {
            layout,
            front: Mapping::new(size)?,
            next: Mapping::new(size)?,
            first: true,
        })
    }

    pub(super) fn draw(&mut self, state: &mut Window, ui: &mut Font) -> Result<()> {
        let Layout { width, height } = self.layout;
        // SAFETY: this exclusive mapping contains width * height aligned pixels.
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(self.next.ptr.cast().as_ptr(), width * height)
        };
        pixels.fill(BG);
        let bar = BAR_HEIGHT.min(height);
        Painter {
            pixels: &mut pixels[width * bar..],
            ui,
            document: height - bar,
            layout: self.layout,
        }
        .draw(state)?;
        let copy_enabled = state.mapped_selection().is_some();
        state
            .menu
            .paint_with_items(MENUS, pixels, width, height, ui, |command| {
                !matches!(command, super::Command::Copy) || copy_enabled
            })?;
        state.textbox.draw(pixels, (width, height), ui)
    }

    pub(super) fn present(&mut self, client: &Client<Window>) -> Result<()> {
        let Layout { width, height } = self.layout;
        // SAFETY: both disjoint, initialized mappings have room for these pixels.
        let (front, next) = unsafe {
            (
                core::slice::from_raw_parts::<u32>(self.front.ptr.cast().as_ptr(), width * height),
                core::slice::from_raw_parts::<u32>(self.next.ptr.cast().as_ptr(), width * height),
            )
        };
        if self.first {
            client.present(width, height, |i| next[i])?;
        } else if let Some(r) = frame_damage(front, next, width) {
            client.patch(r, |i| next[(r.y + i / r.width) * width + r.x + i % r.width])?;
        }
        self.first = false;
        core::mem::swap(&mut self.front, &mut self.next);
        Ok(())
    }
}
