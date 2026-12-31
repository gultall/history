//! Owned emoji chooser shared by desktop document clients. A selection only
//! returns the UTF-8 sequence. The caller owns the document transaction.
use crate::{
    desktop::*,
    desktop_client::{Client, WindowEvents},
    emoji_art::Art,
    emoji_catalog as catalog,
    path_field::Field,
    ui_dialogs::{dialog_paint::*, modal},
    ui_font,
};
use gultall_syscall as p;
use gultall_text::{Font, Surface};

const TOP: usize = 62;
const ROW: usize = 29;
const QUERY_BYTES: usize = 128;

struct Picker<'a> {
    art: &'a Art,
    query: Field,
    index: usize,
    top: usize,
    count: usize,
    held: u8,
    locks: u64,
    error: bool,
    insert_pressed: bool,
}

impl Picker<'_> {
    fn matching(&self) -> impl Iterator<Item = (u16, &'static str)> + '_ {
        let query = core::str::from_utf8(&self.query.bytes).unwrap_or("");
        catalog::entries().filter(move |&(_, name)| {
            query.split_ascii_whitespace().all(|word| {
                name.as_bytes()
                    .windows(word.len())
                    .any(|part| part.eq_ignore_ascii_case(word.as_bytes()))
            })
        })
    }

    fn chosen(&self) -> Input<u16> {
        self.matching()
            .nth(self.index)
            .map_or(Input::None, |(id, _)| Input::Choose(id))
    }

    fn rows(height: usize) -> usize {
        height.saturating_sub(TOP + 49) / ROW
    }

    fn footer(size: (usize, usize)) -> PixelRect {
        rect(size.0.saturating_sub(92), size.1.saturating_sub(39), 80, 28)
    }

    fn field(width: usize) -> PixelRect {
        rect(12, 30, width.saturating_sub(24), 26)
    }

    fn show(&mut self, index: usize, rows: usize) {
        self.index = index.min(self.count.saturating_sub(1));
        self.top = self.top.clamp(
            self.index.saturating_sub(rows.saturating_sub(1)),
            self.index,
        );
    }

    fn refresh(&mut self) {
        self.index = 0;
        self.top = 0;
        self.count = self.matching().count();
    }
}

