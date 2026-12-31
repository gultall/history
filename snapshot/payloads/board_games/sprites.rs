//! Authored RGBA playfield sprites and scaled alpha compositing for Checkers and Minesweeper.
//!
//! All sprite assets are stored as uncompressed straight-alpha RGBA8888 buffers
//! under `payloads/board_games/art/` so they embed directly without runtime
//! decoding or fallible heap allocation.

#[derive(Clone, Copy)]
pub struct Sprite {
    pub side: usize,
    pub rgba: &'static [u8],
}

pub const CHECKERS_SIDE: usize = 48;
pub const MINES_SIDE: usize = 32;

pub const CHECKERS_LIGHT: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-light.rgba"),
};
pub const CHECKERS_DARK: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-dark.rgba"),
};
pub const CHECKERS_IVORY: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-ivory.rgba"),
};
pub const CHECKERS_IVORY_KING: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-ivory-king.rgba"),
};
pub const CHECKERS_CRIMSON: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-crimson.rgba"),
};
pub const CHECKERS_CRIMSON_KING: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-crimson-king.rgba"),
};
pub const CHECKERS_SELECTED: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-selected.rgba"),
};
pub const CHECKERS_LEGAL: Sprite = Sprite {
    side: CHECKERS_SIDE,
    rgba: include_bytes!("art/checkers-legal.rgba"),
};

pub const MINES_COVERED: Sprite = Sprite {
    side: MINES_SIDE,
    rgba: include_bytes!("art/mines-covered.rgba"),
};
pub const MINES_OPEN: Sprite = Sprite {
    side: MINES_SIDE,
    rgba: include_bytes!("art/mines-open.rgba"),
};
pub const MINES_DETONATED: Sprite = Sprite {
    side: MINES_SIDE,
    rgba: include_bytes!("art/mines-detonated.rgba"),
};
pub const MINES_FLAG: Sprite = Sprite {
    side: MINES_SIDE,
    rgba: include_bytes!("art/mines-flag.rgba"),
};
pub const MINES_WRONG_FLAG: Sprite = Sprite {
    side: MINES_SIDE,
    rgba: include_bytes!("art/mines-wrong-flag.rgba"),
};
pub const MINES_MINE: Sprite = Sprite {
    side: MINES_SIDE,
    rgba: include_bytes!("art/mines-mine.rgba"),
};

fn blend_premul(dst: u32, pr: u32, pg: u32, pb: u32, alpha: u32) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha >= 255 {
        return (pr.min(255) << 16) | (pg.min(255) << 8) | pb.min(255);
    }
    let inv = 255 - alpha;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let r = (pr + (dr * inv + 127) / 255).min(255);
    let g = (pg + (dg * inv + 127) / 255).min(255);
    let b = (pb + (db * inv + 127) / 255).min(255);
    (r << 16) | (g << 8) | b
}

impl Sprite {
    fn texel(&self, x: usize, y: usize) -> (u32, u32, u32, u32) {
        let offset = (y * self.side + x) * 4;
        let r = u32::from(self.rgba[offset]);
        let g = u32::from(self.rgba[offset + 1]);
        let b = u32::from(self.rgba[offset + 2]);
        let a = u32::from(self.rgba[offset + 3]);
        // Premultiply before filtering so transparent neighbors never bleed color.
        (
            (r * a + 127) / 255,
            (g * a + 127) / 255,
            (b * a + 127) / 255,
            a,
        )
    }

