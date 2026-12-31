//! Adapted from rust-cowsay 0.1.0, Copyright (c) 2016 Matthew Smith.
//! SPDX-License-Identifier: MIT
#![cfg_attr(not(test), no_std)]

type Result<T> = core::result::Result<T, i32>;
const BAD_COWFILE: i32 = -74;
const BAD_MESSAGE: i32 = -22;
const WRITE_FAILED: i32 = -5;

fn identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn template(source: &[u8]) -> Result<&[u8]> {
    let mut lines = source.split_inclusive(|&byte| byte == b'\n');
    let mut remaining = source;
    let delimiter = loop {
        let line = lines.next().ok_or(BAD_COWFILE)?;
        remaining = &remaining[line.len()..];
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let delimiter = line
            .strip_prefix(b"$the_cow")
            .and_then(|rest| rest.trim_ascii_start().strip_prefix(b"="))
            .and_then(|rest| rest.trim_ascii_start().strip_prefix(b"<<"))
            .ok_or(BAD_COWFILE)?
            .trim_ascii();
        let delimiter = delimiter
            .strip_suffix(b";")
            .unwrap_or(delimiter)
            .trim_ascii_end();
        let delimiter = delimiter
            .strip_prefix(b"\"")
            .and_then(|quoted| quoted.strip_suffix(b"\""))
            .unwrap_or(delimiter);
        if delimiter.is_empty() || !delimiter.iter().copied().all(identifier) {
            return Err(BAD_COWFILE);
        }
        break delimiter;
    };

    let mut length = 0;
    for line in lines.by_ref() {
        let content = line.strip_suffix(b"\n").unwrap_or(line);
        if content.strip_suffix(b"\r").unwrap_or(content) == delimiter {
            if length == 0
                || lines.any(|line| {
                    let line = line.trim_ascii();
                    !line.is_empty() && !line.starts_with(b"#")
                })
            {
                return Err(BAD_COWFILE);
            }
            return Ok(&remaining[..length]);
        }
        length += line.len();
    }
    Err(BAD_COWFILE)
}

fn animal(
    mut source: &[u8],
    eyes: &[u8],
    tongue: &[u8],
    write: &mut impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    while let Some((&byte, rest)) = source.split_first() {
        match byte {
            b'$' => {
                let braced = rest.starts_with(b"{");
                let name = if braced { &rest[1..] } else { rest };
                let end = name.iter().take_while(|&&byte| identifier(byte)).count();
                let value: &[u8] = match &name[..end] {
                    b"eyes" => eyes,
                    b"tongue" => tongue,
                    b"thoughts" => b"\\",
                    _ => return Err(BAD_COWFILE),
                };
                source = &name[end..];
                if braced {
                    source = source.strip_prefix(b"}").ok_or(BAD_COWFILE)?;
                }
                write(value)?;
            }
            b'\\' => {
                let (&escaped, tail) = rest.split_first().ok_or(BAD_COWFILE)?;
                if !matches!(escaped, b'\\' | b'@' | b'$' | b'"') {
                    return Err(BAD_COWFILE);
                }
                write(&rest[..1])?;
                source = tail;
            }
            b'\r' if rest.starts_with(b"\n") => source = rest,
            b'\n' | b' '..=b'~' => {
                let end = source
                    .iter()
                    .position(|&byte| {
                        !matches!(byte, b'\n' | b' '..=b'~') || matches!(byte, b'$' | b'\\')
                    })
                    .unwrap_or(source.len());
                write(&source[..end])?;
                source = &source[end..];
            }
            _ => return Err(BAD_COWFILE),
        }
    }
    Ok(())
}

fn message_lines(message: &[u8], width: usize) -> impl Iterator<Item = &[u8]> {
    message
        .strip_suffix(b"\n")
        .unwrap_or(message)
        .split(|&byte| byte == b'\n')
        .flat_map(move |line| {
            let mut remaining = Some(line.strip_suffix(b"\r").unwrap_or(line));
            core::iter::from_fn(move || {
                let line = remaining.take()?;
                if width == 0 || line.len() <= width {
                    return Some(line);
                }
                let end = line[..=width]
                    .iter()
                    .rposition(|&byte| byte == b' ')
                    .filter(|&end| end > 0)
                    .unwrap_or(width);
                let tail = line[end..].trim_ascii_start();
                if !tail.is_empty() {
                    remaining = Some(tail);
                }
                Some(line[..end].trim_ascii_end())
            })
        })
}

fn repeat(byte: u8, mut count: usize, write: &mut impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let block = [byte; 64];
    while count > 0 {
        let length = count.min(block.len());
        write(&block[..length])?;
        count -= length;
    }
    Ok(())
}

