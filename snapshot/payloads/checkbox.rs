use crate::desktop::PixelRect;

pub(crate) fn draw(x: usize, y: usize, checked: bool, mut fill: impl FnMut(PixelRect, u32)) {
    let mut square = |dx, dy, width, height, color| {
        fill(
            PixelRect {
                x: x + dx,
                y: y + dy,
                width,
                height,
            },
            color,
        );
    };
    square(0, 0, 14, 14, 0x00121720);
    square(0, 0, 13, 13, 0x00515d70);
    square(1, 1, 12, 12, 0x00121720);
    if checked {
        for (x, y) in [(3, 6), (4, 7), (5, 8), (6, 7), (7, 6), (8, 5), (9, 4)] {
            square(x, y, 1, 2, 0x00edf1f5);
        }
    }
}
