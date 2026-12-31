// Dealing uses a reproducible pseudorandom stream. Deals carry no authority
// or secrets, and game outcomes never depend on this generator for security.
pub(super) struct Shuffle(u64);

impl Shuffle {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut next = self.0;
        next = (next ^ (next >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        next = (next ^ (next >> 27)).wrapping_mul(0x94d049bb133111eb);
        next ^ (next >> 31)
    }

    pub(super) fn below(&mut self, count: usize) -> usize {
        let count = count as u64;
        let threshold = count.wrapping_neg() % count;
        loop {
            let value = self.next();
            if value >= threshold {
                return (value % count) as usize;
            }
        }
    }

    pub(super) fn mix<T>(&mut self, cards: &mut [T]) {
        for end in (1..cards.len()).rev() {
            let chosen = self.below(end + 1);
            cards.swap(chosen, end);
        }
    }
}
