//! Draw the selection rectangle over the freshly rendered file pane.
use crate::file_ui::PixelRect;

const BORDER: u32 = 0x68b0ff;

pub(super) fn draw(pixels: &mut [u32], (stride, height): (usize, usize), r: PixelRect) {
    let width = r.width.min(stride.saturating_sub(r.x));
    let rows = r.height.min(height.saturating_sub(r.y));
    if width == 0 {
        return;
    }
    for y in 0..rows {
        let start = (r.y + y) * stride + r.x;
        let row = &mut pixels[start..start + width];
        if y == 0 || y + 1 == rows || width <= 2 {
            row.fill(BORDER);
            continue;
        }
        row[0] = BORDER;
        row[width - 1] = BORDER;
        for pixel in &mut row[1..width - 1] {
            // Blend the border color at 25% opacity into the RGB surface.
            let channel = |shift: u32| {
                let back = (*pixel >> shift) & 255;
                let front = (BORDER >> shift) & 255;
                ((3 * back + front + 2) / 4) << shift
            };
            *pixel = channel(16) | channel(8) | channel(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_ui::rect;

    #[test]
    fn selection_preserves_content_and_stays_inside_bounds() {
        let mut pixels = [0; 20];
        pixels[12] = 0x404040;
        draw(&mut pixels, (5, 4), rect(1, 1, 3, 3));
        assert_eq!(&pixels[5..10], &[0, BORDER, BORDER, BORDER, 0]);
        assert_eq!(&pixels[10..15], &[0, BORDER, 0x4a5c70, BORDER, 0]);
        assert_eq!(&pixels[15..20], &[0, BORDER, BORDER, BORDER, 0]);
    }

    #[test]
    fn thin_selection_at_right_edge_is_only_a_border() {
        let mut pixels = [0; 6];
        draw(&mut pixels, (2, 3), rect(1, 0, 1, 3));
        assert_eq!(pixels, [0, BORDER, 0, BORDER, 0, BORDER]);
    }
}
