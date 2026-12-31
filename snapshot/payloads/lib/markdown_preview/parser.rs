//! Translation of the pinned MD4C callback ABI into graphical layout events.
use super::{Block, Builder, Layout, Span};
use crate::desktop::Result;
use core::sync::atomic::AtomicBool;

pub const SOURCE_LIMIT: usize = 16 * 1024 * 1024;

static BLOCKS: [Block; 16] = [
    Block::Document,
    Block::Quote,
    Block::Unordered,
    Block::Ordered,
    Block::Item,
    Block::Rule,
    Block::Heading,
    Block::Code,
    Block::Literal,
    Block::Paragraph,
    Block::Table,
    Block::TableHead,
    Block::TableBody,
    Block::TableRow,
    Block::TableCell,
    Block::TableCell,
];

static SPANS: [Span; 5] = [
    Span::Emphasis,
    Span::Strong,
    Span::Link,
    Span::ImageAlt,
    Span::Code,
];

type Callback = extern "C" fn(*mut core::ffi::c_void, u32, u32, u32, *const u8, u32) -> i32;

unsafe extern "C" {
    fn gultall_preview_parse(
        source: *const u8,
        len: u32,
        callback: Callback,
        data: *mut core::ffi::c_void,
    ) -> i32;
}

fn scalar(builder: &mut Builder<'_>, value: u32) -> Result<()> {
    let ch = char::from_u32(value)
        .filter(|&ch| ch != '\0')
        .unwrap_or('\u{fffd}');
    builder.text(ch.encode_utf8(&mut [0; 4]))
}

fn text_event(builder: &mut Builder<'_>, kind: u32, text: &str) -> Result<()> {
    match kind {
        1 => scalar(builder, 0),
        2 => builder.text("\n"),
        3 => builder.text(" "),
        4 if text.starts_with("&#") => {
            let digits = &text[2..text.len() - 1];
            let (digits, radix) = digits
                .strip_prefix(['x', 'X'])
                .map_or((digits, 10), |s| (s, 16));
            scalar(builder, u32::from_str_radix(digits, radix).unwrap_or(0))
        }
        _ => builder.text(text),
    }
}

extern "C" fn event(
    data: *mut core::ffi::c_void,
    op: u32,
    kind: u32,
    detail: u32,
    text: *const u8,
    len: u32,
) -> i32 {
    // SAFETY: layout registers an exclusive, live Builder for synchronous
    // callbacks. The adapter provides its readable text only for this call.
    let builder = unsafe { &mut *data.cast::<Builder<'_>>() };
    let result = builder.check().and_then(|()| match op {
        0 | 1 => builder.block(op == 0, *BLOCKS.get(kind as usize).ok_or(-5)?, detail),
        2 | 3 => builder.span(op == 2, *SPANS.get(kind as usize).ok_or(-5)?),
        4 => {
            let bytes = if len == 0 {
                &[]
            } else {
                // SAFETY: the nonempty text range belongs to the active callback.
                unsafe { core::slice::from_raw_parts(text, len as usize) }
            };
            text_event(builder, kind, core::str::from_utf8(bytes).map_err(|_| -84)?)
        }
        5 => {
            scalar(builder, kind)?;
            if detail != 0 {
                scalar(builder, detail)?;
            }
            Ok(())
        }
        6 => Ok(()),
        _ => Err(-5),
    });
    result.map_or_else(|error| error as i32, |()| 0)
}

pub fn layout(source: &[u8], columns: usize, canceled: &AtomicBool) -> Result<Layout> {
    if source.len() > SOURCE_LIMIT {
        return Err(-27);
    }
    let mut builder = Builder::new(columns, canceled);
    // SAFETY: MD4C reads only the counted source and synchronously invokes
    // event with the live Builder. Neither argument is retained.
    let code = unsafe {
        gultall_preview_parse(
            source.as_ptr(),
            source.len() as u32,
            event,
            (&mut builder as *mut Builder<'_>).cast(),
        )
    };
    if code != 0 {
        return Err(i64::from(code));
    }
    builder.finish()
}
