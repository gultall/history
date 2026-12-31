//! Native desktop launcher registrations shared by the shell and file actions.
use crate::{
    buffer::Buffer,
    desktop::{Handle, Result},
    fs,
};
use core::ops::Range;
use gultall_settings::jsonc::{Lexer, Token};
use gultall_syscall as p;

const MAX_DESCRIPTOR: usize = 64 * 1024;
const MAX_LABEL: usize = 128;
pub(super) const DIRECTORIES: [&[u8]; 2] = [b"/usr/launcher/", b"/usr/local/launcher/"];

/// Safe extension key for registration and per-user preference filenames.
pub(super) fn valid_type(value: &[u8]) -> bool {
    let Some((first, remaining)) = value.split_first() else {
        return false;
    };
    value.len() <= 64
        && first.is_ascii_alphanumeric()
        && value.last().is_some_and(u8::is_ascii_alphanumeric)
        && remaining
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

/// A bare MIME type and subtype using RFC 6838 restricted-name characters.
pub(super) fn valid_mime(value: &[u8]) -> bool {
    let mut parts = value.split(|byte| *byte == b'/');
    let mut name = || {
        parts.next().is_some_and(|part| {
            part.len() <= 127
                && part.first().is_some_and(u8::is_ascii_alphanumeric)
                && part
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(byte))
        })
    };
    name() && name() && parts.next().is_none()
}

trait Syntax {
    fn expect(&mut self, punctuation: u8) -> Result<()>;
    fn take_string(&mut self) -> Result<Range<usize>>;
}

impl Syntax for Lexer<'_> {
    fn expect(&mut self, punctuation: u8) -> Result<()> {
        if self.token != Token::Punctuation(punctuation) {
            return Err(-22);
        }
        self.advance()
    }

    fn take_string(&mut self) -> Result<Range<usize>> {
        let Token::String(range) = &self.token else {
            return Err(-22);
        };
        let range = range.clone();
        self.advance()?;
        Ok(range)
    }
}
pub(super) fn append<T>(buffer: &mut Buffer<T>, value: T) -> Result<()> {
    if buffer.len() == buffer.capacity() {
        buffer.reserve(buffer.capacity().saturating_mul(2).max(1))?;
    }
    buffer.push(value);
    Ok(())
}

pub(super) fn bytes(parts: &[&[u8]]) -> Result<Buffer<u8>> {
    let mut out = Buffer::new();
    out.reserve(parts.iter().map(|part| part.len()).sum())?;
    for &byte in parts.iter().flat_map(|part| part.iter()) {
        out.push(byte);
    }
    Ok(out)
}

fn comma(lexer: &mut Lexer<'_>, closing: u8) -> Result<()> {
    if lexer.token != Token::Punctuation(closing) {
        lexer.expect(b',')?;
    }
    Ok(())
}

fn list(lexer: &mut Lexer<'_>) -> Result<Buffer<Range<usize>>> {
    let mut list = Buffer::new();
    lexer.expect(b'[')?;
    while lexer.token != Token::Punctuation(b']') {
        let item = lexer.take_string()?;
        append(&mut list, item)?;
        comma(lexer, b']')?;
    }
    lexer.advance()?;
    Ok(list)
}

fn absolute(path: &[u8]) -> bool {
    path.strip_prefix(b"/").is_some_and(|path| {
        path.split(|&b| b == b'/')
            .all(|component| !matches!(component, b"" | b"." | b"..") && !component.contains(&0))
    })
}

pub(super) struct Descriptor {
    fields: Buffer<u8>,
    label: Range<usize>,
    executable: Option<Range<usize>>,
    icon: Option<Range<usize>>,
    arguments: Buffer<Range<usize>>,
    file_types: Buffer<Range<usize>>,
    mime_types: Buffer<Range<usize>>,
}

impl Descriptor {
    pub(super) fn parse(mut fields: Buffer<u8>) -> Result<Self> {
        let mut lexer = Lexer::new(&mut fields);
        lexer.advance()?;
        lexer.expect(b'{')?;
        let (mut label, mut executable, mut icon, mut arguments) = (None, None, None, None);
        let (mut file_types, mut mime_types) = (None, None);
        let mut screenshot = false;
        while lexer.token != Token::Punctuation(b'}') {
            let name = lexer.take_string()?;
            lexer.expect(b':')?;
            match &lexer.bytes[name] {
                b"name" if label.is_none() => label = Some(lexer.take_string()?),
                b"executable" if executable.is_none() => executable = Some(lexer.take_string()?),
                b"action" if !screenshot => {
                    let action = lexer.take_string()?;
                    if &lexer.bytes[action] != b"screenshot" {
                        return Err(-22);
                    }
                    screenshot = true;
                }
                b"icon" if icon.is_none() => icon = Some(lexer.take_string()?),
                b"arguments" if arguments.is_none() => arguments = Some(list(&mut lexer)?),
                b"file_types" if file_types.is_none() => file_types = Some(list(&mut lexer)?),
                b"mime_types" if mime_types.is_none() => mime_types = Some(list(&mut lexer)?),
                _ => return Err(-22),
            }
            comma(&mut lexer, b'}')?;
        }
        lexer.advance()?;
        if lexer.token != Token::End {
            return Err(-22);
        }
        let label = label.ok_or(-22)?;
        let arguments = arguments.unwrap_or_else(Buffer::new);
        let file_types = file_types.unwrap_or_else(Buffer::new);
        let mime_types = mime_types.unwrap_or_else(Buffer::new);
        let name = core::str::from_utf8(&fields[label.clone()]).map_err(|_| -22)?;
        if name.trim().is_empty()
            || name.chars().count() > MAX_LABEL
            || name.chars().any(char::is_control)
            || screenshot == executable.is_some()
            || screenshot
                && (!arguments.is_empty() || !file_types.is_empty() || !mime_types.is_empty())
            || file_types
                .iter()
                .any(|range| !valid_type(&fields[range.clone()]))
            || mime_types
                .iter()
                .any(|range| !valid_mime(&fields[range.clone()]))
            || executable
                .as_ref()
                .is_some_and(|path| !absolute(&fields[path.clone()]))
            || arguments
                .iter()
                .any(|range| fields[range.clone()].contains(&0))
        {
            return Err(-22);
        }
        Ok(Self {
            fields,
            label,
            executable,
            icon,
            arguments,
            file_types,
            mime_types,
        })
    }

