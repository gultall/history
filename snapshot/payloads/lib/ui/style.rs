//! Drawing primitives for the shared dialogs' blue and charcoal controls.
use crate::{
    Result,
    desktop::PixelRect,
    dialog_paint::{INK, Paint, rect},
};

pub(super) const BACK: u32 = 0x172333;
pub(super) const WELL: u32 = 0x101a28;
pub(super) const STEEL: u32 = 0x536980;

fn mix(top: u32, bottom: u32, i: usize, height: usize) -> u32 {
    let span = height.saturating_sub(1).max(1);
    let channel = |shift| {
        let a = ((top >> shift) & 255u32) as usize;
        let b = ((bottom >> shift) & 255u32) as usize;
        (((a * (span - i) + b * i) / span) as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}

pub(super) fn gradient(paint: &mut Paint<'_>, r: PixelRect, top: u32, bottom: u32, round: bool) {
    for y in 0..r.height {
        let inset = if round {
            match y.min(r.height - y - 1) {
                0 => 3,
                1 => 1,
                _ => 0,
            }
        } else {
            0
        };
        paint.fill(
            rect(r.x + inset, r.y + y, r.width.saturating_sub(2 * inset), 1),
            mix(top, bottom, y, r.height),
        );
    }
}

pub(super) fn inset(r: PixelRect, n: usize) -> PixelRect {
    rect(
        r.x + n,
        r.y + n,
        r.width.saturating_sub(2 * n),
        r.height.saturating_sub(2 * n),
    )
}

pub(super) fn centered(paint: &mut Paint<'_>, r: PixelRect, text: &str, color: u32) -> Result<()> {
    centered_at(paint, r, text, color, 15)
}

fn centered_at(
    paint: &mut Paint<'_>,
    r: PixelRect,
    text: &str,
    color: u32,
    pixels: usize,
) -> Result<()> {
    if r.width < 8 || r.height < 8 {
        return Ok(());
    }
    let px = pixels.min(r.height - 2);
    let width = text.chars().try_fold(0_i64, |acc, ch| {
        Ok::<_, i64>(acc + i64::from(paint.font.advance(px as u32, ch)?))
    })?;
    let pad = r.width.saturating_sub(width.max(0).div_euclid(64) as usize) / 2;
    paint.chars_at(
        rect(r.x + pad, r.y, r.width - pad, r.height),
        text.chars(),
        color,
        px,
    )
}

pub(super) fn button(
    paint: &mut Paint<'_>,
    r: PixelRect,
    label: &str,
    primary: bool,
    focus: bool,
    enabled: bool,
) -> Result<()> {
    paint.action(r, label, primary, focus, enabled)
}

pub(super) fn folder(paint: &mut Paint<'_>, x: usize, y: usize) {
    paint.fill(rect(x + 1, y + 2, 8, 4), 0xf4c273);
    paint.fill(rect(x, y + 5, 18, 11), 0xc38a30);
    gradient(paint, rect(x + 1, y + 6, 16, 9), 0xffd786, 0xe4a53e, false);
}

pub const COMPUTER_ICON_WIDTH: usize = 18;

/// Draw the stock Computer icon using the caller's clipped rectangle fill.
pub fn computer(x: usize, y: usize, mut fill: impl FnMut(usize, usize, usize, usize, u32)) {
    fill(x, y + 2, COMPUTER_ICON_WIDTH, 12, 0xa8c5e1);
    for row in 0..9 {
        fill(x + 1, y + 3 + row, 16, 1, mix(0x5bc3f4, 0x165188, row, 9));
    }
    fill(x + 7, y + 14, 4, 2, STEEL);
    fill(x + 4, y + 16, 10, 1, 0xa8c5e1);
}

pub(super) fn document(paint: &mut Paint<'_>, x: usize, y: usize) {
    paint.fill(rect(x + 3, y + 2, 12, 15), 0xdce9f8);
    paint.fill(rect(x + 11, y + 2, 4, 4), 0x7e9ab7);
    for dy in [8, 11, 14] {
        paint.fill(rect(x + 5, y + dy, 8, 1), 0x708aa7);
    }
}

/// Paint a stock, shaded message symbol. Coordinates are relative to its
/// native 36-pixel tile, which the containing paint surface can clip.
pub(super) fn message_icon(
    paint: &mut Paint<'_>,
    x: usize,
    y: usize,
    icon: super::Icon,
) -> Result<()> {
    use super::Icon;
    let (first, last) = match icon {
        Icon::Information | Icon::Question => (0x5bc8fb, 0x0954b2),
        Icon::Error => (0xff7377, 0xa51c2e),
        Icon::Warning => (0xffedaa, 0xd89323),
    };
    for dy in 0_i32..36 {
        for dx in 0_i32..36 {
            let (u, v) = (dx * 2 - 35, dy * 2 - 35);
            let distance = u * u + v * v;
            let inside = if matches!(icon, Icon::Warning) {
                (2..=32).contains(&dy) && (dx - 17).abs() <= (dy + 2) / 2
            } else {
                distance <= 35 * 35
            };
            if inside {
                let color = if matches!(icon, Icon::Warning) && dy >= 31 {
                    0xae7818
                } else if distance > 31 * 31 && !matches!(icon, Icon::Warning) {
                    0xb8d8f3
                } else {
                    mix(first, last, dy as usize, 36)
                };
                paint.fill(rect(x + dx as usize, y + dy as usize, 1, 1), color);
            }
        }
    }
    if matches!(icon, Icon::Error) {
        for i in 0..14 {
            paint.fill(rect(x + 11 + i, y + 11 + i, 2, 2), INK);
            paint.fill(rect(x + 24 - i, y + 11 + i, 2, 2), INK);
        }
        return Ok(());
    }
    if matches!(icon, Icon::Warning) {
        paint.fill(rect(x + 16, y + 13, 3, 10), 0x473114);
        paint.fill(rect(x + 16, y + 26, 3, 3), 0x473114);
        return Ok(());
    }
    let symbol = if matches!(icon, Icon::Information) {
        "i"
    } else {
        "?"
    };
    centered_at(paint, rect(x, y + 1, 36, 32), symbol, INK, 25)
}

#[cfg(not(ui_client))]
pub(super) fn field(
    paint: &mut Paint<'_>,
    field: PixelRect,
    input: &crate::path_field::Field,
    pointer: &crate::path_field::Pointer,
    focused: bool,
) -> Result<()> {
    use crate::{desktop::path_chars, dialog_paint::BLUE, ui_font};
    let width = field.width.saturating_sub(10);
    let (skip, caret) = if focused {
        ui_font::path_caret(paint.font, 15, &input.bytes[..input.cursor.caret], width)?
    } else {
        (0, 0)
    };
    let _ = pointer.refresh(paint.font, 15, &input.bytes, skip, width);
    if focused {
        let (start, end) =
            ui_font::path_selection(paint.font, 15, &input.bytes, skip, input.selection(), width)?;
        paint.fill(
            rect(
                field.x + 5 + start,
                field.y + 2,
                end - start,
                field.height.saturating_sub(4),
            ),
            BLUE,
        );
    }
    paint.chars(
        rect(field.x + 5, field.y, width, field.height),
        path_chars(&input.bytes, false).skip(skip),
        INK,
    )?;
    if focused && input.selection().is_empty() {
        paint.fill(
            rect(
                field.x + 5 + caret,
                field.y + 5,
                1,
                field.height.saturating_sub(10),
            ),
            INK,
        );
    }
    Ok(())
}
