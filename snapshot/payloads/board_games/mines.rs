use crate::shuffle::Shuffle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    Beginner,
    Intermediate,
    Expert,
}

impl Level {
    pub(super) const ALL: [Self; 3] = [Self::Beginner, Self::Intermediate, Self::Expert];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Beginner => "Beginner",
            Self::Intermediate => "Intermediate",
            Self::Expert => "Expert",
        }
    }

    pub(super) fn dimensions(self) -> (usize, usize, usize) {
        match self {
            Self::Beginner => (9, 9, 10),
            Self::Intermediate => (16, 16, 40),
            Self::Expert => (30, 16, 99),
        }
    }
}

// Expert is the largest supported board. Work lists index at most one
// entry per cell, and all current presets fit in a 16-bit index.
const MAX: usize = 30 * 16;
pub(super) const SECOND: u64 = 1_000_000_000;

#[derive(Clone, Copy, Default)]
pub(super) struct Cell {
    pub(super) mine: bool,
    pub(super) number: u8,
    pub(super) revealed: bool,
    pub(super) flagged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Ready,
    Playing { started: u64 },
    Won { elapsed: u64 },
    Lost { elapsed: u64, mine: usize },
}

pub(super) struct Board {
    pub(super) level: Level,
    pub(super) phase: Phase,
    cells: [Cell; MAX],
    seed: u64,
    cleared: usize,
    flags: usize,
}

fn neighbors(index: usize, width: usize, height: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (index % width, index / width);
    (y.saturating_sub(1)..=(y + 1).min(height - 1)).flat_map(move |row| {
        (x.saturating_sub(1)..=(x + 1).min(width - 1))
            .map(move |col| row * width + col)
            .filter(move |&other| other != index)
    })
}

impl Board {
    pub(super) fn new(level: Level, seed: u64) -> Self {
        Self {
            level,
            phase: Phase::Ready,
            cells: [Cell::default(); MAX],
            seed,
            cleared: 0,
            flags: 0,
        }
    }

    pub(super) fn cells(&self) -> &[Cell] {
        let (width, height, _) = self.level.dimensions();
        &self.cells[..width * height]
    }

    pub(super) fn remaining(&self) -> i32 {
        self.level.dimensions().2 as i32 - self.flags as i32
    }

    pub(super) fn elapsed(&self, now: u64) -> u64 {
        match self.phase {
            Phase::Ready => 0,
            Phase::Playing { started } => now.saturating_sub(started),
            Phase::Won { elapsed } | Phase::Lost { elapsed, .. } => elapsed,
        }
    }

    fn lay_mines(&mut self, first: usize) {
        let (width, height, count) = self.level.dimensions();
        let mut possible = [0; MAX];
        let mut len = 0;
        for index in 0..width * height {
            if index == first || neighbors(first, width, height).any(|i| i == index) {
                continue;
            }
            possible[len] = index;
            len += 1;
        }
        Shuffle::new(self.seed).mix(&mut possible[..len]);
        for &index in &possible[..count] {
            self.cells[index].mine = true;
            for neighbor in neighbors(index, width, height) {
                self.cells[neighbor].number += 1;
            }
        }
    }

    pub(super) fn flag(&mut self, index: usize) -> bool {
        if !matches!(self.phase, Phase::Ready | Phase::Playing { .. })
            || self.cells().get(index).is_none_or(|cell| cell.revealed)
        {
            return false;
        }
        let cell = &mut self.cells[index];
        cell.flagged = !cell.flagged;
        if cell.flagged {
            self.flags += 1;
        } else {
            self.flags -= 1;
        }
        true
    }

