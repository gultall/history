//! Per-window folder layouts. Only user placements survive a listing refresh.
//! Directory and literal name identify a placement, never a transfer target.
use super::{Buffer, Result, Window, bytes, view};
use crate::file_ui::{PixelRect, rect};

pub const WIDTH: usize = 100;
pub const LINES: usize = 3;
pub const LINE_HEIGHT: usize = 18;
pub const HEIGHT: usize = super::icons::SIDE + 4 + LINES * LINE_HEIGHT;
const STEP: usize = HEIGHT + 6;
type Position = (usize, usize);

pub(super) struct Tile {
    point: Position,
    // Keep the last displayed bounds even after a preview is evicted.
    pub image_side: core::cell::Cell<u8>,
    // Preserve the exact wrapped line widths measured during painting. The
    // pointer event path has no font, and scrolled-out tiles can still be selected.
    pub label_widths: core::cell::Cell<Option<[u8; LINES]>>,
}

impl Tile {
    pub(super) fn label_widths(&self) -> [u8; LINES] {
        // Keep label-only tiles reachable between arranging and the first paint.
        self.label_widths
            .get()
            .unwrap_or([super::icons::SIDE as u8, 0, 0])
    }
}

struct Placement {
    directory: Buffer<u8>,
    name: Buffer<u8>,
    point: Position,
}

pub(super) struct Layout {
    moved: Buffer<Placement>,
    pub(super) positions: Buffer<Tile>,
    pub scroll: usize,
    pub enabled: bool,
}

fn overlaps((x, y): Position, (a, b): Position) -> bool {
    x.abs_diff(a) < WIDTH && y.abs_diff(b) < HEIGHT
}
impl Layout {
    pub const fn new() -> Self {
        Self {
            moved: Buffer::new(),
            positions: Buffer::new(),
            scroll: 0,
            enabled: false,
        }
    }

    fn limit(&self, page: usize) -> usize {
        self.positions
            .iter()
            .map(|p| p.point.1 + HEIGHT)
            .max()
            .unwrap_or(0)
            .saturating_sub(page)
    }

    pub fn reveal(&mut self, index: usize, page: usize) {
        if let Some(tile) = self.positions.get(index) {
            let y = tile.point.1;
            self.scroll = self
                .scroll
                .clamp((y + HEIGHT).saturating_sub(page.max(HEIGHT)), y);
        }
    }

    pub fn step(&mut self, delta: isize, page: usize) {
        // Each wheel report reveals the next partly or wholly hidden tile.
        // Fixed pixel increments can skip a row in a one-tile viewport.
        let tops = self.positions.iter().map(|p| p.point.1);
        let slack = page.saturating_sub(HEIGHT);
        let next = if delta > 0 {
            tops.filter(|&y| y > self.scroll + slack)
                .min()
                .map(|y| y - slack)
        } else if delta < 0 {
            tops.filter(|&y| y < self.scroll).max()
        } else {
            None
        };
        if let Some(scroll) = next {
            self.scroll = scroll;
        }
    }

    pub fn neighbor(&self, index: usize, key: u64) -> usize {
        let (x, y) = self.positions[index].point;
        self.positions
            .iter()
            .map(|tile| tile.point)
            .enumerate()
            .filter(|&(_, (a, b))| match key {
                103 => b < y,
                108 => b > y,
                105 => a < x,
                _ => a > x,
            })
            .min_by_key(|&(_, (a, b))| {
                let (dx, dy) = (x.abs_diff(a), y.abs_diff(b));
                if matches!(key, 103 | 108) {
                    dy + dx * 3
                } else {
                    dx + dy * 3
                }
            })
            .map_or(index, |(i, _)| i)
    }
}

impl Window {
    pub(super) fn compact_icons(&self) -> bool {
        self.page.layout.enabled
            && (self.size.1 < view::TOP - 28 + view::STATUS + 4 + HEIGHT
                || self.size.0 < view::side(self.size) + WIDTH + 10)
    }

    pub(super) fn hide_icon_menu_bar(&self) -> bool {
        self.page.layout.enabled && self.size.1 < crate::app_menu::BAR_HEIGHT + 20
    }

    /// Share the pane between drawing, hit testing, scrolling and drops.
    /// Drop the column header first, then use the area below the menu alone.
    pub(super) fn icon_pane(&self) -> PixelRect {
        let (width, height) = self.size;
        if self.compact_icons() {
            let top = if self.hide_icon_menu_bar() {
                0
            } else {
                crate::app_menu::BAR_HEIGHT
                    + if height >= crate::app_menu::BAR_HEIGHT + crate::tabs::HEIGHT + 20 {
                        crate::tabs::HEIGHT
                    } else {
                        0
                    }
            };
            return rect(0, top, width, height.saturating_sub(top));
        }
        let left = view::side(self.size);
        let bottom = height.saturating_sub(view::STATUS + 4);
        let top = if bottom < view::TOP + HEIGHT {
            view::TOP - 28
        } else {
            view::TOP
        };
        rect(
            left,
            top,
            width.saturating_sub(left + 8),
            bottom.saturating_sub(top),
        )
    }

