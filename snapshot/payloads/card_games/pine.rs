use super::deck::{Card, Shuffle};

pub(super) const ROWS: usize = 8;
const COUNT: usize = row_start(ROWS);
const ALL: u64 = (1 << COUNT) - 1;

pub(super) const fn row_start(row: usize) -> usize {
    row * (row + 3) / 2
}

#[derive(Clone, Copy)]
pub(super) struct Pine {
    deal: [Card; COUNT],
    remaining: u64,
    pub(super) attempts: u32,
}

fn exposed(remaining: u64, slot: usize) -> bool {
    let bit = 1 << slot;
    if remaining & bit == 0 {
        return false;
    }
    let row = (0..ROWS).find(|&row| slot < row_start(row + 1)).unwrap();
    row == ROWS - 1 || remaining & (3 << (slot + row + 2)) == 0
}

fn removal_order(reflect: bool) -> impl Iterator<Item = usize> {
    (0..ROWS).rev().flat_map(move |row| {
        (0..row + 2).map(move |column| {
            let column = if reflect { row + 1 - column } else { column };
            row_start(row) + column
        })
    })
}

impl Pine {
    pub(super) fn new(rng: &mut Shuffle) -> Self {
        let reflect = rng.below(2) != 0;
        let mut slots = removal_order(reflect);
        let mut deal = [Card(0); COUNT];
        let mut pairs = core::array::from_fn::<_, 26, _>(|index| Card((2 * index) as u8));
        // Shuffle suits separately within each rank, retaining two disjoint pairs.
        let mut suits = [[0, 1, 2, 3]; 13];
        for suits in &mut suits {
            rng.mix(suits);
        }
        rng.mix(&mut pairs);
        for pair in pairs.into_iter().take(COUNT / 2) {
            // Both scheduled positions are exposed together. A pair crossing
            // rows joins the far edge below with the already uncovered near edge.
            for suit in &suits[(pair.rank() - 1) as usize][(pair.0 % 4) as usize..][..2] {
                let slot = slots.next().unwrap();
                deal[slot] = Card(pair.0 / 4 * 4 + *suit);
            }
        }
        Self {
            deal,
            remaining: ALL,
            attempts: 0,
        }
    }

    pub(super) fn card(&self, slot: usize) -> Option<(Card, bool)> {
        let card = *self.deal.get(slot)?;
        (self.remaining & (1 << slot) != 0).then_some((card, exposed(self.remaining, slot)))
    }

    pub(super) fn pair(&mut self, first: usize, second: usize) -> bool {
        let (Some((first_card, true)), Some((second_card, true))) =
            (self.card(first), self.card(second))
        else {
            return false;
        };
        if first == second {
            return false;
        }
        self.attempts = self.attempts.saturating_add(1);
        if first_card.rank() != second_card.rank() {
            return false;
        }
        self.remaining &= !((1 << first) | (1 << second));
        true
    }

    pub(super) fn won(&self) -> bool {
        self.remaining == 0
    }

    pub(super) fn stuck(&self) -> bool {
        let mut ranks = 0;
        for index in 0..COUNT {
            if let Some((card, true)) = self.card(index) {
                let bit = 1 << card.rank();
                if ranks & bit != 0 {
                    return false;
                }
                ranks |= bit;
            }
        }
        !self.won()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_seed_replays_a_complete_distinct_pair_deal() {
        for seed in 0..256 {
            let mut state = Pine::new(&mut Shuffle::new(seed));
            assert_eq!(state.deal, Pine::new(&mut Shuffle::new(seed)).deal);
            let unique = state.deal.iter().fold(0, |seen, &card| seen | card.bit());
            assert_eq!(unique.count_ones() as usize, COUNT);
            assert!(!state.pair(0, 1));
            let mut order = removal_order(Shuffle::new(seed).below(2) != 0);
            while let Some(first) = order.next() {
                assert!(state.pair(first, order.next().unwrap()));
            }
            assert!(state.won());
        }
    }
}
