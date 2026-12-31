//! Scopa's presentation state. The owning game loop drives both managed
//! connections serially and commits a move only after its animation ends.
use super::*;
use crate::scopa::{DealScore, captures, winner};

const MILLISECOND: u64 = 1_000_000;
const ARRIVE: u64 = 290 * MILLISECOND;
const REVEAL: u64 = 100 * MILLISECOND;
const COLLECT: u64 = 280 * MILLISECOND;
const SWEEP: u64 = 490 * MILLISECOND;
const MIDDLE: Rect = Rect(274, 157, 60, 91);
const REMAINDER: u64 = 260 * MILLISECOND;
pub(super) const VIEW_SCORE: Rect = Rect(448, 332, 130, 35);

pub(super) fn opponent(board: &Scopa) -> impl Iterator<Item = (Card, Rect)> {
    let hand = board.hand(Player::Computer);
    in_mask(hand).zip(centered_cards(hand.count_ones() as usize, 42, 48, 72, 7))
}

fn captured(player: Player) -> Rect {
    match player {
        Player::Human => Rect(140, 334, 34, 51),
        Player::Computer => Rect(408, 54, 34, 51),
    }
}

fn travel(a: Rect, b: Rect, elapsed: u64, duration: u64) -> Rect {
    const UNIT: u64 = 1024;
    let t = elapsed.min(duration) * UNIT / duration;
    // Cubic easing starts and lands at rest, with deterministic subpixel progress.
    let t = t * t * (3 * UNIT - 2 * t) / (UNIT * UNIT);
    let between =
        |a: usize, b: usize| ((a as u64 * (UNIT - t) + b as u64 * t + UNIT / 2) / UNIT) as usize;
    Rect(
        between(a.0, b.0),
        between(a.1, b.1),
        between(a.2, b.2),
        between(a.3, b.3),
    )
}

pub(super) struct Flight {
    pub(super) after: Scopa,
    pub(super) player: Player,
    pub(super) card: Card,
    pub(super) taken: u64,
    sweep: bool,
    remainder: u64,
    start: u64,
}

impl Flight {
    pub(super) fn new(before: &Scopa, card: Card, taken: u64, now: u64) -> Option<Self> {
        let mut after = *before;
        if !after.play(card, taken) {
            return None;
        }
        let sweep = after.sweeps(before.turn) != before.sweeps(before.turn);
        let remainder = if after.finished {
            (before.table & !taken) | if taken == 0 { card.bit() } else { 0 }
        } else {
            0
        };
        Some(Self {
            after,
            player: before.turn,
            card,
            taken,
            sweep,
            remainder,
            start: now,
        })
    }

    fn collect_at(&self) -> u64 {
        ARRIVE + REVEAL
    }

    fn remainder_at(&self) -> u64 {
        self.collect_at() + COLLECT
    }

    pub(super) fn done(&self, now: u64) -> bool {
        let extra = if self.sweep {
            SWEEP
        } else if self.remainder != 0 {
            REMAINDER
        } else {
            0
        };
        now.saturating_sub(self.start) >= self.remainder_at() + extra
    }

    fn elapsed(&self, now: u64) -> u64 {
        now.saturating_sub(self.start)
    }

    pub(super) fn hidden(&self, now: u64) -> u64 {
        let elapsed = self.elapsed(now);
        if elapsed >= self.remainder_at() {
            self.taken | self.remainder
        } else if elapsed >= self.collect_at() {
            self.taken
        } else {
            0
        }
    }

