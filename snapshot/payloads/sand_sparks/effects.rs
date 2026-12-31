//! Draw transient effects over the grid without displacing its materials.
use super::{HEIGHT, Kind, WIDTH};

const TEDDY: &[&[u8]] = &[
    b" bb   bb ",
    b"bllbbbllb",
    b" blllllb ",
    b" blklklb ",
    b" blwkwlb ",
    b"  bwwwb  ",
    b" bbrarrb ",
    b"blbwwwb  ",
    b"bbblwlb  ",
    b" bbbbbbb ",
    b"bwwb bwwb",
    b" bb   bb ",
];
const ENGINE: &[&[u8]] = &[
    b"rrrrrr   aaa ",
    b" bwwb     r  ",
    b" bwwb    rrr ",
    b" bbbbuuuuuuu ",
    b" raaruuuuuua ",
    b" rrrruuuuuuu ",
    b"aaaaaaaaaaaar",
    b" kkk  kk  kk ",
    b" kak  kk  kk ",
    b" kkk         ",
];

pub(super) fn draw(
    kind: Kind,
    age: isize,
    x: isize,
    y: isize,
    mut dot: impl FnMut(isize, isize, u32),
) {
    let white = 0xfff9e5;
    let gold = 0xffcc50;
    let rays = [
        (0, -1),
        (1, 0),
        (0, 1),
        (-1, 0),
        (1, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
    ];
    if kind == Kind::Star {
        let pulse = (age % 30 - 15).abs() / 5;
        for (dx, dy) in rays {
            let length = if dx * dy == 0 {
                3 + pulse
            } else {
                1 + pulse / 2
            };
            for d in 1..=length {
                dot(
                    x + d * dx,
                    y + d * dy,
                    if d == length {
                        0xf38d47
                    } else if d <= pulse {
                        white
                    } else {
                        gold
                    },
                );
            }
        }
        dot(x, y, white);
        return;
    }
    if kind == Kind::Meteor {
        if age == 0 {
            for (d, c) in [
                white, gold, 0xffab54, 0xf58254, 0xb46668, 0x814f71, 0x574461,
            ]
            .into_iter()
            .enumerate()
            {
                dot(x - d as isize / 3, y - d as isize, c);
            }
            dot(x - 1, y, gold);
            dot(x + 1, y, gold);
        }
        return;
    }
    for (dx, dy, c) in [
        (-4, -1, gold),
        (2, -3, 0xff668e),
        (5, 1, 0x7adcff),
        (-2, 3, 0xff668e),
    ] {
        dot(x + dx, y + dy, c);
    }
    if kind == Kind::ToyTree {
        return;
    }
    let side = if x < WIDTH as isize / 2 { 1 } else { -1 };
    let t = age.min(42);
    let cx = x + side * t * 16 / 42;
    let cy = (y + t * 8 / 42 - t * (42 - t) / 40).clamp(6, HEIGHT as isize - 7);
    if age >= 110 {
        let d = 2 + (age - 110) / 3;
        for (dx, dy) in rays {
            dot(
                cx + dx * d,
                cy + dy * d,
                if dx * dy == 0 { white } else { gold },
            );
            if age < 122 {
                dot(cx + dx * d + 1, cy + dy * d, white)
            }
        }
        return;
    }
    let bear = kind == Kind::Bear;
    let sprite = if bear { TEDDY } else { ENGINE };
    for (row, line) in sprite.iter().enumerate() {
        for (col, ink) in line.iter().enumerate() {
            let color = match ink {
                b'b' => 0xbc673b,
                b'l' => 0xf1a958,
                b'w' => white,
                b'k' => 0x302437,
                b'r' => 0xfb454b,
                b'a' => gold,
                b'u' => 0x369adb,
                _ => continue,
            };
            dot(
                cx + col as isize - line.len() as isize / 2,
                cy + row as isize - sprite.len() as isize / 2,
                color,
            );
        }
    }
    if bear {
        let wave = if age < 42 {
            0
        } else {
            (age % 24 - 12).abs() / 4
        };
        for dy in 1 - wave..=1 {
            dot(cx + 3, cy + dy, 0xbc673b);
        }
        for dx in 4..=5 {
            dot(cx + dx, cy + 1 - wave, 0xf1a958);
            dot(cx + dx, cy - wave, 0xbc673b);
        }
    } else if age >= 42 {
        for offset in [0, 10, 20] {
            let phase = (age - 42 + offset) % 30;
            let radius = 1 + phase / 12;
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dy * dy <= radius * radius {
                        dot(
                            cx + 4 + dx - phase / 3,
                            cy - 7 + dy - phase / 3,
                            if phase < 15 { white } else { 0xacc2d8 },
                        );
                    }
                }
            }
        }
    }
}
