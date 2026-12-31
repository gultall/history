pub(super) use super::shuffle::Shuffle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Card(pub(super) u8);

impl Card {
    pub(super) fn rank(self) -> u8 {
        self.0 / 4 + 1
    }

    pub(super) fn suit(self) -> u8 {
        self.0 % 4
    }

    pub(super) fn bit(self) -> u64 {
        1 << self.0
    }

    pub(super) fn red(self) -> bool {
        self.suit() < 2
    }
}

pub(super) fn in_mask(mask: u64) -> impl Iterator<Item = Card> {
    let mut remainder = mask;
    core::iter::from_fn(move || {
        if remainder == 0 {
            return None;
        }
        let first = remainder.trailing_zeros() as u8;
        remainder &= remainder - 1;
        Some(Card(first))
    })
}