fn make_bubble(
    message: &[u8],
    width: usize,
    write: &mut impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let (count, longest) = message_lines(message, width).fold((0, 0), |(count, longest), line| {
        (count + 1, longest.max(line.len()))
    });
    write(b" ")?;
    repeat(b'_', longest + 2, write)?;
    write(b"\n")?;
    for (index, line) in message_lines(message, width).enumerate() {
        let (left, right): (&[u8], &[u8]) = match (index, count) {
            (_, 1) => (b"< ", b" >\n"),
            (0, _) => (b"/ ", b" \\\n"),
            (index, count) if index + 1 == count => (b"\\ ", b" /\n"),
            _ => (b"| ", b" |\n"),
        };
        write(left)?;
        write(line)?;
        repeat(b' ', longest - line.len(), write)?;
        write(right)?;
    }
    write(b" ")?;
    repeat(b'-', longest + 2, write)?;
    write(b"\n")
}

fn render(
    source: &[u8],
    message: &[u8],
    width: usize,
    eyes: &[u8],
    tongue: &[u8],
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    if message.iter().enumerate().any(|(index, &byte)| {
        !matches!(byte, b'\n' | b' '..=b'~')
            && !(byte == b'\r' && message.get(index + 1) == Some(&b'\n'))
    }) {
        return Err(BAD_MESSAGE);
    }
    let source = template(source)?;
    animal(source, eyes, tongue, &mut |_| Ok(()))?;
    make_bubble(message, width, &mut write)?;
    animal(source, eyes, tongue, &mut write)
}

#[cfg(not(test))]
unsafe extern "C" {
    fn cowsay_write(bytes: *const u8, length: usize) -> bool;
}

/// Render through the native command's output stream without retaining input.
///
/// # Safety
/// The command owns each nonempty input slice and both NUL-terminated face
/// strings. They remain readable and immutable throughout the call.
#[cfg(not(test))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cowsay_render(
    source: *const u8,
    source_length: usize,
    message: *const u8,
    message_length: usize,
    width: usize,
    eyes: *const core::ffi::c_char,
    tongue: *const core::ffi::c_char,
) -> i32 {
    let bytes = |address, length| {
        if length == 0 {
            &[]
        } else {
            // SAFETY: forwarded from the caller for each input slice.
            unsafe { core::slice::from_raw_parts(address, length) }
        }
    };
    // SAFETY: the caller borrows both live, immutable native option strings.
    let (eyes, tongue) = unsafe {
        (
            core::ffi::CStr::from_ptr(eyes).to_bytes(),
            core::ffi::CStr::from_ptr(tongue).to_bytes(),
        )
    };
    render(
        bytes(source, source_length),
        bytes(message, message_length),
        width,
        eyes,
        tongue,
        |bytes| {
            // SAFETY: the sink consumes exactly these live bytes synchronously.
            if unsafe { cowsay_write(bytes.as_ptr(), bytes.len()) } {
                Ok(())
            } else {
                Err(WRITE_FAILED)
            }
        },
    )
    .map_or_else(|error| error, |()| 0)
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    gultall_syscall::exit_status(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COW: &[u8] = b"# description\r\n$the_cow = <<\"ART\";\r\n$thoughts ($eyes) $tongue \\\\ \\$ \\@\r\nART\r\n";

    #[test]
    fn wraps_long_words_and_uses_multiline_borders() {
        let mut result = Vec::new();
        render(COW, b"longword\nx", 4, b"^^", b" U", |bytes| {
            result.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            result,
            b" ______\n/ long \\\n| word |\n\\ x    /\n ------\n\\ (^^)  U \\ $ @\n"
        );
    }

    #[test]
    fn malformed_templates_and_messages_produce_no_output() {
        for source in [
            &b"$the_cow = <<EOC;\nhello\n"[..],
            b"$the_cow = <<EOC;\n$other_eye\nEOC\n",
            b"$the_cow = <<EOC;\nhello\nEOC\nexit 1;\n",
            b"system('other');\n$the_cow = <<EOC;\nhello\nEOC\n",
        ] {
            assert_eq!(
                render(source, b"hi", 0, b"oo", b"  ", |_| panic!()),
                Err(BAD_COWFILE)
            );
        }
        assert_eq!(
            render(COW, b"\x1b[2J", 0, b"oo", b"  ", |_| panic!()),
            Err(BAD_MESSAGE)
        );
    }

    #[test]
    fn stops_on_output_error() {
        assert_eq!(
            render(COW, b"text", 40, b"oo", b"  ", |_| Err(WRITE_FAILED)),
            Err(WRITE_FAILED)
        );
    }
}
