//! Readers for versioned /sys JSON documents.
use crate::{
    desktop::{Handle, Result},
    fs,
    jsonc::{Lexer, Token, unsigned},
};
use core::fmt::{self, Write};
use gultall_syscall as p;

#[derive(Clone, Copy)]
pub(super) struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> Text<N> {
    pub const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let text = core::str::from_utf8(bytes).ok()?;
        let mut result = Self::new();
        for ch in text.chars() {
            result
                .write_char(if ch.is_control() { '?' } else { ch })
                .ok()?;
        }
        Some(result)
    }
}
impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

pub(super) enum Value<'a> {
    Number(u64),
    Text(&'a [u8]),
    Boolean(bool),
    Other,
}
impl Value<'_> {
    pub fn number(&self) -> Option<u64> {
        match *self {
            Self::Number(n) => Some(n),
            _ => None,
        }
    }
    pub fn text<const N: usize>(&self) -> Option<Text<N>> {
        match self {
            Self::Text(s) => Text::from_bytes(s),
            _ => None,
        }
    }
}

/// Consume a report object. Unknown structured fields may be skipped so a
/// compatible report can grow. All counters retain exact u64 precision.
pub(super) fn fields(
    bytes: &mut [u8],
    mut visit: impl FnMut(&[u8], Value<'_>) -> Result<()>,
) -> Result<()> {
    let mut lexer = Lexer::with_comments(bytes, false);
    lexer.advance()?;
    if lexer.token != Token::Punctuation(b'{') {
        return Err(-22);
    }
    lexer.advance()?;
    if lexer.token != Token::Punctuation(b'}') {
        loop {
            let Token::String(key) = &lexer.token else {
                return Err(-22);
            };
            let key = key.clone();
            lexer.advance()?;
            if lexer.token != Token::Punctuation(b':') {
                return Err(-22);
            }
            lexer.advance()?;
            let value = match &lexer.token {
                Token::Number(at) => Value::Number(unsigned(&lexer.bytes[at.clone()]).ok_or(-22)?),
                Token::String(at) => Value::Text(&lexer.bytes[at.clone()]),
                Token::Null => Value::Other,
                Token::Boolean(value) => Value::Boolean(*value),
                Token::Punctuation(b'[' | b'{') => {
                    let mut depth = 1usize;
                    while depth != 0 {
                        lexer.advance()?;
                        match lexer.token {
                            Token::Punctuation(b'[' | b'{') => depth += 1,
                            Token::Punctuation(b']' | b'}') => depth -= 1,
                            Token::End => return Err(-22),
                            _ => {}
                        }
                    }
                    Value::Other
                }
                _ => return Err(-22),
            };
            visit(&lexer.bytes[key], value)?;
            lexer.advance()?;
            match lexer.token {
                Token::Punctuation(b'}') => break,
                Token::Punctuation(b',') => lexer.advance()?,
                _ => return Err(-22),
            }
        }
    }
    lexer.advance()?;
    if lexer.token != Token::End {
        return Err(-22);
    }
    Ok(())
}

pub(super) struct Report {
    file: Handle,
    pending: [u8; 512],
    start: usize,
    end: usize,
    first: bool,
    finished: bool,
}
impl Report {
    #[allow(dead_code)]
    pub fn processes() -> Result<Self> {
        Self::array(b"/sys/processes", b"{\"version\":2,\"processes\":[")
    }

    pub fn array(path: &[u8], expected_header: &[u8]) -> Result<Self> {
        let mut report = Self {
            file: fs::open(path, 0, p::FS_READ, None)?,
            pending: [0; 512],
            start: 0,
            end: 0,
            first: true,
            finished: false,
        };
        let mut header = [0; 64];
        let len = report.line(&mut header)?.ok_or(-5)?;
        if &header[..len] != expected_header {
            return Err(-95);
        }
        Ok(report)
    }

    // The kernel emits each array element on its own line. Keep a single
    // record buffered and commit the scan only after the closing JSON delimiters.
    pub fn next(&mut self, output: &mut [u8]) -> Result<Option<usize>> {
        if self.finished {
            return Ok(None);
        }
        let len = self.line(output)?.ok_or(-5)?;
        if &output[..len] == b"]}" {
            if self.line(output)?.is_some() {
                return Err(-22);
            }
            self.finished = true;
            return Ok(None);
        }
        let start = usize::from(!self.first);
        if output.get(start) != Some(&b'{') || (start != 0 && output[0] != b',') {
            return Err(-22);
        }
        self.first = false;
        output.copy_within(start..len, 0);
        Ok(Some(len - start))
    }

    fn line(&mut self, output: &mut [u8]) -> Result<Option<usize>> {
        let mut used = 0;
        loop {
            if self.start == self.end {
                self.end = fs::read(&self.file, 0, &mut self.pending)?;
                self.start = 0;
                if self.end == 0 {
                    return if used == 0 { Ok(None) } else { Err(-5) };
                }
            }
            let remaining = &self.pending[self.start..self.end];
            let newline = remaining.iter().position(|&c| c == b'\n');
            let copied = newline.unwrap_or(remaining.len());
            output
                .get_mut(used..used + copied)
                .ok_or(-75)?
                .copy_from_slice(&remaining[..copied]);
            used += copied;
            self.start += copied;
            if newline.is_some() {
                self.start += 1;
                return Ok(Some(used));
            }
        }
    }
}

pub(super) fn read(path: &[u8], visit: impl FnMut(&[u8], Value<'_>) -> Result<()>) -> Result<()> {
    read_version(path, 2, visit)
}

pub(super) fn read_version(
    path: &[u8],
    expected: u64,
    mut visit: impl FnMut(&[u8], Value<'_>) -> Result<()>,
) -> Result<()> {
    let file = fs::open(path, 0, p::FS_READ, None)?;
    // Sized for the logical CPU inventory in the summary and short disk records.
    let mut bytes = [0; 1536];
    let mut len = 0;
    loop {
        let count = if len == bytes.len() {
            fs::read(&file, 0, &mut [0])?
        } else {
            fs::read(&file, 0, &mut bytes[len..])?
        };
        if count == 0 {
            break;
        }
        if len == bytes.len() {
            return Err(-75);
        }
        len += count;
    }
    let mut version = None;
    fields(&mut bytes[..len], |key, value| {
        if key == b"version" {
            version = value.number();
            Ok(())
        } else {
            visit(key, value)
        }
    })?;
    (version == Some(expected)).then_some(()).ok_or(-95)
}

pub(super) fn bytes(out: &mut impl Write, value: u64) -> fmt::Result {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let scale = usize::try_from(value.checked_ilog2().unwrap_or(0) / 10).unwrap_or(0);
    if scale == 0 {
        return write!(out, "{value} B");
    }
    let div = 1u128 << (10 * scale);
    let tenths = u128::from(value) * 10 / div;
    write!(out, "{}.{} {}", tenths / 10, tenths % 10, UNITS[scale])
}

pub(super) fn duration(out: &mut impl Write, ns: u64) -> fmt::Result {
    let seconds = ns / 1_000_000_000;
    let hours = seconds / 3600;
    if hours >= 24 {
        write!(out, "{}d ", hours / 24)?;
    }
    write!(
        out,
        "{}h {:02}m {:02}s",
        hours % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}