    /// Alpha-composites this square sprite scaled to `tile x tile` at `(dst_x, dst_y)`.
    pub fn blit(
        &self,
        pixels: &mut [u32],
        (width, height): (usize, usize),
        dst_x: usize,
        dst_y: usize,
        tile: usize,
    ) {
        if tile == 0 || dst_x >= width || dst_y >= height {
            return;
        }
        let max_x = tile.min(width - dst_x);
        let max_y = tile.min(height - dst_y);
        if tile == self.side {
            for dy in 0..max_y {
                let row = (dst_y + dy) * width + dst_x;
                for dx in 0..max_x {
                    let (pr, pg, pb, a) = self.texel(dx, dy);
                    pixels[row + dx] = blend_premul(pixels[row + dx], pr, pg, pb, a);
                }
            }
            return;
        }

        // Fixed-point 8.8 bilinear sampling across source pixel centers.
        let scale = ((self.side << 8) / tile) as u32;
        let max_coord = ((self.side - 1) << 8) as u32;
        for dy in 0..max_y {
            let sy_fp = ((dy as u32 * 2 + 1) * scale / 2)
                .saturating_sub(128)
                .min(max_coord);
            let y0 = (sy_fp >> 8) as usize;
            let y1 = (y0 + 1).min(self.side - 1);
            let fy = sy_fp & 0xff;
            let iy = 256 - fy;
            let row = (dst_y + dy) * width + dst_x;
            for dx in 0..max_x {
                let sx_fp = ((dx as u32 * 2 + 1) * scale / 2)
                    .saturating_sub(128)
                    .min(max_coord);
                let x0 = (sx_fp >> 8) as usize;
                let x1 = (x0 + 1).min(self.side - 1);
                let fx = sx_fp & 0xff;
                let ix = 256 - fx;

                let w00 = ix * iy;
                let w10 = fx * iy;
                let w01 = ix * fy;
                let w11 = fx * fy;

                let c00 = self.texel(x0, y0);
                let c10 = self.texel(x1, y0);
                let c01 = self.texel(x0, y1);
                let c11 = self.texel(x1, y1);

                let pr = (c00.0 * w00 + c10.0 * w10 + c01.0 * w01 + c11.0 * w11 + 32768) >> 16;
                let pg = (c00.1 * w00 + c10.1 * w10 + c01.1 * w01 + c11.1 * w11 + 32768) >> 16;
                let pb = (c00.2 * w00 + c10.2 * w10 + c01.2 * w01 + c11.2 * w11 + 32768) >> 16;
                let a = (c00.3 * w00 + c10.3 * w10 + c01.3 * w01 + c11.3 * w11 + 32768) >> 16;

                pixels[row + dx] = blend_premul(pixels[row + dx], pr, pg, pb, a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_sprites_have_exact_dimensions_and_distinct_artwork() {
        for sprite in [
            CHECKERS_LIGHT,
            CHECKERS_DARK,
            CHECKERS_IVORY,
            CHECKERS_IVORY_KING,
            CHECKERS_CRIMSON,
            CHECKERS_CRIMSON_KING,
            CHECKERS_SELECTED,
            CHECKERS_LEGAL,
        ] {
            assert_eq!(sprite.rgba.len(), CHECKERS_SIDE * CHECKERS_SIDE * 4);
        }
        for sprite in [
            MINES_COVERED,
            MINES_OPEN,
            MINES_DETONATED,
            MINES_FLAG,
            MINES_WRONG_FLAG,
            MINES_MINE,
        ] {
            assert_eq!(sprite.rgba.len(), MINES_SIDE * MINES_SIDE * 4);
        }

        // Crowning must visibly change the center artwork for both sides.
        assert_ne!(CHECKERS_IVORY.rgba, CHECKERS_IVORY_KING.rgba);
        assert_ne!(CHECKERS_CRIMSON.rgba, CHECKERS_CRIMSON_KING.rgba);
        assert_ne!(CHECKERS_IVORY.rgba, CHECKERS_CRIMSON.rgba);
        assert_ne!(MINES_COVERED.rgba, MINES_OPEN.rgba);
        assert_ne!(MINES_FLAG.rgba, MINES_WRONG_FLAG.rgba);
    }

    #[test]
    fn sprite_blitter_handles_exact_scaled_and_clipped_targets() {
        let mut exact = [0u32; 48 * 48];
        CHECKERS_DARK.blit(&mut exact, (48, 48), 0, 0, 48);
        let dark_only = exact;
        CHECKERS_IVORY_KING.blit(&mut exact, (48, 48), 0, 0, 48);
        assert_ne!(exact, dark_only);

        // Downscaling Minesweeper sprites to Expert (22px) and minimum playable (14px).
        for tile in [30usize, 22, 14] {
            let mut buf = [0u32; 32 * 32];
            MINES_COVERED.blit(&mut buf, (32, 32), 0, 0, tile);
            let covered_only = buf;
            MINES_FLAG.blit(&mut buf, (32, 32), 0, 0, tile);
            assert_ne!(buf, covered_only);
        }

        // Partial clip at the right/bottom surface edge must not panic.
        let mut small = [0u32; 16 * 16];
        MINES_MINE.blit(&mut small, (16, 16), 10, 10, 14);
        assert!(small.iter().any(|&px| px != 0));
    }
}
