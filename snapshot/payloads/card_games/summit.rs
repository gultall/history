use super::deck::{Card, Shuffle};

pub(super) const COLUMNS: usize = 8;
pub(super) const CELLS: usize = 4;
const DECK: usize = 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Column(usize),
    Cell(usize),
    Foundation(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Summit {
    // A tableau column can never contain more cards than the deck itself.
    columns: [[Card; DECK]; COLUMNS],
    lengths: [usize; COLUMNS],
    cells: [Option<Card>; CELLS],
    foundations: [Option<Card>; 4],
    pub(super) moves: u32,
}

impl Summit {
    pub(super) fn new(rng: &mut Shuffle) -> Self {
        let mut deck = core::array::from_fn::<_, DECK, _>(|index| Card(index as u8));
        rng.mix(&mut deck);
        let mut game = Self {
            columns: [[Card(0); DECK]; COLUMNS],
            lengths: [0; COLUMNS],
            cells: [None; CELLS],
            foundations: [None; 4],
            moves: 0,
        };
        for (index, card) in deck.into_iter().enumerate() {
            game.push(Place::Column(index % COLUMNS), card);
        }
        game
    }

    pub(super) fn column(&self, index: usize) -> &[Card] {
        &self.columns[index][..self.lengths[index]]
    }

    pub(super) fn top(&self, place: Place) -> Option<Card> {
        match place {
            Place::Column(index) => self.column(index).last().copied(),
            Place::Cell(index) => self.cells[index],
            Place::Foundation(index) => self.foundations[index],
        }
    }

    fn push(&mut self, place: Place, card: Card) {
        match place {
            Place::Column(index) => {
                self.columns[index][self.lengths[index]] = card;
                self.lengths[index] += 1;
            }
            Place::Cell(index) => self.cells[index] = Some(card),
            Place::Foundation(index) => self.foundations[index] = Some(card),
        }
    }

    fn builds_on(card: Card, parent: Card) -> bool {
        parent.rank() == card.rank() + 1 && parent.red() != card.red()
    }

    /// The selected row and all cards below it must form a descending run.
    /// Cells select one card and foundations only receive cards.
    pub(super) fn selectable(&self, place: Place, row: usize) -> bool {
        match place {
            Place::Column(index) => self.column(index).get(row..).is_some_and(|run| {
                !run.is_empty() && run.windows(2).all(|pair| Self::builds_on(pair[1], pair[0]))
            }),
            Place::Cell(index) => self.cells[index].is_some(),
            Place::Foundation(_) => false,
        }
    }

    /// Empty columns double the staging capacity. An empty destination
    /// must stay available for the move itself and cannot stage cards.
    fn capacity(&self, destination: usize) -> usize {
        let cells = self.cells.iter().filter(|cell| cell.is_none()).count();
        let columns = self
            .lengths
            .iter()
            .enumerate()
            .filter(|&(index, length)| index != destination && *length == 0)
            .count();
        (cells + 1) << columns
    }

    pub(super) fn transfer(&mut self, from: Place, row: usize, to: Place) -> bool {
        if from == to || !self.selectable(from, row) {
            return false;
        }
        let (card, count) = match from {
            Place::Column(index) => (self.columns[index][row], self.lengths[index] - row),
            Place::Cell(index) => (self.cells[index].unwrap(), 1),
            Place::Foundation(_) => unreachable!(),
        };
        let fits = match to {
            Place::Column(index) => {
                count <= self.capacity(index)
                    && self.top(to).is_none_or(|top| Self::builds_on(card, top))
            }
            Place::Cell(index) => count == 1 && self.cells[index].is_none(),
            Place::Foundation(index) => {
                count == 1
                    && self.foundations[index].map_or(card.rank() == 1, |top| {
                        top.suit() == card.suit() && top.rank() + 1 == card.rank()
                    })
            }
        };
        if !fits {
            return false;
        }
        if let (Place::Column(source), Place::Column(destination)) = (from, to) {
            let start = self.lengths[destination];
            for i in 0..count {
                self.columns[destination][start + i] = self.columns[source][row + i];
            }
            self.lengths[destination] += count;
            self.lengths[source] = row;
        } else {
            match from {
                Place::Column(index) => self.lengths[index] = row,
                Place::Cell(index) => self.cells[index] = None,
                Place::Foundation(_) => unreachable!(),
            }
            self.push(to, card);
        }
        self.moves = self.moves.saturating_add(1);
        true
    }

    fn promote(&mut self, from: Place, row: usize) -> bool {
        (0..self.foundations.len()).any(|i| self.transfer(from, row, Place::Foundation(i)))
    }

    pub(super) fn quick_move(&mut self, from: Place, row: usize) -> bool {
        self.promote(from, row)
            || (matches!(from, Place::Column(_))
                && (0..CELLS).any(|i| self.transfer(from, row, Place::Cell(i))))
    }

    // A legal promotion only exposes more cards and advances one suit.
    // Simulate on a copy so a blocked finish never commits a partial run.
    pub(super) fn finish_if_possible(&mut self) {
        let mut trial = *self;
        loop {
            let mut advanced = false;
            for i in 0..COLUMNS {
                if let Some(row) = trial.lengths[i].checked_sub(1) {
                    advanced |= trial.promote(Place::Column(i), row);
                }
            }
            for i in 0..CELLS {
                advanced |= trial.promote(Place::Cell(i), 0);
            }
            if !advanced {
                break;
            }
        }
        if trial.won() {
            *self = trial;
        }
    }

    pub(super) fn won(&self) -> bool {
        self.foundations
            .iter()
            .all(|top| top.is_some_and(|card| card.rank() == 13))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(columns: &[&[u8]], held: usize) -> Summit {
        let mut game = Summit {
            columns: [[Card(0); DECK]; COLUMNS],
            lengths: [0; COLUMNS],
            cells: [None; CELLS],
            foundations: [None; 4],
            moves: 0,
        };
        for (index, column) in columns.iter().enumerate() {
            for &card in *column {
                game.push(Place::Column(index), Card(card));
            }
        }
        for i in 0..held {
            game.cells[i] = Some(Card(48 + i as u8));
        }
        game
    }

    #[test]
    fn aces_claim_any_empty_foundation_then_enforce_suit_and_rank() {
        let mut game = position(&[&[2], &[3], &[6], &[10]], 0);
        let foundation = Place::Foundation(0);
        assert!(game.transfer(Place::Column(0), 0, foundation));
        assert!(!game.transfer(Place::Column(1), 0, foundation));
        assert!(!game.transfer(Place::Column(3), 0, foundation));
        assert!(game.transfer(Place::Column(2), 0, foundation));
        assert!(game.transfer(Place::Column(1), 0, Place::Foundation(3)));
        assert_eq!(game.top(foundation), Some(Card(6)));
    }

    #[test]
    fn runs_use_free_cells_and_empty_columns_except_the_destination() {
        let source = Place::Column(0);
        let destination = Place::Column(1);
        let mut game = position(
            &[
                &[12, 10, 4, 2],
                &[],
                &[24],
                &[25],
                &[26],
                &[27],
                &[28],
                &[29],
            ],
            2,
        );
        assert_eq!(game.capacity(1), 3);
        assert!(!game.transfer(source, 0, destination));
        assert_eq!(game.moves, 0);
        game.lengths[7] = 0;
        assert_eq!(game.capacity(1), 6);
        assert!(game.transfer(source, 0, destination));
        assert_eq!(game.column(1), [Card(12), Card(10), Card(4), Card(2)]);
        assert!(game.column(0).is_empty());
        assert_eq!(game.moves, 1);
        assert!(!game.transfer(destination, 1, Place::Cell(2)));
        assert!(!game.transfer(destination, 1, Place::Foundation(0)));
        assert!(game.transfer(destination, 3, Place::Cell(3)));
    }

    #[test]
    fn run_must_alternate_and_land_on_the_next_rank() {
        let mut game = position(&[&[12, 8, 6], &[18]], 0);
        assert!(!game.selectable(Place::Column(0), 0));
        assert!(game.selectable(Place::Column(0), 1));
        assert!(!game.transfer(Place::Column(0), 1, Place::Column(1)));
        let mut game = position(&[&[12, 10, 4], &[18]], 0);
        assert!(game.transfer(Place::Column(0), 0, Place::Column(1)));
        assert_eq!(game.column(1), [Card(18), Card(12), Card(10), Card(4)]);
    }

    #[test]
    fn quick_moves_one_exposed_card_or_nothing() {
        let mut g = position(&[&[4, 0], &[9]], 0);
        assert!(!g.quick_move(Place::Column(0), 0));
        assert!(g.quick_move(Place::Column(0), 1));
        assert_eq!(g.foundations[0], Some(Card(0)));
        assert_eq!(g.moves, 1);
        assert!(g.quick_move(Place::Column(1), 0));
        assert_eq!(g.cells[0], Some(Card(9)));
        assert!(!g.quick_move(Place::Cell(0), 0));
        assert_eq!(g.moves, 2);
        let mut full = position(&[&[8]], CELLS);
        assert!(!full.quick_move(Place::Column(0), 0));
        assert_eq!(full.moves, 0);
        assert_eq!(full.column(0), &[Card(8)]);
    }

    #[test]
    fn finish_requires_a_complete_plan_and_revisits_columns_after_cells() {
        let mut g = position(&[&[48], &[49]], 0);
        g.cells[1] = Some(Card(44));
        g.foundations = [
            Some(Card(40)),
            Some(Card(45)),
            Some(Card(50)),
            Some(Card(51)),
        ];
        let mut manual = g;
        assert!(manual.quick_move(Place::Cell(1), 0));
        assert_eq!(manual.moves, 1);
        g.finish_if_possible();
        assert!(g.won());
        assert_eq!(g.moves, 3);
        let mut blocked = position(&[&[0], &[1, 5]], 0);
        blocked.finish_if_possible();
        assert_eq!(blocked.moves, 0);
        assert_eq!(blocked.column(0), &[Card(0)]);
        assert_eq!(blocked.foundations, [None; 4]);
    }
}
