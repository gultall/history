#![no_std]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

mod app_menu;
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
#[path = "card_games/cards_art.rs"]
mod cards_art;
mod clipboard_client;
mod clipboard_wire;
#[path = "card_games/deck.rs"]
mod deck;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "card_games/pine.rs"]
mod pine;
#[path = "card_games/scopa.rs"]
mod scopa;
#[path = "card_games/scopa_ui.rs"]
mod scopa_ui;
#[path = "card_games/score.rs"]
mod score;
#[path = "lib/shuffle.rs"]
mod shuffle;
#[path = "card_games/summit.rs"]
mod summit;
mod ui_dialogs;

use app_menu::{BAR_HEIGHT, Input, Item, Menu, MenuBar, Shortcut, fill, point};
use buffer::Buffer;
use cards_art::{Atlas, Deck};
use core::fmt::{self, Write};
use deck::{Card, Shuffle, in_mask};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use pine::Pine;
use scopa::{HumanPlay, Player, Scopa, human_play, match_score, winner};
use scopa_ui::{Answer, Flight, Prompt, VIEW_SCORE};
use score::Scores;
use summit::{Place, Summit};

const WIDTH: usize = 608;
const HEIGHT: usize = 420;
const INK: u32 = 0x00edf1f5;
const ORNAMENT: u32 = 0x00eed274;
const FIELD: u32 = 0x001c3936;
const SCOPA_FELT: u32 = 0x0033614e;
const SCOPA_RAIL: u32 = 0x0024443b;
const LABELS: [&str; 4] = ["Denari", "Coppe", "Spade", "Bastoni"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pine,
    Summit,
    Scopa,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Pine => "Pine Pairs",
            Self::Summit => "Summit Stacks",
            Self::Scopa => "Scopa",
        }
    }

    fn icon(self) -> &'static [u8] {
        match self {
            Self::Pine => include_bytes!("../config/icons/pine-pairs.png"),
            Self::Summit => include_bytes!("../config/icons/summit-stacks.png"),
            Self::Scopa => include_bytes!("../config/icons/scopa.png"),
        }
    }

    fn score_file(self) -> &'static [u8] {
        match self {
            Self::Pine => b"/.pine-pairs-scores-v1",
            Self::Summit => b"/.summit-stacks-scores-v1",
            Self::Scopa => b"/.scopa-scores-v1",
        }
    }
}

#[derive(Clone, Copy)]
enum Command {
    Exit,
    Deal,
    Restart,
    Scores,
}

const MENUS: &[Menu<Command>] = &[
    crate::app_menu::application!(
        if cfg!(pine_pairs) {
            "Pine Pairs"
        } else if cfg!(summit_stacks) {
            "Summit Stacks"
        } else {
            "Scopa"
        },
        if cfg!(pine_pairs) {
            crate::app_menu::metadata!(
                "Find the matching pairs of cards.",
                "../build/about-pine-pairs.rgba"
            )
        } else if cfg!(summit_stacks) {
            crate::app_menu::metadata!(
                "Build the four foundations by suit.",
                "../build/about-summit-stacks.rgba"
            )
        } else {
            crate::app_menu::metadata!(
                "Capture cards and sweep the table.",
                "../build/about-scopa.rgba"
            )
        },
        Command::Exit,
    ),
    Menu {
        about: None,
        label: "Game",
        parent: None,
        mnemonic: b'g',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::New,
                label: "New Deal",
                action: Some(Command::Deal),
                shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Restart This Deal",
                action: Some(Command::Restart),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "High Scores…",
                action: Some(Command::Scores),
                shortcut: None,
            },
        ],
    },
];

#[allow(clippy::large_enum_variant)] // Private bounded state for one complete deck.
enum Board {
    Pine(Pine),
    Summit(Summit),
    Scopa(Scopa),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Pine(usize),
    Summit(Place, usize),
    Hand(Card),
    DealScore,
    Back,
}

#[derive(Clone, Copy)]
struct Rect(usize, usize, usize, usize);

impl Rect {
    fn contains(self, point: (usize, usize)) -> bool {
        point.0 >= self.0
            && point.0 - self.0 < self.2
            && point.1 >= self.1
            && point.1 - self.1 < self.3
    }

    fn pressed(self, point: (usize, usize), view: (usize, usize)) -> bool {
        self.scale(view.0, view.1).contains(point)
    }