impl modal::Dialog for Picker<'_> {
    type Action = u16;

    fn size(&self) -> (usize, usize) {
        (440, 288)
    }

    fn title(&self) -> &[u8] {
        b"Insert Emoji"
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        let (w, h) = paint.size;
        paint.pixels.fill(FACE);
        if w < 110 || h < TOP + 49 {
            return Ok(());
        }
        paint.text(rect(12, 8, w - 24, 20), "Search emoji", INK)?;
        let field = Self::field(w);
        paint.panel(field, INSET);
        let query = core::str::from_utf8(&self.query.bytes).unwrap_or("");
        let width = field.width - 12;
        let (skip, caret) = ui_font::path_caret(
            paint.font,
            15,
            &self.query.bytes[..self.query.cursor.caret],
            width,
        )?;
        let _ = self
            .query
            .pointer
            .refresh(paint.font, 15, &self.query.bytes, skip, width);
        let (left, right) = ui_font::path_selection(
            paint.font,
            15,
            &self.query.bytes,
            skip,
            self.query.selection(),
            width,
        )?;
        if left < right {
            paint.fill(
                rect(field.x + 6 + left, field.y + 3, right - left, 20),
                BLUE,
            );
        }
        paint.text(
            rect(field.x + 6, field.y + 1, width, 24),
            &query[skip..],
            INK,
        )?;
        if left == right {
            paint.fill(rect(field.x + 6 + caret, field.y + 4, 1, 18), INK);
        }
        for (row, (id, name)) in self
            .matching()
            .skip(self.top)
            .take(Self::rows(h))
            .enumerate()
        {
            let y = TOP + row * ROW;
            let color = if self.top + row == self.index {
                BLUE
            } else {
                INSET
            };
            paint.fill(rect(12, y, w - 24, ROW), color);
            let mut surface = Surface::new(paint.pixels, w, h, w)?;
            if !self.art.draw(id, &mut surface, 17, y as i64 + 2, 24, 24) {
                paint.text(rect(20, y, 22, ROW), "◈", MUTED)?;
            }
            paint.text(rect(48, y, w - 60, ROW), name, INK)?;
        }
        if self.count == 0 || self.error {
            let text = if self.error {
                "Search input could not be changed"
            } else {
                "No matching emoji"
            };
            paint.text(rect(14, TOP, w - 28, ROW), text, MUTED)?;
        }
        let button = Self::footer(paint.size);
        paint.panel(button, if self.count == 0 { INSET } else { BLUE });
        paint.text(rect(button.x + 17, button.y, 62, 27), "Insert", INK)
    }

    fn error(&mut self, _: i64) {
        self.error = true;
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        Some((&self.query.bytes[self.query.selection()], QUERY_BYTES))
    }

    fn text_select_all(&mut self) {
        self.query.select_all();
    }

    fn text_focus_at(&mut self, size: (usize, usize), cursor: u64) -> bool {
        size.0 >= 110
            && size.1 >= TOP + 49
            && point(cursor).is_some_and(|(x, y)| contains(Self::field(size.0), x, y))
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.query.apply_clipboard(text, QUERY_BYTES)?;
        self.error = false;
        self.refresh();
        Ok(())
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<u16> {
        let rows = Self::rows(size.1);
        let can_choose = size.0 >= 110 && rows != 0;
        if size.0 >= 110
            && size.1 >= TOP + 49
            && self
                .query
                .pointer_event(Self::field(size.0), 6, self.held & 3 != 0, (op, a, b))
        {
            return Input::None;
        }
        match (op, a, b) {
            (WINDOW_CONFIGURE, _, _) => {
                self.show(self.index, rows);
                self.insert_pressed = false;
            }
            (WINDOW_RESET, _, locks) => {
                self.held = 0;
                self.locks = locks;
                self.insert_pressed = false;
            }
            (WINDOW_LOCK_STATE, locks, _) => self.locks = locks,
            (WINDOW_KEY, 42 | 54 | 29 | 97, value) => {
                let bit = 1
                    << match a {
                        42 => 0,
                        54 => 1,
                        29 => 2,
                        _ => 3,
                    };
                if value == 0 {
                    self.held &= !bit;
                } else {
                    self.held |= bit;
                }
            }
            (WINDOW_KEY, 1, 1) => return Input::Cancel,
            (WINDOW_KEY, 28 | 96, 1) => {
                return if can_choose {
                    self.chosen()
                } else {
                    Input::None
                };
            }
            (WINDOW_KEY, 103 | 104 | 108 | 109, 1 | 2) => {
                let step = if matches!(a, 104 | 109) {
                    rows.max(1)
                } else {
                    1
                };
                let index = if matches!(a, 103 | 104) {
                    self.index.saturating_sub(step)
                } else {
                    self.index + step
                };
                self.show(index, rows);
            }
            (WINDOW_KEY, code, 1 | 2) => {
                let old = self.query.bytes.len();
                let selection = self.query.selection();
                self.error = self
                    .query
                    .key_limited(
                        code,
                        self.held & 3 != 0,
                        self.held & 12 != 0,
                        self.locks,
                        QUERY_BYTES,
                    )
                    .is_err();
                if !self.error && (old != self.query.bytes.len() || !selection.is_empty()) {
                    self.refresh();
                }
            }
            (WINDOW_BUTTON, _, value) if value as u32 == u32::from(p::BTN_LEFT) => {
                if let Some((x, y)) = point(a) {
                    let insert = can_choose && contains(Self::footer(size), x, y);
                    if value >> 32 == 1 {
                        self.insert_pressed = insert;
                        if (12..size.0.saturating_sub(12)).contains(&x)
                            && (TOP..TOP + rows * ROW).contains(&y)
                        {
                            let index = self.top + (y - TOP) / ROW;
                            if index < self.count {
                                self.show(index, rows);
                            }
                        }
                    } else if core::mem::take(&mut self.insert_pressed) && insert {
                        return self.chosen();
                    }
                }
            }
            (WINDOW_WHEEL, _, _) if b as u32 == u32::from(p::REL_WHEEL) => {
                self.show(
                    self.index
                        .saturating_add_signed(-((b >> 32) as i32 as isize)),
                    rows,
                );
            }
            _ => {}
        }
        Input::None
    }
}

pub(crate) fn pick(
    parent: &Client<impl WindowEvents>,
    ui: &mut Font,
    art: &Art,
) -> Result<Option<&'static str>> {
    let mut picker = Picker {
        art,
        query: Field::new(b"")?,
        index: 0,
        top: 0,
        count: catalog::count(),
        held: 0,
        locks: 0,
        error: false,
        insert_pressed: false,
    };
    let mut result = None;
    modal::run(parent, &mut picker, ui, |_, id| {
        result = catalog::entry(id).map(|(sequence, _)| sequence);
        Ok(())
    })?;
    Ok(result)
}
