//! Shared 14 by 14 command artwork. The destination clips and translates
//! rectangles so the same symbols work on a client surface and shell canvas.
/// Custom artwork uses row-major RGBA8. Alpha below 128 is transparent,
/// matching the binary mask used for disabled artwork.
pub const ART_BYTES: usize = 14 * 14 * 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuIcon<'a> {
    Generic,
    Cut,
    Copy,
    Paste,
    Folder,
    New,
    Save,
    Trash,
    Exit,
    Information,
    Settings,
    Undo,
    Custom(&'a [u8; ART_BYTES]),
}

impl MenuIcon<'_> {
    // Stable IDs shared by hosted C forms and tray messages.
    const STANDARD: [Self; 12] = [
        Self::Generic,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Folder,
        Self::New,
        Self::Save,
        Self::Trash,
        Self::Exit,
        Self::Information,
        Self::Settings,
        Self::Undo,
    ];
    pub fn standard(id: u8) -> Option<Self> {
        Self::STANDARD.get(id as usize).copied()
    }

    pub fn standard_id(self) -> Option<u8> {
        Self::STANDARD
            .iter()
            .position(|&icon| icon == self)
            .map(|id| id as u8)
    }
}

pub fn draw(
    icon: MenuIcon<'_>,
    enabled: bool,
    mut fill: impl FnMut(usize, usize, usize, usize, u32),
) {
    let mut r = |x, y, w, h, color| fill(x, y, w, h, if enabled { color } else { 0x8493a5 });
    let paper = 0xe3edf7;
    let blue = 0x70baff;
    let dark = 0x224061;
    let gold = 0xf1bf66;
    match icon {
        MenuIcon::Custom(pixels) => {
            for (i, &[red, green, blue, alpha]) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if alpha >= 128 {
                    r(
                        i % 14,
                        i / 14,
                        1,
                        1,
                        u32::from_be_bytes([0, red, green, blue]),
                    );
                }
            }
        }
        MenuIcon::Cut => {
            for n in 0..9 {
                r(2 + n, 1 + n, 2, 1, paper);
                r(10 - n, 1 + n, 2, 1, paper);
            }
            for x in [1, 8] {
                r(x, 9, 5, 5, blue);
                r(x + 1, 10, 3, 3, dark);
            }
        }
        MenuIcon::Copy => {
            for (x, y) in [(0, 0), (5, 3)] {
                r(x, y, 9, 11, dark);
                r(x + 1, y + 1, 7, 9, paper);
                for row in [3, 5, 7] {
                    r(x + 2, y + row, 5, 1, blue);
                }
            }
        }
        MenuIcon::Paste => {
            r(1, 2, 11, 11, gold);
            r(4, 0, 5, 4, blue);
            r(5, 5, 9, 9, dark);
            r(6, 6, 7, 7, paper);
            for y in [8, 10] {
                r(7, y, 5, 1, blue);
            }
        }
        MenuIcon::Folder => {
            r(0, 1, 6, 4, gold);
            r(0, 3, 13, 9, 0xcb9233);
            r(1, 5, 13, 7, gold);
        }
        MenuIcon::New => {
            r(1, 0, 9, 13, paper);
            r(5, 8, 9, 3, 0x46c387);
            r(8, 5, 3, 9, 0x46c387);
        }
        MenuIcon::Save => {
            r(1, 1, 12, 12, blue);
            r(3, 1, 8, 5, dark);
            r(8, 1, 2, 4, paper);
            r(3, 8, 8, 5, paper);
            r(4, 10, 6, 1, dark);
        }
        MenuIcon::Trash => {
            r(3, 4, 8, 9, paper);
            r(2, 2, 10, 1, paper);
            r(5, 1, 4, 1, paper);
            for x in [5, 8] {
                r(x, 6, 1, 5, dark);
            }
        }
        MenuIcon::Exit => {
            r(1, 0, 7, 14, gold);
            r(3, 2, 5, 10, dark);
            r(5, 6, 9, 2, paper);
            for i in 0..4 {
                r(9 + i, 3 + i, 2, 1, paper);
                r(9 + i, 10 - i, 2, 1, paper);
            }
        }
        MenuIcon::Information => {
            r(2, 1, 10, 12, blue);
            r(1, 3, 12, 8, blue);
            r(6, 3, 2, 2, dark);
            r(6, 6, 2, 5, dark);
        }
        MenuIcon::Settings => {
            for (x, y) in [(4, 2), (8, 6), (2, 10)] {
                r(0, y, 14, 1, paper);
                r(x, y - 1, 4, 3, blue);
            }
        }
        MenuIcon::Undo => {
            for i in 0..5 {
                r(1 + i, 6 - i, 2, 1, blue);
                r(1 + i, 6 + i, 2, 1, blue);
            }
            r(2, 6, 10, 2, blue);
            r(11, 7, 2, 5, blue);
        }
        MenuIcon::Generic => {
            r(1, 1, 12, 12, blue);
            r(2, 4, 10, 8, dark);
            for i in 0..3 {
                r(4 + i, 6 + i, 2, 1, paper);
                r(4 + i, 10 - i, 2, 1, paper);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn custom_art_is_bounded_masked_and_dimmed() {
    let mut pixels = [0; ART_BYTES];
    pixels[..4].copy_from_slice(&[1, 2, 3, 127]);
    pixels[ART_BYTES - 4..].copy_from_slice(&[1, 2, 3, 255]);
    for (enabled, expected) in [(true, 0x010203), (false, 0x8493a5)] {
        let mut calls = 0;
        draw(MenuIcon::Custom(&pixels), enabled, |x, y, w, h, c| {
            assert_eq!((x, y, w, h, c), (13, 13, 1, 1, expected));
            calls += 1;
        });
        assert_eq!(calls, 1);
    }
    assert_eq!(MenuIcon::Custom(&pixels).standard_id(), None);
}