    fn scale(self, width: usize, height: usize) -> Self {
        let y = |value: usize| {
            BAR_HEIGHT
                + value.saturating_sub(BAR_HEIGHT) * height.saturating_sub(BAR_HEIGHT)
                    / (HEIGHT - BAR_HEIGHT)
        };
        let x = self.0 * width / WIDTH;
        let top = y(self.1);
        Self(
            x,
            top,
            (self.0 + self.2) * width / WIDTH - x,
            y(self.1 + self.3) - top,
        )
    }
}

const BACK: Rect = Rect(242, 286, 124, 33);

fn pine_slots() -> impl Iterator<Item = (usize, Rect)> {
    (0..pine::ROWS).flat_map(|row| {
        (0..row + 2).map(move |column| {
            let left = (WIDTH - ((row + 1) * 61 + 54)) / 2;
            (
                pine::row_start(row) + column,
                Rect(left + column * 61, 70 + row * 33, 54, 75),
            )
        })
    })
}

fn summit_slots() -> impl Iterator<Item = (Place, Rect)> {
    (0..summit::CELLS)
        .map(|i| (Place::Cell(i), Rect(24 + 65 * i, 67, 58, 79)))
        .chain((0..4).map(|i| (Place::Foundation(i), Rect(324 + 65 * i, 67, 58, 79))))
}

fn summit_column(game: &Summit, i: usize) -> impl Iterator<Item = (Option<Card>, Rect)> + '_ {
    let stack = game.column(i);
    let len = stack.len().max(1);
    let step = (165 / len.saturating_sub(1).max(1)).min(25);
    (0..len).map(move |row| {
        (
            stack.get(row).copied(),
            Rect(24 + 71 * i, 163 + row * step, 57, 78),
        )
    })
}

fn scopa_hand(game: &Scopa) -> impl Iterator<Item = (Card, Rect)> {
    let cards = game.hand(Player::Human);
    in_mask(cards).zip(centered_cards(cards.count_ones() as usize, 305, 66, 99, 8))
}

fn centered_cards(
    count: usize,
    y: usize,
    w: usize,
    h: usize,
    gap: usize,
) -> impl Iterator<Item = Rect> {
    let stride = w + gap;
    let left = (WIDTH - (count * stride).saturating_sub(gap)) / 2;
    (0..count).map(move |i| Rect(left + i * stride, y, w, h))
}

fn scopa_table(game: &Scopa) -> impl Iterator<Item = (Card, Rect)> {
    let count = game.table.count_ones() as usize;
    let (first, second, y, w, h) = if count <= 7 {
        (count, 0, 154, 63, 95)
    } else {
        let first = count.div_ceil(2);
        (first, count - first, 130, 47, 70)
    };
    let slots = centered_cards(first, y, w, h, 10).chain(centered_cards(second, y + 76, w, h, 10));
    in_mask(game.table).zip(slots)
}

struct Game {
    kind: Kind,
    board: Board,
    seed: u64,
    dealer: Player,
    selection: Option<Spot>,
    flight: Option<Flight>,
    prompt: Option<Prompt>,
    dialog_open: bool,
    match_before_deal: [u64; 2],
    press: Option<Spot>,
    last_click: Option<(Spot, (usize, usize), u64)>,
    double_click_ns: u64,
    notice: &'static str,
    menu: MenuBar,
    width: usize,
    height: usize,
    score_view: bool,
    score_error: bool,
    scores: Scores,
    save: Buffer<u32>,
    refresh_scores: bool,
    recorded: bool,
    dirty: bool,
    closed: bool,
}

impl Game {
    fn deal(kind: Kind, seed: u64, first: Player) -> Board {
        let mut rng = Shuffle::new(seed);
        match kind {
            Kind::Pine => Board::Pine(Pine::new(&mut rng)),
            Kind::Summit => Board::Summit(Summit::new(&mut rng)),
            Kind::Scopa => Board::Scopa(Scopa::new(&mut rng, first)),
        }
    }

    fn scopa_prompt(&self) -> Option<Prompt> {
        let Board::Scopa(board) = &self.board else {
            return None;
        };
        let deal = board.score()?;
        let previous = self.match_before_deal;
        Some(Prompt::Score {
            deal,
            previous,
            total: match_score(previous, deal.total()),
        })
    }