    pub fn read(id: &[u8]) -> Result<Self> {
        let descriptor = Self::parse(read_blob(id, MAX_DESCRIPTOR)?)?;
        if descriptor.is_screenshot() && id != b"/usr/launcher/screenshot.jsonc" {
            return Err(-13);
        }
        Ok(descriptor)
    }

    pub fn label(&self) -> &[u8] {
        &self.fields[self.label.clone()]
    }

    pub fn executable(&self) -> Option<&[u8]> {
        self.executable
            .as_ref()
            .map(|path| &self.fields[path.clone()])
    }

    pub fn is_screenshot(&self) -> bool {
        self.executable.is_none()
    }

    /// Literal arguments after argv[0], in descriptor order.
    pub fn arguments(&self) -> impl Iterator<Item = &[u8]> {
        self.arguments
            .iter()
            .map(|range| &self.fields[range.clone()])
    }

    pub fn argv(&self) -> Result<Buffer<p::Arg>> {
        let mut args = Buffer::new();
        args.reserve(self.arguments.len() + 1)?;
        let program = self
            .executable()
            .ok_or(-22)?
            .rsplit(|&b| b == b'/')
            .next()
            .unwrap();
        for text in core::iter::once(program).chain(self.arguments()) {
            args.push(p::Arg {
                address: text.as_ptr() as u64,
                bytes: text.len() as u64,
            });
        }
        Ok(args)
    }

    #[allow(dead_code)] // The file chooser can use the application label alone.
    pub fn icon_path(&self) -> Option<&[u8]> {
        let path = &self.fields[self.icon.clone()?];
        absolute(path).then_some(path)
    }

    #[allow(dead_code)] // The desktop shell only consumes the menu fields.
    pub fn handles_files(&self) -> bool {
        !self.file_types.is_empty() || !self.mime_types.is_empty()
    }

    #[allow(dead_code)] // Only file association clients query MIME registration.
    pub fn handles_mime(&self, mime: &[u8]) -> bool {
        self.mime_types
            .iter()
            .any(|range| self.fields[range.clone()].eq_ignore_ascii_case(mime))
    }

    #[allow(dead_code)] // The desktop shell only consumes the menu fields.
    pub fn handles_type(&self, extension: &[u8]) -> bool {
        self.file_types
            .iter()
            .any(|range| self.fields[range.clone()].eq_ignore_ascii_case(extension))
    }
}

// Descriptor and artwork readers need READ. Do not require independent
// filesystem metadata rights merely to size an untrusted input.
pub(super) fn read_blob(path: &[u8], limit: usize) -> Result<Buffer<u8>> {
    let file = fs::open(path, p::FS_REGULAR, p::FS_READ, None)?;
    read_bounded(&file, limit)
}

pub(super) fn read_bounded(file: &Handle, limit: usize) -> Result<Buffer<u8>> {
    let mut buffer = Buffer::new();
    let mut stage = [0; 4096];
    loop {
        let requested = stage.len().min(limit + 1 - buffer.len());
        let count = fs::read(file, buffer.len(), &mut stage[..requested])?;
        if count == 0 {
            return Ok(buffer);
        }
        let end = buffer.len() + count;
        if end > limit {
            return Err(-27);
        }
        if end > buffer.capacity() {
            buffer.reserve(end.max(buffer.capacity().saturating_mul(2)).min(limit))?;
        }
        for &b in &stage[..count] {
            buffer.push(b);
        }
    }
}

pub(super) fn valid_id(id: &[u8]) -> bool {
    DIRECTORIES.iter().any(|prefix| {
        id.strip_prefix(*prefix).is_some_and(|name| {
            name.ends_with(b".jsonc")
                && !name.contains(&b'/')
                && core::str::from_utf8(name).is_ok_and(|name| !name.chars().any(char::is_control))
        })
    })
}
