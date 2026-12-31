//! Shared file-picker geometry, row rendering and basename presentation.
use super::{
    Action, DEVICE_HEADER, DEVICE_ROW, EJECT_WIDTH, Entry, Mode, Picker, ROW, SIDE, TOP, child,
};
use crate::{
    Result,
    desktop::PixelRect,
    dialog_paint::{INK, MUTED, Paint, rect},
    eject_icon, fs,
    path_field::Field,
    style,
};
use core::fmt::Write;
use gultall_syscall as p;
use gultall_text::Font;

#[path = "../../../../core/src/civil.rs"]
#[allow(dead_code)]
mod civil;

struct Text {
    bytes: [u8; 32],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Self {
            bytes: [0; 32],
            len: 0,
        }
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn file_type<'a>(
    types: Option<&'a crate::association_config::Registry>,
    kind: u64,
    name: &[u8],
) -> &'a str {
    match kind {
        p::FS_DIRECTORY_KIND => "Folder",
        p::FS_SYMLINK_KIND => "Link",
        _ => types
            .and_then(|registry| registry.classify(super::extension(name)?))
            .and_then(|ty| core::str::from_utf8(&ty.name).ok())
            .unwrap_or("File"),
    }
}

#[cfg(test)]
#[test]
fn details_use_registry_and_respect_object_kind() {
    let types = crate::association_config::test_registry();
    let label = |kind| file_type(Some(&types), kind, b"example.BmP");
    assert_eq!(label(p::FS_FILE_KIND), "BMP image");
    assert_eq!(label(p::FS_DIRECTORY_KIND), "Folder");
    assert_eq!(label(p::FS_SYMLINK_KIND), "Link");
    assert_eq!(file_type(None, p::FS_FILE_KIND, b"example.bmp"), "File");
}

