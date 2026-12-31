use super::deck::{Card, Shuffle, in_mask};

const DECK: usize = 40;
const DENARI: u64 = 0x11_1111_1111;
const SETTEBELLO: u64 = 1 << 24;
const PRIMIERA: [u8; 10] = [16, 12, 13, 14, 15, 18, 21, 10, 10, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Player {
    Human,
    Computer,
}

impl Player {
    fn index(self) -> usize {
        self as usize
    }

    pub(super) fn other(self) -> Self {
        match self {
            Self::Human => Self::Computer,
            Self::Computer => Self::Human,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Play {
    pub(super) card: Card,
    pub(super) taken: u64,
    pub(super) sweep: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Scopa {
    deck: [Card; DECK],
    dealt: usize,
    pub(super) table: u64,
    hands: [u64; 2],
    captured: [u64; 2],
    sweeps: [u8; 2],
    pub(super) turn: Player,
    last_capture: Player,
    pub(super) last_computer: Option<Play>,
    pub(super) finished: bool,
}

fn rank_sum(cards: u64) -> u16 {
    in_mask(cards).map(|card| u16::from(card.rank())).sum()
}

fn choose_sum(cards: u64, rank: u8, taken: u64, yield_set: &mut impl FnMut(u64)) {
    if rank == 0 {
        yield_set(taken);
        return;
    }
    let mut later = cards;
    for card in in_mask(cards) {
        let value = card.rank();
        if value > rank {
            break;
        }
        later &= !card.bit();
        choose_sum(later, rank - value, taken | card.bit(), yield_set);
    }
}

/// Enumerates each legal capture once. Exact-rank cards take precedence.
/// With a target of at most ten and strictly positive ranks, recursion is
/// bounded by the legal rank sum even when most of the deck is on the table.
pub(super) fn captures(table: u64, card: Card, mut yield_set: impl FnMut(u64)) {
    let exact = table & (15 << ((card.rank() - 1) * 4));
    if exact != 0 {
        for card in in_mask(exact) {
            yield_set(card.bit());
        }
    } else {
        choose_sum(table, card.rank(), 0, &mut yield_set);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HumanPlay {
    Automatic(u64),
    Choose(usize),
}

/// An exact match bypasses the chooser. If several suits have that rank,
/// take denari first, then the first matching card in deck suit order.
pub(super) fn human_play(table: u64, card: Card) -> HumanPlay {
    let exact = table & (15 << ((card.rank() - 1) * 4));
    if let Some(card) = in_mask(exact).next() {
        return HumanPlay::Automatic(card.bit());
    }
    let (mut count, mut first) = (0, 0);
    captures(table, card, |taken| {
        if count == 0 {
            first = taken;
        }
        count += 1;
    });
    if count <= 1 {
        HumanPlay::Automatic(first)
    } else {
        HumanPlay::Choose(count)
    }
}

fn each_move(table: u64, card: Card, mut yield_set: impl FnMut(u64)) {
    let mut found = false;
    captures(table, card, |taken| {
        found = true;
        yield_set(taken);
    });
    if !found {
        yield_set(0);
    }
}

fn primiera(cards: u64) -> Option<u8> {
    let mut best = [0; 4];
    for card in in_mask(cards) {
        let suit = usize::from(card.suit());
        best[suit] = best[suit].max(PRIMIERA[usize::from(card.rank() - 1)]);
    }
    (!best.contains(&0)).then(|| best.into_iter().sum())
}

#[derive(Clone, Copy)]
pub(super) struct DealScore {
    pub(super) cards: [u32; 2],
    pub(super) denari: [u32; 2],
    pub(super) primiera: [Option<u8>; 2],
    // Rows align with the score window: Carte, Denari, Settebello,
    // Primiera, Napola and Scope.
    pub(super) points: [[u8; 2]; 6],
}

impl DealScore {
    pub(super) fn total(self) -> [u8; 2] {
        core::array::from_fn(|i| self.points.iter().map(|row| row[i]).sum())
    }
}

fn napola(cards: u64) -> u8 {
    let count = (0..10)
        .take_while(|rank| cards & (1 << (rank * 4)) != 0)
        .count();
    if count >= 3 { count as u8 } else { 0 }
}

pub(super) fn match_score(previous: [u64; 2], deal: [u8; 2]) -> [u64; 2] {
    core::array::from_fn(|i| previous[i].saturating_add(u64::from(deal[i])))
}

pub(super) fn winner(total: [u64; 2]) -> Option<Player> {
    if total[0] >= 11 && total[0] > total[1] {
        Some(Player::Human)
    } else if total[1] >= 11 && total[1] > total[0] {
        Some(Player::Computer)
    } else {
        None
    }
}

impl Scopa {
    pub(super) fn new(rng: &mut Shuffle, first: Player) -> Self {
        let mut deck = core::array::from_fn::<_, DECK, _>(|index| Card(index as u8));
        loop {
            rng.mix(&mut deck);
            if deck[..4].iter().filter(|card| card.rank() == 10).count() < 3 {
                break;
            }
        }
        let mut game = Self {
            table: deck[..4].iter().fold(0, |all, card| all | card.bit()),
            deck,
            dealt: 4,
            hands: [0; 2],
            captured: [0; 2],
            sweeps: [0; 2],
            turn: first,
            last_capture: first,
            last_computer: None,
            finished: false,
        };
        game.refill();
        game
    }

    fn refill(&mut self) {
        for _ in 0..3 {
            for who in [self.turn, self.turn.other()] {
                self.hands[who.index()] |= self.deck[self.dealt].bit();
                self.dealt += 1;
            }
        }
    }

    pub(super) fn hand(&self, player: Player) -> u64 {
        self.hands[player.index()]
    }

    pub(super) fn sweeps(&self, player: Player) -> u8 {
        self.sweeps[player.index()]
    }

    pub(super) fn has_stock(&self) -> bool {
        self.dealt < DECK
    }

    pub(super) fn captured_count(&self, player: Player) -> u32 {
        self.captured[player.index()].count_ones()
    }

    pub(super) fn played(&self) -> usize {
        self.dealt
            - 4
            - self
                .hands
                .iter()
                .map(|hand| hand.count_ones() as usize)
                .sum::<usize>()
    }

    pub(super) fn play(&mut self, card: Card, taken: u64) -> bool {
        let current = self.turn.index();
        if self.finished || self.hands[current] & card.bit() == 0 {
            return false;
        }
        let mut valid = false;
        each_move(self.table, card, |choice| valid |= choice == taken);
        if !valid {
            return false;
        }
        self.hands[current] &= !card.bit();
        let last = self.dealt == DECK && self.hands == [0, 0];
        let sweep = taken != 0 && taken == self.table && !last;
        if taken == 0 {
            self.table |= card.bit();
        } else {
            self.table &= !taken;
            self.captured[current] |= taken | card.bit();
            self.last_capture = self.turn;
        }
        self.sweeps[current] += u8::from(sweep);
        if self.turn == Player::Computer {
            self.last_computer = Some(Play { card, taken, sweep });
        }
        self.turn = self.turn.other();
        if last {
            self.captured[self.last_capture.index()] |= core::mem::take(&mut self.table);
            self.finished = true;
        } else if self.hands == [0, 0] {
            self.refill();
        }
        true
    }

    pub(super) fn computer_choice(&self) -> Option<(Card, u64)> {
        if self.turn != Player::Computer || self.finished {
            return None;
        }
        let mut best = None;
        let mut best_weight = i32::MIN;
        let last = self.played() == DECK - 5;
        for card in in_mask(self.hand(Player::Computer)) {
            each_move(self.table, card, |taken| {
                let (picked, left) = if taken == 0 {
                    (0, self.table | card.bit())
                } else {
                    (taken | card.bit(), self.table & !taken)
                };
                let remaining_sum = rank_sum(left);
                let weight = 2 * picked.count_ones() as i32
                    + 3 * (picked & DENARI).count_ones() as i32
                    + 16 * i32::from(picked & SETTEBELLO != 0)
                    + 12 * i32::from(left == 0 && !last)
                    - 9 * i32::from((1..=10).contains(&remaining_sum) && !last)
                    - 10 * i32::from(taken == 0 && card.bit() == SETTEBELLO);
                if weight > best_weight {
                    best_weight = weight;
                    best = Some((card, taken));
                }
            });
        }
        best
    }

    pub(super) fn last_capture(&self) -> Player {
        self.last_capture
    }

    pub(super) fn score(&self) -> Option<DealScore> {
        if !self.finished {
            return None;
        }
        let cards = self.captured.map(u64::count_ones);
        let denari = self.captured.map(|mask| (mask & DENARI).count_ones());
        let primiera = self.captured.map(primiera);
        Some(DealScore {
            cards,
            denari,
            primiera,
            points: [
                majority(cards),
                majority(denari),
                self.captured.map(|mask| u8::from(mask & SETTEBELLO != 0)),
                majority(primiera),
                self.captured.map(napola),
                self.sweeps,
            ],
        })
    }
}

fn majority<T: Ord>(value: [T; 2]) -> [u8; 2] {
    [u8::from(value[0] > value[1]), u8::from(value[1] > value[0])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_rank_precedes_sums_and_distinct_sums_are_legal() {
        let (ace, two, three, four) = (Card(0), Card(4), Card(8), Card(12));
        let mut sets = std::vec::Vec::new();
        captures(ace.bit() | two.bit() | three.bit(), Card(9), |set| {
            sets.push(set)
        });
        assert_eq!(sets, [three.bit()]);
        sets.clear();
        captures(
            ace.bit() | two.bit() | three.bit() | four.bit(),
            Card(16),
            |set| sets.push(set),
        );
        assert_eq!(sets, [ace.bit() | four.bit(), two.bit() | three.bit()]);
    }

    #[test]
    fn human_exact_rank_bypasses_both_sums_and_other_suits() {
        let exact = Card(32).bit();
        let sum = Card(8).bit() | Card(20).bit();
        assert_eq!(human_play(sum, Card(35)), HumanPlay::Automatic(sum));
        assert_eq!(
            human_play(sum | exact | Card(33).bit(), Card(35)),
            HumanPlay::Automatic(exact)
        );
        assert_eq!(human_play(0, Card(35)), HumanPlay::Automatic(0));
        let alternatives = Card(12).bit() | Card(16).bit();
        assert_eq!(
            human_play(sum | alternatives, Card(35)),
            HumanPlay::Choose(2)
        );
    }

    #[test]
    fn napola_counts_only_a_contiguous_run_and_ties_extend_the_match() {
        assert_eq!(napola(DENARI), 10);
        assert_eq!(napola(0x1011), 0);
        assert_eq!(napola(0x10111), 3);
        assert_eq!(napola(0x11111), 5);
        assert_eq!(winner([10, 9]), None);
        assert_eq!(winner([11, 11]), None);
        assert_eq!(
            winner(match_score([11, 11], [1, 2])),
            Some(Player::Computer)
        );
        assert_eq!(winner([12, 11]), Some(Player::Human));
    }

    #[test]
    fn complete_games_conserve_all_cards_and_score_both_sides() {
        for seed in 0..100 {
            let mut game = Scopa::new(&mut Shuffle::new(seed), Player::Human);
            while !game.finished {
                let (card, taken) = if let Some(choice) = game.computer_choice() {
                    choice
                } else {
                    let card = in_mask(game.hand(game.turn)).next().unwrap();
                    let mut taken = 0;
                    each_move(game.table, card, |set| taken = set);
                    (card, taken)
                };
                assert!(game.play(card, taken));
                let owned = [
                    game.table,
                    game.hands[0],
                    game.hands[1],
                    game.captured[0],
                    game.captured[1],
                ];
                assert_eq!(
                    owned.into_iter().map(u64::count_ones).sum::<u32>(),
                    owned.into_iter().reduce(|a, b| a | b).unwrap().count_ones()
                );
            }
            assert_eq!((game.captured[0] | game.captured[1]).count_ones(), 40);
            assert_eq!(
                game.score().unwrap().total().into_iter().sum::<u8>()
                    - game.sweeps[0]
                    - game.sweeps[1]
                    - game.captured.map(napola).into_iter().sum::<u8>(),
                1 + u8::from(game.captured[0].count_ones() != game.captured[1].count_ones())
                    + u8::from(
                        (game.captured[0] & DENARI).count_ones()
                            != (game.captured[1] & DENARI).count_ones()
                    )
                    + u8::from(primiera(game.captured[0]) != primiera(game.captured[1]))
            );
        }
    }

    #[test]
    fn computer_prefers_the_settebello_and_the_final_play_is_not_a_sweep() {
        let mut game = Scopa::new(&mut Shuffle::new(0), Player::Computer);
        game.hands = [0, Card(25).bit()];
        game.table = SETTEBELLO | Card(26).bit();
        assert_eq!(game.computer_choice(), Some((Card(25), SETTEBELLO)));
        game.dealt = DECK;
        game.table = SETTEBELLO;
        assert!(game.play(Card(25), SETTEBELLO));
        assert_eq!(game.sweeps(Player::Computer), 0);
    }
}