    pub(super) fn reveal(&mut self, index: usize, now: u64) -> bool {
        let Some(&cell) = self.cells().get(index) else {
            return false;
        };
        if cell.flagged || !matches!(self.phase, Phase::Ready | Phase::Playing { .. }) {
            return false;
        }
        if self.phase == Phase::Ready {
            self.lay_mines(index);
            self.phase = Phase::Playing { started: now };
        }
        let (width, height, count) = self.level.dimensions();
        let adjacent = || neighbors(index, width, height);
        if cell.revealed
            && (cell.number == 0
                || adjacent().filter(|&i| self.cells[i].flagged).count()
                    != usize::from(cell.number))
        {
            return false;
        }

        let mut queue = [0u16; MAX];
        let mut len = 0;
        let mut cursor = 0;
        for candidate in core::iter::once(index)
            .filter(|_| !cell.revealed)
            .chain(adjacent().filter(|_| cell.revealed))
        {
            if self.expose(candidate, now, &mut queue, &mut len) {
                return true;
            }
        }
        while cursor < len {
            let current = usize::from(queue[cursor]);
            cursor += 1;
            for neighbor in neighbors(current, width, height) {
                // A zero has no mined neighbors.
                self.expose(neighbor, now, &mut queue, &mut len);
            }
        }
        if self.cleared == width * height - count {
            self.phase = Phase::Won {
                elapsed: self.elapsed(now),
            };
            for cell in &mut self.cells[..width * height] {
                cell.flagged = cell.mine;
            }
            self.flags = count;
        }
        true
    }

    /// Marks cells before queuing to bound the list to one entry per cell.
    /// Returns true when the candidate was a mine and play has ended.
    fn expose(&mut self, index: usize, now: u64, queue: &mut [u16; MAX], len: &mut usize) -> bool {
        let cell = &mut self.cells[index];
        if cell.revealed || cell.flagged {
            return false;
        }
        if cell.mine {
            self.phase = Phase::Lost {
                elapsed: self.elapsed(now),
                mine: index,
            };
            return true;
        }
        cell.revealed = true;
        self.cleared += 1;
        if cell.number == 0 {
            queue[*len] = index as u16;
            *len += 1;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_first_cell_is_safe_and_all_presets_have_the_requested_mines() {
        for level in Level::ALL {
            let (w, h, mines) = level.dimensions();
            for first in 0..w * h {
                let mut board = Board::new(level, first as u64);
                assert!(board.reveal(first, SECOND));
                assert_eq!(board.cells().iter().filter(|cell| cell.mine).count(), mines);
                assert!(board.cells[first].revealed);
                assert_eq!(board.cells[first].number, 0);
                assert!(neighbors(first, w, h).all(|i| board.cells[i].revealed));
            }
        }
    }

    #[test]
    fn correct_chord_reveals_and_incorrect_chord_can_lose() {
        for correct in [false, true] {
            let mut board = Board::new(Level::Beginner, 0);
            board.phase = Phase::Playing { started: SECOND };
            board.cells[0].revealed = true;
            board.cells[0].number = 1;
            board.cells[1].mine = true;
            board.cells[9].number = 1;
            board.cells[10].number = 1;
            assert!(!board.reveal(0, SECOND));
            board.flag(if correct { 1 } else { 9 });
            assert!(board.reveal(0, 2 * SECOND));
            if correct {
                assert!(board.cells[9].revealed && board.cells[10].revealed);
            } else {
                assert_eq!(
                    board.phase,
                    Phase::Lost {
                        elapsed: SECOND,
                        mine: 1
                    }
                );
            }
        }
    }

    #[test]
    fn flags_before_the_first_click_are_preserved_and_win_freezes_time() {
        let mut board = Board::new(Level::Beginner, 41);
        board.flag(0);
        assert!(!board.reveal(0, 0));
        assert_eq!(board.phase, Phase::Ready);
        board.reveal(40, 5 * SECOND);
        assert!(board.cells[0].flagged);
        board.flag(0);
        for i in 0..81 {
            if !board.cells[i].mine {
                board.reveal(i, 8 * SECOND);
            }
        }
        assert_eq!(
            board.phase,
            Phase::Won {
                elapsed: 3 * SECOND
            }
        );
        assert_eq!(board.elapsed(20 * SECOND), 3 * SECOND);
        assert_eq!(board.remaining(), 0);
    }
}
