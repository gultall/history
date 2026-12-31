//! Live cell grid and bounded per-session scrollback. Each row ends with a cell-sized soft-wrap marker.
//! Printed spaces and blanks with a nondefault background survive reflow.
use crate::desktop::{Mapping, Result};
use crate::emoji_catalog::Candidate;
use crate::terminal_stream::{Action, Parser, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) scalar: char,
    pub(crate) emoji: u16,
    // Two four-bit ANSI palette indices and the bold bit leave space for
    // the artwork ID in the existing eight-byte scrollback cell.
    rendition: u16,
}

const _: () = assert!(size_of::<Cell>() == 8);

impl Cell {
    fn new(scalar: char, style: Style, emoji: u16) -> Self {
        Self {
            scalar,
            emoji,
            rendition: u16::from(style.foreground)
                | (u16::from(style.background) << 4)
                | (u16::from(style.bold) << 8),
        }
    }

    pub(crate) fn style(self) -> Style {
        Style {
            foreground: (self.rendition & 15) as u8,
            background: ((self.rendition >> 4) & 15) as u8,
            bold: self.rendition & 256 != 0,
        }
    }

    fn blank(background: u8) -> Self {
        Self::new(
            '\0',
            Style {
                background,
                ..Style::default()
            },
            0,
        )
    }

    fn occupied(self) -> bool {
        self.scalar != '\0' || self.style().background != 0
    }
}

pub(crate) struct Grid {
    storage: Mapping,
    pub(crate) columns: usize,
    pub(crate) rows: usize,
    pub(crate) x: usize,
    pub(crate) y: usize,
    pub(crate) cursor_visible: bool,
    first: usize,
    scrolled: usize,
    history: Option<History>,
    pub(crate) evicted: usize,
    history_unfunded: bool,
    utf8: Utf8Prefix,
    candidate: Candidate,
    candidate_cell: Option<(usize, usize)>,
    // Tracks whether the preceding scalar opened an unpaired regional-indicator
    // pair (UAX #29 GB12/GB13) independently of catalog artwork availability.
    ri_pending: bool,
}

#[derive(Clone, Copy, Default)]
struct Utf8Prefix {
    bytes: [u8; 4],
    // Only incomplete, well-formed prefixes are retained, at most three bytes.
    len: usize,
}

// The byte budget bounds retained output even after maximizing. Scrollback is
// allocated on first use and is optional under memory pressure.
const HISTORY_BYTES: usize = 1024 * 1024;

struct History {
    storage: Mapping,
    capacity: usize,
    first: usize,
    len: usize,
}

impl History {
    fn new(stride: usize) -> Option<Self> {
        let capacity = HISTORY_BYTES / (stride * size_of::<Cell>());
        if capacity == 0 {
            return None;
        }
        Some(Self {
            storage: Mapping::new(capacity * stride * size_of::<Cell>()).ok()?,
            capacity,
            first: 0,
            len: 0,
        })
    }

    fn row(&self, index: usize, stride: usize) -> &[Cell] {
        let offset = (self.first + index) % self.capacity * stride;
        // SAFETY: index selects an initialized row in this owned mapping.
        unsafe {
            core::slice::from_raw_parts(
                self.storage.ptr.as_ptr().cast::<Cell>().add(offset),
                stride,
            )
        }
    }

    fn push(&mut self, row: &[Cell]) -> bool {
        let offset = (self.first + self.len) % self.capacity * row.len();
        // SAFETY: the slot holds a full row and does not overlap the live grid.
        unsafe {
            self.storage
                .ptr
                .as_ptr()
                .cast::<Cell>()
                .add(offset)
                .copy_from_nonoverlapping(row.as_ptr(), row.len());
        }
        if self.len == self.capacity {
            self.first = (self.first + 1) % self.capacity;
            true
        } else {
            self.len += 1;
            false
        }
    }
}

impl Grid {
    pub(crate) fn new(columns: usize, rows: usize) -> Result<Self> {
        if columns == 0 || rows == 0 {
            return Err(-22);
        }
        let bytes = columns
            .checked_add(1)
            .and_then(|stride| stride.checked_mul(rows))
            .and_then(|cells| cells.checked_mul(size_of::<Cell>()))
            .ok_or(-75)?;
        let storage = Mapping::new(bytes)?;
        // SAFETY: the mapping is uniquely owned, aligned for Cell and large
        // enough. Zeroed pages are valid Cells (zero is a valid scalar and style).
        let mut grid = Self {
            storage,
            columns,
            rows,
            x: 0,
            y: 0,
            cursor_visible: true,
            first: 0,
            scrolled: 0,
            history: None,
            evicted: 0,
            history_unfunded: false,
            utf8: Utf8Prefix::default(),
            candidate: Candidate::default(),
            candidate_cell: None,
            ri_pending: false,
        };
        grid.clear();
        Ok(grid)
    }

