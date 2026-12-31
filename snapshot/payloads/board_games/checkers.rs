//! English draughts rules. A turn may comprise several jumps by one piece.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Player,
    Computer,
}

impl Side {
    fn opposite(self) -> Self {
        match self {
            Self::Player => Self::Computer,
            Self::Computer => Self::Player,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) side: Side,
    pub(super) king: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Won,
    Lost,
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Move {
    pub(super) from: usize,
    pub(super) to: usize,
    captured: Option<usize>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Position {
    player: u32,
    computer: u32,
    kings: u32,
    computer_to_move: bool,
}

// Forty turns by each player without a capture or a man advancing.
const REVERSIBLE_LIMIT: usize = 80;

pub(super) struct Board {
    pub(super) cells: [Option<Piece>; 64],
    pub(super) turn: Side,
    pub(super) outcome: Option<Outcome>,
    pub(super) turns: u32,
    pub(super) chain: Option<usize>,
    history: [Position; REVERSIBLE_LIMIT + 1],
    history_len: usize,
}

impl Board {
    pub(super) fn new() -> Self {
        let mut board = Self {
            cells: core::array::from_fn(|i| {
                let (row, col) = (i / 8, i % 8);
                if (row + col) % 2 == 0 {
                    return None;
                }
                let side = match row {
                    0..=2 => Side::Computer,
                    5..=7 => Side::Player,
                    _ => return None,
                };
                Some(Piece { side, king: false })
            }),
            turn: Side::Player,
            outcome: None,
            turns: 0,
            chain: None,
            history: [Position::default(); REVERSIBLE_LIMIT + 1],
            history_len: 1,
        };
        board.history[0] = board.position();
        board
    }

    fn position(&self) -> Position {
        let mut position = Position {
            computer_to_move: self.turn == Side::Computer,
            ..Position::default()
        };
        for (square, piece) in self.cells.iter().enumerate() {
            if let Some(piece) = piece {
                let bit = 1 << (square / 2);
                match piece.side {
                    Side::Player => position.player |= bit,
                    Side::Computer => position.computer |= bit,
                }
                if piece.king {
                    position.kings |= bit;
                }
            }
        }
        position
    }

    fn moves_from(&self, from: usize, jump: bool) -> impl Iterator<Item = Move> + '_ {
        [(-1, -1), (-1, 1), (1, -1), (1, 1)]
            .into_iter()
            .filter_map(move |(dy, dx)| {
                let piece = self.cells[from].filter(|p| p.side == self.turn)?;
                if !piece.king && (dy < 0) != (piece.side == Side::Player) {
                    return None;
                }
                let (row, col) = ((from / 8) as i32, (from % 8) as i32);
                let square = |y, x| {
                    ((0..8).contains(&y) && (0..8).contains(&x)).then(|| (y * 8 + x) as usize)
                };
                let mid = square(row + dy, col + dx)?;
                let (to, captured) = if jump {
                    self.cells[mid].filter(|p| p.side != self.turn)?;
                    (square(row + 2 * dy, col + 2 * dx)?, Some(mid))
                } else {
                    (mid, None)
                };
                self.cells[to]
                    .is_none()
                    .then_some(Move { from, to, captured })
            })
    }

    pub(super) fn must_capture(&self) -> bool {
        (0..64).any(|from| self.moves_from(from, true).next().is_some())
    }

    pub(super) fn legal_moves(&self) -> impl Iterator<Item = Move> + '_ {
        let jump = self.chain.is_some() || self.must_capture();
        (0..64)
            .filter(move |&from| self.outcome.is_none() && self.chain.is_none_or(|i| i == from))
            .flat_map(move |from| self.moves_from(from, jump))
    }

    pub(super) fn play(&mut self, from: usize, to: usize) -> bool {
        let Some(step) = self.legal_moves().find(|m| (m.from, m.to) == (from, to)) else {
            return false;
        };
        self.apply(step);
        true
    }

    fn promotes(&self, piece: Piece, to: usize) -> bool {
        !piece.king && to / 8 == if piece.side == Side::Player { 0 } else { 7 }
    }

    fn apply(&mut self, step: Move) {
        let mut piece = self.cells[step.from].take().unwrap();
        let promoted = self.promotes(piece, step.to);
        if step.captured.is_some() || !piece.king {
            self.history_len = 0;
        }
        self.cells[step.to] = Some(piece);
        if let Some(victim) = step.captured {
            self.cells[victim] = None;
            if !promoted && self.moves_from(step.to, true).next().is_some() {
                self.chain = Some(step.to);
                return;
            }
        }
        if promoted {
            piece.king = true;
            self.cells[step.to] = Some(piece);
        }
        self.chain = None;
        self.turn = self.turn.opposite();
        self.turns = self.turns.saturating_add(1);

        if self.legal_moves().next().is_none() {
            self.outcome = Some(match self.turn {
                Side::Player => Outcome::Lost,
                Side::Computer => Outcome::Won,
            });
            return;
        }
        let position = self.position();
        if self.history_len == REVERSIBLE_LIMIT
            || self.history[..self.history_len]
                .iter()
                .filter(|&&old| old == position)
                .count()
                >= 2
        {
            self.outcome = Some(Outcome::Draw);
        } else {
            self.history[self.history_len] = position;
            self.history_len += 1;
        }
    }

    /// The opponent prefers promotion, then captures of kings, then the center.
    pub(super) fn computer_turn(&mut self) {
        while self.turn == Side::Computer && self.outcome.is_none() {
            let step = self.legal_moves().max_by_key(|step| {
                let piece = self.cells[step.from].unwrap();
                let takes_king = step
                    .captured
                    .and_then(|i| self.cells[i])
                    .is_some_and(|p| p.king);
                let row = (step.to / 8).abs_diff(3).min((step.to / 8).abs_diff(4));
                let col = (step.to % 8).abs_diff(3).min((step.to % 8).abs_diff(4));
                (self.promotes(piece, step.to), takes_king, 6 - row - col)
            });
            let Some(step) = step else { break };
            self.apply(step);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(player: &[(usize, bool)], computer: &[(usize, bool)]) -> Board {
        let mut board = Board::new();
        board.cells.fill(None);
        for (side, pieces) in [(Side::Player, player), (Side::Computer, computer)] {
            for &(i, king) in pieces {
                assert_eq!((i / 8 + i % 8) % 2, 1);
                board.cells[i] = Some(Piece { side, king });
            }
        }
        board.history[0] = board.position();
        board
    }

    #[test]
    fn jumps_are_global_and_kinging_ends_a_chain() {
        let mut board = position(
            &[(35, false), (46, false)],
            &[(26, false), (10, false), (12, false)],
        );
        assert!(!board.play(46, 37));
        assert!(board.play(35, 17));
        assert_eq!(board.chain, Some(17));
        assert!(!board.play(46, 37));
        assert!(board.play(17, 3));
        assert!(board.cells[3].unwrap().king);
        assert_eq!(board.turn, Side::Computer);
        assert_eq!(board.turns, 1);
    }

    #[test]
    fn repeated_positions_draw() {
        let mut board = position(&[(58, true)], &[(5, true)]);
        for _ in 0..2 {
            for (from, to) in [(58, 49), (5, 14), (49, 58), (14, 5)] {
                assert!(board.play(from, to));
            }
        }
        assert_eq!(board.outcome, Some(Outcome::Draw));
        assert_eq!(board.legal_moves().count(), 0);
    }

    #[test]
    fn immobile_opponent_loses() {
        let mut board = position(&[(51, false)], &[(56, false)]);
        assert!(board.play(51, 42));
        assert_eq!(board.outcome, Some(Outcome::Won));
    }
}
