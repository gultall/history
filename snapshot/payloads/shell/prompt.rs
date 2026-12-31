use super::{Buffer, Result, copy, cwd, digits, push, report, reserve, status, write};
use core::ops::Range;
use gultall_settings::{
    Personal, Settings,
    jsonc::{Lexer, Token},
};
use gultall_syscall as p;

struct Segment {
    text: Buffer<u8>,
    foreground: u8,
    bold: bool,
}

pub(super) struct Prompt {
    segments: Buffer<Segment>,
    needs_cwd: bool,
    user: Option<Buffer<u8>>,
    columns: usize,
    cells: usize,
    viewport: bool,
    continuation: bool,
}

impl Prompt {
    pub fn load(home: Option<&[u8]>) -> Self {
        let personal = home.filter(|home| !home.is_empty()).map(|home| Personal {
            home,
            keys: &["prompt"],
        });
        let result = Settings::load(b"shell.jsonc", personal).and_then(|settings| {
            let mut json = settings.json()?;
            parse(json.as_mut_bytes())
        });
        let segments = match result {
            Ok(segments) => segments,
            Err(code) => {
                if code != -2 {
                    report(
                        b"shell",
                        b"shell.jsonc (using built-in prompt)",
                        if code == -22 { -74 } else { code },
                    );
                }
                Buffer::new()
            }
        };
        let user = if segments.is_empty() || segments.iter().any(|s| s.text.contains(&2)) {
            account_name().ok()
        } else {
            None
        };
        Self {
            user,
            needs_cwd: segments.is_empty() || segments.iter().any(|s| s.text.contains(&1)),
            segments,
            columns: 0,
            cells: 0,
            viewport: false,
            continuation: false,
        }
    }

    pub fn show(&mut self) -> Result<()> {
        self.columns = geometry(1).unwrap_or(0);
        self.viewport = false;
        self.cells = 0;
        if self.continuation {
            self.cells = 2;
            return write(b"> ");
        }
        let ansi = geometry(3).is_some_and(|flags| flags & p::CONSOLE_FEATURE_ANSI as usize != 0);
        let cwd = if self.needs_cwd { cwd().ok() } else { None };
        if self.segments.is_empty() {
            self.cells = display(
                b"\x02@gultall:\x01 $ ",
                cwd.as_deref(),
                self.user.as_deref(),
            )?;
        } else {
            for segment in self.segments.iter() {
                let styled = ansi && (segment.bold || segment.foreground != 0);
                if styled {
                    write(b"\x1b[0")?;
                    if segment.foreground != 0 {
                        write(b";")?;
                        write(digits(u64::from(segment.foreground), &mut [0; 20]))?;
                    }
                    if segment.bold {
                        write(b";1")?;
                    }
                    write(b"m")?;
                }
                self.cells = self.cells.saturating_add(display(
                    &segment.text,
                    cwd.as_deref(),
                    self.user.as_deref(),
                )?);
                if styled {
                    write(b"\x1b[0m")?;
                }
            }
        }
        Ok(())
    }

    pub fn set_continuation(&mut self, continuation: bool) {
        self.continuation = continuation;
    }

    pub fn redraw(&mut self, old: usize, line: &[u8]) -> Result<()> {
        let mut cells = old.saturating_add(self.cells);
        while cells != 0 {
            let count = cells.min(256);
            write(&[8; 256][..count])?;
            cells -= count;
        }
        self.show()?;
        write_edit(line)
    }

