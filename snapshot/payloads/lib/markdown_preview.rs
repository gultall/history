//! Read-only Markdown layout shared by native graphical consumers. The parser
//! supplies borrowed events. Layout owns its glyphs independently of the
//! source text. Painting resolves optional font faces as needed.
use crate::{app_font, desktop, desktop::Result, storage::Buffer};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_text::{Font, Surface};

#[path = "markdown_preview/parser.rs"]
mod parser;
pub use parser::{SOURCE_LIMIT, layout};

/// Semantic blocks consumed by the graphical layout. The source format and
/// its validation are owned by the caller.
#[derive(Clone, Copy)]
pub(crate) enum Block {
    Document,
    Quote,
    Unordered,
    Ordered,
    Item,
    Rule,
    Heading,
    Code,
    Literal,
    Paragraph,
    Table,
    TableHead,
    TableBody,
    TableRow,
    TableCell,
}

#[derive(Clone, Copy)]
pub(crate) enum Span {
    Emphasis,
    Strong,
    Link,
    ImageAlt,
    Code,
}

pub const CELL: usize = 9;
pub const ROW: usize = 20;
pub const INK: u32 = 0x00edf1f5;
const ACCENT: u32 = 0x009cc4ff;
const MUTED: u32 = 0x00a4b1c4;
const EMPHASIS: u8 = 1;
const STRONG: u8 = 2;
const LINK: u8 = 4;
const ALT: u8 = 8;
const CODE: u8 = 16;
const MARKER: u8 = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum StyleFace {
    Regular = 0,
    Italic = EMPHASIS,
    Bold = STRONG,
    BoldItalic = EMPHASIS | STRONG,
}

impl StyleFace {
    fn preferences(style: u8) -> &'static [Self] {
        use StyleFace::*;
        match style & (EMPHASIS | STRONG) {
            EMPHASIS => &[Italic, Regular],
            STRONG => &[Bold, Regular],
            3 => &[BoldItalic, Bold, Italic, Regular],
            _ => &[Regular],
        }
    }
}

#[derive(Default)]
struct StyleFont<'a> {
    path: Option<&'a [u8]>,
    loaded: Option<Font>,
}

impl StyleFont<'_> {
    fn get(&mut self, size: u32, cells: app_font::Cells) -> Option<&mut Font> {
        if let Some(path) = self.path.take() {
            let start = desktop::profile_time();
            if let Ok((font, style_cells)) = app_font::open(path, size)
                && style_cells == cells
            {
                self.loaded = Some(font);
            }
            desktop::profile("editor-preview-style-font", start);
        }
        self.loaded.as_mut()
    }
}

/// Fixed-cell faces and their raster caches, owned by one Editor window.
/// Style paths come from the startup settings and are tried once per window.
pub(crate) struct Fonts<'a> {
    pub regular: Font,
    emoji: &'a crate::emoji_art::Art,
    size: u32,
    cells: app_font::Cells,
    bold: StyleFont<'a>,
    italic: StyleFont<'a>,
    bold_italic: StyleFont<'a>,
}

impl<'a> Fonts<'a> {
    pub fn new(
        regular: Font,
        emoji: &'a crate::emoji_art::Art,
        size: u32,
        cells: app_font::Cells,
        [bold, italic, bold_italic]: [Option<&'a [u8]>; 3],
    ) -> Self {
        let pending = |path| StyleFont {
            path,
            ..StyleFont::default()
        };
        Self {
            regular,
            emoji,
            size,
            cells,
            bold: pending(bold),
            italic: pending(italic),
            bold_italic: pending(bold_italic),
        }
    }

    fn paint_glyph(
        &mut self,
        surface: &mut Surface<'_>,
        size: u32,
        origin: (i64, i64),
        atom: Atom,
        color: u32,
    ) -> Result<()> {
        use StyleFace::*;
        for &face in StyleFace::preferences(atom.style) {
            let font = match face {
                Regular => Some(&mut self.regular),
                Italic => self.italic.get(self.size, self.cells),
                Bold => self.bold.get(self.size, self.cells),
                BoldItalic => self.bold_italic.get(self.size, self.cells),
            };
            let Some(font) = font else {
                continue;
            };
            let mask = match font.glyph(size, atom.ch) {
                Ok(mask) if face == Regular || !mask.missing() => mask,
                Err(error) if face == Regular => return Err(error.into()),
                _ => continue,
            };
            let synthetic = atom.style & !(face as u8);
            let paint = if synthetic & EMPHASIS != 0 {
                Surface::draw_oblique_glyph
            } else {
                Surface::draw_glyph
            };
            let (x, baseline) = origin;
            paint(surface, x, baseline, &mask, color);
            if synthetic & STRONG != 0 {
                paint(surface, x + 1, baseline, &mask, color);
            }
            return Ok(());
        }
        unreachable!("regular face is the final candidate")
    }
}

#[derive(Clone, Copy)]
struct Atom {
    emoji: u16,
    ch: char,
    style: u8,
}

#[derive(Clone, Copy)]
struct Glyph {
    atom: Atom,
    x: usize,
}

#[derive(Clone, Copy)]
enum Face {
    Prose,
    Heading(u8),
    Code,
    Table(bool),
    Rule,
    Gap,
}

impl Face {
    fn step(self) -> usize {
        match self {
            Self::Heading(1 | 2) => 2,
            _ => 1,
        }
    }

