//! Dispatch window-owned dialogs on File Manager's existing UI thread.
use super::{Edit, Prompt, Window, view};
use crate::{
    buffer::Buffer,
    desktop::{
        PixelRect, Result, WINDOW_BUTTON, WINDOW_CLOSE, WINDOW_CONFIGURE, WINDOW_KEY,
        WINDOW_LOCK_STATE, WINDOW_RESET, WINDOW_WHEEL,
    },
    desktop_client::Client,
    file_ui::{
        BLUE, EDGE, FACE, INK, INSET, Input, Line, MUTED, Paint, contains,
        modal::{self, Dialog},
        rect,
    },
};
use core::{cell::RefCell, fmt::Write};
use gultall_syscall as p;
use gultall_text::Font;

#[derive(Default)]
pub(crate) struct Keys {
    modifiers: u8,
    locks: u64,
}

impl Keys {
    pub fn values(&self) -> (bool, bool, u64) {
        (
            self.modifiers & 3 != 0,
            self.modifiers & 12 != 0,
            self.locks,
        )
    }

    pub fn event(&mut self, op: u64, a: u64, b: u64) -> bool {
        match op {
            WINDOW_RESET => {
                self.modifiers = 0;
                if a == 1 {
                    self.locks = b & 3;
                }
            }
            WINDOW_LOCK_STATE => self.locks = a & 3,
            WINDOW_KEY => {
                let bit = match a {
                    42 => 1,
                    54 => 2,
                    29 => 4,
                    97 => 8,
                    _ => return false,
                };
                if b == 0 {
                    self.modifiers &= !bit;
                } else {
                    self.modifiers |= bit;
                }
            }
            _ => return false,
        }
        true
    }
}