    fn next_deal(&mut self) {
        self.seed = p::monotonic_time() ^ self.seed.rotate_left(29);
        self.dealer = self.dealer.other();
        self.recorded = false;
        self.reset_deal();
    }

    fn reset_deal(&mut self) {
        self.last_click = None;
        self.board = Self::deal(self.kind, self.seed, self.dealer);
        self.score_view = false;
        self.selection = None;
        self.flight = None;
        self.prompt = None;
        self.notice = "";
        self.dirty = true;
    }

    fn animate(&mut self, card: Card, taken: u64) {
        if let Board::Scopa(board) = &self.board {
            self.flight = Flight::new(board, card, taken, p::monotonic_time());
            self.dirty = true;
        }
    }

    fn advance_scopa(&mut self, now: u64) {
        if let Some(flight) = &self.flight {
            self.dirty = true;
            if !flight.done(now) {
                return;
            }
            self.board = Board::Scopa(self.flight.take().unwrap().after);
            self.record_result();
            self.prompt = self.scopa_prompt();
        }
        if let Board::Scopa(board) = &self.board
            && let Some((card, taken)) = board.computer_choice()
        {
            self.animate(card, taken);
        }
    }

    fn finish_dialog(&mut self, prompt: Prompt, answer: Answer) {
        self.dialog_open = false;
        self.press = None;
        self.dirty = true;
        match (prompt, answer) {
            (Prompt::Capture { card, .. }, Answer::Capture(taken)) => self.animate(card, taken),
            (Prompt::Score { total, .. }, Answer::Continue) if winner(total).is_none() => {
                self.match_before_deal = total;
                self.next_deal();
            }
            _ => {}
        }
    }

    fn command(&mut self, action: Command) {
        self.dirty = true;
        self.press = None;
        match action {
            Command::Exit => self.closed = true,
            Command::Scores => {
                self.score_view = true;
                self.refresh_scores = true;
            }
            Command::Deal => {
                self.match_before_deal = [0; 2];
                self.next_deal();
            }
            Command::Restart => self.reset_deal(),
        }
    }

    fn hit(&self, at: (usize, usize)) -> Option<Spot> {
        let test = |rect: Rect| rect.pressed(at, (self.width, self.height));
        if self.score_view {
            return test(BACK).then_some(Spot::Back);
        }
        match &self.board {
            Board::Pine(game) => pine_slots()
                .filter(|&(i, rect)| game.card(i).is_some() && test(rect))
                .last()
                .map(|(i, _)| Spot::Pine(i)),
            Board::Summit(game) => summit_slots()
                .map(|(place, rect)| (Spot::Summit(place, 0), rect))
                .chain((0..summit::COLUMNS).flat_map(|i| {
                    summit_column(game, i)
                        .enumerate()
                        .map(move |(row, (_, rect))| (Spot::Summit(Place::Column(i), row), rect))
                }))
                .filter(|&(_, rect)| test(rect))
                .last()
                .map(|(spot, _)| spot),
            Board::Scopa(game) if game.finished => test(VIEW_SCORE).then_some(Spot::DealScore),
            Board::Scopa(game)
                if self.flight.is_none() && self.prompt.is_none() && game.turn == Player::Human =>
            {
                scopa_hand(game)
                    .find(|&(_, rect)| test(rect))
                    .map(|(card, _)| Spot::Hand(card))
            }
            Board::Scopa(_) => None,
        }
    }

    fn click(&mut self, spot: Spot) {
        self.dirty = true;
        if spot == Spot::Back {
            self.score_view = false;
            return;
        }
        self.notice = "";
        match (&mut self.board, spot) {
            (Board::Pine(game), Spot::Pine(index)) => {
                if !game.card(index).is_some_and(|(_, up)| up) {
                    return;
                }
                if let Some(Spot::Pine(first)) = self.selection.take() {
                    if first != index && !game.pair(first, index) {
                        self.notice = "Those ranks differ.";
                    }
                    if game.stuck() {
                        self.notice = "No exposed matches. Restart this deal or start a new one.";
                    }
                } else {
                    self.selection = Some(spot);
                }
            }
            (Board::Summit(game), Spot::Summit(place, row)) => {
                if let Some(Spot::Summit(from, start)) = self.selection.take() {
                    if (from, start) == (place, row) {
                        return;
                    }
                    if from != place && game.transfer(from, start, place) {
                        game.finish_if_possible();
                        self.record_result();
                        return;
                    }
                    if from != place {
                        self.notice = "That move does not fit the destination or available space.";
                    }
                }
                if game.selectable(place, row) {
                    self.selection = Some(spot);
                }
            }
            (Board::Scopa(board), Spot::Hand(card)) => match human_play(board.table, card) {
                HumanPlay::Automatic(taken) => self.animate(card, taken),
                HumanPlay::Choose(count) => {
                    self.prompt = Some(Prompt::Capture {
                        table: board.table,
                        card,
                        count,
                    });
                }
            },
            (Board::Scopa(_), Spot::DealScore) => self.prompt = self.scopa_prompt(),
            _ => {}
        }
        self.record_result();
    }

