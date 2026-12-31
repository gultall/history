//! Board grid layout, minimum playable size thresholds, and hit testing.
//!
//! Both Checkers and Minesweeper use [`Grid`] to compute square tile geometry
//! and enforce the same minimum playable tile size for rendering and pointer
//! input. When a window is resized below [`Grid::playable`], hit testing
//! suspends board input while preserving the active game state until the
//! window is enlarged again.

pub const BOARD_PAD_X: usize = 24;
pub const BOARD_TOP: usize = 69;
pub const BOARD_PAD_Y: usize = 78;
pub const CHECKERS_MIN_TILE: usize = 16;
pub const MINES_MAX_TILE: usize = 30;
pub const MINES_MIN_TILE: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub x: usize,
    pub y: usize,
    pub tile: usize,
    pub cols: usize,
    pub rows: usize,
    pub min_tile: usize,
}

impl Grid {
    pub fn new(
        (w, h): (usize, usize),
        cols: usize,
        rows: usize,
        max_tile: usize,
        min_tile: usize,
    ) -> Self {
        let tile = max_tile
            .min(w.saturating_sub(BOARD_PAD_X) / cols)
            .min(h.saturating_sub(BOARD_PAD_Y) / rows);
        Self {
            x: w.saturating_sub(tile * cols) / 2,
            y: BOARD_TOP,
            tile,
            cols,
            rows,
            min_tile,
        }
    }

    pub fn checkers(size: (usize, usize)) -> Self {
        Self::new(size, 8, 8, usize::MAX, CHECKERS_MIN_TILE)
    }

    pub fn mines(size: (usize, usize), cols: usize, rows: usize) -> Self {
        Self::new(size, cols, rows, MINES_MAX_TILE, MINES_MIN_TILE)
    }

    /// Returns `true` when tiles are large enough for legible play and input.
    pub fn playable(self) -> bool {
        self.tile >= self.min_tile
    }

    /// Minimum client `(width, height)` required for [`Self::playable`].
    pub fn min_window_size(self) -> (usize, usize) {
        (
            self.min_tile * self.cols + BOARD_PAD_X,
            self.min_tile * self.rows + BOARD_PAD_Y,
        )
    }

    pub fn cell(self, index: usize) -> (usize, usize) {
        (
            self.x + index % self.cols * self.tile,
            self.y + index / self.cols * self.tile,
        )
    }

    /// Maps a client pixel coordinate to a cell index when the grid is playable.
    pub fn hit(self, (x, y): (usize, usize)) -> Option<usize> {
        if !self.playable() {
            return None;
        }
        let col = x.checked_sub(self.x)? / self.tile;
        let row = y.checked_sub(self.y)? / self.tile;
        (col < self.cols && row < self.rows).then_some(row * self.cols + col)
    }
}

/// Font pixel size for Minesweeper clues at any playable tile size.
pub fn mines_number_px(tile: usize) -> u32 {
    ((tile * 2) / 3).max(9) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expert_mines_resize_boundary_suspends_input_below_playable() {
        // Default 690x462 Expert window is playable at 22px tiles.
        let full = Grid::mines((690, 462), 30, 16);
        assert_eq!(full.tile, 22);
        assert!(full.playable());
        let (c0x, c0y) = full.cell(0);
        assert_eq!(full.hit((c0x + 1, c0y + 1)), Some(0));

        // Exact R40G-01 narrow window (294x462) yields 9px tiles: unplayable, no hits.
        let narrow = Grid::mines((294, 462), 30, 16);
        assert_eq!(narrow.tile, 9);
        assert!(!narrow.playable());
        let (nx, ny) = narrow.cell(0);
        assert_eq!(narrow.hit((nx + 1, ny + 1)), None);

        // Exact width boundary around MINES_MIN_TILE (14px -> 444px wide).
        let (min_w, min_h) = full.min_window_size();
        assert_eq!((min_w, min_h), (444, 302));

        let just_too_narrow = Grid::mines((min_w - 1, 462), 30, 16);
        assert_eq!(just_too_narrow.tile, MINES_MIN_TILE - 1);
        assert!(!just_too_narrow.playable());
        let (bx, by) = just_too_narrow.cell(0);
        assert_eq!(just_too_narrow.hit((bx + 1, by + 1)), None);

        let exact_width = Grid::mines((min_w, 462), 30, 16);
        assert_eq!(exact_width.tile, MINES_MIN_TILE);
        assert!(exact_width.playable());
        let (ex, ey) = exact_width.cell(0);
        assert_eq!(exact_width.hit((ex + 1, ey + 1)), Some(0));
        assert!(mines_number_px(exact_width.tile) >= 9);

        // Exact height boundary.
        assert!(!Grid::mines((690, min_h - 1), 30, 16).playable());
        assert!(Grid::mines((690, min_h), 30, 16).playable());
    }

    #[test]
    fn narrow_window_allows_smaller_mines_preset_and_checkers_boundary() {
        // Switching to Beginner inside the 294x462 window makes the grid playable again.
        let beginner = Grid::mines((294, 462), 9, 9);
        assert_eq!(beginner.tile, MINES_MAX_TILE);
        assert!(beginner.playable());
        let (x, y) = beginner.cell(40);
        assert_eq!(beginner.hit((x + 5, y + 5)), Some(40));

        // Checkers enforces its own minimum tile threshold.
        let checkers_full = Grid::checkers((480, 462));
        assert_eq!(checkers_full.tile, 48);
        for (size, tile) in [((824, 718), 80), ((536, 718), 64), ((280, 350), 32)] {
            let grid = Grid::checkers(size);
            assert_eq!(grid.tile, tile);
            for index in 0..64 {
                let (x, y) = grid.cell(index);
                assert_eq!(grid.hit((x + tile - 1, y + tile - 1)), Some(index));
            }
        }
        assert!(checkers_full.playable());
        let (cw, ch) = checkers_full.min_window_size();
        assert_eq!((cw, ch), (152, 206));
        let too_small = Grid::checkers((cw - 1, ch));
        assert!(!too_small.playable());
        let (cx, cy) = too_small.cell(0);
        assert_eq!(too_small.hit((cx + 1, cy + 1)), None);
        assert!(Grid::checkers((cw, ch)).playable());
    }
}