    pub fn edit(&mut self, old: usize, line: &[u8], cursor: usize) -> Result<bool> {
        let Some(width) = geometry(1).filter(|n| (4..=u16::MAX as usize).contains(n)) else {
            return Ok(false);
        };
        if !geometry(3).is_some_and(|flags| flags & p::CONSOLE_FEATURE_ANSI as usize != 0) {
            return Ok(false);
        }
        let cells = edit_cells(line);
        let cursor = edit_cells(&line[..cursor]);
        if self.viewport && line.is_empty() {
            write(b"\r\x1b[2K")?;
            self.show()?;
        } else if self.fits_reflowed_row(width, old, cells) {
            column(self.cells)?;
            write(b"\x1b[K")?;
            write_edit(line)?;
            column(self.cells + cursor)?;
            self.columns = width;
        } else {
            if !self.viewport || width != self.columns {
                write(b"\n")?;
            }
            self.viewport = true;
            self.columns = width;
            let visible = width - 3;
            let start = cursor.saturating_sub(visible);
            let end = cells.min(start + visible);
            write(b"\r\x1b[2K")?;
            write(if start == 0 { b" " } else { b"<" })?;
            edit_range(line, start..end)?;
            if end < cells {
                write(b">")?;
            }
            column(1 + cursor - start)?;
        }
        Ok(true)
    }

    fn fits_reflowed_row(&self, width: usize, old: usize, cells: usize) -> bool {
        // Terminal reflows the active logical line and preserves the cursor.
        // A column-only repaint needs the old input, cursor and new text on
        // the prompt row. A previously wrapped line can have lost its start.
        !self.viewport
            && self.cells.saturating_add(old) <= self.columns.min(width)
            && self.cells.saturating_add(cells) < width
    }
}

pub(super) fn edit_cells(line: &[u8]) -> usize {
    line.utf8_chunks()
        .map(|chunk| {
            chunk
                .valid()
                .chars()
                .map(|c| if c == '\n' { 2 } else { 1 })
                .sum::<usize>()
                + usize::from(!chunk.invalid().is_empty())
        })
        .sum()
}

pub(super) fn write_edit(line: &[u8]) -> Result<()> {
    edit_range(line, 0..edit_cells(line))
}

// Render a window in display columns, including either half of an escaped LF.
fn edit_range(line: &[u8], range: Range<usize>) -> Result<()> {
    if line.is_ascii() && !line.contains(&b'\n') {
        return write(&line[range]);
    }
    let mut column = 0;
    for chunk in line.utf8_chunks() {
        let text = chunk.valid();
        let mut run = None;
        let mut end = 0;
        for (offset, scalar) in text.char_indices() {
            if scalar == '\n' {
                if let Some(start) = run.take() {
                    write(&text.as_bytes()[start..end])?;
                }
                for byte in b"\\n" {
                    if range.contains(&column) {
                        write(core::slice::from_ref(byte))?;
                    }
                    column += 1;
                }
            } else {
                if range.contains(&column) {
                    run.get_or_insert(offset);
                    end = offset + scalar.len_utf8();
                }
                column += 1;
            }
            if column >= range.end {
                break;
            }
        }
        if let Some(start) = run {
            write(&text.as_bytes()[start..end])?;
        }
        if column >= range.end {
            break;
        }
        if !chunk.invalid().is_empty() {
            if range.contains(&column) {
                write(chunk.invalid())?;
            }
            column += 1;
        }
    }
    Ok(())
}

fn geometry(op: u64) -> Option<usize> {
    // SAFETY: the shell owns the active console continuation; this is a scalar query.
    usize::try_from(unsafe { p::console_control(op) }).ok()
}

fn column(index: usize) -> Result<()> {
    write(b"\x1b[")?;
    write(digits(index as u64 + 1, &mut [0; 20]))?;
    write(b"G")
}

fn account_name() -> Result<Buffer<u8>> {
    let mut identity = Buffer::new();
    loop {
        let size = status(p::self_identity(None))? as usize;
        if size < p::SELF_IDENTITY_HEADER_BYTES {
            return Err(-74);
        }
        identity.clear();
        reserve(&mut identity, size)?;
        for _ in 0..size {
            identity.push(0);
        }
        match p::self_identity(Some(&mut identity)) {
            -34 => continue, // Tag memberships changed between the two calls.
            result => status(result)?,
        };
        let length = u32::from_le_bytes(identity[4..8].try_into().unwrap()) as usize;
        if !(1..=p::SELF_IDENTITY_HEADER_BYTES - 8).contains(&length) {
            return Err(-74);
        }
        let name = copy(&identity[8..8 + length])?;
        return Ok(name);
    }
}