    fn offset(&self, y: usize) -> usize {
        (self.first + y) % self.rows * (self.columns + 1)
    }

    fn row(&self, y: usize) -> &[Cell] {
        // SAFETY: the initialized mapping holds rows * (columns + 1) Cells.
        unsafe {
            core::slice::from_raw_parts(
                self.storage.ptr.as_ptr().cast::<Cell>().add(self.offset(y)),
                self.columns + 1,
            )
        }
    }

    fn row_mut(&mut self, y: usize) -> &mut [Cell] {
        // SAFETY: same bounds as row(); exclusive grid ownership.
        unsafe {
            core::slice::from_raw_parts_mut(
                self.storage.ptr.as_ptr().cast::<Cell>().add(self.offset(y)),
                self.columns + 1,
            )
        }
    }

    pub(crate) fn line(&self, y: usize) -> &[Cell] {
        &self.row(y)[..self.columns]
    }

    pub(crate) fn history_len(&self) -> usize {
        self.history.as_ref().map_or(0, |history| history.len)
    }

    fn display_row(&self, y: usize) -> &[Cell] {
        let past = self.history_len();
        if y < past {
            self.history.as_ref().unwrap().row(y, self.columns + 1)
        } else {
            self.row(y - past)
        }
    }

    pub(crate) fn display_line(&self, y: usize) -> &[Cell] {
        if y >= self.history_len() {
            self.line(y - self.history_len())
        } else {
            &self.display_row(y)[..self.columns]
        }
    }

    pub(crate) fn clear(&mut self) {
        self.history = None;
        self.history_unfunded = false;
        self.clear_display();
    }

    pub(crate) fn clear_display(&mut self) {
        self.finish_candidate();
        for y in 0..self.rows {
            self.row_mut(y).fill(Cell::blank(0));
        }
        self.x = 0;
        self.y = 0;
    }

    fn next(&mut self, wrapped: bool, background: u8) {
        let (y, columns) = (self.y, self.columns);
        self.row_mut(y)[columns].scalar = char::from(u8::from(wrapped));
        self.x = 0;
        if self.y + 1 < self.rows {
            self.y += 1;
        } else {
            if !self.history_unfunded {
                if let Some(mut history) = self.history.take().or_else(|| History::new(columns + 1))
                {
                    if history.push(self.row(0)) {
                        self.evicted = self.evicted.saturating_add(1);
                    }
                    self.history = Some(history);
                } else {
                    self.history_unfunded = true;
                }
            }
            self.first = (self.first + 1) % self.rows;
            self.scrolled = self.scrolled.saturating_add(1);
            let row = self.row_mut(y);
            row[..columns].fill(Cell::blank(background));
            row[columns] = Cell::blank(0);
        }
    }

    fn put(&mut self, cell: Cell, background: u8) {
        if self.x == self.columns {
            self.next(true, background);
        }
        let (x, y) = (self.x, self.y);
        self.row_mut(y)[x] = cell;
        self.x += 1;
    }

    fn print_control(&mut self, byte: u8, style: Style) {
        let background = style.background;
        match byte {
            8 => {
                if self.x > 0 {
                    self.x -= 1;
                } else if self.y > 0 {
                    self.y -= 1;
                    self.x = self.columns - 1;
                    let (y, columns) = (self.y, self.columns);
                    self.row_mut(y)[columns].scalar = '\0';
                } else {
                    return;
                }
                let (x, y) = (self.x, self.y);
                self.row_mut(y)[x] = Cell::blank(background);
            }
            9 => {
                for _ in 0..(8 - self.x % 8) {
                    self.put(Cell::new(' ', style, 0), background);
                }
            }
            10 => self.next(false, background),
            13 => self.x = 0,
            _ => unreachable!("parser input control"),
        }
    }

