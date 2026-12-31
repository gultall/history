//! Layout for the compositor's keyboard window switcher.
use super::window::Rect;

const MARGIN: i32 = 12;
pub(super) const TITLE_HEIGHT: i32 = 26;
const FOOTER_HEIGHT: i32 = 26;
const CARD_WIDTH: i32 = 204;
const CARD_HEIGHT: i32 = 136;

pub(super) struct Layout {
    pub bounds: Rect,
    pub first: usize,
    pub end: usize,
    columns: usize,
    card_width: i32,
    card_height: i32,
}

impl Layout {
    pub fn new(width: i32, height: i32, count: usize, selected: usize) -> Self {
        let space_x = (width - 2 * MARGIN).max(1);
        let space_y = (height - TITLE_HEIGHT - FOOTER_HEIGHT - 2 * MARGIN).max(1);
        let columns = (space_x / CARD_WIDTH).max(1) as usize;
        let columns = columns.min(count);
        let rows = (space_y / CARD_HEIGHT).max(1) as usize;
        let per_page = columns * rows;
        let first = selected / per_page * per_page;
        let end = count.min(first + per_page);
        let rows = rows.min(count.div_ceil(columns));
        let card_width = CARD_WIDTH.min(space_x / columns as i32);
        let card_height = CARD_HEIGHT.min(space_y / rows as i32);
        let w = (columns as i32 * card_width + 2 * MARGIN).min(width);
        let h = (rows as i32 * card_height + TITLE_HEIGHT + FOOTER_HEIGHT + 2 * MARGIN).min(height);
        Self {
            bounds: Rect::new((width - w) / 2, (height - h) / 2, w, h),
            first,
            end,
            columns,
            card_width,
            card_height,
        }
    }

    pub fn card(&self, index: usize) -> Rect {
        let at = index - self.first;
        Rect::new(
            self.bounds.x + MARGIN + (at % self.columns) as i32 * self.card_width,
            self.bounds.y + TITLE_HEIGHT + MARGIN + (at / self.columns) as i32 * self.card_height,
            self.card_width - 6,
            self.card_height - 6,
        )
        .intersection(self.bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_keep_the_selected_card_visible_for_arbitrary_counts() {
        let count = 127;
        for selected in 0..count {
            let layout = Layout::new(800, 570, count, selected);
            assert!((layout.first..layout.end).contains(&selected));
            let card = layout.card(selected);
            assert!(!card.empty());
            assert_eq!(card.intersection(layout.bounds), card);
        }
    }
}