    fn height(self) -> usize {
        match self {
            Self::Heading(1 | 2) => 30,
            Self::Heading(_) => 24,
            Self::Gap => 8,
            _ => ROW,
        }
    }
}

struct Line {
    start: usize,
    end: usize,
    y: usize,
    face: Face,
    quote: bool,
    indent: usize,
}

pub struct Layout {
    glyphs: Buffer<Glyph>,
    lines: Buffer<Line>,
    pub height: usize,
    pub columns: usize,
}

impl Layout {
    fn new() -> Self {
        Self {
            glyphs: Buffer::new(),
            lines: Buffer::new(),
            height: 0,
            columns: 0,
        }
    }

    fn line(&mut self, start: usize, face: Face, quote: bool, indent: usize) -> Result<()> {
        self.lines.reserve_additional(1)?;
        self.lines.push(Line {
            start,
            end: self.glyphs.len(),
            y: self.height,
            face,
            quote,
            indent,
        });
        self.height += face.height();
        Ok(())
    }

    pub fn paint(
        &self,
        surface: &mut Surface<'_>,
        fonts: &mut Fonts<'_>,
        size: (usize, usize),
        offset: (usize, usize),
    ) -> Result<()> {
        let (width, height) = size;
        let (horizontal, top) = offset;
        let first = self
            .lines
            .partition_point(|line| line.y + line.face.height() <= top);
        for line in &self.lines[first..] {
            if line.y >= top + height {
                break;
            }
            let y = line.y as i64 - top as i64;
            let left = if matches!(line.face, Face::Code | Face::Table(_)) {
                horizontal
            } else {
                0
            };
            let h = line.face.height();
            let indent = (line.indent as i64 - left as i64) * CELL as i64;
            if matches!(line.face, Face::Code | Face::Table(_)) {
                let paint = match line.face {
                    Face::Table(true) => 0x002d3d55,
                    Face::Table(false) => 0x00222f40,
                    _ => 0x00121822,
                };
                surface.fill_rect(indent, y, width as i64 - indent, h as i64, paint);
            }
            if line.quote {
                surface.fill_rect(1, y, 2, h as i64, 0x006987ac);
            }
            if matches!(line.face, Face::Rule) {
                surface.fill_rect(indent, y + 9, width as i64 - indent, 1, MUTED);
            }
            let glyphs = &self.glyphs[line.start..line.end];
            let first = glyphs.partition_point(|glyph| glyph.x + line.face.step() <= left);
            for glyph in &glyphs[first..] {
                let x = (glyph.x as i64 - left as i64) * CELL as i64;
                if x >= width as i64 {
                    break;
                }
                let Atom { ch, style, emoji } = glyph.atom;
                let px = match line.face {
                    Face::Heading(1) => 24,
                    Face::Heading(2) => 21,
                    Face::Heading(_) => 17,
                    _ => 14,
                };
                let color = if style & LINK != 0 {
                    ACCENT
                } else if style & (ALT | MARKER) != 0 {
                    MUTED
                } else if style & CODE != 0 {
                    0x00bdd8ad
                } else {
                    INK
                };
                let baseline = y + h as i64 - 5;
                if style & CODE != 0 && !matches!(line.face, Face::Code) {
                    surface.fill_rect(x, y + 1, CELL as i64, h as i64 - 2, 0x00121822);
                }
                if style & LINK != 0 {
                    surface.fill_rect(x, baseline + 2, CELL as i64, 1, color);
                }
                if emoji != 0
                    && fonts
                        .emoji
                        .draw(emoji, surface, x, y, CELL * line.face.step(), h)
                {
                    continue;
                }
                if ch != ' ' {
                    let style = if matches!(line.face, Face::Heading(_)) {
                        style | STRONG
                    } else {
                        style
                    };
                    fonts.paint_glyph(
                        surface,
                        px,
                        (x, baseline),
                        Atom { ch, style, emoji },
                        color,
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Container {
    Quote,
    Unordered,
    Ordered(u32),
    Item,
}

#[derive(Clone, Copy, Default)]
enum Align {
    #[default]
    Left,
    Center,
    Right,
}

impl Align {
    fn padding(self, gap: usize) -> usize {
        match self {
            Self::Left => 0,
            Self::Center => gap / 2,
            Self::Right => gap,
        }
    }
}

struct Cell {
    start: usize,
    end: usize,
    align: Align,
}

struct TableLayout {
    atoms: Buffer<Atom>,
    cells: Buffer<Cell>,
    row_ends: Buffer<usize>,
    columns: Buffer<usize>,
    head_rows: usize,
    cell_start: usize,
    align: Align,
    column: usize,
}

impl TableLayout {
    fn new() -> Self {
        Self {
            atoms: Buffer::new(),
            cells: Buffer::new(),
            row_ends: Buffer::new(),
            columns: Buffer::new(),
            head_rows: 0,
            cell_start: 0,
            align: Align::Left,
            column: 0,
        }
    }

    fn end_cell(&mut self) -> Result<()> {
        let end = self.atoms.len();
        let width = end - self.cell_start;
        if let Some(column) = self.columns.get_mut(self.column) {
            *column = (*column).max(width);
        } else {
            push(&mut self.columns, width)?;
        }
        self.column += 1;
        push(
            &mut self.cells,
            Cell {
                start: self.cell_start,
                end,
                align: self.align,
            },
        )
    }
}

pub(crate) struct Builder<'a> {
    layout: Layout,
    columns: usize,
    containers: Buffer<Container>,
    indent: usize,
    quotes: usize,
    marker: Option<(u32, u8)>,
    atoms: Buffer<Atom>,
    styles: [usize; 5],
    face: Face,
    table: Option<TableLayout>,
    canceled: &'a AtomicBool,
}

fn push<T>(buffer: &mut Buffer<T>, item: T) -> Result<()> {
    buffer.reserve_additional(1)?;
    buffer.push(item);
    Ok(())
}

fn advance_column(x: usize, ch: char, step: usize) -> usize {
    if ch == '\t' {
        x + (4 - x % 4)
    } else {
        x + step
    }
}

fn is_wrap_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t')
}

fn marker_width(number: u32, kind: u8) -> usize {
    match kind {
        1 | 2 => 4,
        3 => {
            let mut n = number;
            let mut digits = 1;
            while n >= 10 {
                n /= 10;
                digits += 1;
            }
            digits + 2
        }
        _ => 2,
    }
}

impl<'a> Builder<'a> {
    pub(crate) fn new(columns: usize, canceled: &'a AtomicBool) -> Self {
        Self {
            layout: Layout::new(),
            columns: columns.max(1),
            containers: Buffer::new(),
            indent: 0,
            quotes: 0,
            marker: None,
            atoms: Buffer::new(),
            styles: [0; 5],
            face: Face::Prose,
            table: None,
            canceled,
        }
    }

    pub(crate) fn finish(mut self) -> Result<Layout> {
        self.flush()?;
        Ok(self.layout)
    }

    fn check(&self) -> Result<()> {
        if self.canceled.load(Ordering::Relaxed) {
            return Err(-125);
        }
        Ok(())
    }

    fn x(&self) -> usize {
        self.indent.min(self.columns.saturating_sub(8))
    }

    fn line_start_x(&self) -> usize {
        let base = self.x();
        self.marker
            .map_or(base, |(number, kind)| base.max(marker_width(number, kind)))
    }

    fn enter_container(&mut self, container: Container) -> Result<()> {
        push(&mut self.containers, container)?;
        match container {
            Container::Quote => {
                self.quotes += 1;
                self.indent += 2;
            }
            Container::Item => self.indent += 4,
            _ => {}
        }
        Ok(())
    }

    fn leave_container(&mut self) -> Result<()> {
        match self.containers.pop().ok_or(-5)? {
            Container::Quote => {
                self.quotes -= 1;
                self.indent -= 2;
            }
            Container::Item => self.indent -= 4,
            _ => {}
        }
        Ok(())
    }

    fn glyph(&mut self, x: usize, atom: Atom, step: usize) -> Result<()> {
        self.layout.columns = self.layout.columns.max(x + step);
        push(&mut self.layout.glyphs, Glyph { x, atom })
    }

    fn line(&mut self, atoms: &[Atom], face: Face) -> Result<()> {
        self.check()?;
        let start = self.layout.glyphs.len();
        let mut x = self.x();
        if let Some((number, kind)) = self.marker.take() {
            let mut digits = [0u8; 10];
            let text: &[u8] = match kind {
                1 => b"[ ]",
                2 => b"[x]",
                3 => {
                    let mut n = number;
                    let mut offset = digits.len();
                    loop {
                        offset -= 1;
                        digits[offset] = b'0' + (n % 10) as u8;
                        n /= 10;
                        if n == 0 {
                            break;
                        }
                    }
                    &digits[offset..]
                }
                _ => b"*",
            };
            let marker_x = x.saturating_sub(text.len() + 1 + usize::from(kind == 3));
            for (i, &byte) in text.iter().enumerate() {
                self.glyph(
                    marker_x + i,
                    Atom {
                        ch: char::from(byte),
                        style: MARKER,
                        emoji: 0,
                    },
                    1,
                )?;
            }
            if kind == 3 {
                self.glyph(
                    marker_x + text.len(),
                    Atom {
                        ch: '.',
                        style: MARKER,
                        emoji: 0,
                    },
                    1,
                )?;
            }
            x = x.max(marker_x + text.len() + 1 + usize::from(kind == 3));
        }
        for (index, &atom) in atoms.iter().enumerate() {
            if index % 4096 == 0 {
                self.check()?;
            }
            if atom.ch != '\t' {
                self.glyph(x, atom, face.step())?;
            }
            x = advance_column(x, atom.ch, face.step());
        }
        self.layout.line(start, face, self.quotes != 0, self.x())
    }

    fn gap(&mut self) -> Result<()> {
        if self
            .layout
            .lines
            .last()
            .is_some_and(|line| !matches!(line.face, Face::Gap))
        {
            self.layout.line(
                self.layout.glyphs.len(),
                Face::Gap,
                self.quotes != 0,
                self.x(),
            )?;
        }
        Ok(())
    }

    fn wrap_point(&self, part: &[Atom], face: Face) -> (usize, usize) {
        let mut x = self.line_start_x();
        let step = face.step();
        let mut last_break = None;
        for (index, atom) in part.iter().enumerate() {
            let next = advance_column(x, atom.ch, step);
            if next > self.columns {
                if index > 0 && is_wrap_space(atom.ch) {
                    return (index, 1);
                }
                if let Some(split) = last_break {
                    return (split, 1);
                }
                return (index.max(1), 0);
            }
            if index > 0 && is_wrap_space(atom.ch) {
                last_break = Some(index);
            }
            x = next;
        }
        (part.len(), 0)
    }

    fn flush(&mut self) -> Result<()> {
        if self.atoms.is_empty() {
            return Ok(());
        }
        let mut atoms = core::mem::replace(&mut self.atoms, Buffer::new());
        let face = self.face;
        let verbatim = matches!(face, Face::Code);
        let mut parts = atoms.split(|atom| atom.ch == '\n').peekable();
        while let Some(mut part) = parts.next() {
            if verbatim {
                if !part.is_empty() || parts.peek().is_some() {
                    self.line(part, face)?;
                }
                continue;
            }
            if part.is_empty() {
                self.line(part, face)?;
                continue;
            }
            while !part.is_empty() {
                let (end, skip) = self.wrap_point(part, face);
                self.line(&part[..end], face)?;
                part = &part[end + skip..];
            }
        }
        atoms.clear();
        self.atoms = atoms;
        Ok(())
    }

    fn finish_table(&mut self, table: TableLayout) -> Result<()> {
        let mut begin = 0;
        for (row, &end) in table.row_ends.iter().enumerate() {
            self.check()?;
            let start = self.layout.glyphs.len();
            let mut x = self.x();
            self.glyph(
                x,
                Atom {
                    ch: '|',
                    style: MARKER,
                    emoji: 0,
                },
                1,
            )?;
            for (i, cell) in table.cells[begin..end].iter().enumerate() {
                x += 2;
                let atoms = &table.atoms[cell.start..cell.end];
                let padding = cell.align.padding(table.columns[i] - atoms.len());
                for (offset, &atom) in atoms.iter().enumerate() {
                    if offset % 4096 == 0 {
                        self.check()?;
                    }
                    self.glyph(x + padding + offset, atom, 1)?;
                }
                x += table.columns[i] + 1;
                self.glyph(
                    x,
                    Atom {
                        ch: '|',
                        style: MARKER,
                        emoji: 0,
                    },
                    1,
                )?;
            }
            self.layout.line(
                start,
                Face::Table(row < table.head_rows),
                self.quotes != 0,
                self.x(),
            )?;
            begin = end;
        }
        self.gap()
    }

    /// Supply balanced block events. The payload carries the heading level,
    /// ordered-list start number, task state (1 unchecked, 2 checked), or
    /// table cell alignment (2 center, 3 right, otherwise left).
    pub(crate) fn block(&mut self, enter: bool, kind: Block, detail: u32) -> Result<()> {
        use Block::*;
        match (enter, kind) {
            (true, Quote | Unordered | Ordered | Item) => {
                self.flush()?;
                if self.marker.is_some() {
                    self.line(&[], self.face)?;
                }
                let container = match kind {
                    Quote => Container::Quote,
                    Unordered => Container::Unordered,
                    Ordered => Container::Ordered(detail),
                    _ => {
                        let number = match self.containers.last_mut() {
                            Some(Container::Ordered(number)) => {
                                let value = *number;
                                *number = number.saturating_add(1);
                                Some(value)
                            }
                            _ => None,
                        };
                        self.marker = Some((
                            number.unwrap_or(0),
                            if detail == 0 && number.is_some() {
                                3
                            } else {
                                detail as u8
                            },
                        ));
                        Container::Item
                    }
                };
                self.enter_container(container)?;
            }
            (false, Quote | Unordered | Ordered | Item) => {
                self.flush()?;
                if matches!(kind, Item) && self.marker.is_some() {
                    self.line(&[], self.face)?;
                }
                self.leave_container()?;
                if !matches!(kind, Item) {
                    self.gap()?;
                }
            }
            (true, Rule) => {
                self.flush()?;
                self.line(&[], Face::Rule)?;
            }
            (true, Heading | Code | Literal | Paragraph) => {
                self.flush()?;
                self.face = match kind {
                    Heading => Face::Heading(detail as u8),
                    Code | Literal => Face::Code,
                    _ => Face::Prose,
                };
            }
            (false, Heading | Code | Literal | Paragraph) => {
                self.flush()?;
                self.face = Face::Prose;
                self.gap()?;
            }
            (true, Table) => {
                self.flush()?;
                if self.marker.is_some() {
                    self.line(&[], self.face)?;
                }
                self.table = Some(TableLayout::new());
            }
            (false, Table) => {
                let table = self.table.take().ok_or(-5)?;
                self.finish_table(table)?;
            }
            (_, TableHead | TableBody | TableRow | TableCell) => {
                let table = self.table.as_mut().ok_or(-5)?;
                match (enter, kind) {
                    (false, TableHead) => table.head_rows = table.row_ends.len(),
                    (true, TableRow) => table.column = 0,
                    (false, TableRow) => push(&mut table.row_ends, table.cells.len())?,
                    (true, TableCell) => {
                        table.cell_start = table.atoms.len();
                        table.align = match detail {
                            2 => Align::Center,
                            3 => Align::Right,
                            _ => Align::Left,
                        };
                    }
                    (false, TableCell) => table.end_cell()?,
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Supply balanced semantic styles around text. Styles may be nested.
    pub(crate) fn span(&mut self, enter: bool, kind: Span) -> Result<()> {
        let depth = &mut self.styles[kind as usize];
        if enter {
            *depth += 1;
        } else {
            *depth = depth.checked_sub(1).ok_or(-5)?;
        }
        Ok(())
    }

    /// Copy text into the current block. Newlines are explicit hard breaks.
    pub(crate) fn text(&mut self, text: &str) -> Result<()> {
        let style = self
            .styles
            .iter()
            .enumerate()
            .fold(0, |style, (bit, &depth)| {
                style | if depth == 0 { 0 } else { 1 << bit }
            })
            | if matches!(self.face, Face::Code) {
                CODE
            } else {
                0
            };
        let table = self.table.is_some();
        let atoms = self
            .table
            .as_mut()
            .map_or(&mut self.atoms, |t| &mut t.atoms);
        use unicode_segmentation::UnicodeSegmentation;
        for (i, cluster) in text.graphemes(true).enumerate() {
            if i % 4096 == 0 && self.canceled.load(Ordering::Relaxed) {
                return Err(-125);
            }
            let emoji = if cluster.len() > 1 {
                crate::emoji_catalog::exact(cluster)
            } else {
                0
            };
            for ch in cluster.chars() {
                let ch = match ch {
                    '\t' | '\n' if table => ' ',
                    '\t' | '\n' => ch,
                    ch if ch.is_control() => '\u{fffd}',
                    ch => ch,
                };
                push(atoms, Atom { ch, style, emoji })?;
                if emoji != 0 {
                    break;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str, columns: usize) -> Layout {
        layout(source.as_bytes(), columns, &AtomicBool::new(false)).unwrap()
    }

    fn text(view: &Layout, line: &Line) -> String {
        view.glyphs[line.start..line.end]
            .iter()
            .map(|g| g.atom.ch)
            .collect()
    }

    #[test]
    fn emoji_remain_whole_when_wrapping() {
        let view = parse("abcdefghijklmnop😀👩‍💻xyz", 12);
        let ids: Vec<_> = view
            .glyphs
            .iter()
            .filter_map(|g| (g.atom.emoji != 0).then_some(g.atom.emoji))
            .collect();
        assert_eq!(
            ids,
            [
                crate::emoji_catalog::exact("😀"),
                crate::emoji_catalog::exact("👩‍💻")
            ]
        );
        assert_eq!(view.glyphs.len(), 21);
        assert!(view.lines.len() > 1);
    }

    #[test]
    fn native_layout_preserves_structure_and_literal_content() {
        let view = parse(
            concat!(
                "# Preview\n\n> - [x] *first*\n>   - [ ] **café**\n\n",
                "[link](https://example.org) ![λ &amp; &#x3A9;](hidden.png)\n\n",
                "<table>**literal**</table>\n\n---\n\n`two words`\n",
            ),
            60,
        );
        assert!(matches!(view.lines[0].face, Face::Heading(1)));
        assert!(
            view.lines
                .iter()
                .any(|line| line.quote && text(&view, line) == "[x]first")
        );
        assert!(
            view.lines
                .iter()
                .any(|line| line.indent >= 10 && text(&view, line) == "[ ]café")
        );
        assert!(
            view.glyphs
                .iter()
                .any(|g| g.atom.style & LINK != 0 && g.atom.ch == 'k')
        );
        assert!(
            view.glyphs
                .iter()
                .any(|g| g.atom.style & EMPHASIS != 0 && g.atom.ch == 'f')
        );
        assert!(
            view.glyphs
                .iter()
                .any(|g| g.atom.style & STRONG != 0 && g.atom.ch == 'é')
        );
        assert!(
            view.lines
                .iter()
                .any(|line| text(&view, line).contains("λ & Ω"))
        );
        assert!(
            view.lines
                .iter()
                .any(|line| text(&view, line) == "<table>**literal**</table>")
        );
        assert!(
            view.lines
                .iter()
                .any(|line| matches!(line.face, Face::Rule))
        );
        assert!(
            view.glyphs
                .iter()
                .any(|g| g.atom.style == CODE && g.atom.ch == 'w')
        );
    }

    #[test]
    fn reflow_wraps_prose_but_keeps_table_columns_and_unfinished_code() {
        let prose = "alpha beta gamma delta epsilon zeta eta theta";
        let table = "\n\n| col | next |\n| ---: | --- |\n| long table cell | body |";
        let code = "\n\n```rust\n     an unfinished fence is a code block\n";
        let source = format!("{prose}{table}{code}");
        let narrow = parse(&source, 12);
        let wide = parse(&source, 88);
        assert!(narrow.height > wide.height);
        assert_eq!(narrow.columns, code.lines().last().unwrap().len());
        let table_lines: Vec<_> = narrow
            .lines
            .iter()
            .filter(|line| matches!(line.face, Face::Table(_)))
            .collect();
        assert_eq!(table_lines.len(), 2);
        let separators = |line: &Line| {
            narrow.glyphs[line.start..line.end]
                .iter()
                .filter(|g| g.atom.ch == '|')
                .map(|g| g.x)
                .collect::<Vec<_>>()
        };
        assert_eq!(separators(table_lines[0]), separators(table_lines[1]));
        let column_end = |line: &Line, ch| {
            narrow.glyphs[line.start..line.end]
                .iter()
                .find(|g| g.atom.ch == ch)
                .unwrap()
                .x
        };
        assert_eq!(
            column_end(table_lines[0], 'l'),
            narrow.glyphs[table_lines[1].start..table_lines[1].end]
                .iter()
                .rfind(|g| g.atom.ch == 'l')
                .unwrap()
                .x
        );

        assert!(
            narrow
                .lines
                .iter()
                .any(|line| matches!(line.face, Face::Code)
                    && text(&narrow, line).starts_with("     an unfinished"))
        );
    }

    #[test]
    fn tab_expanded_prose_wraps_within_pane_columns_and_preserves_trailing_link() {
        let source = concat!(
            "a\tb\tc\td\te\tf\tg\t[tail](https://example.org)\n\n",
            "[tail](https://example.org)\n",
        );
        for columns in [14, 24, 40] {
            let view = parse(source, columns);
            assert!(
                view.columns <= columns,
                "prose exceeded {columns} columns: {}",
                view.columns
            );
            for line in view.lines.iter() {
                for glyph in &view.glyphs[line.start..line.end] {
                    assert!(
                        glyph.x + line.face.step() <= columns,
                        "glyph {:?} at x={} exceeded {columns} columns",
                        glyph.atom.ch,
                        glyph.x
                    );
                }
            }
            let link_lines: Vec<_> = view
                .lines
                .iter()
                .filter(|line| {
                    view.glyphs[line.start..line.end]
                        .iter()
                        .any(|g| g.atom.style & LINK != 0)
                })
                .collect();
            assert_eq!(
                link_lines.len(),
                2,
                "expected both links visible at {columns} columns"
            );
            for line in link_lines {
                let link_text: String = view.glyphs[line.start..line.end]
                    .iter()
                    .filter(|g| g.atom.style & LINK != 0)
                    .map(|g| g.atom.ch)
                    .collect();
                assert_eq!(link_text, "tail");
            }
        }
        let default_width = parse(source, 24);
        let wide = parse(source, 40);
        let prose_count = |view: &Layout| {
            view.lines
                .iter()
                .filter(|line| matches!(line.face, Face::Prose))
                .count()
        };
        assert!(prose_count(&default_width) > prose_count(&wide));
    }

    #[test]
    fn tab_wrapping_accounts_for_indentation_markers_and_headings_while_keeping_code_verbatim() {
        let source = concat!(
            "# a\tb\tc\td\n\n",
            "> a\tb\tc\td\t[q](https://example.org)\n\n",
            "10000. a\tb\tc\td\t[item](https://example.org)\n\n",
            "```\n1\t2\t3\t4\t5\t6\t7\tverbatim\n```\n",
        );
        let columns = 16;
        let view = parse(source, columns);
        for line in view.lines.iter() {
            if matches!(line.face, Face::Code) {
                continue;
            }
            for glyph in &view.glyphs[line.start..line.end] {
                assert!(
                    glyph.x + line.face.step() <= columns,
                    "non-verbatim glyph {:?} at x={} exceeded {columns} columns",
                    glyph.atom.ch,
                    glyph.x
                );
            }
        }
        let code_lines: Vec<_> = view
            .lines
            .iter()
            .filter(|line| matches!(line.face, Face::Code))
            .collect();
        assert_eq!(code_lines.len(), 1);
        assert!(text(&view, code_lines[0]).ends_with("verbatim"));
        assert!(view.columns > columns);

        // Edge case: very narrow pane with heading and tabs still terminates.
        let tiny = parse("# a\tb\n\n\t\tc", 1);
        assert!(!tiny.lines.is_empty());
    }

    #[test]
    fn cancellation_and_preview_limit_are_fallible() {
        assert!(matches!(
            layout(b"# Heading", 20, &AtomicBool::new(true)),
            Err(-125)
        ));
        assert!(matches!(
            layout(&vec![b'a'; SOURCE_LIMIT + 1], 20, &AtomicBool::new(false)),
            Err(-27)
        ));
    }
}