    fn put_scalar(&mut self, scalar: char, style: Style) {
        let regional = matches!(scalar, '\u{1f1e6}'..='\u{1f1ff}');
        if let Some((x, y)) = self.candidate_cell {
            if scalar == '\u{fe0e}' {
                self.row_mut(y)[x].emoji = 0;
                self.finish_candidate();
                return;
            }
            if let Some(id) = self.candidate.extend(scalar) {
                if id != 0 {
                    self.row_mut(y)[x].emoji = id;
                }
                if regional {
                    self.ri_pending = false;
                }
                return;
            }
        }
        let closing_ri_pair = self.ri_pending && regional;
        self.finish_candidate();
        // Standalone presentation selectors and joiners have no printable
        // cell. Other unsupported output follows the existing scalar path.
        if matches!(scalar, '\u{fe0e}' | '\u{fe0f}' | '\u{200d}') {
            return;
        }
        let emoji = if closing_ri_pair {
            0
        } else {
            self.candidate.extend(scalar).unwrap_or(0)
        };
        self.put(Cell::new(scalar, style, emoji), style.background);
        if self.candidate.active() {
            self.candidate_cell = Some((self.x - 1, self.y));
        }
        self.ri_pending = !closing_ri_pair && regional;
    }

    fn finish_candidate(&mut self) {
        self.candidate.clear();
        self.candidate_cell = None;
        self.ri_pending = false;
    }

    fn print(&mut self, byte: u8, style: Style) -> bool {
        if byte < b' ' {
            self.print_control(byte, style);
            return true;
        }
        if self.utf8.len != 0 {
            let at = self.utf8.len;
            self.utf8.bytes[at] = byte;
            match core::str::from_utf8(&self.utf8.bytes[..=at]) {
                Ok(text) => {
                    let scalar = text.chars().next().expect("complete UTF-8 scalar");
                    self.utf8.len = 0;
                    self.put_scalar(scalar, style);
                    return true;
                }
                Err(error) if error.error_len().is_none() => {
                    self.utf8.len += 1;
                    return false;
                }
                Err(_) => {
                    // The valid prefix is the maximal malformed subsequence.
                    // The byte which interrupted it may begin another scalar.
                    self.flush_utf8(style);
                    self.start_scalar(byte, style);
                    return true;
                }
            }
        }
        self.start_scalar(byte, style)
    }

    fn start_scalar(&mut self, byte: u8, style: Style) -> bool {
        match byte {
            b' '..=b'~' => self.put_scalar(char::from(byte), style),
            0xc2..=0xf4 => {
                self.utf8.bytes[0] = byte;
                self.utf8.len = 1;
                return false;
            }
            _ => self.put_scalar(char::REPLACEMENT_CHARACTER, style),
        }
        true
    }

    fn flush_utf8(&mut self, style: Style) -> bool {
        if core::mem::take(&mut self.utf8.len) == 0 {
            return false;
        }
        self.put_scalar(char::REPLACEMENT_CHARACTER, style);
        true
    }

    /// End the previous foreground producer's text and ANSI sequences.
    pub(crate) fn recover_foreground(&mut self, parser: &mut Parser) -> bool {
        let changed = self.flush_utf8(parser.style()) || !self.cursor_visible;
        self.finish_candidate();
        *parser = Parser::default();
        self.cursor_visible = true;
        changed
    }

    /// Apply ordinary output in FIFO order. The caller owns the parser for
    /// this session and keeps it across output batches and grid replacement.
    pub(crate) fn feed(&mut self, parser: &mut Parser, bytes: &[u8]) -> bool {
        let mut changed = false;
        for &byte in bytes {
            if byte < b' ' || byte == 0x7f {
                changed |= self.flush_utf8(parser.style());
                self.finish_candidate();
            }
            let Some(action) = parser.feed(byte) else {
                continue;
            };
            let style = parser.style();
            let x = self.x.min(self.columns - 1);
            match action {
                Action::Print(byte) => {
                    changed |= self.print(byte, style);
                    continue;
                }
                Action::Position(row, column) => {
                    self.y = row.min(self.rows - 1);
                    self.x = column.min(self.columns - 1);
                }
                Action::Move(dy, dx) => {
                    self.y = self.y.saturating_add_signed(dy as isize).min(self.rows - 1);
                    self.x = x.saturating_add_signed(dx as isize).min(self.columns - 1);
                }
                Action::Column(column) => self.x = column.min(self.columns - 1),
                Action::EraseDisplay(mode) => self.erase(
                    0,
                    self.rows * self.columns,
                    self.y * self.columns + x,
                    mode,
                    style,
                ),
                Action::EraseLine(mode) => self.erase(
                    self.y * self.columns,
                    (self.y + 1) * self.columns,
                    self.y * self.columns + x,
                    mode,
                    style,
                ),
                Action::Visibility(visible) => self.cursor_visible = visible,
                Action::Reset => {
                    self.clear();
                    self.cursor_visible = true;
                }
            }
            changed = true;
        }
        changed
    }