    fn record_result(&mut self) {
        if !self.recorded {
            let result = match &self.board {
                Board::Pine(game) if game.won() => Some(game.attempts),
                Board::Summit(game) if game.won() => Some(game.moves),
                Board::Scopa(game) => game.score().map(|deal| u32::from(deal.total()[0])),
                _ => None,
            };
            if let Some(result) = result {
                self.recorded = true;
                if self.save.reserve_additional(1).is_ok() {
                    self.save.push(result);
                } else {
                    self.scores.offer(result);
                    self.score_error = true;
                }
            }
        }
    }
}

impl WindowEvents for Game {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if (self.dialog_open || self.prompt.is_some() || self.flight.is_some())
            && !matches!(
                op,
                WINDOW_CONFIGURE | WINDOW_RESET | WINDOW_CLOSE | WINDOW_MENU_DISMISS
            )
        {
            if op == WINDOW_KEY {
                self.menu.track_suppressed_key(a, b);
            }
            return Ok(());
        }
        if matches!(op, WINDOW_CONFIGURE | WINDOW_RESET | WINDOW_KEY)
            || (op == WINDOW_BUTTON && b as u32 != u32::from(p::BTN_LEFT))
        {
            self.last_click = None;
        }
        if op == WINDOW_CLICK_INTERVAL {
            // The client supplies the session interval before every button edge.
            if self.double_click_ns != a {
                self.last_click = None;
                self.double_click_ns = a;
            }
            return Ok(());
        }
        let previous = self.menu;
        let input = self.menu.event(MENUS, (self.width, self.height), op, a, b);
        self.dirty |= !self.menu.same_view(&previous);
        match input {
            Input::Action(command) => {
                self.command(command);
                return Ok(());
            }
            Input::Consumed => {
                self.last_click = None;
                self.press = None;
                return Ok(());
            }
            Input::Pass => {}
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.width = a as usize;
                self.height = b as usize;
                self.press = None;
                self.dirty = true;
            }
            WINDOW_RESET => self.press = None,
            WINDOW_CLOSE => self.command(Command::Exit),
            WINDOW_KEY if a == 1 && b == 1 && self.score_view => {
                self.score_view = false;
                self.dirty = true;
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let position = point(a);
                let spot = position.and_then(|at| self.hit(at));
                if b >> 32 == 1 {
                    self.press = spot;
                } else if let Some(pressed) = self.press.take()
                    && spot == Some(pressed)
                    && let Some(at) = position
                {
                    let now = p::monotonic_time();
                    let double = self.last_click.take().is_some_and(|(last, (x, y), time)| {
                        last == pressed
                            && x.abs_diff(at.0) <= 5
                            && y.abs_diff(at.1) <= 5
                            && now.saturating_sub(time) <= self.double_click_ns
                    });
                    if double
                        && let (Board::Summit(game), Spot::Summit(place, row)) =
                            (&mut self.board, pressed)
                    {
                        self.selection = None;
                        self.notice = "";
                        self.dirty = true;
                        if game.quick_move(place, row) {
                            game.finish_if_possible();
                            self.record_result();
                        }
                    } else {
                        self.click(pressed);
                        if matches!(pressed, Spot::Summit(..)) && self.selection == Some(pressed) {
                            self.last_click = Some((pressed, at, now));
                        }
                    }
                } else {
                    self.last_click = None;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

struct Painter<'a> {
    pixels: &'a mut [u32],
    font: &'a mut Font,
    atlas: &'a Atlas,
    width: usize,
    height: usize,
}

impl Painter<'_> {
    fn shape(&mut self, rect: Rect, color: u32) {
        let Rect(x, y, w, h) = rect.scale(self.width, self.height);
        fill(self.pixels, self.width, (x, y, w, h), color);
    }

    fn text(&mut self, x: usize, y: usize, value: &str, color: u32) -> Result<()> {
        let Rect(x, y, _, _) = Rect(x, y, 0, 0).scale(self.width, self.height);
        let mut surface = Surface::new(self.pixels, self.width, self.height, self.width)?;
        surface.draw_line(self.font, 15, (x as i64, y as i64), value, color)?;
        Ok(())
    }

    fn slot(&mut self, rect: Rect, label: &str) -> Result<()> {
        self.shape(rect, 0x0053736d);
        self.shape(Rect(rect.0 + 1, rect.1 + 1, rect.2 - 2, rect.3 - 2), FIELD);
        self.text(rect.0 + 5, rect.1 + 20, label, INK)
    }

    fn card(&mut self, rect: Rect, card: Option<Card>, selected: bool, italian: bool) {
        let Rect(x, y, w, h) = rect;
        if selected {
            self.shape(Rect(x - 2, y - 2, w + 4, h + 4), ORNAMENT);
        }
        if italian {
            self.shape(Rect(x + 2, y + 3, w, h), 0x001e3d33);
        }
        self.shape(rect, if italian { 0x00abb2a4 } else { 0x000d2322 });
        let inset = Rect(x + 1, y + 1, w - 2, h - 2);
        let face = self.atlas.face(card);
        let Rect(left, top, columns, rows) = inset.scale(self.width, self.height);
        for dy in 0..rows.min(self.height.saturating_sub(top)) {
            let start = dy * cards_art::HEIGHT / rows * cards_art::WIDTH;
            for dx in 0..columns.min(self.width.saturating_sub(left)) {
                self.pixels[(top + dy) * self.width + left + dx] =
                    face.pixel(start + dx * cards_art::WIDTH / columns);
            }
        }
    }

    fn scopa_table(&mut self, board: &Scopa, game: &Game, now: u64) -> Result<()> {
        self.shape(Rect(0, BAR_HEIGHT, WIDTH, 104), SCOPA_RAIL);
        self.shape(Rect(0, 298, WIDTH, HEIGHT - 298), SCOPA_RAIL);
        self.shape(Rect(0, 127, WIDTH, 1), 0x00739a78);
        self.shape(Rect(0, 297, WIDTH, 1), 0x00739a78);
        let mut label = Label::new();
        self.text(23, 50, "Stock", INK)?;
        if board.has_stock() {
            self.card(Rect(23, 61, 35, 53), None, false, true);
        }
        let flight = game.flight.as_ref();
        let flying = flight.map(|f| f.card);
        for (card, rect) in scopa_ui::opponent(board) {
            if flying != Some(card) {
                self.card(rect, None, false, true);
            }
        }
        scopa_ui::draw_piles(self, board);
        for (player, name, y) in [
            (Player::Computer, "Computer", 55),
            (Player::Human, "You", 335),
        ] {
            self.text(
                23 + usize::from(player == Player::Computer) * 439,
                y,
                name,
                INK,
            )?;
            label.len = 0;
            let _ = write!(label, "{} captured", board.captured_count(player));
            self.text(
                23 + usize::from(player == Player::Computer) * 439,
                y + 20,
                label.text(),
                INK,
            )?;
            label.len = 0;
            let _ = write!(label, "{} sweeps", board.sweeps(player));
            self.text(
                23 + usize::from(player == Player::Computer) * 439,
                y + 40,
                label.text(),
                INK,
            )?;
        }
        let hidden = flight.map_or(0, |f| f.hidden(now));
        for (card, rect) in scopa_table(board) {
            if hidden & card.bit() == 0 {
                self.card(rect, Some(card), false, true);
            }
        }
        for (card, rect) in scopa_hand(board) {
            if flying != Some(card) {
                self.card(rect, Some(card), false, true);
            }
        }
        if let Some(play) = board.last_computer {
            label.len = 0;
            let _ = write!(
                label,
                "Last: {} {}",
                play.card.rank(),
                LABELS[usize::from(play.card.suit())]
            );
            self.text(462, 114, label.text(), ORNAMENT)?;
            if play.sweep {
                self.text(23, 116, "Scopa!", ORNAMENT)?;
            } else if play.taken != 0 {
                label.len = 0;
                let _ = write!(label, "Took {}", play.taken.count_ones());
                self.text(68, 112, label.text(), INK)?;
            }
        }
        label.len = 0;
        let total = board.score().map_or(game.match_before_deal, |deal| {
            match_score(game.match_before_deal, deal.total())
        });
        let _ = write!(label, "Match  {}–{}", total[0], total[1]);
        self.text(448, 408, label.text(), INK)?;
        if let Some(flight) = flight {
            flight.paint(board, self, now)?;
        } else if board.finished {
            self.text(223, 214, "Deal complete", ORNAMENT)?;
            if !game.notice.is_empty() {
                self.text(23, 282, game.notice, ORNAMENT)?;
            }
            self.button(VIEW_SCORE, "Deal score…")?;
        } else if game.notice.is_empty() {
            self.text(23, 282, "Click a card in your hand to play it.", INK)?;
        } else {
            self.text(23, 282, game.notice, ORNAMENT)?;
        }
        Ok(())
    }

    fn button(&mut self, rect: Rect, text: &str) -> Result<()> {
        let Rect(x, y, width, height) = rect.scale(self.width, self.height);
        crate::ui_font::Button::default().draw(
            self.pixels,
            (self.width, self.height),
            self.font,
            crate::desktop::PixelRect {
                x,
                y,
                width,
                height,
            },
            text,
        )
    }
}

struct Label {
    bytes: [u8; 120],
    len: usize,
}

impl Label {
    fn new() -> Self {
        Self {
            bytes: [0; 120],
            len: 0,
        }
    }
    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl Write for Label {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn paint(game: &Game, pixels: &mut [u32], font: &mut Font, atlas: &Atlas, now: u64) -> Result<()> {
    pixels.fill(if game.kind == Kind::Scopa {
        SCOPA_FELT
    } else {
        FIELD
    });
    let mut canvas = Painter {
        pixels,
        font,
        atlas,
        width: game.width,
        height: game.height,
    };
    let mut label = Label::new();
    if game.score_view {
        canvas.shape(Rect(166, 57, 276, 278), 0x00282f3a);
        canvas.text(242, 88, "High Scores", INK)?;
        canvas.text(
            200,
            111,
            match game.kind {
                Kind::Pine => "Pair attempts · fewest first",
                Kind::Summit => "Moves · fewest first",
                Kind::Scopa => "Points per deal · most first",
            },
            INK,
        )?;
        for (index, score) in game.scores.best.iter().flatten().enumerate() {
            label.len = 0;
            let _ = write!(label, "{}.   {score}", index + 1);
            canvas.text(251, 139 + index * 25, label.text(), INK)?;
        }
        if game.scores.best[0].is_none() {
            canvas.text(221, 169, "No completed deals.", INK)?;
        }
        canvas.button(BACK, "Back to game")?;
    } else {
        match &game.board {
            Board::Pine(board) => {
                let _ = write!(
                    label,
                    "Match two exposed cards of the same rank.   Attempts {}",
                    board.attempts
                );
                canvas.text(24, 52, label.text(), INK)?;
                for (index, rect) in pine_slots() {
                    if let Some((card, face)) = board.card(index) {
                        canvas.card(
                            rect,
                            face.then_some(card),
                            game.selection == Some(Spot::Pine(index)),
                            false,
                        );
                    }
                }
                let text = if board.won() {
                    "Tableau cleared!"
                } else {
                    game.notice
                };
                canvas.text(24, 402, text, ORNAMENT)?;
            }
            Board::Summit(board) => {
                let _ = write!(
                    label,
                    "Build from ace to king in each suit.   Moves {}",
                    board.moves
                );
                canvas.text(24, 50, label.text(), INK)?;
                for (place, rect) in summit_slots() {
                    if let Some(card) = board.top(place) {
                        canvas.card(
                            rect,
                            Some(card),
                            game.selection == Some(Spot::Summit(place, 0)),
                            false,
                        );
                    } else {
                        let name = match place {
                            Place::Cell(_) => "Hold",
                            Place::Foundation(_) => "Ace",
                            _ => "",
                        };
                        canvas.slot(rect, name)?;
                    }
                }
                for i in 0..summit::COLUMNS {
                    for (row, (card, rect)) in summit_column(board, i).enumerate() {
                        if let Some(card) = card {
                            canvas.card(
                                rect,
                                Some(card),
                                matches!(game.selection, Some(Spot::Summit(Place::Column(column), start)) if column == i && row >= start),
                                false,
                            );
                        } else {
                            canvas.slot(rect, "")?;
                        }
                    }
                }
                let text = if board.won() {
                    "All four foundations complete!"
                } else {
                    game.notice
                };
                canvas.text(24, 405, text, ORNAMENT)?;
            }
            Board::Scopa(board) => {
                canvas.scopa_table(board, game, now)?;
            }
        }
    }
    game.menu
        .paint(MENUS, pixels, game.width, game.height, font)
}

struct BoardFrame {
    drawing: Mapping,
    committed: Option<Mapping>,
    geometry: Option<(usize, usize)>,
}

impl BoardFrame {
    fn draw(&mut self, game: &Game, font: &mut Font, atlas: &Atlas, now: u64) -> Result<()> {
        let count = game.width * game.height;
        if self.drawing.size / 4 < count {
            self.committed = None;
            self.geometry = None;
            self.drawing = Mapping::new(count * 4)?;
        }
        // SAFETY: the drawing mapping is exclusively borrowed and covers the frame.
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(self.drawing.ptr.as_ptr().cast::<u32>(), count)
        };
        paint(game, pixels, font, atlas, now)
    }

    /// Cache the last committed Scopa frame. The two mappings exchange roles
    /// only after successful presentation. Memory pressure can disable patches.
    fn present(&mut self, client: &Client<Game>, size: (usize, usize), cache: bool) -> Result<()> {
        let (width, height) = size;
        let count = width * height;
        fn pixels_of(mapping: &Mapping, count: usize) -> &[u32] {
            assert!(mapping.size / 4 >= count);
            // SAFETY: the mapping is live and immutable for the borrow.
            unsafe { core::slice::from_raw_parts(mapping.ptr.as_ptr().cast::<u32>(), count) }
        }
        let pixels = pixels_of(&self.drawing, count);
        let previous = self
            .committed
            .as_ref()
            .filter(|_| self.geometry == Some(size));
        let full = || client.present(width, height, |i| pixels[i]);
        if let Some(previous) = previous {
            if let Some(rect) = frame_damage(pixels_of(previous, count), pixels, width) {
                if rect.width * rect.height * 3 >= count * 2 {
                    full()?;
                } else {
                    match client.patch(rect, |i| {
                        pixels[(rect.y + i / rect.width) * width + rect.x + i % rect.width]
                    }) {
                        Err(-22 | -12) => full()?,
                        result => result?,
                    }
                }
            }
        } else {
            full()?;
        }
        if cache {
            if self
                .committed
                .as_ref()
                .is_none_or(|mapping| mapping.size / 4 < count)
            {
                self.committed = Mapping::new(count * 4).ok();
            }
            if let Some(committed) = &mut self.committed {
                core::mem::swap(committed, &mut self.drawing);
                self.geometry = Some(size);
            }
        }
        Ok(())
    }
}

fn run(startup: &p::Startup, kind: Kind) -> Result<()> {
    let directory = application_directory(startup)?;
    let deck = if kind == Kind::Scopa {
        Deck::Neapolitan
    } else {
        Deck::French
    };
    let atlas = Atlas::load(deck)
        .inspect_err(|_| log(b"card game: could not load deck from /usr/share/cards\n"))?;
    let watchdog = Watchdog::start()?;
    // SAFETY: native entry retains the validated startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    let mut environment = p::Environment::new();
    // SAFETY: the entry continuation retains the validated shared startup record until join.
    unsafe { environment.from_startup(startup) }?;
    let mut path = Buffer::new();
    if let Some(home) = environment
        .get(b"HOME")?
        .filter(|home| home.starts_with(b"/"))
    {
        path.append(home)?;
        path.append(kind.score_file())?;
    }
    let mut scores = Scores::new(kind == Kind::Scopa);
    let score_error = path.is_empty() || scores.load(&path).is_err();
    let seed = p::monotonic_time();
    let board = Game::deal(kind, seed, Player::Human);
    let game = Game {
        kind,
        board,
        seed,
        dealer: Player::Human,
        selection: None,
        flight: None,
        prompt: None,
        dialog_open: false,
        match_before_deal: [0; 2],
        press: None,
        last_click: None,
        double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
        notice: "",
        menu: MenuBar::new(),
        width: WIDTH,
        height: HEIGHT,
        score_view: false,
        score_error,
        scores,
        save: Buffer::new(),
        refresh_scores: false,
        recorded: false,
        dirty: true,
        closed: false,
    };
    let client = if kind == Kind::Scopa {
        Client::connect_with_bulk(directory.0, game)?
    } else if kind == Kind::Summit {
        Client::connect_with_locks(directory.0, game)?
    } else {
        Client::connect(directory.0, game)?
    };
    client.open_with_icon(kind.title().as_bytes(), kind.icon())?;
    let mut next_keepalive = 0;
    let mut menu_published = false;
    let mut cadence = FrameClock::default();
    let mut frame = BoardFrame {
        drawing: Mapping::new(WIDTH * HEIGHT * 4)?,
        committed: None,
        geometry: None,
    };
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let menu_open = client.state.borrow().menu.is_open();
        if menu_open != menu_published {
            client.set_menu_state(menu_open)?;
            menu_published = menu_open;
            continue;
        }
        let changed = {
            let mut game = client.state.borrow_mut();
            if !game.closed {
                game.advance_scopa(now);
            }
            if core::mem::take(&mut game.refresh_scores) && !path.is_empty() {
                game.score_error = game.scores.load(&path).is_err();
            }
            while let Some(result) = game.save.pop() {
                if path.is_empty() || score::record(&path, result).is_err() {
                    game.score_error = true;
                }
                game.scores.offer(result);
            }
            if game.closed {
                return Ok(());
            }
            if core::mem::take(&mut game.dirty) {
                frame.draw(&game, &mut font, &atlas, now)?;
                Some((game.width, game.height))
            } else {
                None
            }
        };
        if let Some(size) = changed
            && let Err(error) = frame.present(&client, size, kind == Kind::Scopa)
        {
            return if client.state.borrow().closed {
                Ok(())
            } else {
                Err(error)
            };
        }
        if core::mem::take(&mut client.state.borrow_mut().score_error) {
            ui_dialogs::error_message(
                &client,
                &mut font,
                kind.title(),
                "Score storage is unavailable.",
            )?;
            continue;
        }
        let prompt = client.state.borrow_mut().prompt.take();
        if let Some(prompt) = prompt {
            client.state.borrow_mut().dialog_open = true;
            let answer = scopa_ui::dialog(&client, prompt, &mut font, &atlas);
            let mut game = client.state.borrow_mut();
            if game.closed {
                return Ok(());
            }
            match answer {
                Ok(answer) => game.finish_dialog(prompt, answer),
                Err(_) => {
                    game.finish_dialog(prompt, Answer::Cancel);
                    drop(game);
                    ui_dialogs::error_message(
                        &client,
                        &mut font,
                        "Scopa",
                        "Could not open the Scopa window. Please try again.",
                    )?;
                    log(b"Scopa: dialog could not be shown\n");
                }
            }
            next_keepalive = 0;
        } else if client.state.borrow().flight.is_some() {
            cadence.advance(now);
            if let Some(until) = cadence.deadline()
                && p::monotonic_time() < until
            {
                sleep_until(until)?;
            }
        } else {
            cadence.idle();
            if changed.is_none() {
                client.wait_event()?;
            }
        }
    }
}

#[cfg(not(test))]
entry!(cards_entry, worker);
#[cfg(not(test))]
extern "C" fn worker(startup: u64) -> ! {
    let kind = if cfg!(pine_pairs) {
        Kind::Pine
    } else if cfg!(summit_stacks) {
        Kind::Summit
    } else {
        Kind::Scopa
    };
    // SAFETY: the entry continuation owns the startup record and waits for this worker.
    let result = run(unsafe { &*(startup as *const p::Startup) }, kind);
    if result.is_err() {
        log(b"card game: could not open, update or present the window\n");
    }
    // SAFETY: run has released its thread-local resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 {
        return 2;
    }
    match thread_with_stack(cards_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: this owns the completion handle until synchronous join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("card game", info)
}