fn display(template: &[u8], cwd: Option<&[u8]>, user: Option<&[u8]>) -> Result<usize> {
    let mut cells = 0usize;
    let mut start = 0;
    for (index, &byte) in template.iter().enumerate() {
        let value = match byte {
            1 => cwd.unwrap_or(b"<cwd unavailable>"),
            2 => user.unwrap_or(b"?"),
            _ => continue,
        };
        let literal = &template[start..index];
        write(literal)?;
        cells = cells.saturating_add(edit_cells(literal));
        cells = cells.saturating_add(display_value(value)?);
        start = index + 1;
    }
    let literal = &template[start..];
    write(literal)?;
    Ok(cells.saturating_add(edit_cells(literal)))
}

fn display_value(value: &[u8]) -> Result<usize> {
    let mut cells = 0usize;
    let mut start = 0;
    for (i, &byte) in value.iter().enumerate() {
        if byte.is_ascii_control() {
            write(&value[start..i])?;
            cells = cells.saturating_add(edit_cells(&value[start..i]));
            let hex = b"0123456789abcdef";
            write(&[
                b'\\',
                b'x',
                hex[usize::from(byte >> 4)],
                hex[usize::from(byte & 15)],
            ])?;
            start = i + 1;
            cells = cells.saturating_add(4);
        }
    }
    write(&value[start..])?;
    Ok(cells.saturating_add(edit_cells(&value[start..])))
}

fn punctuation(lexer: &mut Lexer<'_>, byte: u8) -> Result<()> {
    if lexer.token != Token::Punctuation(byte) {
        return Err(-74);
    }
    lexer.advance()
}

fn separator(lexer: &mut Lexer<'_>, end: u8) -> Result<()> {
    if lexer.token != Token::Punctuation(end) {
        punctuation(lexer, b',')?;
    }
    Ok(())
}

fn parse(bytes: &mut [u8]) -> Result<Buffer<Segment>> {
    let mut lexer = Lexer::new(bytes);
    lexer.advance()?;
    punctuation(&mut lexer, b'{')?;
    let mut version = false;
    let mut segments = Buffer::new();
    while lexer.token != Token::Punctuation(b'}') {
        let key = string_range(&lexer)?;
        lexer.advance()?;
        punctuation(&mut lexer, b':')?;
        match &lexer.bytes[key] {
            b"version" if !version => {
                let Token::Number(range) = &lexer.token else {
                    return Err(-74);
                };
                if &lexer.bytes[range.clone()] != b"1" {
                    return Err(-74);
                }
                lexer.advance()?;
                version = true;
            }
            b"prompt" if segments.is_empty() => {
                punctuation(&mut lexer, b'[')?;
                loop {
                    push(&mut segments, segment(&mut lexer)?)?;
                    separator(&mut lexer, b']')?;
                    if lexer.token == Token::Punctuation(b']') {
                        break;
                    }
                }
                punctuation(&mut lexer, b']')?;
            }
            _ => return Err(-74),
        }
        separator(&mut lexer, b'}')?;
    }
    punctuation(&mut lexer, b'}')?;
    if !version || lexer.token != Token::End {
        return Err(-74);
    }
    Ok(segments)
}

fn string_range(lexer: &Lexer<'_>) -> Result<core::ops::Range<usize>> {
    match &lexer.token {
        Token::String(range) => Ok(range.clone()),
        _ => Err(-74),
    }
}