    fn erase(&mut self, start: usize, end: usize, cursor: usize, mode: u16, style: Style) {
        let (start, end) = match mode {
            0 => (cursor, end),
            1 => (start, cursor + 1),
            _ => (start, end),
        };
        let columns = self.columns;
        for y in start / columns..=(end - 1) / columns {
            let row_start = y * columns;
            let from = start.saturating_sub(row_start);
            let to = (end - row_start).min(columns);
            let row = self.row_mut(y);
            row[from..to].fill(Cell::blank(style.background));
            if from == 0 && to == columns {
                row[columns].scalar = '\0';
            }
        }
    }

    pub(crate) fn reflow(&self, columns: usize, rows: usize) -> Result<Self> {
        let mut result = Self::new(columns, rows)?;
        result.cursor_visible = self.cursor_visible;
        result.utf8 = self.utf8;
        result.ri_pending = self.ri_pending;
        // Reflow can leave text below the cursor. Include its occupied rows
        // and wrap markers, without turning unused rows into hard line breaks.
        let last = (self.y + 1..self.rows)
            .rev()
            .find(|&y| {
                self.row(y)[self.columns].scalar != '\0'
                    || self.line(y).iter().any(|cell| cell.occupied())
            })
            .unwrap_or(self.y);
        if let Some(history) = &self.history {
            let mut resized = History::new(columns + 1).ok_or(-12)?;
            let scratch = result.row_mut(0);
            let mut x = 0;
            for y in 0..history.len {
                let row = history.row(y, self.columns + 1);
                let wrap = row[self.columns].scalar != '\0';
                let end = if wrap {
                    self.columns
                } else {
                    row[..self.columns]
                        .iter()
                        .rposition(|cell| cell.occupied())
                        .map_or(0, |i| i + 1)
                };
                for cell in &row[..end] {
                    if x == columns {
                        scratch[columns].scalar = '\x01';
                        resized.push(scratch);
                        scratch.fill(Cell::blank(0));
                        x = 0;
                    }
                    scratch[x] = *cell;
                    x += 1;
                }
                if !wrap {
                    scratch[columns].scalar = '\0';
                    resized.push(scratch);
                    scratch.fill(Cell::blank(0));
                    x = 0;
                }
            }
            // The scratch row is the first live row. When scrollback ends
            // mid-line, continue there (including a pending full-width wrap).
            result.x = x;
            result.history = Some(resized);
        }
        let mut cursor = (0, 0);
        let mut candidate = None;
        for y in 0..=last {
            let row = self.row(y);
            let wrap = y < last && row[self.columns].scalar != '\0';
            let end = if wrap {
                self.columns
            } else {
                let used = self
                    .line(y)
                    .iter()
                    .rposition(|cell| cell.occupied())
                    .map_or(0, |x| x + 1);
                if y == self.y { used.max(self.x) } else { used }
            };
            for (x, &cell) in row[..end].iter().enumerate() {
                if y == self.y && x == self.x {
                    // This cursor precedes a cell, so it follows the cell to
                    // the next row if the destination is at a wrap boundary.
                    if result.x == result.columns {
                        result.next(true, 0);
                    }
                    cursor = (result.x, result.y + result.scrolled);
                }
                result.put(cell, 0);
                if self.candidate_cell == Some((x, y)) {
                    candidate = Some((result.x - 1, result.y + result.scrolled));
                }
            }
            if y == self.y && self.x == end {
                // Preserve pending wrap at the end of a full row. At the
                // start of an empty continuation, the cursor is on that row.
                if end == 0 && result.x == result.columns {
                    result.next(true, 0);
                }
                cursor = (result.x, result.y + result.scrolled);
            }
            if y < last && !wrap {
                result.next(false, 0);
            }
        }
        (result.x, result.y) = if cursor.1 < result.scrolled {
            (0, 0)
        } else {
            (cursor.0, cursor.1 - result.scrolled)
        };
        if let Some((x, y)) = candidate.filter(|&(_, y)| y >= result.scrolled) {
            result.candidate = self.candidate;
            result.candidate_cell = Some((x, y - result.scrolled));
        }
        result.scrolled = 0;
        Ok(result)
    }
}
