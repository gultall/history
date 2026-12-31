//! Top-level edits against the original JSONC token spans.
use super::{
    Buffer, Result, Settings, extend,
    jsonc::{Lexer, Token},
};
use core::ops::Range;

struct Member {
    name: Range<usize>,
    colon: Range<usize>,
    value: Range<usize>,
    comma: Option<Range<usize>>,
}

enum Location {
    Member(Member),
    Missing {
        at: usize,
        insert_comma: Option<usize>,
    },
}

fn locate(input: &[u8], key: &str) -> Result<Location> {
    // All callers supply a validated object. The lexer decodes escaped keys
    // on a scratch copy so that edits can retain the original spelling.
    let mut scratch = Buffer::new();
    extend(&mut scratch, input)?;
    let mut lexer = Lexer::new(&mut scratch);
    lexer.advance()?;
    lexer.advance()?;
    let mut previous_comma = None;
    let mut insert_comma = None;
    while let Token::String(name) = &lexer.token {
        let matches = lexer.equals(name.clone(), key.as_bytes());
        let name = lexer.span();
        lexer.advance()?;
        let colon = lexer.span();
        lexer.advance()?;
        let start = lexer.span().start;
        let mut depth = 0;
        let end = loop {
            match lexer.token {
                Token::Punctuation(b'{' | b'[') => depth += 1,
                Token::Punctuation(b'}' | b']') if depth != 0 => depth -= 1,
                Token::Punctuation(b',' | b'}') if depth == 0 => break lexer.span().start,
                Token::End => return Err(-22),
                _ => {}
            }
            let end = lexer.span().end;
            lexer.advance()?;
            if depth == 0 {
                break end;
            }
        };
        let comma = (lexer.token == Token::Punctuation(b',')).then(|| lexer.span());
        if matches {
            return Ok(Location::Member(Member {
                name,
                colon,
                value: start..end,
                comma: comma.or(previous_comma),
            }));
        }
        insert_comma = comma.is_none().then_some(end);
        if let Some(comma) = comma {
            previous_comma = Some(comma);
            lexer.advance()?;
        }
    }
    Ok(Location::Missing {
        at: lexer.span().start,
        insert_comma,
    })
}

pub(super) fn member<'a>(input: &'a [u8], key: &str) -> Result<Option<&'a [u8]>> {
    match locate(input, key)? {
        Location::Member(member) => Ok(Some(&input[member.value])),
        Location::Missing { .. } => Ok(None),
    }
}

pub(super) fn edit(input: &[u8], key: &str, value: Option<&[u8]>) -> Result<Buffer<u8>> {
    let (at, insert_comma) = match locate(input, key)? {
        Location::Member(Member {
            name,
            colon,
            value: range,
            comma,
        }) => {
            return match value {
                Some(value) => splice(input, &[range], value),
                None => {
                    let mut ranges = [name, colon, range, comma.unwrap_or(0..0)];
                    ranges.sort_unstable_by_key(|range| range.start);
                    splice(input, &ranges, b"")
                }
            };
        }
        Location::Missing { at, insert_comma } => (at, insert_comma),
    };
    let Some(value) = value else {
        return splice(input, &[], b"");
    };
    let mut output = Buffer::new();
    let line_start = input[..at]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |end| end + 1);
    let indent = &input[line_start..at];
    let own_line = line_start > 0 && indent.iter().all(|&byte| matches!(byte, b' ' | b'\t'));
    let insert_at = if own_line { line_start } else { at };
    if let Some(comma) = insert_comma {
        extend(&mut output, &input[..comma])?;
        extend(&mut output, b",")?;
        extend(&mut output, &input[comma..insert_at])?;
    } else {
        extend(&mut output, &input[..insert_at])?;
    }
    if own_line {
        extend(&mut output, indent)?;
    } else {
        extend(&mut output, b"\n")?;
    }
    extend(&mut output, b"  \"")?;
    // Key encoding is shared with object serialization, including escaping.
    let encoded = Settings::from_jsonc(b"{}")?.with_key(key, Some(b"null"))?;
    extend(
        &mut output,
        &encoded.as_bytes()[2..encoded.as_bytes().len() - 5],
    )?;
    extend(&mut output, value)?;
    extend(&mut output, b"\n")?;
    extend(&mut output, &input[insert_at..])?;
    Ok(output)
}

fn splice(input: &[u8], ranges: &[Range<usize>], replacement: &[u8]) -> Result<Buffer<u8>> {
    let mut output = Buffer::new();
    let mut cursor = 0;
    for range in ranges {
        extend(&mut output, &input[cursor..range.start])?;
        extend(&mut output, replacement)?;
        cursor = range.end;
    }
    extend(&mut output, &input[cursor..])?;
    Ok(output)
}

#[cfg(test)]
#[test]
fn edits_keep_comments_and_unrelated_spelling() {
    let original = br#"{
  // keyboard preferences
  "\u0066ont" /* key */: "/old",
  // leave this escaped string intact
  "bold_font": "/\u0062old",
}"#;
    let updated = edit(original, "font", Some(br#""/new""#)).unwrap();
    let at = original
        .windows(6)
        .position(|part| part == br#""/old""#)
        .unwrap();
    assert_eq!(&updated[..at], &original[..at]);
    assert_eq!(&updated[at..at + 6], br#""/new""#);
    assert_eq!(&updated[at + 6..], &original[at + 6..]);
    let restored = edit(&updated, "font", None).unwrap();
    let settings = Settings::from_jsonc(&restored).unwrap();
    assert_eq!(settings.string("font"), Ok(None));
    assert_eq!(settings.string("bold_font"), Ok(Some(&b"/bold"[..])));
    assert!(
        restored
            .windows(b"/* key */".len())
            .any(|part| part == b"/* key */")
    );
    for input in [
        b"{}" as &[u8],
        br#"{"a":1}"#,
        br#"{"a":1,"b":2}"#,
        br#"{"a":1,}"#,
    ] {
        let changed = edit(input, "next_tip", Some(b"5")).unwrap();
        assert_eq!(
            Settings::from_jsonc(&changed).unwrap().unsigned("next_tip"),
            Ok(Some(5))
        );
        let changed = edit(&changed, "next_tip", None).unwrap();
        assert_eq!(
            Settings::from_jsonc(&changed).unwrap().unsigned("next_tip"),
            Ok(None)
        );
    }
}