    pub(super) fn paint(&self, board: &Scopa, canvas: &mut Painter<'_>, now: u64) -> Result<()> {
        let elapsed = self.elapsed(now);
        let dock = captured(self.player);
        if elapsed < self.collect_at() {
            let source = match self.player {
                Player::Human => scopa_hand(board).find(|(c, _)| *c == self.card),
                Player::Computer => opponent(board).find(|(c, _)| *c == self.card),
            }
            .expect("the animated card is still in the source hand")
            .1;
            let visible = self.player == Player::Human || elapsed >= ARRIVE / 2;
            canvas.card(
                travel(source, MIDDLE, elapsed, ARRIVE),
                visible.then_some(self.card),
                true,
                true,
            );
        } else if elapsed < self.remainder_at() {
            let progress = elapsed - self.collect_at();
            if self.taken != 0 {
                for (index, (card, rect)) in scopa_table(board)
                    .filter(|(c, _)| self.taken & c.bit() != 0)
                    .enumerate()
                {
                    let delay = index.min(5) as u64 * 12 * MILLISECOND;
                    canvas.card(
                        travel(rect, dock, progress.saturating_sub(delay), COLLECT - delay),
                        Some(card),
                        false,
                        true,
                    );
                }
                canvas.card(
                    travel(MIDDLE, dock, progress, COLLECT),
                    Some(self.card),
                    false,
                    true,
                );
            } else {
                let target = scopa_table(&self.after)
                    .find(|(c, _)| *c == self.card)
                    .map_or(MIDDLE, |(_, rect)| rect);
                canvas.card(
                    travel(MIDDLE, target, progress, COLLECT),
                    Some(self.card),
                    false,
                    true,
                );
            }
        } else if self.sweep {
            canvas.card(dock, None, false, true);
            broom(canvas, elapsed - self.remainder_at())?;
        } else if self.remainder != 0 {
            if self.taken != 0 {
                canvas.card(dock, None, false, true);
            }
            let progress = elapsed - self.remainder_at();
            let dock = captured(self.after.last_capture());
            for (card, rect) in scopa_table(board).filter(|(c, _)| self.remainder & c.bit() != 0) {
                canvas.card(
                    travel(rect, dock, progress, REMAINDER),
                    Some(card),
                    false,
                    true,
                );
            }
            if self.remainder & self.card.bit() != 0 {
                canvas.card(
                    travel(MIDDLE, dock, progress, REMAINDER),
                    Some(self.card),
                    false,
                    true,
                );
            }
        }
        Ok(())
    }
}

fn broom(canvas: &mut Painter<'_>, elapsed: u64) -> Result<()> {
    let Rect(x, y, _, _) = travel(Rect(85, 218, 1, 1), Rect(450, 206, 1, 1), elapsed, SWEEP);
    for i in 0..10 {
        let drift = (elapsed / (15 * MILLISECOND)) as usize;
        let left = x.saturating_sub(5 + i * 8 + drift);
        let top = y + 37 - (i * 13 % 22) - drift / 3;
        let size = 2 + (i % 3);
        canvas.shape(Rect(left, top, size, size), 0x00d6c7a1);
    }
    for i in 0..42 {
        canvas.shape(Rect(x + 10 + i, y - i, 4, 4), 0x00b97d42);
    }
    for i in 0..12 {
        canvas.shape(Rect(x + 12 - i, y + i, 19 + i, 2), 0x00dfbc6b);
    }
    canvas.shape(Rect(x + 10, y + 1, 22, 3), 0x00874a36);
    canvas.text(266, 171, "Scopa!", ORNAMENT)
}