const MOVE_DIALOG_SIZE: (usize, usize) = (560, 296);
const ERROR_DIALOG_SIZE: (usize, usize) = (560, 316);
const PATH_FONT_PX: u32 = 15;
const PATH_LINE_HEIGHT: usize = 18;
const PATH_SCROLLBAR_WIDTH: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MoveTarget {
    Yes,
    No,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum MoveConfirm {
    Confirmed,
    Canceled,
    LocalError(i64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PathLine {
    Label(usize),
    Path {
        field: usize,
        start: usize,
        end: usize,
    },
    Spacer,
}

struct WrapState {
    width: usize,
    lines: Buffer<PathLine>,
}

/// Scrollable, pixel-wrapped display for complete escaped source and intended
/// destination paths backed by fallible buffers.
struct PathWell {
    fields: Buffer<(Line, Buffer<u8>)>,
    pair_grouped: bool,
    wrap: RefCell<WrapState>,
    scroll: usize,
}

/// Owner-modal confirmation for clipboard moves. Displays every complete escaped
/// source path and intended destination path with pixel-accurate wrapping and
/// vertical scrolling so long shared prefixes or additional queued items cannot
/// hide item identity.
struct MoveConfirmation {
    title: Line,
    header: Line,
    subtitle: Line,
    well: PathWell,
    drop_moving: Option<bool>,
    default_yes: bool,
    pressed: Option<MoveTarget>,
}

/// Owner-modal error report for file transfers. Displays the failure reason,
/// partial-copy and claim-state guidance, and the complete escaped source and
/// intended destination paths (including the child created by the worker).
struct TransferErrorDialog {
    title: &'static str,
    cause: Line,
    partial: bool,
    claimed: bool,
    well: PathWell,
    pressed: bool,
}

fn escape_path(path: &[u8]) -> Result<Buffer<u8>> {
    let mut out = Buffer::new();
    let mut encoded = [0u8; 4];
    for ch in crate::desktop::path_chars(path, true) {
        out.append(ch.encode_utf8(&mut encoded).as_bytes())?;
    }
    Ok(out)
}

struct TransferFailure<'a> {
    source: &'a [u8],
    destination: &'a [u8],
    moving: bool,
    claimed: bool,
    code: i64,
    partial: bool,
}

impl<'a> TransferFailure<'a> {
    fn from_error(error: &'a super::TransferError) -> Self {
        Self {
            source: &error.transfer.source,
            destination: &error.transfer.destination,
            moving: error.transfer.moving,
            claimed: error.transfer.claimed,
            code: error.code,
            partial: error.partial,
        }
    }
}

fn transfer_target_paths(source: &[u8], destination: &[u8]) -> Result<Buffer<u8>> {
    let name = super::basename(source);
    if name.is_empty() {
        crate::launcher_descriptor::bytes(&[destination])
    } else {
        super::model::child(destination, name)
    }
}

#[cfg(test)]
fn transfer_target(transfer: &super::Transfer) -> Result<Buffer<u8>> {
    transfer_target_paths(&transfer.source, &transfer.destination)
}

fn wrap_path_lines(
    text: &str,
    field: usize,
    max_width: usize,
    advance: &mut impl FnMut(char) -> Result<i64>,
    out: &mut Buffer<PathLine>,
) -> Result<()> {
    let limit = i64::try_from(max_width.max(1))
        .unwrap_or(i64::MAX / 64)
        .saturating_mul(64);
    let mut line_start = 0usize;
    let mut pen = 0i64;
    let mut break_at = None::<usize>;
    let mut break_pen = 0i64;
    for (idx, ch) in text.char_indices() {
        let ch_adv = advance(ch)?.max(0);
        if line_start < idx && pen.saturating_add(ch_adv) > limit {
            if let Some(split) = break_at
                && split > line_start
                && break_pen >= limit / 2
            {
                out.reserve_additional(1)?;
                out.push(PathLine::Path {
                    field,
                    start: line_start,
                    end: split,
                });
                line_start = split;
                pen = pen.saturating_sub(break_pen);
                break_at = None;
                break_pen = 0;
                if line_start < idx && pen.saturating_add(ch_adv) > limit {
                    out.reserve_additional(1)?;
                    out.push(PathLine::Path {
                        field,
                        start: line_start,
                        end: idx,
                    });
                    line_start = idx;
                    pen = 0;
                }
            } else {
                out.reserve_additional(1)?;
                out.push(PathLine::Path {
                    field,
                    start: line_start,
                    end: idx,
                });
                line_start = idx;
                pen = 0;
                break_at = None;
                break_pen = 0;
            }
        }
        pen = pen.saturating_add(ch_adv);
        if matches!(ch, '/' | '-' | '_' | ' ') {
            break_at = Some(idx + ch.len_utf8());
            break_pen = pen;
        }
    }
    out.reserve_additional(1)?;
    out.push(PathLine::Path {
        field,
        start: line_start,
        end: text.len(),
    });
    Ok(())
}

fn build_path_lines(
    fields: &[(Line, Buffer<u8>)],
    max_width: usize,
    pair_grouped: bool,
    mut advance: impl FnMut(char) -> Result<i64>,
) -> Result<Buffer<PathLine>> {
    let mut lines = Buffer::new();
    for (field, (_, text)) in fields.iter().enumerate() {
        lines.reserve_additional(2)?;
        if field != 0 && (!pair_grouped || field % 2 == 0) {
            lines.push(PathLine::Spacer);
        }
        lines.push(PathLine::Label(field));
        wrap_path_lines(
            core::str::from_utf8(text).unwrap(),
            field,
            max_width,
            &mut advance,
            &mut lines,
        )?;
    }
    Ok(lines)
}

fn line_from_str(text: &str) -> Line {
    let mut line = Line::new();
    let _ = line.write_str(text);
    line
}

impl PathWell {
    fn with_advance(
        source: &[u8],
        target: &[u8],
        well: PixelRect,
        advance: impl FnMut(char) -> Result<i64>,
    ) -> Result<Self> {
        Self::with_fields(&[("From", source), ("To", target)], well, advance)
    }

    fn with_fields(
        content: &[(&'static str, &[u8])],
        well: PixelRect,
        advance: impl FnMut(char) -> Result<i64>,
    ) -> Result<Self> {
        let mut fields = Buffer::new();
        fields.reserve(content.len())?;
        for &(label, path) in content {
            fields.push((line_from_str(label), escape_path(path)?));
        }
        let width = Self::text_width(well);
        let lines = build_path_lines(&fields, width, false, advance)?;
        Ok(Self {
            fields,
            pair_grouped: false,
            wrap: RefCell::new(WrapState { width, lines }),
            scroll: 0,
        })
    }

    fn with_pairs(
        pairs: &[(Buffer<u8>, Buffer<u8>)],
        well: PixelRect,
        advance: impl FnMut(char) -> Result<i64>,
    ) -> Result<Self> {
        if pairs.len() == 1 {
            return Self::with_advance(&pairs[0].0, &pairs[0].1, well, advance);
        }
        let mut fields = Buffer::new();
        fields.reserve(pairs.len().checked_mul(2).ok_or(-12)?)?;
        for (index, (source, target)) in pairs.iter().enumerate() {
            let mut from_label = Line::new();
            let _ = write!(from_label, "{}. From", index + 1);
            let mut to_label = Line::new();
            let _ = write!(to_label, "{}. To", index + 1);
            fields.push((from_label, escape_path(source)?));
            fields.push((to_label, escape_path(target)?));
        }
        let width = Self::text_width(well);
        let lines = build_path_lines(&fields, width, true, advance)?;
        Ok(Self {
            fields,
            pair_grouped: true,
            wrap: RefCell::new(WrapState { width, lines }),
            scroll: 0,
        })
    }

    fn text_width(well: PixelRect) -> usize {
        well.width
            .saturating_sub(16 + PATH_SCROLLBAR_WIDTH + 6)
            .max(32)
    }

    fn visible_lines(well: PixelRect) -> usize {
        (well.height.saturating_sub(12) / PATH_LINE_HEIGHT).max(1)
    }

    fn scrollbar_rects(
        well: PixelRect,
        total: usize,
        scroll: usize,
    ) -> Option<(PixelRect, PixelRect)> {
        let visible = Self::visible_lines(well);
        if total <= visible {
            return None;
        }
        if well.width < PATH_SCROLLBAR_WIDTH + 8 || well.height < 12 {
            return None;
        }
        let track = rect(
            well.x + well.width - PATH_SCROLLBAR_WIDTH - 3,
            well.y + 3,
            PATH_SCROLLBAR_WIDTH,
            well.height - 6,
        );
        let thumb_h = ((track.height * visible) / total).max(20).min(track.height);
        let max_scroll = total - visible;
        let travel = track.height.saturating_sub(thumb_h);
        let thumb_y = track.y + (travel * scroll.min(max_scroll)) / max_scroll;
        Some((track, rect(track.x, thumb_y, track.width, thumb_h)))
    }

    fn line_count(&self) -> usize {
        self.wrap.borrow().lines.len()
    }

    fn max_scroll(&self, well: PixelRect) -> usize {
        self.line_count().saturating_sub(Self::visible_lines(well))
    }

    fn clamp_scroll(&mut self, well: PixelRect) {
        self.scroll = self.scroll.min(self.max_scroll(well));
    }

    fn scroll_by(&mut self, delta: isize, well: PixelRect) {
        let max = self.max_scroll(well);
        self.scroll = if delta < 0 {
            self.scroll.saturating_sub(delta.unsigned_abs())
        } else {
            self.scroll.saturating_add(delta as usize).min(max)
        };
    }

    fn scroll_key(&mut self, well: PixelRect, code: u64, repeat: bool) {
        match code {
            103 => self.scroll_by(-1, well),
            108 => self.scroll_by(1, well),
            104 => self.scroll_by(-(Self::visible_lines(well) as isize), well),
            109 => self.scroll_by(Self::visible_lines(well) as isize, well),
            102 if !repeat => self.scroll = 0,
            107 if !repeat => self.scroll = self.max_scroll(well),
            _ => {}
        }
    }

    fn scroll_wheel(&mut self, well: PixelRect, b: u64) {
        if b as u32 == u32::from(p::REL_WHEEL) {
            let delta = -((b >> 32) as i32 as isize);
            self.scroll_by(delta.saturating_mul(3), well);
        }
    }

    fn scrollbar_click(&mut self, well: PixelRect, x: usize, y: usize) {
        if let Some((track, thumb)) = Self::scrollbar_rects(well, self.line_count(), self.scroll)
            && contains(track, x, y)
        {
            let page = Self::visible_lines(well) as isize;
            if y < thumb.y {
                self.scroll_by(-page, well);
            } else if y >= thumb.y + thumb.height {
                self.scroll_by(page, well);
            }
        }
    }

    fn line_slice(&self, line: PathLine) -> Option<&str> {
        match line {
            PathLine::Label(field) => Some(self.fields[field].0.text()),
            PathLine::Path { field, start, end } => {
                Some(core::str::from_utf8(&self.fields[field].1[start..end]).unwrap())
            }
            PathLine::Spacer => None,
        }
    }

    fn ensure_wrapped(&self, well: PixelRect, font: &mut Font) -> Result<()> {
        let width = Self::text_width(well);
        if self.wrap.borrow().width == width {
            return Ok(());
        }
        let lines = build_path_lines(&self.fields, width, self.pair_grouped, |ch| {
            font.advance(PATH_FONT_PX, ch)
                .map(|n| i64::from(n).max(0))
                .map_err(i64::from)
        })?;
        *self.wrap.borrow_mut() = WrapState { width, lines };
        Ok(())
    }

    fn draw(&self, paint: &mut Paint<'_>, well: PixelRect) -> Result<()> {
        self.ensure_wrapped(well, paint.font)?;
        paint.panel(well, INSET);
        let text_w = Self::text_width(well);
        let visible = Self::visible_lines(well);
        let wrap = self.wrap.borrow();
        let total = wrap.lines.len();
        let scroll = self.scroll.min(total.saturating_sub(visible));
        for (row, &line) in wrap.lines.iter().skip(scroll).take(visible).enumerate() {
            if let Some(text) = self.line_slice(line) {
                let color = match line {
                    PathLine::Label(_) => MUTED,
                    PathLine::Path { .. } => INK,
                    PathLine::Spacer => continue,
                };
                paint.text(
                    rect(
                        well.x + 8,
                        well.y + 6 + row * PATH_LINE_HEIGHT,
                        text_w,
                        PATH_LINE_HEIGHT,
                    ),
                    text,
                    color,
                )?;
            }
        }
        if let Some((track, thumb)) = Self::scrollbar_rects(well, total, scroll) {
            paint.fill(track, FACE);
            paint.fill(thumb, EDGE);
        }
        Ok(())
    }
}

impl MoveConfirmation {
    fn with_advance(
        source: &[u8],
        target: &[u8],
        advance: impl FnMut(char) -> Result<i64>,
    ) -> Result<Self> {
        let well =
            PathWell::with_advance(source, target, Self::well_rect(MOVE_DIALOG_SIZE), advance)?;
        Ok(Self {
            title: line_from_str("Move file or folder"),
            header: line_from_str("Move can replace a compatible item."),
            subtitle: line_from_str("Review the source and intended destination below."),
            well,
            drop_moving: None,
            default_yes: false,
            pressed: None,
        })
    }

    fn with_pairs(
        pairs: &[(Buffer<u8>, Buffer<u8>)],
        advance: impl FnMut(char) -> Result<i64>,
    ) -> Result<Self> {
        if pairs.is_empty() {
            return Err(-22);
        }
        if pairs.len() == 1 {
            return Self::with_advance(&pairs[0].0, &pairs[0].1, advance);
        }
        let well = PathWell::with_pairs(pairs, Self::well_rect(MOVE_DIALOG_SIZE), advance)?;
        let mut title = Line::new();
        let _ = write!(title, "Move {} items", pairs.len());
        let mut subtitle = Line::new();
        let _ = write!(
            subtitle,
            "Review all {} sources and intended destinations below.",
            pairs.len()
        );
        Ok(Self {
            title,
            header: line_from_str("Move can replace compatible items."),
            subtitle,
            well,
            drop_moving: None,
            default_yes: false,
            pressed: None,
        })
    }

    fn well_rect((w, h): (usize, usize)) -> PixelRect {
        rect(16, 58, w.saturating_sub(32), h.saturating_sub(108))
    }

    fn move_buttons((w, h): (usize, usize)) -> [(MoveTarget, PixelRect); 2] {
        let gap = 10;
        let width = (w.saturating_sub(20 + gap) / 2).min(94);
        let group = width * 2 + gap;
        let x = w.saturating_sub(group) / 2;
        let y = h.saturating_sub(38);
        [
            (MoveTarget::Yes, rect(x, y, width, 27)),
            (MoveTarget::No, rect(x + width + gap, y, width, 27)),
        ]
    }
}

fn draw_warning_triangle(paint: &mut Paint<'_>, x: usize, y: usize) {
    for dy in 0_i32..36 {
        for dx in 0_i32..36 {
            if (2..=32).contains(&dy) && (dx - 17).abs() <= (dy + 2) / 2 {
                let color = if dy >= 31 { 0xae7818 } else { 0xe8b948 };
                paint.fill(rect(x + dx as usize, y + dy as usize, 1, 1), color);
            }
        }
    }
    paint.fill(rect(x + 16, y + 13, 3, 10), 0x473114);
    paint.fill(rect(x + 16, y + 26, 3, 3), 0x473114);
}

fn draw_error_circle(paint: &mut Paint<'_>, x: usize, y: usize) {
    for dy in 0_i32..36 {
        for dx in 0_i32..36 {
            let (u, v) = (dx * 2 - 35, dy * 2 - 35);
            let distance = u * u + v * v;
            if distance <= 35 * 35 {
                let color = if distance > 31 * 31 {
                    0xb8d8f3
                } else {
                    0xc93545
                };
                paint.fill(rect(x + dx as usize, y + dy as usize, 1, 1), color);
            }
        }
    }
    for i in 0..14 {
        paint.fill(rect(x + 11 + i, y + 11 + i, 2, 2), INK);
        paint.fill(rect(x + 24 - i, y + 11 + i, 2, 2), INK);
    }
}

fn draw_dialog_button(
    paint: &mut Paint<'_>,
    r: PixelRect,
    label: &str,
    primary: bool,
    focused: bool,
) -> Result<()> {
    paint.action(r, label, primary, focused, true)
}

#[derive(Clone, Copy)]
pub(super) enum FolderChoice {
    Run,
    OpenContents,
    Cancel,
}

struct FolderConfirmation {
    paths: PathWell,
    focus: usize,
    pressed: Option<usize>,
}

impl FolderConfirmation {
    const OPTIONS: [(FolderChoice, &'static str); 3] = [
        (FolderChoice::Run, "Run"),
        (FolderChoice::OpenContents, "Open Contents"),
        (FolderChoice::Cancel, "Cancel"),
    ];

    fn paths_rect((width, height): (usize, usize)) -> PixelRect {
        rect(16, 16, width.saturating_sub(32), height.saturating_sub(66))
    }

    fn buttons((width, height): (usize, usize)) -> [PixelRect; 3] {
        let width_each = (width.saturating_sub(40) / 3).min(130);
        let start = width.saturating_sub(3 * width_each + 20) / 2;
        core::array::from_fn(|i| {
            rect(
                start + i * (width_each + 10),
                height.saturating_sub(38),
                width_each,
                27,
            )
        })
    }
}

impl Dialog for FolderConfirmation {
    type Action = FolderChoice;

    fn size(&self) -> (usize, usize) {
        MOVE_DIALOG_SIZE
    }

    fn title(&self) -> &[u8] {
        b"Run Folder Action?"
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        paint.fill(rect(0, 0, paint.size.0, paint.size.1), FACE);
        self.paths.draw(paint, Self::paths_rect(paint.size))?;
        for (i, area) in Self::buttons(paint.size).into_iter().enumerate() {
            draw_dialog_button(paint, area, Self::OPTIONS[i].1, i == 0, self.focus == i)?;
        }
        Ok(())
    }

    fn error(&mut self, _: i64) {}

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<FolderChoice> {
        let paths = Self::paths_rect(size);
        match op {
            WINDOW_CLOSE => return Input::Cancel,
            WINDOW_RESET | WINDOW_CONFIGURE => {
                self.pressed = None;
                self.paths.clamp_scroll(paths);
            }
            WINDOW_KEY if b == 1 => match a {
                1 => return Input::Cancel,
                28 | 96 => return Input::Choose(Self::OPTIONS[self.focus].0),
                15 | 106 => self.focus = (self.focus + 1) % Self::OPTIONS.len(),
                105 => self.focus = (self.focus + Self::OPTIONS.len() - 1) % Self::OPTIONS.len(),
                code => self.paths.scroll_key(paths, code, false),
            },
            WINDOW_KEY if b == 2 => self.paths.scroll_key(paths, a, true),
            WINDOW_WHEEL => self.paths.scroll_wheel(paths, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let point = crate::file_ui::point(a);
                let hit = point.and_then(|(x, y)| {
                    Self::buttons(size)
                        .into_iter()
                        .position(|area| contains(area, x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if hit.is_none()
                        && let Some((x, y)) = point
                    {
                        self.paths.scrollbar_click(paths, x, y);
                    }
                } else if let Some(pressed) = self.pressed.take()
                    && hit == Some(pressed)
                {
                    return Input::Choose(Self::OPTIONS[pressed].0);
                }
            }
            _ => {}
        }
        Input::None
    }
}

pub(super) fn confirm_folder_action(
    client: &Client<Window>,
    font: &mut Font,
    folder: &[u8],
    name: &[u8],
    command: &[u8],
) -> Result<FolderChoice> {
    let paths = PathWell::with_fields(
        &[("Folder", folder), ("Action", name), ("Command", command)],
        FolderConfirmation::paths_rect(MOVE_DIALOG_SIZE),
        |ch| {
            font.advance(PATH_FONT_PX, ch)
                .map(|n| i64::from(n).max(0))
                .map_err(i64::from)
        },
    )?;
    let mut dialog = FolderConfirmation {
        paths,
        focus: 2,
        pressed: None,
    };
    let mut chosen = FolderChoice::Cancel;
    modal::run(client, &mut dialog, font, |_, choice| {
        chosen = choice;
        Ok(())
    })?;
    Ok(chosen)
}

impl Dialog for MoveConfirmation {
    type Action = bool;

    fn size(&self) -> (usize, usize) {
        MOVE_DIALOG_SIZE
    }

    fn title(&self) -> &[u8] {
        self.title.text().as_bytes()
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = paint.size;
        paint.fill(rect(0, 0, w, h), FACE);
        draw_warning_triangle(paint, 16, 12);
        let header_w = w.saturating_sub(78);
        paint.text(
            rect(62, 12, header_w, 20),
            match self.drop_moving {
                None => self.header.text(),
                Some(true) if self.well.pair_grouped => "Move these items to this folder?",
                Some(false) if self.well.pair_grouped => "Copy these items to this folder?",
                Some(true) => "Move the item to this folder?",
                Some(false) => "Copy the item to this folder?",
            },
            INK,
        )?;
        paint.text(rect(62, 32, header_w, 20), self.subtitle.text(), MUTED)?;
        self.well.draw(paint, Self::well_rect(paint.size))?;
        for (target, r) in Self::move_buttons(paint.size) {
            let (label, primary, focused) = match target {
                MoveTarget::Yes => ("Yes", true, self.default_yes),
                MoveTarget::No => ("No", false, !self.default_yes),
            };
            draw_dialog_button(paint, r, label, primary, focused)?;
        }
        Ok(())
    }

    fn error(&mut self, _: i64) {}

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<bool> {
        let well = Self::well_rect(size);
        match op {
            WINDOW_CLOSE => return Input::Cancel,
            WINDOW_RESET => self.pressed = None,
            WINDOW_CONFIGURE => {
                self.pressed = None;
                self.well.clamp_scroll(well);
            }
            WINDOW_KEY if b == 1 => match a {
                1 => return Input::Cancel,
                28 | 96 => return Input::Choose(self.default_yes),
                15 | 105 | 106 => self.default_yes = !self.default_yes,
                code => self.well.scroll_key(well, code, false),
            },
            WINDOW_KEY if b == 2 => self.well.scroll_key(well, a, true),
            WINDOW_WHEEL => self.well.scroll_wheel(well, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let pt = crate::file_ui::point(a);
                let hit = pt.and_then(|(x, y)| {
                    Self::move_buttons(size)
                        .into_iter()
                        .find_map(|(target, r)| contains(r, x, y).then_some(target))
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if hit.is_none()
                        && let Some((x, y)) = pt
                    {
                        self.well.scrollbar_click(well, x, y);
                    }
                } else if let Some(pressed) = self.pressed.take()
                    && hit == Some(pressed)
                {
                    return Input::Choose(pressed == MoveTarget::Yes);
                }
            }
            _ => {}
        }
        Input::None
    }
}

fn transfer_cause(code: i64) -> Line {
    let mut cause = Line::new();
    let reason = match code {
        -2 => "Item or destination does not exist",
        -12 => "Out of memory",
        -13 => "Permission denied",
        -16 => "Another file operation is in progress",
        -17 => "An item with that name already exists",
        -18 => "A folder cannot be moved across volumes",
        -20 => "A path component is not a folder",
        -22 => "Invalid path or operation",
        -28 => "No space available",
        -30 => "Read-only volume",
        -39 => "Folder is not empty",
        -95 => "Unsupported operation",
        -116 => "The clipboard or destination changed",
        -117 => "Check the destination and remaining Trash data",
        crate::clipboard_client::UNCERTAIN => "The move claim acknowledgment was lost",
        _ => "Filesystem operation failed",
    };
    let _ = write!(cause, "{reason} ({code})");
    cause
}

impl TransferErrorDialog {
    fn well_rect_for(size: (usize, usize), header_lines: usize) -> PixelRect {
        let top = if header_lines >= 3 { 78 } else { 58 };
        rect(
            16,
            top,
            size.0.saturating_sub(32),
            size.1.saturating_sub(top + 50),
        )
    }

    fn header_lines(&self) -> usize {
        1 + usize::from(self.partial) + usize::from(self.claimed)
    }

    fn well_rect(&self, size: (usize, usize)) -> PixelRect {
        Self::well_rect_for(size, self.header_lines())
    }

    fn ok_button((w, h): (usize, usize)) -> PixelRect {
        let width = w.saturating_sub(20).min(94);
        rect(w.saturating_sub(width) / 2, h.saturating_sub(38), width, 27)
    }

    fn with_advance(
        failure: &TransferFailure<'_>,
        target: &[u8],
        advance: impl FnMut(char) -> Result<i64>,
    ) -> Result<Self> {
        let title = if failure.moving {
            "Move failed"
        } else {
            "Copy failed"
        };
        let header_lines = 1 + usize::from(failure.partial) + usize::from(failure.claimed);
        let well = PathWell::with_advance(
            failure.source,
            target,
            Self::well_rect_for(ERROR_DIALOG_SIZE, header_lines),
            advance,
        )?;
        Ok(Self {
            title,
            cause: transfer_cause(failure.code),
            partial: failure.partial,
            claimed: failure.claimed,
            well,
            pressed: false,
        })
    }

    fn new(failure: &TransferFailure<'_>, target: &[u8], font: &mut Font) -> Result<Self> {
        Self::with_advance(failure, target, |ch| {
            font.advance(PATH_FONT_PX, ch)
                .map(|n| i64::from(n).max(0))
                .map_err(i64::from)
        })
    }
}

impl Dialog for TransferErrorDialog {
    type Action = ();

    fn size(&self) -> (usize, usize) {
        ERROR_DIALOG_SIZE
    }

    fn title(&self) -> &[u8] {
        self.title.as_bytes()
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = paint.size;
        paint.fill(rect(0, 0, w, h), FACE);
        draw_error_circle(paint, 16, 12);
        let header_w = w.saturating_sub(78);
        paint.text(rect(62, 12, header_w, 20), self.cause.text(), INK)?;
        let mut y = 32;
        if self.partial {
            paint.text(
                rect(62, y, header_w, 20),
                "Inspect the destination for a partial copy.",
                MUTED,
            )?;
            y += 20;
        }
        if self.claimed {
            paint.text(
                rect(62, y, header_w, 20),
                "Cut the source again before retrying.",
                MUTED,
            )?;
        }
        self.well.draw(paint, self.well_rect(paint.size))?;
        draw_dialog_button(paint, Self::ok_button(paint.size), "OK", true, true)?;
        Ok(())
    }

    fn error(&mut self, _: i64) {}

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<()> {
        let well = self.well_rect(size);
        match op {
            WINDOW_CLOSE => return Input::Cancel,
            WINDOW_RESET => self.pressed = false,
            WINDOW_CONFIGURE => {
                self.pressed = false;
                self.well.clamp_scroll(well);
            }
            WINDOW_KEY if b == 1 => match a {
                1 => return Input::Cancel,
                28 | 96 => return Input::Choose(()),
                code => self.well.scroll_key(well, code, false),
            },
            WINDOW_KEY if b == 2 => self.well.scroll_key(well, a, true),
            WINDOW_WHEEL => self.well.scroll_wheel(well, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let pt = crate::file_ui::point(a);
                let hit = pt.is_some_and(|(x, y)| contains(Self::ok_button(size), x, y));
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if !hit && let Some((x, y)) = pt {
                        self.well.scrollbar_click(well, x, y);
                    }
                } else if core::mem::take(&mut self.pressed) && hit {
                    return Input::Choose(());
                }
            }
            _ => {}
        }
        Input::None
    }
}

#[cfg(test)]
fn prepare_move_confirmation(
    transfer: &super::Transfer,
    advance: impl FnMut(char) -> Result<i64>,
) -> Result<MoveConfirmation> {
    let target = transfer_target(transfer)?;
    MoveConfirmation::with_advance(&transfer.source, &target, advance)
}

fn prepare_move_confirmation_queue(
    queue: &[super::QueuedTransfer],
    advance: impl FnMut(char) -> Result<i64>,
) -> Result<MoveConfirmation> {
    if queue.is_empty() {
        return Err(-22);
    }
    let mut pairs = Buffer::new();
    pairs.reserve(queue.len())?;
    for item in queue {
        let source = crate::launcher_descriptor::bytes(&[&item.source])?;
        let target = transfer_target_paths(&item.source, &item.destination)?;
        pairs.push((source, target));
    }
    MoveConfirmation::with_pairs(&pairs, advance)
}

fn classify_move_modal_result(
    outcome: Result<bool>,
    parent_closed: bool,
    probe_parent: impl FnOnce() -> Result<()>,
) -> Result<MoveConfirm> {
    match outcome {
        Ok(true) => Ok(MoveConfirm::Confirmed),
        Ok(false) => Ok(MoveConfirm::Canceled),
        Err(code) => {
            if parent_closed {
                return Ok(MoveConfirm::Canceled);
            }
            probe_parent()?;
            Ok(MoveConfirm::LocalError(code))
        }
    }
}

pub(super) fn confirm_drop(
    client: &Client<Window>,
    font: &mut Font,
    queue: &[super::QueuedTransfer],
) -> Result<MoveConfirm> {
    let mut dialog = match prepare_move_confirmation_queue(queue, |ch| {
        font.advance(PATH_FONT_PX, ch)
            .map(|n| i64::from(n).max(0))
            .map_err(i64::from)
    }) {
        Ok(dialog) => dialog,
        Err(code) => return Ok(MoveConfirm::LocalError(code)),
    };
    let moving = queue[0].moving;
    dialog.drop_moving = Some(moving);
    if !moving {
        dialog.title = Line::new();
        if queue.len() == 1 {
            dialog.title = line_from_str("Copy file or folder");
        } else {
            let _ = write!(dialog.title, "Copy {} items", queue.len());
        }
    }
    run_move_confirmation(client, font, &mut dialog)
}

pub(super) fn confirm_clipboard_move(
    client: &Client<Window>,
    font: &mut Font,
    queue: &[super::QueuedTransfer],
) -> Result<MoveConfirm> {
    let mut dialog = match prepare_move_confirmation_queue(queue, |ch| {
        font.advance(PATH_FONT_PX, ch)
            .map(|n| i64::from(n).max(0))
            .map_err(i64::from)
    }) {
        Ok(dialog) => dialog,
        Err(code) => return Ok(MoveConfirm::LocalError(code)),
    };
    run_move_confirmation(client, font, &mut dialog)
}

fn run_move_confirmation(
    client: &Client<Window>,
    font: &mut Font,
    dialog: &mut MoveConfirmation,
) -> Result<MoveConfirm> {
    let mut accepted = false;
    let modal_result = modal::run(client, dialog, font, |_, choice| {
        accepted = choice;
        Ok(())
    })
    .map(|()| accepted);
    classify_move_modal_result(modal_result, client.state.borrow().closed, || {
        client.keepalive(p::monotonic_time())
    })
}

fn show_transfer_error(
    client: &Client<Window>,
    font: &mut Font,
    failure: TransferFailure<'_>,
) -> Result<()> {
    let title = if failure.moving {
        "Move failed"
    } else {
        "Copy failed"
    };
    let prepared = transfer_target_paths(failure.source, failure.destination)
        .and_then(|target| TransferErrorDialog::new(&failure, &target, font));
    match prepared {
        Ok(mut dialog) => modal::run(client, &mut dialog, font, |_, ()| Ok(())),
        Err(_) => {
            use crate::ui_dialogs::{self, Buttons, Choice, Icon, Message};
            let cause = transfer_cause(failure.code);
            let mut lines = [cause.text(), "", ""];
            let mut count = 1;
            if failure.partial {
                lines[count] = "Inspect the destination for a partial copy.";
                count += 1;
            }
            if failure.claimed {
                lines[count] = "Cut the source again before retrying.";
                count += 1;
            }
            ui_dialogs::message(
                client,
                font,
                Message::new(title, &lines[..count], Icon::Error, Buttons::Ok, Choice::Ok)?,
            )
            .map(|_| ())
        }
    }
}

pub(super) fn restore_uncertain(
    client: &Client<Window>,
    font: &mut Font,
    source: &[u8],
    target: &[u8],
) -> Result<()> {
    let failure = TransferFailure {
        source,
        destination: target,
        moving: true,
        claimed: false,
        code: -117,
        partial: true,
    };
    let mut dialog = TransferErrorDialog::new(&failure, target, font)?;
    dialog.title = "Restore incomplete";
    modal::run(client, &mut dialog, font, |_, ()| Ok(()))
}

fn transfer_error(
    client: &Client<Window>,
    font: &mut Font,
    error: super::TransferError,
) -> Result<()> {
    show_transfer_error(client, font, TransferFailure::from_error(&error))
}

fn prepare_picked_transfer(
    source: Buffer<u8>,
    selected_destination: &[u8],
    kind: u64,
    moving: bool,
    directory: &[u8],
    home: &[u8],
    resolve: impl FnOnce(&[u8], &[u8], &[u8]) -> Result<Buffer<u8>>,
) -> core::result::Result<super::Transfer, (Buffer<u8>, i64)> {
    match resolve(selected_destination, directory, home) {
        Ok(destination) => Ok(super::Transfer {
            source,
            destination,
            kind,
            moving,
            claimed: false,
        }),
        Err(code) => Err((source, code)),
    }
}

use super::work::{ChoiceOnConflict, Conflict};

struct Collision {
    paths: PathWell,
    focus: usize,
    repeat: bool,
    pressed: Option<usize>,
}

impl Collision {
    fn paths((w, h): (usize, usize)) -> PixelRect {
        rect(16, 44, w.saturating_sub(32), h.saturating_sub(124))
    }

    fn checkbox((w, h): (usize, usize)) -> PixelRect {
        rect(16, h.saturating_sub(72), w.saturating_sub(32), 24)
    }

    fn activate(&mut self) -> Input<ChoiceOnConflict> {
        match self.focus {
            0 => Input::Choose(ChoiceOnConflict::Skip),
            1 => Input::Choose(ChoiceOnConflict::Overwrite),
            2 => Input::Cancel,
            _ => {
                self.repeat = !self.repeat;
                Input::None
            }
        }
    }
}

impl Dialog for Collision {
    type Action = ChoiceOnConflict;
    fn size(&self) -> (usize, usize) {
        ERROR_DIALOG_SIZE
    }
    fn title(&self) -> &[u8] {
        b"File already exists"
    }
    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = paint.size;
        paint.fill(rect(0, 0, w, h), FACE);
        paint.text(
            rect(16, 12, w.saturating_sub(32), 22),
            "A file with this name already exists in the destination.",
            INK,
        )?;
        self.paths.draw(paint, Self::paths(paint.size))?;
        let check = Self::checkbox(paint.size);
        if self.focus == 3 {
            paint.fill(check, BLUE);
        }
        super::properties::checkbox(
            paint,
            check,
            self.repeat,
            "Apply this choice to all remaining conflicts",
        )?;
        for (i, area) in FolderConfirmation::buttons(paint.size)
            .into_iter()
            .enumerate()
        {
            draw_dialog_button(
                paint,
                area,
                ["Skip", "Overwrite", "Cancel"][i],
                i == 0,
                self.focus == i,
            )?;
        }
        Ok(())
    }
    fn error(&mut self, _: i64) {}
    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Self::Action> {
        let paths = Self::paths(size);
        match op {
            WINDOW_CLOSE => return Input::Cancel,
            WINDOW_RESET | WINDOW_CONFIGURE => {
                self.pressed = None;
                self.paths.clamp_scroll(paths);
            }
            WINDOW_KEY if b == 1 => match a {
                1 => return Input::Cancel,
                28 | 96 | 57 => return self.activate(),
                15 | 106 => self.focus = (self.focus + 1) % 4,
                105 => self.focus = (self.focus + 3) % 4,
                code => self.paths.scroll_key(paths, code, false),
            },
            WINDOW_KEY if b == 2 => self.paths.scroll_key(paths, a, true),
            WINDOW_WHEEL => self.paths.scroll_wheel(paths, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let point = crate::file_ui::point(a);
                let hit = point.and_then(|(x, y)| {
                    FolderConfirmation::buttons(size)
                        .into_iter()
                        .chain([Self::checkbox(size)])
                        .position(|area| contains(area, x, y))
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if hit.is_none()
                        && let Some((x, y)) = point
                    {
                        self.paths.scrollbar_click(paths, x, y);
                    }
                } else if let Some(pressed) = self.pressed.take()
                    && hit == Some(pressed)
                {
                    self.focus = pressed;
                    return self.activate();
                }
            }
            _ => {}
        }
        Input::None
    }
}

fn collision(
    client: &Client<Window>,
    font: &mut Font,
    conflict: Conflict,
) -> Result<(Option<ChoiceOnConflict>, bool)> {
    let paths = PathWell::with_advance(
        &conflict.source,
        &conflict.target,
        Collision::paths(ERROR_DIALOG_SIZE),
        |ch| {
            font.advance(PATH_FONT_PX, ch)
                .map(|n| i64::from(n).max(0))
                .map_err(i64::from)
        },
    )?;
    let mut dialog = Collision {
        paths,
        focus: 0,
        repeat: false,
        pressed: None,
    };
    let mut answer = None;
    modal::run(client, &mut dialog, font, |_, choice| {
        answer = Some(choice);
        Ok(())
    })?;
    Ok((answer, dialog.repeat))
}

pub(super) fn pending(client: &Client<Window>, font: &mut Font) -> bool {
    let request = client
        .state
        .borrow_mut()
        .page
        .work
        .as_mut()
        .and_then(|(job, _)| job.conflict());
    if let Some(request) = request {
        let result = collision(client, font, request);
        let mut window = client.state.borrow_mut();
        let (choice, repeat) = result.unwrap_or((None, false));
        if repeat {
            window.conflict_default = choice;
        }
        if choice.is_none() {
            window.transfer_queue.clear();
        }
        if let Some((job, _)) = &window.page.work {
            job.answer(choice, repeat);
        }
        window.error = result.err();
        window.dirty = true;
        return true;
    }
    if core::mem::take(&mut client.state.borrow_mut().settings_requested) {
        let result = super::defaults::show(client, font);
        let mut window = client.state.borrow_mut();
        if let Err(error) = result {
            window.error = Some(error);
        }
        window.dirty = true;
        return true;
    }
    let failure = client.state.borrow_mut().transfer_error.take();
    if let Some(failure) = failure {
        let result = transfer_error(client, font, failure);
        let mut state = client.state.borrow_mut();
        state.error = result.err();
        if state.error.is_none() {
            state.resume_transfer_queue();
        }
        state.dirty = true;
        return true;
    }
    let (prompt, open_with, properties) = {
        let mut window = client.state.borrow_mut();
        (
            window.prompt.take(),
            window.open_with.take(),
            window.properties.take(),
        )
    };
    let choosing_handler = open_with.is_some();
    let result = if let Some(prompt) = prompt {
        operate(client, font, prompt)
    } else if let Some(mut dialog) = open_with {
        let mut publication = Ok(());
        modal::run(client, &mut dialog, font, |dialog, save| {
            let window = client.state.borrow();
            publication = dialog.chooser.open(save, window.session.0, &window.env)?;
            Ok(())
        })
        .and(publication)
    } else if let Some(mut dialog) = properties {
        let result = loop {
            let mut action = None;
            let result = modal::run(client, &mut dialog, font, |_, next| {
                action = Some(next);
                Ok(())
            });
            match (result, action) {
                (Ok(()), Some(super::properties::Action::BrowseIcon)) => {
                    if let Err(error) = dialog.browse_icon(client, font) {
                        let _ = dialog.show_error(client, font, error);
                    }
                }
                (Ok(()), Some(super::properties::Action::Error(error))) => {
                    let _ = dialog.show_error(client, font, error);
                }
                (result, _) => break result,
            }
        };
        if dialog.take_updated() {
            client.state.borrow_mut().reset_icons();
        }
        result
    } else {
        return false;
    };
    let mut window = client.state.borrow_mut();
    window.closed |= choosing_handler && window.desktop_activation && result.is_ok();
    window.error = result.err();
    window.dirty = true;
    true
}

fn operate(client: &Client<Window>, font: &mut Font, mut prompt: Prompt) -> Result<()> {
    use crate::ui_dialogs::{self, Buttons, Choice, Icon, Message, Mode};
    match prompt.operation {
        Edit::Copy | Edit::Move => {
            let mut home = crate::buffer::Buffer::new();
            home.append(&client.state.borrow().home)?;
            let title = if prompt.operation == Edit::Copy {
                "Copy to Folder"
            } else {
                "Move to Folder"
            };
            let mut picker = ui_dialogs::Picker::new(
                title,
                Mode::Directory,
                Some(&home),
                prompt.field.as_ref().map(|field| &*field.bytes),
                b"",
                ui_dialogs::lease(client),
            )?;
            if prompt.operation == Edit::Move {
                picker = picker.with_hint("Move can replace a compatible item.");
            }
            if let Some((selection, ())) =
                ui_dialogs::pick_prepared(client, font, picker, |_| Ok(()))?
            {
                let moving = prompt.operation == Edit::Move;
                let prepared = {
                    let state = client.state.borrow();
                    prepare_picked_transfer(
                        prompt.source,
                        selection.path(),
                        prompt.kind,
                        moving,
                        state.directory(),
                        &state.home,
                        super::model::absolute,
                    )
                };
                match prepared {
                    Ok(transfer) => client.state.borrow_mut().dispatch_transfer(transfer),
                    Err((source, code)) => {
                        let destination =
                            crate::file_actions::without_trailing_slashes(selection.path());
                        return show_transfer_error(
                            client,
                            font,
                            TransferFailure {
                                source: &source,
                                destination,
                                moving,
                                claimed: false,
                                code,
                                partial: false,
                            },
                        );
                    }
                }
            }
            Ok(())
        }
        Edit::Delete => {
            let mut name = Line::new();
            for ch in crate::desktop::path_chars(super::basename(&prompt.source), true) {
                if name.write_char(ch).is_err() {
                    break;
                }
            }
            let mut question = Line::new();
            let count = prompt.delete_targets.len();
            let lines = if count > 1 {
                write!(question, "Delete {count} selected items permanently?").map_err(|_| -75)?;
                [
                    question.text(),
                    "This cannot be undone.",
                    "Folders are deleted with their contents.",
                ]
            } else {
                [
                    "Delete this item permanently?",
                    name.text(),
                    "Folders are deleted with their contents.",
                ]
            };
            let message =
                Message::new("Delete", &lines, Icon::Warning, Buttons::YesNo, Choice::No)?;
            if ui_dialogs::message(client, font, message)? == Some(Choice::Yes) {
                client.state.borrow_mut().confirm(&mut prompt)?;
            }
            Ok(())
        }
        _ => modal::run(client, &mut prompt, font, |prompt, ()| {
            client.state.borrow_mut().confirm(prompt)
        }),
    }
}

fn buttons((w, h): (usize, usize)) -> [(bool, PixelRect); 2] {
    let width = (w.saturating_sub(28) / 2).min(105);
    let x = w.saturating_sub(12 + 2 * width + 6);
    let y = h.saturating_sub(36);
    [
        (true, rect(x, y, width, 26)),
        (false, rect(x + width + 6, y, width, 26)),
    ]
}

fn prompt_field((w, h): (usize, usize), operation: Edit) -> PixelRect {
    let y = if h < 100 {
        5
    } else if operation == Edit::NewFolder {
        36
    } else {
        61
    };
    rect(
        12,
        y,
        w.saturating_sub(24),
        h.saturating_sub(y + 38).min(29),
    )
}

impl Dialog for Prompt {
    type Action = ();

    fn size(&self) -> (usize, usize) {
        (500, 173)
    }

    fn title(&self) -> &[u8] {
        self.operation.title().as_bytes()
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = paint.size;
        paint.fill(rect(0, 0, w, h), FACE);
        let inner = |y, h| rect(12, y, w.saturating_sub(24), h);
        let details = match self.operation {
            Edit::Copy | Edit::Move | Edit::Delete => unreachable!(),
            Edit::Rename => "New name. Rename can replace a compatible item.",
            Edit::NewFolder => "Folder name",
        };
        let named = self.operation != Edit::NewFolder;
        if named && h >= 115 {
            paint.path(inner(9, 24), &self.source, INK)?;
        }
        let offset = if named && h >= 115 { 35 } else { 10 };
        if h >= 100 {
            paint.text(inner(offset, 23), details, MUTED)?;
        }
        if let Some(input) = &self.field {
            view::field(paint, prompt_field(paint.size, self.operation), input, true)?;
        }
        for (confirm, r) in buttons(paint.size) {
            paint.action(
                r,
                if confirm {
                    self.operation.title()
                } else {
                    "Cancel"
                },
                confirm,
                false,
                true,
            )?;
        }
        Ok(())
    }

    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        self.error.take().map(|error| {
            (
                self.operation.title(),
                match error {
                    -13 => "Permission denied.",
                    -17 => "An item with that name already exists.",
                    -28 => "There is no space left on the device.",
                    -30 => "The filesystem is read-only.",
                    _ => "Could not complete the operation. Check the name and try again.",
                },
            )
        })
    }

    fn error(&mut self, error: i64) {
        self.error = Some(error);
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = self.field.as_ref()?;
        Some((&field.bytes[field.selection()], usize::MAX))
    }

    fn text_select_all(&mut self) {
        if let Some(field) = &mut self.field {
            field.select_all();
        }
    }

    fn text_focus_at(&mut self, size: (usize, usize), cursor: u64) -> bool {
        self.field.is_some()
            && crate::file_ui::point(cursor)
                .is_some_and(|(x, y)| contains(prompt_field(size, self.operation), x, y))
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        if let Some(field) = &mut self.field {
            if text.is_empty() {
                field.replace(field.selection(), text, usize::MAX)?;
            } else {
                field.paste(text)?;
            }
        }
        self.error = None;
        Ok(())
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<()> {
        if matches!(op, WINDOW_CONFIGURE | WINDOW_RESET) {
            self.pressed = None;
        }
        if self.keys.event(op, a, b) {
            return Input::None;
        }
        if let Some(field) = &mut self.field
            && field.pointer_event(
                prompt_field(size, self.operation),
                4,
                self.keys.values().0,
                (op, a, b),
            )
        {
            return Input::None;
        }
        match (op, a, b) {
            (WINDOW_KEY, 1, 1) => return Input::Cancel,
            (WINDOW_KEY, 28 | 96, 1) => return Input::Choose(()),
            (WINDOW_KEY, code, 1 | 2) if let Some(field) = &mut self.field => {
                let (shift, ctrl, locks) = self.keys.values();
                self.error = field.key(code, shift, ctrl, locks).err();
            }
            (WINDOW_BUTTON, _, _) if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = crate::file_ui::point(a).and_then(|(x, y)| {
                    buttons(size)
                        .into_iter()
                        .find_map(|(confirm, r)| contains(r, x, y).then_some(confirm))
                });
                if b >> 32 == 1 {
                    self.pressed = hit;
                } else if hit == self.pressed.take() {
                    match hit {
                        Some(true) => return Input::Choose(()),
                        Some(false) => return Input::Cancel,
                        None => {}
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

    fn fixed_advance(_ch: char) -> Result<i64> {
        Ok(8 * 64)
    }

    fn collision_dialog() -> Collision {
        Collision {
            paths: PathWell::with_advance(
                b"/a/item",
                b"/b/item",
                Collision::paths(ERROR_DIALOG_SIZE),
                fixed_advance,
            )
            .unwrap(),
            focus: 0,
            repeat: false,
            pressed: None,
        }
    }

    #[test]
    fn conflict_default_skip_check_and_cancel() {
        let mut dialog = collision_dialog();
        let size = ERROR_DIALOG_SIZE;
        assert!(matches!(
            dialog.input(size, WINDOW_KEY, 28, 1),
            Input::Choose(ChoiceOnConflict::Skip)
        ));
        assert!(!dialog.repeat);
        for _ in 0..3 {
            dialog.input(size, WINDOW_KEY, 15, 1);
        }
        assert!(matches!(dialog.input(size, WINDOW_KEY, 57, 1), Input::None));
        assert!(dialog.repeat);
        for _ in 0..2 {
            dialog.input(size, WINDOW_KEY, 15, 1);
        }
        assert!(matches!(
            dialog.input(size, WINDOW_KEY, 28, 1),
            Input::Choose(ChoiceOnConflict::Overwrite)
        ));
        dialog.input(size, WINDOW_KEY, 15, 1);
        assert!(matches!(
            dialog.input(size, WINDOW_KEY, 28, 1),
            Input::Cancel
        ));
        assert!(matches!(
            dialog.input(size, WINDOW_KEY, 1, 1),
            Input::Cancel
        ));
        assert!(matches!(
            dialog.input(size, WINDOW_CLOSE, 0, 0),
            Input::Cancel
        ));
        assert!(!collision_dialog().repeat);
    }

    #[test]
    fn conflict_pointer_requires_matching_press_and_release() {
        let mut dialog = collision_dialog();
        let size = ERROR_DIALOG_SIZE;
        let point = |area: PixelRect| (area.x + 8) as u64 | (((area.y + 8) as u64) << 32);
        let buttons = FolderConfirmation::buttons(size);
        let overwrite = point(buttons[1]);
        let check = point(Collision::checkbox(size));
        let up = u64::from(p::BTN_LEFT);
        let down = up | (1 << 32);
        dialog.input(size, WINDOW_BUTTON, check, down);
        dialog.input(size, WINDOW_BUTTON, check, up);
        assert!(dialog.repeat);
        dialog.input(size, WINDOW_BUTTON, overwrite, down);
        dialog.input(size, WINDOW_RESET, 0, 0);
        assert!(matches!(
            dialog.input(size, WINDOW_BUTTON, overwrite, up),
            Input::None
        ));
        dialog.input(size, WINDOW_BUTTON, point(buttons[0]), down);
        assert!(matches!(
            dialog.input(size, WINDOW_BUTTON, overwrite, up),
            Input::None
        ));
        dialog.input(size, WINDOW_BUTTON, overwrite, down);
        assert!(matches!(
            dialog.input(size, WINDOW_BUTTON, overwrite, up),
            Input::Choose(ChoiceOnConflict::Overwrite)
        ));
    }

    #[test]
    fn folder_confirmation_wraps_full_command_and_defaults_to_cancel() {
        let command = b"/folder/with/a/long/name/with/an/escaped/\xff/suffix";
        let compact = rect(0, 0, 120, 48);
        let paths = PathWell::with_fields(
            &[
                ("Folder", b"/folder"),
                ("Action", b"View"),
                ("Command", command),
            ],
            compact,
            fixed_advance,
        )
        .unwrap();
        let reconstructed = paths
            .wrap
            .borrow()
            .lines
            .iter()
            .filter_map(|&row| match row {
                PathLine::Path { field: 2, .. } => paths.line_slice(row),
                _ => None,
            })
            .collect::<std::string::String>();
        assert_eq!(
            reconstructed,
            "/folder/with/a/long/name/with/an/escaped/\\xFF/suffix"
        );
        let mut dialog = FolderConfirmation {
            paths,
            focus: 2,
            pressed: None,
        };
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(FolderChoice::Cancel)
        ));
        dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 15, 1);
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(FolderChoice::Run)
        ));
    }

    fn collect_section(well: &PathWell, source: bool) -> std::string::String {
        let wrap = well.wrap.borrow();
        let mut out = std::string::String::new();
        for &line in wrap.lines.iter() {
            if let PathLine::Path { field, .. } = line
                && field == usize::from(!source)
            {
                out.push_str(well.line_slice(line).unwrap());
            }
        }
        out
    }

    fn visible_strings(well: &PathWell, rect: PixelRect) -> std::vec::Vec<std::string::String> {
        let wrap = well.wrap.borrow();
        let visible = PathWell::visible_lines(rect);
        wrap.lines
            .iter()
            .skip(well.scroll)
            .take(visible)
            .map(|&line| well.line_slice(line).unwrap_or("").into())
            .collect()
    }

    #[test]
    fn move_confirmation_distinguishes_long_shared_prefix_paths_and_shows_target() {
        let prefix = b"/data/home/alice/harvest/autumn-field-notes-autumn-field-notes-";
        let dest = b"/data/home/alice/archive";
        let mut src_a = std::vec::Vec::from(prefix);
        src_a.extend_from_slice(b"first");
        let mut src_b = std::vec::Vec::from(prefix);
        src_b.extend_from_slice(b"second");
        let target_a = super::super::model::child(dest, super::super::basename(&src_a)).unwrap();
        let target_b = super::super::model::child(dest, super::super::basename(&src_b)).unwrap();

        let dialog_a = MoveConfirmation::with_advance(&src_a, &target_a, fixed_advance).unwrap();
        let dialog_b = MoveConfirmation::with_advance(&src_b, &target_b, fixed_advance).unwrap();

        assert_eq!(
            collect_section(&dialog_a.well, true),
            core::str::from_utf8(&src_a).unwrap()
        );
        assert_eq!(
            collect_section(&dialog_a.well, false),
            core::str::from_utf8(&target_a).unwrap()
        );
        assert_eq!(
            collect_section(&dialog_b.well, true),
            core::str::from_utf8(&src_b).unwrap()
        );
        assert_eq!(
            collect_section(&dialog_b.well, false),
            core::str::from_utf8(&target_b).unwrap()
        );

        let well_rect = MoveConfirmation::well_rect(MOVE_DIALOG_SIZE);
        let vis_a = visible_strings(&dialog_a.well, well_rect);
        let vis_b = visible_strings(&dialog_b.well, well_rect);
        assert_ne!(vis_a, vis_b);
        assert!(vis_a.iter().any(|line| line.contains("first")));
        assert!(vis_b.iter().any(|line| line.contains("second")));
        assert!(
            vis_a
                .iter()
                .any(|line| line.contains("/data/home/alice/archive/"))
        );
        assert!(
            vis_b
                .iter()
                .any(|line| line.contains("/data/home/alice/archive/"))
        );

        let max_px = PathWell::text_width(well_rect) as i64 * 64;
        for dialog in [&dialog_a, &dialog_b] {
            for &line in dialog.well.wrap.borrow().lines.iter() {
                if let Some(text) = dialog.well.line_slice(line) {
                    let width: i64 = text.chars().map(|ch| fixed_advance(ch).unwrap()).sum();
                    assert!(width <= max_px, "wrapped line exceeded viewport: {text}");
                }
            }
        }
    }

    #[test]
    fn move_confirmation_preserves_and_scrolls_very_long_and_non_utf8_paths() {
        let mut name = std::vec::Vec::new();
        name.extend_from_slice(&[b'a'; 240]);
        name.push(0xff);
        name.extend_from_slice(b"-unique-tail");
        let mut dir = std::vec::Vec::from(b"/data/home/alice".as_slice());
        for _ in 0..8 {
            dir.extend_from_slice(b"/nested-directory-segment");
        }
        let source = super::super::model::child(&dir, &name).unwrap();
        let target = super::super::model::child(b"/data/home/alice/archive", &name).unwrap();
        assert!(source.len() > 400);
        assert!(target.len() > 260);

        let mut dialog = MoveConfirmation::with_advance(&source, &target, fixed_advance).unwrap();
        let well_rect = MoveConfirmation::well_rect(MOVE_DIALOG_SIZE);
        let full_source = collect_section(&dialog.well, true);
        let full_target = collect_section(&dialog.well, false);
        assert!(full_source.contains("\\xFF-unique-tail"));
        assert!(full_target.contains("\\xFF-unique-tail"));
        assert!(dialog.well.max_scroll(well_rect) > 0);

        // End reaches the last lines including the target's distinguishing suffix.
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 107, 1),
            Input::None
        ));
        assert_eq!(dialog.well.scroll, dialog.well.max_scroll(well_rect));
        let bottom = visible_strings(&dialog.well, well_rect);
        assert!(bottom.iter().any(|line| line.contains("\\xFF-unique-tail")));

        // Home returns to top; wheel down and PageDown advance scroll.
        dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 102, 1);
        assert_eq!(dialog.well.scroll, 0);
        let wheel_down = u64::from(p::REL_WHEEL) | (((-1_i32) as u32 as u64) << 32);
        dialog.input(MOVE_DIALOG_SIZE, WINDOW_WHEEL, 0, wheel_down);
        assert!(dialog.well.scroll > 0);
        dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 109, 1);
        assert!(dialog.well.scroll >= 3);
    }

    #[test]
    fn move_confirmation_defaults_to_no_and_preserves_cancel_and_reset_semantics() {
        let mut dialog = MoveConfirmation::with_advance(
            b"/data/home/alice/from/a",
            b"/data/home/alice/to/a",
            fixed_advance,
        )
        .unwrap();
        // Safe default is No.
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(false)
        ));
        // Left switches focus to Yes; Enter accepts.
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 105, 1),
            Input::None
        ));
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(true)
        ));
        // Escape and close cancel.
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 1, 1),
            Input::Cancel
        ));
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_CLOSE, 0, 0),
            Input::Cancel
        ));
        // WINDOW_RESET clears an armed Yes button press.
        let yes = MoveConfirmation::move_buttons(MOVE_DIALOG_SIZE)[0].1;
        let pt = ((yes.x + 10) as u64) | (((yes.y + 10) as u64) << 32);
        let press = u64::from(p::BTN_LEFT) | (1u64 << 32);
        let release = u64::from(p::BTN_LEFT);
        dialog.input(MOVE_DIALOG_SIZE, WINDOW_BUTTON, pt, press);
        dialog.input(MOVE_DIALOG_SIZE, WINDOW_RESET, 0, 0);
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_BUTTON, pt, release),
            Input::None
        ));
    }

    #[test]
    fn transfer_error_distinguishes_long_shared_prefix_partial_copy_destinations() {
        let source = b"/home/alice/source/records";
        let dest_west = b"/home/alice/incoming-backup-for-december-incoming-backup-for-december-incoming-backup-for-december-west";
        let dest_east = b"/home/alice/incoming-backup-for-december-incoming-backup-for-december-incoming-backup-for-december-east";

        let err_west = super::super::TransferError {
            transfer: super::super::Transfer {
                source: crate::launcher_descriptor::bytes(&[source]).unwrap(),
                destination: crate::launcher_descriptor::bytes(&[dest_west]).unwrap(),
                kind: p::FS_DIRECTORY_KIND,
                moving: false,
                claimed: false,
            },
            code: -95,
            partial: true,
        };
        let err_east = super::super::TransferError {
            transfer: super::super::Transfer {
                source: crate::launcher_descriptor::bytes(&[source]).unwrap(),
                destination: crate::launcher_descriptor::bytes(&[dest_east]).unwrap(),
                kind: p::FS_DIRECTORY_KIND,
                moving: false,
                claimed: false,
            },
            code: -95,
            partial: true,
        };

        let target_west = transfer_target(&err_west.transfer).unwrap();
        let target_east = transfer_target(&err_east.transfer).unwrap();
        assert!(target_west.ends_with(b"-west/records"));
        assert!(target_east.ends_with(b"-east/records"));

        let dlg_west = TransferErrorDialog::with_advance(
            &TransferFailure::from_error(&err_west),
            &target_west,
            fixed_advance,
        )
        .unwrap();
        let dlg_east = TransferErrorDialog::with_advance(
            &TransferFailure::from_error(&err_east),
            &target_east,
            fixed_advance,
        )
        .unwrap();

        assert_eq!(dlg_west.title(), b"Copy failed");
        assert_eq!(dlg_west.cause.text(), "Unsupported operation (-95)");
        assert!(dlg_west.partial);
        assert!(!dlg_west.claimed);
        assert_eq!(
            collect_section(&dlg_west.well, true),
            core::str::from_utf8(source).unwrap()
        );
        assert_eq!(
            collect_section(&dlg_west.well, false),
            core::str::from_utf8(&target_west).unwrap()
        );
        assert_eq!(
            collect_section(&dlg_east.well, false),
            core::str::from_utf8(&target_east).unwrap()
        );

        let well_rect = dlg_west.well_rect(ERROR_DIALOG_SIZE);
        let vis_west = visible_strings(&dlg_west.well, well_rect);
        let vis_east = visible_strings(&dlg_east.well, well_rect);
        assert_ne!(vis_west, vis_east);
        assert!(vis_west.iter().any(|line| line.contains("-west/records")));
        assert!(vis_east.iter().any(|line| line.contains("-east/records")));

        let max_px = PathWell::text_width(well_rect) as i64 * 64;
        for dialog in [&dlg_west, &dlg_east] {
            for &line in dialog.well.wrap.borrow().lines.iter() {
                if let Some(text) = dialog.well.line_slice(line) {
                    let width: i64 = text.chars().map(|ch| fixed_advance(ch).unwrap()).sum();
                    assert!(width <= max_px, "wrapped line exceeded viewport: {text}");
                }
            }
        }
    }

    #[test]
    fn transfer_error_preserves_advice_claim_state_scrolling_and_dismissal() {
        let mut name = std::vec::Vec::new();
        name.extend_from_slice(&[b'x'; 220]);
        name.push(0xfe);
        name.extend_from_slice(b"-partial-tail");
        let source =
            super::super::model::child(b"/data/home/alice/src/deep/folder", &name).unwrap();
        let error = super::super::TransferError {
            transfer: super::super::Transfer {
                source,
                destination: crate::launcher_descriptor::bytes(&[
                    b"/data/home/alice/dst/deep/folder",
                ])
                .unwrap(),
                kind: p::FS_FILE_KIND,
                moving: true,
                claimed: true,
            },
            code: -28,
            partial: true,
        };
        let target = transfer_target(&error.transfer).unwrap();
        let mut dialog = TransferErrorDialog::with_advance(
            &TransferFailure::from_error(&error),
            &target,
            fixed_advance,
        )
        .unwrap();

        assert_eq!(dialog.title(), b"Move failed");
        assert_eq!(dialog.cause.text(), "No space available (-28)");
        assert_eq!(dialog.header_lines(), 3);
        assert!(dialog.partial);
        assert!(dialog.claimed);
        let well_rect = dialog.well_rect(ERROR_DIALOG_SIZE);
        assert!(dialog.well.max_scroll(well_rect) > 0);

        // End reveals the escaped non-UTF-8 target tail.
        assert!(matches!(
            dialog.input(ERROR_DIALOG_SIZE, WINDOW_KEY, 107, 1),
            Input::None
        ));
        let bottom = visible_strings(&dialog.well, well_rect);
        assert!(
            bottom
                .iter()
                .any(|line| line.contains("\\xFE-partial-tail"))
        );

        // Enter, Escape, Close, and OK button dismissal; WINDOW_RESET disarms press.
        assert!(matches!(
            dialog.input(ERROR_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(())
        ));
        assert!(matches!(
            dialog.input(ERROR_DIALOG_SIZE, WINDOW_KEY, 1, 1),
            Input::Cancel
        ));
        assert!(matches!(
            dialog.input(ERROR_DIALOG_SIZE, WINDOW_CLOSE, 0, 0),
            Input::Cancel
        ));
        let ok = TransferErrorDialog::ok_button(ERROR_DIALOG_SIZE);
        let pt = ((ok.x + 10) as u64) | (((ok.y + 10) as u64) << 32);
        let press = u64::from(p::BTN_LEFT) | (1u64 << 32);
        let release = u64::from(p::BTN_LEFT);
        dialog.input(ERROR_DIALOG_SIZE, WINDOW_BUTTON, pt, press);
        dialog.input(ERROR_DIALOG_SIZE, WINDOW_RESET, 0, 0);
        assert!(matches!(
            dialog.input(ERROR_DIALOG_SIZE, WINDOW_BUTTON, pt, release),
            Input::None
        ));
        dialog.input(ERROR_DIALOG_SIZE, WINDOW_BUTTON, pt, press);
        assert!(matches!(
            dialog.input(ERROR_DIALOG_SIZE, WINDOW_BUTTON, pt, release),
            Input::Choose(())
        ));
    }

    #[test]
    fn move_confirmation_error_classification_distinguishes_local_vs_parent_failure() {
        let transfer = super::super::Transfer {
            source: crate::launcher_descriptor::bytes(&[b"/data/home/alice/from/item"]).unwrap(),
            destination: crate::launcher_descriptor::bytes(&[b"/data/home/alice/to"]).unwrap(),
            kind: p::FS_FILE_KIND,
            moving: true,
            claimed: false,
        };
        // Recoverable local layout/allocation failure during preparation returns Err(-12),
        // which confirm_clipboard_move maps to MoveConfirm::LocalError(-12) before claiming.
        assert_eq!(
            prepare_move_confirmation(&transfer, |_| Err(-12)).err(),
            Some(-12)
        );

        // Modal allocation/layout failure while parent connection is healthy is recoverable.
        assert_eq!(
            classify_move_modal_result(Err(-12), false, || Ok(())),
            Ok(MoveConfirm::LocalError(-12))
        );
        // Destroyed parent connection remains fatal to the event loop.
        assert_eq!(
            classify_move_modal_result(Err(-5), false, || Err(-5)),
            Err(-5)
        );
        // Clean parent close cancels without terminal error.
        assert_eq!(
            classify_move_modal_result(Err(-5), true, || Err(-5)),
            Ok(MoveConfirm::Canceled)
        );
        assert_eq!(
            classify_move_modal_result(Ok(true), false, || Ok(())),
            Ok(MoveConfirm::Confirmed)
        );
        assert_eq!(
            classify_move_modal_result(Ok(false), false, || Ok(())),
            Ok(MoveConfirm::Canceled)
        );
    }

    #[test]
    fn picked_transfer_preparation_failure_preserves_operation_and_paths() {
        for (moving, expected_title) in [(false, b"Copy failed".as_slice()), (true, b"Move failed")]
        {
            let source =
                crate::launcher_descriptor::bytes(&[b"/home/alice/m39a/settings.jsonc"]).unwrap();
            let selected = b"/home/alice/m39a/backup/";
            let Err((returned_source, code)) = prepare_picked_transfer(
                source,
                selected,
                p::FS_FILE_KIND,
                moving,
                b"/home/alice/m39a",
                b"/home/alice",
                |_, _, _| Err(-12),
            ) else {
                panic!("expected preparation failure");
            };
            assert_eq!(code, -12);
            assert_eq!(&*returned_source, b"/home/alice/m39a/settings.jsonc");

            let destination = crate::file_actions::without_trailing_slashes(selected);
            let failure = TransferFailure {
                source: &returned_source,
                destination,
                moving,
                claimed: false,
                code,
                partial: false,
            };
            let target = transfer_target_paths(failure.source, failure.destination).unwrap();
            assert_eq!(&*target, b"/home/alice/m39a/backup/settings.jsonc");

            let dialog =
                TransferErrorDialog::with_advance(&failure, &target, fixed_advance).unwrap();
            assert_eq!(dialog.title(), expected_title);
            assert_eq!(dialog.cause.text(), "Out of memory (-12)");
            assert!(!dialog.partial);
            assert!(!dialog.claimed);
            assert_eq!(
                collect_section(&dialog.well, true),
                "/home/alice/m39a/settings.jsonc"
            );
            assert_eq!(
                collect_section(&dialog.well, false),
                "/home/alice/m39a/backup/settings.jsonc"
            );
        }

        // Normal preparation moves source and resolves destination without losing identity.
        let source =
            crate::launcher_descriptor::bytes(&[b"/home/alice/m39a/settings.jsonc"]).unwrap();
        let Ok(transfer) = prepare_picked_transfer(
            source,
            b"/home/alice/m39a/backup/",
            p::FS_FILE_KIND,
            true,
            b"/home/alice/m39a",
            b"/home/alice",
            super::super::model::absolute,
        ) else {
            panic!("expected normal preparation to succeed");
        };
        assert_eq!(&*transfer.source, b"/home/alice/m39a/settings.jsonc");
        assert_eq!(&*transfer.destination, b"/home/alice/m39a/backup");
        assert!(transfer.moving);
        assert!(!transfer.claimed);
    }

    #[test]
    fn multi_item_move_confirmation_discloses_all_sources_and_destinations() {
        let queue = [
            super::super::QueuedTransfer {
                guard: None,
                source: crate::launcher_descriptor::bytes(&[b"/mnt/usb2p1/beta.txt"]).unwrap(),
                destination: crate::launcher_descriptor::bytes(&[b"/mnt/usb2p5"]).unwrap(),
                expected_kind: Some(p::FS_FILE_KIND),
                moving: true,
                claimed: false,
            },
            super::super::QueuedTransfer {
                guard: None,
                source: crate::launcher_descriptor::bytes(&[b"/mnt/usb2p1/delta.txt"]).unwrap(),
                destination: crate::launcher_descriptor::bytes(&[b"/mnt/usb2p5"]).unwrap(),
                expected_kind: Some(p::FS_FILE_KIND),
                moving: true,
                claimed: false,
            },
            super::super::QueuedTransfer {
                guard: None,
                source: crate::launcher_descriptor::bytes(&[b"/mnt/usb2p1/ledger.txt"]).unwrap(),
                destination: crate::launcher_descriptor::bytes(&[b"/mnt/usb2p5"]).unwrap(),
                expected_kind: Some(p::FS_FILE_KIND),
                moving: true,
                claimed: false,
            },
        ];
        assert_eq!(
            prepare_move_confirmation_queue(&[], fixed_advance).err(),
            Some(-22)
        );
        assert_eq!(
            prepare_move_confirmation_queue(&queue, |_| Err(-12)).err(),
            Some(-12)
        );

        let mut dialog = prepare_move_confirmation_queue(&queue, fixed_advance).unwrap();
        assert_eq!(dialog.title(), b"Move 3 items");
        assert_eq!(dialog.header.text(), "Move can replace compatible items.");
        assert_eq!(
            dialog.subtitle.text(),
            "Review all 3 sources and intended destinations below."
        );
        assert!(!dialog.default_yes);

        // Every source and intended destination must appear in the well.
        let all_lines: std::vec::Vec<std::string::String> = dialog
            .well
            .wrap
            .borrow()
            .lines
            .iter()
            .filter_map(|&line| dialog.well.line_slice(line).map(std::string::String::from))
            .collect();
        for expected in [
            "1. From",
            "/mnt/usb2p1/beta.txt",
            "1. To",
            "/mnt/usb2p5/beta.txt",
            "2. From",
            "/mnt/usb2p1/delta.txt",
            "2. To",
            "/mnt/usb2p5/delta.txt",
            "3. From",
            "/mnt/usb2p1/ledger.txt",
            "3. To",
            "/mnt/usb2p5/ledger.txt",
        ] {
            assert!(
                all_lines.iter().any(|line| line == expected),
                "missing {expected} in {all_lines:?}"
            );
        }

        // Scrollable well reveals the final item when End is pressed.
        let well_rect = MoveConfirmation::well_rect(MOVE_DIALOG_SIZE);
        assert!(dialog.well.max_scroll(well_rect) > 0);
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 107, 1),
            Input::None
        ));
        let bottom = visible_strings(&dialog.well, well_rect);
        assert!(bottom.iter().any(|line| line == "/mnt/usb2p5/ledger.txt"));

        // Safe default: Enter cancels (false) unless Yes is explicitly selected.
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(false)
        ));
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 1, 1),
            Input::Cancel
        ));
        // Tab selects Yes, then Enter confirms.
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 15, 1),
            Input::None
        ));
        assert!(matches!(
            dialog.input(MOVE_DIALOG_SIZE, WINDOW_KEY, 28, 1),
            Input::Choose(true)
        ));
    }
}