    // In very small windows a single logical row is shown with a clipped label.
    pub(super) fn icon_page(&self) -> usize {
        self.icon_pane().height.max(HEIGHT)
    }

    pub(super) fn content_tile(&self, index: usize) -> Option<PixelRect> {
        let pane = self.icon_pane();
        let (x, y) = self.page.layout.positions.get(index)?.point;
        Some(rect(x, y, WIDTH.min(pane.width), HEIGHT.min(pane.height)))
    }

    pub(super) fn tile(&self, index: usize) -> Option<PixelRect> {
        let pane = self.icon_pane();
        let mut tile = self.content_tile(index)?;
        tile.y = tile.y.checked_sub(self.page.layout.scroll)?;
        if tile.y + HEIGHT > self.icon_page() {
            return None;
        }
        tile.x += pane.x;
        tile.y += pane.y;
        Some(tile)
    }

    pub(super) fn arrange(&mut self) {
        if !self.page.layout.enabled {
            return;
        }
        if let Err(error) = self.place_tiles() {
            self.page.layout.enabled = false;
            self.error = Some(error);
        }
        self.dirty = true;
    }

    fn place_tiles(&mut self) -> Result<()> {
        let width = self.icon_pane().width;
        let columns = (width / (WIDTH + 6)).max(1);
        let mut fixed = Buffer::new();
        fixed.reserve(self.page.layout.moved.len())?;
        for entry in self
            .page
            .layout
            .moved
            .iter()
            .rev()
            .filter(|e| *e.directory == *self.directory())
        {
            let point = (
                entry.point.0.min(width.saturating_sub(WIDTH)),
                entry.point.1,
            );
            if let Some(index) = (0..self.page.listing.rows.len())
                .find(|&i| self.page.listing.name(i) == &*entry.name)
                && !fixed.iter().any(|&(_, p)| overlaps(p, point))
            {
                fixed.push((index, point));
            }
        }
        let positions = &mut self.page.layout.positions;
        positions.reserve(self.page.listing.rows.len())?;
        positions.clear();
        let mut spare = self.page.listing.rows.len();
        for i in 0..self.page.listing.rows.len() {
            let point = if let Some(&(_, point)) = fixed.iter().find(|&&(index, _)| index == i) {
                point
            } else {
                let mut slot = i;
                loop {
                    let point = (
                        ((slot % columns) * (WIDTH + 6) + 2).min(width.saturating_sub(WIDTH)),
                        (slot / columns) * STEP + 4,
                    );
                    if !fixed.iter().any(|&(_, p)| overlaps(p, point)) {
                        break point;
                    }
                    // Displaced automatic icons go below the default grid.
                    slot = spare;
                    spare += 1;
                }
            };
            positions.push(Tile {
                point,
                image_side: core::cell::Cell::new(view::GLYPH_SIDE),
                label_widths: core::cell::Cell::new(None),
            });
        }
        let page = self.icon_page();
        self.page.layout.scroll = self.page.layout.scroll.min(self.page.layout.limit(page));
        // Include the focused tile after reflow. Without a selection,
        // expose the tile closest to the current scroll position.
        if let Some(index) = self.page.selected.or_else(|| {
            self.page
                .layout
                .positions
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| p.point.1.abs_diff(self.page.layout.scroll))
                .map(|(index, _)| index)
        }) {
            self.page.layout.reveal(index, page);
        }
        Ok(())
    }

    pub(super) fn reposition(
        &mut self,
        index: usize,
        offset: Position,
        (x, y): Position,
    ) -> Result<()> {
        let pane = self.icon_pane();
        let point = (
            x.saturating_sub(pane.x + offset.0)
                .min(pane.width.saturating_sub(WIDTH)),
            y.saturating_sub(pane.y + offset.1)
                .min(self.icon_page().saturating_sub(HEIGHT))
                + self.page.layout.scroll,
        );
        let name = self.page.listing.name(index);
        let existing = self
            .page
            .layout
            .moved
            .iter()
            .position(|e| *e.directory == *self.directory() && *e.name == *name);
        let entry = if let Some(i) = existing {
            self.page.layout.moved.swap_remove(i)
        } else {
            self.page.layout.moved.reserve_additional(1)?;
            Placement {
                directory: bytes(&[self.directory()])?,
                name: bytes(&[name])?,
                point,
            }
        };
        self.page.layout.moved.push(Placement { point, ..entry });
        self.arrange();
        self.select(index);
        Ok(())
    }
}