pub(super) fn draw_piles(canvas: &mut Painter<'_>, board: &Scopa) {
    for player in [Player::Human, Player::Computer] {
        if board.captured_count(player) != 0 {
            canvas.card(captured(player), None, false, true);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Prompt {
    Capture {
        table: u64,
        card: Card,
        count: usize,
    },
    Score {
        deal: DealScore,
        previous: [u64; 2],
        total: [u64; 2],
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Answer {
    Cancel,
    Capture(u64),
    Continue,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Take(u64),
    Previous,
    Next,
    Close,
    Continue,
}

const PAGE: usize = 3;
const DIALOG_SIZE: (usize, usize) = (470, 216);
const PREVIOUS: Rect = Rect(24, 364, 126, 36);
const NEXT: Rect = Rect(158, 364, 126, 36);
const CLOSE: Rect = Rect(452, 364, 130, 36);
const CONTINUE: Rect = Rect(259, 364, 181, 36);

struct Dialog {
    prompt: Prompt,
    view: (usize, usize),
    page: usize,
    pressed: Option<Control>,
    answer: Option<Answer>,
    dirty: bool,
}

impl Dialog {
    fn choices(&self, mut visit: impl FnMut(usize, Rect, u64)) {
        let Prompt::Capture { table, card, .. } = self.prompt else {
            return;
        };
        let mut index = 0usize;
        captures(table, card, |mask| {
            if let Some(row) = index
                .checked_sub(self.page * PAGE)
                .filter(|&row| row < PAGE)
            {
                visit(index, Rect(24, 79 + row * 90, 558, 82), mask);
            }
            index += 1;
        });
    }

    fn hit(&self, point: (usize, usize)) -> Option<Control> {
        let hit = |rect: Rect| rect.pressed(point, self.view);
        if hit(CLOSE) {
            return Some(Control::Close);
        }
        match self.prompt {
            Prompt::Score { total, .. } => {
                (winner(total).is_none() && hit(CONTINUE)).then_some(Control::Continue)
            }
            Prompt::Capture { count, .. } => {
                if self.page > 0 && hit(PREVIOUS) {
                    return Some(Control::Previous);
                }
                if (self.page + 1) * PAGE < count && hit(NEXT) {
                    return Some(Control::Next);
                }
                let mut picked = None;
                self.choices(|_, rect, cards| {
                    if hit(rect) {
                        picked = Some(Control::Take(cards));
                    }
                });
                picked
            }
        }
    }

    fn paint(&self, pixels: &mut [u32], font: &mut Font, atlas: &Atlas) -> Result<()> {
        pixels.fill(0x0024443b);
        let (width, height) = self.view;
        fill(
            pixels,
            width,
            (0, 0, width, BAR_HEIGHT.min(height)),
            0x00385047,
        );
        let mut canvas = Painter {
            pixels,
            font,
            atlas,
            width,
            height,
        };
        match self.prompt {
            Prompt::Capture { card, count, .. } => {
                let mut heading = Label::new();
                let _ = write!(
                    heading,
                    "Choose a capture for {} {}",
                    card.rank(),
                    LABELS[usize::from(card.suit())]
                );
                canvas.text(24, 55, heading.text(), INK)?;
                let mut result = Ok(());
                self.choices(|index, rect, mask| {
                    if result.is_err() {
                        return;
                    }
                    canvas.shape(rect, SCOPA_FELT);
                    let mut label = Label::new();
                    let _ = write!(label, "{}", index + 1);
                    result = canvas.text(rect.0 + 13, rect.1 + 46, label.text(), INK);
                    for (column, card) in in_mask(mask).enumerate() {
                        canvas.card(
                            Rect(rect.0 + 52 + column * 46, rect.1 + 4, 30, 72),
                            Some(card),
                            false,
                            true,
                        );
                    }
                });
                result?;
                if self.page > 0 {
                    canvas.button(PREVIOUS, "Previous")?;
                }
                if (self.page + 1) * PAGE < count {
                    canvas.button(NEXT, "Next")?;
                }
                canvas.button(CLOSE, "Cancel")?;
            }
            Prompt::Score {
                deal,
                previous,
                total,
            } => {
                score_card(&mut canvas, deal, previous, total)?;
                if winner(total).is_none() {
                    canvas.button(CONTINUE, "Continue match")?;
                }
                canvas.button(CLOSE, "Close")?;
            }
        }
        Ok(())
    }
}

fn score_card(
    canvas: &mut Painter<'_>,
    deal: DealScore,
    previous: [u64; 2],
    total: [u64; 2],
) -> Result<()> {
    canvas.text(24, 55, "Deal breakdown", INK)?;
    canvas.text(273, 55, "You", INK)?;
    canvas.text(423, 55, "Computer", INK)?;
    let labels = [
        "Carte",
        "Denari",
        "Settebello",
        "Primiera",
        "Napola",
        "Scope",
    ];
    for (row, name) in labels.into_iter().enumerate() {
        let row_y = 88 + row * 32;
        canvas.text(24, row_y, name, INK)?;
        for (i, x) in [273, 423].into_iter().enumerate() {
            let mut label = Label::new();
            let points = deal.points[row][i];
            match row {
                0 => write!(label, "{points} pt  ({} cards)", deal.cards[i]),
                1 => write!(label, "{points} pt  ({} coins)", deal.denari[i]),
                3 => match deal.primiera[i] {
                    Some(raw) => write!(label, "{points} pt  ({raw})"),
                    None => write!(label, "{points} pt  (incomplete)"),
                },
                _ => write!(label, "{points} pt"),
            }
            .ok();
            canvas.text(x, row_y, label.text(), INK)?;
        }
    }
    for (y, description, values) in [
        (280, "This deal", deal.total().map(u64::from)),
        (316, "Before this deal", previous),
        (352, "Match total", total),
    ] {
        canvas.text(24, y, description, ORNAMENT)?;
        for (i, x) in [273, 423].into_iter().enumerate() {
            let mut label = Label::new();
            let _ = write!(label, "{}", values[i]);
            canvas.text(x, y, label.text(), ORNAMENT)?;
        }
    }
    let notice = match winner(total) {
        Some(Player::Human) => "You win the match!",
        Some(Player::Computer) => "Computer wins the match.",
        None if total[0] == total[1] && total[0] >= 11 => "Match tied",
        None => "Target: 11 with a lead",
    };
    canvas.text(24, 389, notice, INK)
}

impl WindowEvents for Dialog {
    fn closed(&self) -> bool {
        false // Close is a dialog answer, including during a presentation request.
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.view = (a as usize, b as usize);
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_RESET => self.pressed = None,
            WINDOW_CLOSE | WINDOW_KEY if op == WINDOW_CLOSE || (a == 1 && b == 1) => {
                self.answer = Some(Answer::Cancel);
            }
            WINDOW_BUTTON if self.answer.is_none() && b as u32 == u32::from(p::BTN_LEFT) => {
                let choice = point(a).and_then(|point| self.hit(point));
                if b >> 32 == 1 {
                    self.pressed = choice;
                } else if let Some(pressed) = self.pressed.take()
                    && choice == Some(pressed)
                {
                    match pressed {
                        Control::Close => self.answer = Some(Answer::Cancel),
                        Control::Continue => self.answer = Some(Answer::Continue),
                        Control::Take(cards) => self.answer = Some(Answer::Capture(cards)),
                        Control::Previous => {
                            self.page -= 1;
                            self.dirty = true;
                        }
                        Control::Next => {
                            self.page += 1;
                            self.dirty = true;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Keep the board alive during the dialog. Its acknowledged menu-state request
/// drains queued board events, including title-bar Close, without a second
/// watchdog or concurrent requests. The compositor's heartbeats wake the dialog.
pub(super) fn dialog(
    parent: &Client<Game>,
    prompt: Prompt,
    font: &mut Font,
    atlas: &Atlas,
) -> Result<Answer> {
    let title: &[u8] = match prompt {
        Prompt::Capture { .. } => b"Scopa - Capture",
        Prompt::Score { .. } => b"Scopa - Deal score",
    };
    let size = DIALOG_SIZE;
    let client = Client::connect_owned(
        parent,
        Dialog {
            prompt,
            view: size,
            page: 0,
            pressed: None,
            answer: None,
            dirty: true,
        },
        0,
    )?;
    client.open(title)?;
    let mut storage = Mapping::new(size.0 * size.1 * 4)?;
    let mut next_keepalive = 0;
    loop {
        let now = p::monotonic_time();
        if now >= next_keepalive {
            parent.set_menu_state(false)?;
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 4);
        }
        let draw = {
            let mut dialog = client.state.borrow_mut();
            if let Some(answer) = dialog.answer {
                parent.set_menu_state(false)?;
                return Ok(answer);
            }
            if core::mem::take(&mut dialog.dirty) {
                let (w, h) = dialog.view;
                let count = w * h;
                if storage.size / 4 < count {
                    storage = Mapping::new(count * 4)?;
                }
                // SAFETY: this is the live private frame mapping sized for the view.
                let pixels = unsafe {
                    core::slice::from_raw_parts_mut(storage.ptr.as_ptr().cast::<u32>(), count)
                };
                dialog.paint(pixels, font, atlas)?;
                Some((w, h, &*pixels))
            } else {
                None
            }
        };
        if let Some((w, h, pixels)) = draw {
            client.present(w, h, |i| pixels[i])?;
        } else {
            client.wait_event()?;
        }
    }
}