impl Picker<'_> {
    fn columns(&self, width: usize) -> [usize; 5] {
        let start = self.list_start();
        let width = width.saturating_sub(18 + start);
        [
            start,
            start + width * 44 / 100,
            start + width * 57 / 100,
            start + width * 79 / 100,
            start + width,
        ]
    }

    fn render_sidebar(&self, paint: &mut Paint<'_>) -> Result<()> {
        for (index, (action, title)) in [(Action::Root, "Computer"), (Action::Home, "Home")]
            .into_iter()
            .enumerate()
        {
            if action == Action::Home && self.home.is_none() {
                continue;
            }
            let y = TOP + index * ROW;
            let selected = self.focus == action
                || if action == Action::Root {
                    self.directory.as_ref() == b"/"
                } else {
                    self.home == Some(&self.directory)
                };
            if selected {
                style::gradient(
                    paint,
                    rect(10, y, SIDE - 17, ROW - 1),
                    0x2258a7,
                    0x123c7c,
                    true,
                );
            }
            let x = 15 + index * 10;
            if index == 0 {
                style::computer(x, y + 2, |x, y, w, h, color| {
                    paint.fill(rect(x, y, w, h), color);
                });
            } else {
                style::folder(paint, x, y + 2);
            }
            paint.text(
                rect(x + 23, y, SIDE.saturating_sub(x + 29), ROW),
                title,
                INK,
            )?;
        }
        let width = SIDE - 7;
        let count = self.visible_ancestors(paint.size.1).count();
        for (index, (_, name)) in self.visible_ancestors(paint.size.1).enumerate() {
            let y = self.folder_places_top() + index * ROW;
            let x = 26 + index * 7;
            if index + 1 == count {
                style::gradient(
                    paint,
                    rect(10, y, width.saturating_sub(12), ROW - 1),
                    0x2258a7,
                    0x123c7c,
                    true,
                );
            }
            paint.fill(rect(x - 7, y, 1, ROW / 2 + 1), style::STEEL);
            paint.fill(rect(x - 7, y + ROW / 2, 6, 1), style::STEEL);
            style::folder(paint, x, y + 2);
            paint.path(
                rect(x + 22, y, width.saturating_sub(x + 26), ROW),
                name,
                INK,
            )?;
        }
        let top = self.devices_top(paint.size.1);
        let right = SIDE.saturating_sub(8);
        let scrollable = self.devices_scrollable(paint.size.1);
        let offset = self.devices_offset(paint.size.1);
        let max_offset = self.devices_max_offset(paint.size.1);
        paint.fill(rect(10, top, right.saturating_sub(10), 1), style::STEEL);
        let title_width = if scrollable {
            right.saturating_sub(48)
        } else {
            right.saturating_sub(14)
        };
        paint.text(
            rect(12, top + 1, title_width, DEVICE_HEADER - 1),
            "Devices",
            MUTED,
        )?;
        if scrollable {
            let prev = self.devices_prev_rect(paint.size.1);
            let next = self.devices_next_rect(paint.size.1);
            paint.panel(prev, style::WELL);
            style::centered(paint, prev, "▲", if offset > 0 { INK } else { MUTED })?;
            paint.panel(next, style::WELL);
            style::centered(
                paint,
                next,
                "▼",
                if offset < max_offset { INK } else { MUTED },
            )?;
        }
        let rows_top = top + DEVICE_HEADER;
        if self.devices.is_empty() {
            paint.text(
                rect(14, rows_top, right.saturating_sub(16), DEVICE_ROW),
                "No devices",
                MUTED,
            )?;
            return Ok(());
        }
        let active = self.devices.active_index(&self.directory);
        let page = self.devices_rows(paint.size.1);
        let eject_x = self.devices_eject_x(paint.size.1);
        let row_right = eject_x + EJECT_WIDTH;
        for (slot, item) in self
            .devices
            .items()
            .iter()
            .skip(offset)
            .take(page)
            .enumerate()
        {
            let index = offset + slot;
            let y = rows_top + slot * DEVICE_ROW;
            if active == Some(index) {
                style::gradient(
                    paint,
                    rect(10, y + 1, row_right.saturating_sub(10), DEVICE_ROW - 2),
                    0x2258a7,
                    0x123c7c,
                    true,
                );
            }
            paint.panel(rect(12, y + 7, 11, 8), 0x899cb0);
            paint.fill(rect(15, y + 11, 2, 1), 0x245f39);
            let label_x = 27;
            let label_width = eject_x.saturating_sub(label_x + 2);
            let label_rect = rect(label_x, y, label_width, DEVICE_ROW);
            let mut fitted = crate::buffer::Buffer::new();
            item.with_fitted_display(paint.font, 15, label_width, |bytes| fitted.append(bytes))?;
            paint.path(label_rect, &fitted, INK)?;
            eject_icon(eject_x + 3, y + 5, INK, |rx, ry, rw, rh, color| {
                paint.fill(rect(rx, ry, rw, rh), color);
            });
        }
        if scrollable && page != 0 {
            let count = self.devices.len();
            let track = page * DEVICE_ROW;
            let thumb = (track * page / count).max(8);
            let thumb_offset = (track - thumb) * offset / (count - page);
            paint.fill(
                rect(right.saturating_sub(2), rows_top + thumb_offset, 2, thumb),
                style::STEEL,
            );
        }
        Ok(())
    }

    fn render_details(
        &self,
        paint: &mut Paint<'_>,
        entry: &Entry,
        name: &[u8],
        y: usize,
        c: [usize; 5],
    ) -> Result<()> {
        if self.mode.is_directory() || c[4] - c[0] < 350 {
            return Ok(());
        }
        let details = entry.details.get_or_init(|| {
            let path = child(&self.directory, name).ok()?;
            let file = fs::open(&path, p::FS_NOFOLLOW, p::FS_METADATA, None).ok()?;
            let record = fs::timed_stat(&file).ok()?;
            (record.base.base.inode == entry.inode)
                .then_some((record.base.base.bytes, record.modified))
        });
        let cell = |i: usize| rect(c[i] + 5, y, c[i + 1].saturating_sub(c[i] + 9), ROW);
        let mut size = Text::new();
        let mut modified = Text::new();
        if let Some((bytes, time)) = details {
            if entry.kind == p::FS_FILE_KIND {
                let _ = if *bytes < 1024 {
                    write!(size, "{bytes} B")
                } else if *bytes < 1024 * 1024 {
                    write!(size, "{} KB", bytes / 1024)
                } else {
                    write!(size, "{} MB", bytes / (1024 * 1024))
                };
            }
            if let Some((_, month, day, hour, min, _)) = civil::utc_parts(*time) {
                let _ = write!(modified, "{month:02}/{day:02} {hour:02}:{min:02}");
            }
        }
        paint.text(
            cell(1),
            if size.len == 0 { "—" } else { size.as_str() },
            MUTED,
        )?;
        paint.text(
            cell(2),
            file_type(self.types.as_ref(), entry.kind, name),
            INK,
        )?;
        paint.text(
            cell(3),
            if modified.len == 0 {
                "—"
            } else {
                modified.as_str()
            },
            MUTED,
        )
    }

    pub fn draw(&self, pixels: &mut [u32], size: (usize, usize), font: &mut Font) -> Result<()> {
        if size.0.checked_mul(size.1) != Some(pixels.len()) {
            return Err(-22);
        }
        let mut paint = Paint { pixels, size, font };
        let (w, h) = size;
        let c = self.columns(w);
        let list = c[0];
        let rows = self.rows(h);
        paint.pixels.fill(style::BACK);
        style::gradient(&mut paint, rect(0, 0, w, 42), 0x212f43, 0x172333, false);
        for (x, action, glyph) in [
            (8, Action::Back, "←"),
            (46, Action::Forward, "→"),
            (84, Action::Up, "Up"),
        ] {
            style::button(
                &mut paint,
                rect(x, 8, 33, 28),
                glyph,
                false,
                self.focus == action,
                self.enabled(action),
            )?;
        }
        let location = rect(124, 8, w.saturating_sub(132), 28);
        paint.panel(location, style::WELL);
        style::folder(&mut paint, location.x + 7, location.y + 5);
        self.draw_field(
            &mut paint,
            rect(location.x + 27, 9, location.width.saturating_sub(28), 26),
            &self.location,
            Action::Location,
        )?;
        paint.panel(rect(8, 43, SIDE - 14, rows * ROW + ROW + 2), style::WELL);
        self.render_sidebar(&mut paint)?;
        paint.panel(
            rect(
                list,
                43,
                c[4].saturating_sub(list),
                self.rows_top().saturating_sub(43) + rows * ROW + 3,
            ),
            style::WELL,
        );
        style::gradient(
            &mut paint,
            rect(list + 1, 44, c[4].saturating_sub(list + 2), ROW - 1),
            0x31435b,
            0x1e2e43,
            false,
        );
        let detailed = !self.mode.is_directory() && c[4] - c[0] >= 350;
        if detailed {
            for (i, label) in ["Name ▴", "Size", "Type", "Modified"]
                .into_iter()
                .enumerate()
            {
                if i > 0 {
                    paint.fill(rect(c[i], 44, 1, ROW - 1), style::STEEL);
                }
                paint.text(
                    rect(c[i] + 5, 43, c[i + 1].saturating_sub(c[i] + 7), ROW),
                    label,
                    INK,
                )?;
            }
        } else {
            paint.text(
                rect(list + 6, 43, c[4].saturating_sub(list + 8), ROW),
                if self.mode.is_directory() {
                    "Select a folder"
                } else {
                    "Name"
                },
                INK,
            )?;
        }
        for (index, entry) in self
            .list
            .entries
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(rows)
        {
            let y = self.rows_top() + (index - self.offset) * ROW;
            if self.selected == Some(index) {
                style::gradient(
                    &mut paint,
                    rect(list + 2, y, c[4].saturating_sub(list + 4), ROW - 1),
                    0x2260bd,
                    0x154183,
                    true,
                );
            }
            let name = &self.list.names[entry.name.clone()];
            if self.mode.is_directory() {
                let x = list + 10;
                paint.fill(rect(x, y, 1, ROW), style::STEEL);
                paint.fill(rect(x, y + ROW / 2, 8, 1), style::STEEL);
            }
            let icon_x = list + if self.mode.is_directory() { 22 } else { 7 };
            if entry.kind == p::FS_DIRECTORY_KIND {
                style::folder(&mut paint, icon_x, y + 2);
            } else {
                style::document(&mut paint, icon_x, y + 2);
            }
            let label_end = if detailed { c[1] } else { c[4] };
            paint.path(
                rect(icon_x + 23, y, label_end.saturating_sub(icon_x + 30), ROW),
                name,
                INK,
            )?;
            self.render_details(&mut paint, entry, name, y, c)?;
        }
        if !self.mode.is_directory() {
            let y = h.saturating_sub(91);
            paint.text(rect(10, y, 90, 26), "File name:", INK)?;
            self.draw_field(
                &mut paint,
                rect(100, y, w.saturating_sub(110), 26),
                &self.name,
                Action::Name,
            )?;
            paint.text(
                rect(10, y + 28, 88, 20),
                if matches!(self.mode, Mode::Save(..)) {
                    "Save as type:"
                } else {
                    "Files of type:"
                },
                MUTED,
            )?;
            let type_field = Self::filter_bounds(size);
            let label = match self.mode {
                Mode::Save(format, _) => format,
                _ => self.filter_label(self.filter),
            };
            if self.enabled(Action::Filter) {
                paint.panel(
                    type_field,
                    if self.focus == Action::Filter {
                        style::STEEL
                    } else {
                        style::WELL
                    },
                );
                paint.text(
                    rect(
                        type_field.x + type_field.width.saturating_sub(22),
                        type_field.y,
                        20,
                        20,
                    ),
                    "▾",
                    INK,
                )?;
            } else {
                paint.panel(type_field, style::WELL);
            }
            paint.text(
                rect(
                    type_field.x + 6,
                    type_field.y,
                    type_field.width.saturating_sub(28),
                    20,
                ),
                label,
                INK,
            )?;
        } else {
            let y = h.saturating_sub(70);
            paint.text(rect(10, y, 82, 25), "Folder:", INK)?;
            self.draw_field(
                &mut paint,
                rect(96, y, w.saturating_sub(106), 24),
                &self.location,
                Action::Location,
            )?;
        }
        let y = h.saturating_sub(38);
        if let Some((note, false)) = self.device_status {
            paint.text(rect(10, y, w.saturating_sub(218), 27), note, INK)?;
        } else if let Some(note) = self.hint {
            paint.text(rect(10, y, w.saturating_sub(218), 27), note, MUTED)?;
        }
        let label = self.mode.open_label();
        style::button(
            &mut paint,
            rect(w.saturating_sub(202), y, 92, 28),
            label,
            true,
            self.focus == Action::Accept,
            true,
        )?;
        style::button(
            &mut paint,
            rect(w.saturating_sub(102), y, 92, 28),
            "Cancel",
            false,
            self.focus == Action::Cancel,
            true,
        )?;
        if let Some(cursor) = self.filter_menu {
            let (area, start) = self.filter_popup(size, cursor);
            paint.panel(area, style::WELL);
            for (line, index) in (start..self.mode.filter_count() + 1)
                .take(area.height / 20)
                .enumerate()
            {
                let y = area.y + line * 20;
                if index == cursor {
                    style::gradient(
                        &mut paint,
                        rect(area.x, y, area.width, 20),
                        0x2260bd,
                        0x154183,
                        true,
                    );
                }
                paint.text(
                    rect(area.x + 6, y, area.width.saturating_sub(12), 20),
                    self.filter_label(index),
                    INK,
                )?;
            }
        }
        if let Some(message) = self
            .error
            .as_ref()
            .or_else(|| self.replace.as_ref().map(|(_, message)| message))
        {
            let area = Self::confirmation_area(size);
            paint.fill(
                rect(area.x + 5, area.y + 5, area.width, area.height),
                0x090f19,
            );
            style::gradient(&mut paint, area, 0x8daed3, 0x516d89, true);
            style::gradient(
                &mut paint,
                style::inset(area, 2),
                style::BACK,
                style::BACK,
                true,
            );
            let heading = rect(area.x + 3, area.y + 3, area.width.saturating_sub(6), 22);
            style::gradient(&mut paint, heading, 0x3169bb, 0x163d82, true);
            paint.text(
                rect(
                    heading.x + 7,
                    heading.y,
                    heading.width.saturating_sub(13),
                    22,
                ),
                message.caption(),
                INK,
            )?;
            let close = Self::confirmation_close(area);
            style::gradient(&mut paint, close, 0xc94f5b, 0x8f2233, true);
            style::centered(&mut paint, close, "×", INK)?;
            let content = Self::confirmation_content(area);
            message.paint(&mut paint, content)?;
            let Some((path, _)) = &self.replace else {
                return Ok(());
            };
            if self.error.is_some() {
                return Ok(());
            }
            let name = path.rsplit(|&byte| byte == b'/').next().unwrap_or(path);
            paint.path(
                rect(
                    content.x + 66,
                    content.y + 54,
                    content.width.saturating_sub(80),
                    20,
                ),
                name,
                MUTED,
            )?;
        }
        Ok(())
    }

    pub(super) fn confirmation_close(area: PixelRect) -> PixelRect {
        rect(area.x + area.width.saturating_sub(33), area.y + 4, 28, 19)
    }

    pub(super) fn confirmation_content(area: PixelRect) -> PixelRect {
        rect(
            area.x + 3,
            area.y + 25,
            area.width.saturating_sub(6),
            area.height.saturating_sub(27),
        )
    }

    fn draw_field(
        &self,
        paint: &mut Paint<'_>,
        field: crate::desktop::PixelRect,
        input: &Field,
        target: Action,
    ) -> Result<()> {
        let focused = self.focus == target;
        if field.x < 124 || target != Action::Location {
            paint.panel(field, style::WELL);
        }
        let pointer = if self.mode.is_directory() && target == Action::Location && field.y < 42 {
            &self.location_header
        } else {
            &input.pointer
        };
        style::field(paint, field, input, pointer, focused)
    }
}
