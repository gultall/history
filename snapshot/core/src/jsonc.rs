//! In-place JSONC tokenizer shared by the settings tree and init schema.
use core::ops::Range;

type Result<T> = core::result::Result<T, i64>;

#[derive(PartialEq, Eq)]
pub enum Token {
    Punctuation(u8),
    String(Range<usize>),
    Number(Range<usize>),
    Boolean(bool),
    Null,
    End,
}

/// Private, mutable backing for an in-place JSONC decode. The lexer
/// calls these methods only for in-bounds ranges, and reads can cross
/// the implementation's storage boundaries.
pub trait Text {
    fn len(&self) -> usize;
    fn read(&mut self, at: usize, bytes: &mut [u8]);
    fn replace(&mut self, at: usize, bytes: &[u8]);

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Text for [u8] {
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }

    fn read(&mut self, at: usize, bytes: &mut [u8]) {
        bytes.copy_from_slice(&self[at..at + bytes.len()]);
    }

    fn replace(&mut self, at: usize, bytes: &[u8]) {
        self[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

pub struct Lexer<'a, B: Text + ?Sized = [u8]> {
    pub bytes: &'a mut B,
    at: usize,
    start: usize,
    comments: bool,
    pub token: Token,
}

const INVALID: i64 = -22;

impl<'a> Lexer<'a> {
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self::with_comments(bytes, true)
    }

    /// Select strict JSON or JSONC and report original token offsets even
    /// though the string decoder compacts its working copy in place.
    pub fn with_comments(bytes: &'a mut [u8], comments: bool) -> Self {
        Self::with_backing(bytes, comments)
    }
}

impl<'a, B: Text + ?Sized> Lexer<'a, B> {
    pub fn with_backing(bytes: &'a mut B, comments: bool) -> Self {
        Self {
            bytes,
            at: 0,
            start: 0,
            comments,
            token: Token::End,
        }
    }

    pub fn span(&self) -> Range<usize> {
        self.start..self.at
    }

    pub fn get(&mut self, at: usize) -> Option<u8> {
        if at >= self.bytes.len() {
            return None;
        }
        let mut byte = [0];
        self.bytes.read(at, &mut byte);
        Some(byte[0])
    }

    pub fn equals(&mut self, range: Range<usize>, bytes: &[u8]) -> bool {
        range.len() == bytes.len()
            && range
                .zip(bytes)
                .all(|(at, &byte)| self.get(at) == Some(byte))
    }

    fn peek(&mut self) -> Option<u8> {
        self.get(self.at)
    }

    fn byte(&mut self) -> Result<u8> {
        let byte = self.peek().ok_or(INVALID)?;
        self.at += 1;
        Ok(byte)
    }

    fn prefix(&mut self, prefix: &[u8]) -> bool {
        if self.equals(self.at..self.at + prefix.len(), prefix) {
            self.at += prefix.len();
            true
        } else {
            false
        }
    }

    fn hex(&mut self) -> Result<u32> {
        let mut value = 0;
        for _ in 0..4 {
            value = value * 16 + char::from(self.byte()?).to_digit(16).ok_or(INVALID)?;
        }
        Ok(value)
    }

    fn escape(&mut self) -> Result<char> {
        Ok(match self.byte()? {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\x08',
            b'f' => '\x0c',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let mut scalar = self.hex()?;
                if (0xd800..=0xdbff).contains(&scalar) {
                    if !self.prefix(b"\\u") {
                        return Err(INVALID);
                    }
                    let low = self.hex()?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return Err(INVALID);
                    }
                    scalar = 0x10000 + ((scalar - 0xd800) << 10) + low - 0xdc00;
                }
                char::from_u32(scalar).ok_or(INVALID)?
            }
            _ => return Err(INVALID),
        })
    }

    fn string(&mut self) -> Result<Range<usize>> {
        let start = self.at;
        let mut output = start;
        loop {
            let first = self.byte()?;
            match first {
                b'"' => return Ok(start..output),
                b'\\' => {
                    let mut code = [0; 4];
                    let decoded = self.escape()?.encode_utf8(&mut code).as_bytes();
                    self.bytes.replace(output, decoded);
                    output += decoded.len();
                }
                0..=31 => return Err(INVALID),
                _ => {
                    let width = match first {
                        32..=127 => 1,
                        0xc2..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf4 => 4,
                        _ => return Err(INVALID),
                    };
                    let source = self.at - 1;
                    let end = source + width;
                    if end > self.bytes.len() {
                        return Err(INVALID);
                    }
                    let mut encoded = [0; 4];
                    let bytes = &mut encoded[..width];
                    if width > 1 || source != output {
                        self.bytes.read(source, bytes);
                        if width > 1 {
                            core::str::from_utf8(bytes).map_err(|_| INVALID)?;
                        }
                        if source != output {
                            self.bytes.replace(output, bytes);
                        }
                    }
                    self.at = end;
                    output += width;
                }
            }
        }
    }

    pub fn advance(&mut self) -> Result<()> {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                self.at += 1;
            }
            if self.comments && self.prefix(b"//") {
                while !matches!(self.peek(), Some(b'\n') | None) {
                    self.at += 1;
                }
            } else if self.comments && self.prefix(b"/*") {
                while !self.prefix(b"*/") {
                    self.byte()?;
                }
            } else {
                break;
            }
        }
        self.start = self.at;
        self.token = if self.peek().is_none() {
            Token::End
        } else {
            match self.byte()? {
                p @ (b'{' | b'}' | b'[' | b']' | b':' | b',') => Token::Punctuation(p),
                b'"' => Token::String(self.string()?),
                b't' if self.prefix(b"rue") => Token::Boolean(true),
                b'f' if self.prefix(b"alse") => Token::Boolean(false),
                b'n' if self.prefix(b"ull") => Token::Null,
                b'-' | b'0'..=b'9' => Token::Number(self.number()?),
                _ => return Err(INVALID),
            }
        };
        Ok(())
    }

    fn digits(&mut self) -> Result<()> {
        let start = self.at;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.at += 1;
        }
        if self.at == start {
            Err(INVALID)
        } else {
            Ok(())
        }
    }

    fn number(&mut self) -> Result<Range<usize>> {
        self.at -= 1;
        let start = self.at;
        self.prefix(b"-");
        if !self.prefix(b"0") {
            self.digits()?;
        }
        if self.prefix(b".") {
            self.digits()?;
        }
        if self.prefix(b"e") || self.prefix(b"E") {
            if !self.prefix(b"+") {
                self.prefix(b"-");
            }
            self.digits()?;
        }
        Ok(start..self.at)
    }
}

/// Convert a lexer number to the schema's unsigned decimal integer type.
pub fn unsigned(bytes: &[u8]) -> Option<u64> {
    if bytes.iter().all(u8::is_ascii_digit) {
        core::str::from_utf8(bytes).ok()?.parse().ok()
    } else {
        None
    }
}
