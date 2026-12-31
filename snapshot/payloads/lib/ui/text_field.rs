//! Single-line text rendering with matching selection and pointer metrics.
use crate::{
    desktop::Result,
    dialog_paint::{self as paint, Paint},
    path_field::Field,
    ui_font,
};
pub(crate) fn draw(
    paint: &mut Paint<'_>,
    field: &Field,
    bounds: crate::desktop::PixelRect,
    focused: bool,
) -> Result<()> {
    paint.panel(bounds, paint::INSET);
    let width = bounds.width.saturating_sub(14);
    let bytes = &field.bytes;
    const PX: u32 = 15;
    let (skip, caret) = ui_font::path_caret(paint.font, PX, &bytes[..field.cursor.caret], width)?;
    let _ = field.pointer.refresh(paint.font, PX, bytes, skip, width);
    if focused {
        let (left, right) =
            ui_font::path_selection(paint.font, PX, bytes, skip, field.selection(), width)?;
        paint.fill(
            paint::rect(bounds.x + 7 + left, bounds.y + 4, right - left, 18),
            paint::BLUE,
        );
    }
    paint.chars_at(
        paint::rect(bounds.x + 7, bounds.y, width, bounds.height),
        crate::desktop::path_chars(bytes, false).skip(skip),
        paint::INK,
        PX as usize,
    )?;
    if focused && field.selection().is_empty() {
        paint.fill(
            paint::rect(bounds.x + 7 + caret, bounds.y + 4, 1, 18),
            paint::INK,
        );
    }
    Ok(())
}