fn segment(lexer: &mut Lexer<'_>) -> Result<Segment> {
    punctuation(lexer, b'{')?;
    let (mut text, mut foreground, mut bold) = (None, None, None);
    while lexer.token != Token::Punctuation(b'}') {
        let key = string_range(lexer)?;
        lexer.advance()?;
        punctuation(lexer, b':')?;
        match &lexer.bytes[key] {
            b"text" if text.is_none() => {
                text = Some(template(&lexer.bytes[string_range(lexer)?])?);
            }
            b"foreground" if foreground.is_none() => {
                let value = &lexer.bytes[string_range(lexer)?];
                foreground = Some(color(value).ok_or(-74)?);
            }
            b"bold" if bold.is_none() => {
                if let Token::Boolean(value) = lexer.token {
                    bold = Some(value);
                } else {
                    return Err(-74);
                }
            }
            _ => return Err(-74),
        }
        lexer.advance()?;
        separator(lexer, b'}')?;
    }
    punctuation(lexer, b'}')?;
    Ok(Segment {
        text: text.ok_or(-74)?,
        foreground: foreground.unwrap_or(0),
        bold: bold.unwrap_or(false),
    })
}

fn color(value: &[u8]) -> Option<u8> {
    if value == b"default" {
        return Some(0);
    }
    let (base, name) = value
        .strip_prefix(b"bright-")
        .map_or((30, value), |name| (90, name));
    let colors: &[&[u8]] = &[
        b"black", b"red", b"green", b"yellow", b"blue", b"magenta", b"cyan", b"white",
    ];
    colors
        .iter()
        .position(|&color| color == name)
        .map(|i| base + i as u8)
}

fn template(mut bytes: &[u8]) -> Result<Buffer<u8>> {
    if bytes.iter().any(|b| !(b' '..=b'~').contains(b)) {
        return Err(-74);
    }
    if !bytes.contains(&b'{') && !bytes.contains(&b'}') {
        return copy(bytes);
    }
    let mut compiled = Buffer::new();
    while let Some((&byte, rest)) = bytes.split_first() {
        match byte {
            b'{' if bytes.starts_with(b"{cwd}") || bytes.starts_with(b"{user}") => {
                let cwd = bytes[1] == b'c';
                push(&mut compiled, if cwd { 1 } else { 2 })?;
                bytes = &bytes[if cwd { 5 } else { 6 }..];
            }
            b'{' | b'}' if rest.first() == Some(&byte) => {
                push(&mut compiled, byte)?;
                bytes = &rest[1..];
            }
            b'{' | b'}' => return Err(-74),
            _ => {
                push(&mut compiled, byte)?;
                bytes = rest;
            }
        }
    }
    Ok(compiled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_the_prompt_row_after_widening_and_shrinking() {
        let mut prompt = Prompt {
            segments: Buffer::new(),
            needs_cwd: false,
            user: None,
            columns: 58,
            cells: 22,
            viewport: false,
            continuation: false,
        };
        assert!(prompt.fits_reflowed_row(70, 3, 6));
        prompt.columns = 70;
        assert!(prompt.fits_reflowed_row(48, 3, 6));
        assert!(!prompt.fits_reflowed_row(48, 29, 6));
        assert!(!prompt.fits_reflowed_row(48, 3, 26));
        prompt.viewport = true;
        assert!(!prompt.fits_reflowed_row(48, 3, 6));
    }

    #[test]
    fn accepts_layered_prompt_schema_and_rejects_unsafe_text() {
        let mut sample = *br#"{"version":1,"prompt":[{"text":"{{{user}@{cwd}}}","bold":true,"foreground":"bright-green"}]}"#;
        let prompt = parse(&mut sample).ok().unwrap();
        assert_eq!(&prompt[0].text[..], b"{\x02@\x01}");
        assert_eq!(prompt[0].foreground, 92);
        assert!(prompt[0].bold);
        let mut invalid = *br#"{"version":1,"prompt":[{"text":"\u001B"}]}"#;
        assert_eq!(parse(&mut invalid).err(), Some(-74));
    }
}
