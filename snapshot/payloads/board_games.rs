#![no_std]

mod app_menu;
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
#[path = "board_games/checkers.rs"]
mod checkers;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)] // Only the standard score file operations are used here.
mod fs;
#[path = "board_games/layout.rs"]
#[allow(dead_code)] // Shared layout constants are also exercised by host tests.
mod layout;
#[path = "board_games/mines.rs"]
mod mines;
#[path = "card_games/score.rs"]
mod score;
#[path = "lib/shuffle.rs"]
mod shuffle;
#[path = "board_games/sprites.rs"]
mod sprites;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // This client opens the shared font using the retained HOME.
mod ui_font;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut, fill, point};
use buffer::Buffer;
use checkers::{Outcome, Side};
use core::fmt::{self, Write};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use layout::Grid;
use mines::{Level, Phase, SECOND};
use score::Scores;

const BACKGROUND: u32 = 0x00202832;
const INK: u32 = 0x00edf1f5;
const MUTED: u32 = 0x00b7c7d9;
const ACCENT: u32 = 0x00f4cb79;
const LEFT: u32 = p::BTN_LEFT as u32;
const RIGHT: u32 = LEFT + 1;
const SCORE_FILES: [&[u8]; 4] = [
    b"/.checkers-scores-v1",
    b"/.minesweeper-beginner-v1",
    b"/.minesweeper-intermediate-v1",
    b"/.minesweeper-expert-v1",
];
const MATCH_TURNS: u32 = (1 << 30) - 1;

#[derive(Clone, Copy)]
enum Command {
    Exit,
    New,
    Scores,
    Level(Level),
}

const APP: Menu<Command> = crate::app_menu::application!(
    if cfg!(checkers_app) {
        "Checkers"
    } else {
        "Minesweeper"
    },
    if cfg!(checkers_app) {
        crate::app_menu::metadata!(
            "Jump and capture the opposing pieces.",
            "../build/about-checkers.rgba"
        )
    } else {
        crate::app_menu::metadata!(
            "Clear the board without hitting a mine.",
            "../build/about-minesweeper.rgba"
        )
    },
    Command::Exit,
);
const NEW_GAME: Item<'static, Command> = Item {
    icon: crate::app_menu::MenuIcon::New,
    label: "New Game",
    action: Some(Command::New),
    shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
};
const CHECKERS_MENUS: &[Menu<Command>] = &[
    APP,
    Menu {
        about: None,
        label: "Game",
        parent: None,
        mnemonic: b'g',
        items: &[
            NEW_GAME,
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "High Scores…",
                action: Some(Command::Scores),
                shortcut: None,
            },
        ],
    },
];
const MINES_MENUS: &[Menu<Command>] = &[
    APP,
    Menu {
        about: None,
        label: "Game",
        parent: None,
        mnemonic: b'g',
        items: &[
            NEW_GAME,
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Beginner",
                action: Some(Command::Level(Level::Beginner)),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Intermediate",
                action: Some(Command::Level(Level::Intermediate)),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Expert",
                action: Some(Command::Level(Level::Expert)),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Best Times…",
                action: Some(Command::Scores),
                shortcut: None,
            },
        ],
    },
];

#[allow(clippy::large_enum_variant)] // Each fixed-size board owns one puzzle or match.
enum Game {
    Checkers(checkers::Board),
    Mines(mines::Board),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Cell(usize),
    Back,
}

struct Window {
    game: Game,
    size: (usize, usize),
    selected: Option<usize>,
    press: Option<(Target, u32)>,
    menu: MenuBar,
    last_seconds: u64,
    show_scores: bool,
    refresh_scores: bool,
    score_error: [bool; 4],
    scores: [Scores; 4],
    pending: Buffer<(usize, u32)>,
    dirty: bool,
    closed: bool,
}

impl Window {
    fn menus(&self) -> &'static [Menu<Command>] {
        match self.game {
            Game::Checkers(_) => CHECKERS_MENUS,
            Game::Mines(_) => MINES_MENUS,
        }
    }

    fn grid(&self) -> Grid {
        match &self.game {
            Game::Checkers(_) => Grid::checkers(self.size),
            Game::Mines(game) => {
                let (cols, rows, _) = game.level.dimensions();
                Grid::mines(self.size, cols, rows)
            }
        }
    }

    fn back_y(&self) -> usize {
        self.size.1.saturating_sub(39).min(286)
    }

    fn hit(&self, at: (usize, usize)) -> Option<Target> {
        if self.show_scores {
            return (at.0 >= 18
                && at.0 < 155
                && at.1 >= self.back_y()
                && at.1 < self.back_y() + 30)
                .then_some(Target::Back);
        }
        self.grid().hit(at).map(Target::Cell)
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Exit => self.closed = true,
            Command::Scores => {
                self.show_scores = true;
                self.refresh_scores = true;
            }
            Command::New | Command::Level(_) => {
                self.game = match &self.game {
                    Game::Checkers(_) => Game::Checkers(checkers::Board::new()),
                    Game::Mines(game) => {
                        let level = match command {
                            Command::Level(level) => level,
                            _ => game.level,
                        };
                        Game::Mines(mines::Board::new(level, p::monotonic_time()))
                    }
                };
                self.last_seconds = 0;
                self.show_scores = false;
                self.selected = None;
            }
        }
        self.press = None;
        self.dirty = true;
    }

    fn save(&mut self, index: usize, record: u32) {
        if self.pending.reserve_additional(1).is_ok() {
            self.pending.push((index, record));
        } else {
            self.score_error[index] = true;
        }
    }

    fn click(&mut self, target: Target, button: u32) {
        match (target, &mut self.game) {
            (Target::Back, _) if button == LEFT => {
                self.show_scores = false;
                self.dirty = true;
            }
            (Target::Cell(index), Game::Checkers(board))
                if button == LEFT && board.outcome.is_none() =>
            {
                if let Some(from) = self.selected
                    && board.play(from, index)
                {
                    if board.chain.is_none() {
                        board.computer_turn();
                    }
                    self.selected = board.chain;
                    if let Some(outcome) = board.outcome {
                        let rank = match outcome {
                            Outcome::Won => 3,
                            Outcome::Draw => 2,
                            Outcome::Lost => 1,
                        };
                        // Rank outcomes first, then shorter matches of equal outcome.
                        let value = (rank << 30) | (MATCH_TURNS - board.turns.min(MATCH_TURNS));
                        self.save(0, value);
                    }
                } else if board.chain.is_none() {
                    self.selected = if self.selected != Some(index)
                        && board.legal_moves().any(|m| m.from == index)
                    {
                        Some(index)
                    } else {
                        None
                    };
                }
                self.dirty = true;
            }
            (Target::Cell(index), Game::Mines(board)) => {
                let played = if button == LEFT {
                    board.reveal(index, p::monotonic_time())
                } else {
                    board.flag(index)
                };
                self.dirty |= played;
                if played && let Phase::Won { elapsed } = board.phase {
                    let index = Level::ALL
                        .iter()
                        .position(|&level| level == board.level)
                        .unwrap()
                        + 1;
                    let seconds = u32::try_from(elapsed / SECOND).unwrap_or(u32::MAX);
                    self.save(index, seconds);
                }
            }
            _ => {}
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        let previous = self.menu;
        match self.menu.event(self.menus(), self.size, op, a, b) {
            Input::Action(command) => {
                self.command(command);
                return Ok(());
            }
            Input::Consumed => {
                self.press = None;
                self.dirty |= !self.menu.same_view(&previous);
                return Ok(());
            }
            Input::Pass => self.dirty |= !self.menu.same_view(&previous),
        }
        match op {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.press = None;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.command(Command::Exit),
            WINDOW_RESET => self.press = None,
            WINDOW_BUTTON_CANCEL => {
                if self
                    .press
                    .is_some_and(|(_, button)| a & (1 << (button - LEFT)) != 0)
                {
                    self.press = None;
                }
            }
            WINDOW_KEY if a == 1 && b == 1 && self.show_scores => self.click(Target::Back, LEFT),
            WINDOW_BUTTON if matches!(b as u32, LEFT | RIGHT) => {
                let button = b as u32;
                let target = point(a).and_then(|at| self.hit(at));
                if b >> 32 == 1 {
                    self.press = target.map(|target| (target, button));
                } else if let Some((pressed, pressed_button)) = self.press.take()
                    && button == pressed_button
                    && target == Some(pressed)
                {
                    self.click(pressed, button);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

struct Label {
    bytes: [u8; 96],
    len: usize,
}

impl Write for Label {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.len + value.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(value.as_bytes());
        self.len = end;
        Ok(())
    }
}

struct Paint<'a> {
    pixels: &'a mut [u32],
    size: (usize, usize),
    font: &'a mut Font,
}

impl Paint<'_> {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        fill(self.pixels, self.size.0, (x, y, w, h), color);
    }

    fn line(&mut self, x: usize, y: usize, value: &str, color: u32, px: u32) -> Result<()> {
        Surface::new(self.pixels, self.size.0, self.size.1, self.size.0)?.draw_line(
            self.font,
            px,
            (x as i64, y as i64),
            value,
            color,
        )?;
        Ok(())
    }

    fn formatted(
        &mut self,
        x: usize,
        y: usize,
        value: fmt::Arguments<'_>,
        color: u32,
    ) -> Result<()> {
        let mut label = Label {
            bytes: [0; 96],
            len: 0,
        };
        label.write_fmt(value).map_err(|_| -75)?;
        self.line(
            x,
            y,
            core::str::from_utf8(&label.bytes[..label.len]).unwrap(),
            color,
            16,
        )
    }

    fn sprite(&mut self, sprite: sprites::Sprite, x: usize, y: usize, tile: usize) {
        sprite.blit(self.pixels, self.size, x, y, tile);
    }

    fn resize_notice(&mut self, grid: Grid) -> Result<()> {
        let (w, h) = self.size;
        let top = layout::BOARD_TOP;
        if w <= 24 || h <= top + 16 {
            return Ok(());
        }
        let box_w = w.saturating_sub(36).min(360);
        let box_h = h.saturating_sub(top + 18).min(108);
        let box_x = w.saturating_sub(box_w) / 2;
        let box_y = top + h.saturating_sub(top + box_h) / 3;
        self.rect(box_x, box_y, box_w, box_h, 0x002b3644);
        if box_w > 2 && box_h > 2 {
            self.rect(box_x + 1, box_y + 1, box_w - 2, box_h - 2, 0x00182029);
        }
        let (min_w, min_h) = grid.min_window_size();
        let text_x = box_x + 14;
        if box_h >= 34 {
            self.line(text_x, box_y + 28, "Resize window to play", ACCENT, 15)?;
        }
        if box_h >= 60 {
            self.formatted(
                text_x,
                box_y + 54,
                format_args!("Need at least {min_w}x{min_h} px"),
                INK,
            )?;
        }
        if box_h >= 84 {
            self.line(text_x, box_y + 80, "Game state is preserved", MUTED, 13)?;
        }
        Ok(())
    }

    fn checkers(&mut self, window: &Window, board: &checkers::Board) -> Result<()> {
        let status = match (board.outcome, board.chain) {
            (Some(Outcome::Won), _) => "You won",
            (Some(Outcome::Lost), _) => "Computer won",
            (Some(Outcome::Draw), _) => "Draw",
            (None, Some(_)) => "Continue jumping with the selected checker",
            (None, None) if board.must_capture() => "Your turn · Capture required",
            (None, None) => "Your turn · You play ivory",
        };
        self.line(18, 51, status, INK, 17)?;
        let grid = window.grid();
        if !grid.playable() {
            return self.resize_notice(grid);
        }
        let n = grid.tile;
        let mut destinations = [false; 64];
        for step in board.legal_moves() {
            if window.selected == Some(step.from) {
                destinations[step.to] = true;
            }
        }
        for (i, (piece, destination)) in board.cells.iter().zip(destinations).enumerate() {
            let (x, y) = grid.cell(i);
            let square = if (i / 8 + i % 8) % 2 == 0 {
                sprites::CHECKERS_LIGHT
            } else {
                sprites::CHECKERS_DARK
            };
            self.sprite(square, x, y, n);
            if window.selected == Some(i) {
                self.sprite(sprites::CHECKERS_SELECTED, x, y, n);
            }
            if let Some(piece) = piece {
                let art = match (piece.side, piece.king) {
                    (Side::Player, false) => sprites::CHECKERS_IVORY,
                    (Side::Player, true) => sprites::CHECKERS_IVORY_KING,
                    (Side::Computer, false) => sprites::CHECKERS_CRIMSON,
                    (Side::Computer, true) => sprites::CHECKERS_CRIMSON_KING,
                };
                self.sprite(art, x, y, n);
            } else if destination {
                self.sprite(sprites::CHECKERS_LEGAL, x, y, n);
            }
        }
        Ok(())
    }

    fn mines(&mut self, window: &Window, board: &mines::Board) -> Result<()> {
        let status = match board.phase {
            Phase::Ready => "Choose a tile",
            Phase::Playing { .. } => "In play",
            Phase::Won { .. } => "You won",
            Phase::Lost { .. } => "Mine hit",
        };
        self.formatted(
            18,
            47,
            format_args!(
                "{}   ·   {} mines left   ·   {} s",
                board.level.label(),
                board.remaining(),
                window.last_seconds
            ),
            INK,
        )?;
        self.line(18, 63, status, MUTED, 13)?;
        let grid = window.grid();
        if !grid.playable() {
            return self.resize_notice(grid);
        }
        let n = grid.tile;
        let lost = matches!(board.phase, Phase::Lost { .. });
        let colors = [
            INK, 0x0099c6ff, 0x00a9e2ac, 0x00ffad9b, 0x00d5b6fa, 0x00ffbd91, 0x009be6dd,
            0x00ffe097, 0x00ffffff,
        ];
        for (i, cell) in board.cells().iter().enumerate() {
            let (x, y) = grid.cell(i);
            let detonated = matches!(board.phase, Phase::Lost { mine, .. } if mine == i);
            let tile_art = if detonated {
                sprites::MINES_DETONATED
            } else if cell.revealed || lost && cell.mine {
                sprites::MINES_OPEN
            } else {
                sprites::MINES_COVERED
            };
            self.sprite(tile_art, x, y, n);
            if cell.flagged && !(lost && cell.mine) {
                let flag_art = if lost {
                    sprites::MINES_WRONG_FLAG
                } else {
                    sprites::MINES_FLAG
                };
                self.sprite(flag_art, x, y, n);
            } else if lost && cell.mine {
                self.sprite(sprites::MINES_MINE, x, y, n);
            } else if cell.revealed && cell.number != 0 {
                let number = usize::from(cell.number);
                let label = ["", "1", "2", "3", "4", "5", "6", "7", "8"][number];
                let px = layout::mines_number_px(n);
                let advance = self.font.measure(px, label)?.max(0) as usize;
                self.line(
                    x + n.saturating_sub(advance) / 2,
                    y + (n * 3 + 2) / 4,
                    label,
                    colors[number],
                    px,
                )?;
            }
        }
        Ok(())
    }

    fn scores(&mut self, window: &Window) -> Result<()> {
        match window.game {
            Game::Checkers(_) => {
                self.line(18, 54, "High Scores", INK, 20)?;
                self.line(
                    18,
                    79,
                    "Wins, draws, then losses · Fewest turns first",
                    MUTED,
                    15,
                )?;
                for (i, &value) in window.scores[0].best.iter().flatten().enumerate() {
                    let outcome = match value >> 30 {
                        3 => "Win",
                        2 => "Draw",
                        1 => "Loss",
                        _ => continue,
                    };
                    self.formatted(
                        18,
                        109 + 25 * i,
                        format_args!(
                            "{}.   {}   ·   {} turns",
                            i + 1,
                            outcome,
                            MATCH_TURNS - (value & MATCH_TURNS)
                        ),
                        INK,
                    )?;
                }
                if window.scores[0].best[0].is_none() {
                    self.line(18, 109, "No completed matches", MUTED, 16)?;
                }
            }
            Game::Mines(_) => {
                self.line(18, 54, "Best Times", INK, 20)?;
                for (i, level) in Level::ALL.into_iter().enumerate() {
                    let y = 91 + i * 35;
                    self.line(18, y, level.label(), INK, 16)?;
                    match window.scores[i + 1].best[0] {
                        Some(seconds) => {
                            self.formatted(135, y, format_args!("{seconds} s"), INK)?
                        }
                        None => self.line(135, y, "No completed game", MUTED, 16)?,
                    }
                }
            }
        }
        let y = window.back_y();
        self.rect(18, y, 137, 30, 0x003e5674);
        self.line(29, y + 20, "Back to game", INK, 16)
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let (title, icon, size, game): (&str, &[u8], _, _) = if cfg!(checkers_app) {
        (
            "Checkers",
            include_bytes!("../config/icons/checkers.png"),
            (480, 462),
            Game::Checkers(checkers::Board::new()),
        )
    } else {
        (
            "Minesweeper",
            include_bytes!("../config/icons/minesweeper.png"),
            (690, 462),
            Game::Mines(mines::Board::new(Level::Beginner, p::monotonic_time())),
        )
    };
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: the entry continuation retains the validated startup environment through join.
    unsafe { environment.from_startup(startup) }?;
    let home = environment
        .get(b"HOME")?
        .filter(|home| home.starts_with(b"/"));
    let mut font = ui_font::open(home, 2 * 1024 * 1024, 256 * 1024)?;
    let mut path = Buffer::new();
    if let Some(home) = home {
        path.append(home)?;
        path.reserve_additional(SCORE_FILES.iter().map(|name| name.len()).max().unwrap())?;
    }
    let path_for = |path: &mut Buffer<u8>, index| -> Result<()> {
        let home = home.ok_or(-2)?;
        path.truncate_bytes(home.len());
        path.append(SCORE_FILES[index])
    };
    let watchdog = Watchdog::start()?;
    let client = Client::connect_bulk_options(
        directory.0,
        Window {
            game,
            size,
            selected: None,
            press: None,
            menu: MenuBar::new(),
            last_seconds: 0,
            show_scores: false,
            refresh_scores: false,
            scores: core::array::from_fn(|i| Scores::new(i == 0)),
            score_error: [false; 4],
            pending: Buffer::new(),
            dirty: true,
            closed: false,
        },
        CONNECTION_LOCK_STATE
            | CONNECTION_SERIAL
            | CONNECTION_FIT_INITIAL_WINDOW
            | CONNECTION_CLICK_TIMING
            | CONNECTION_BUTTON_CANCEL,
    )?;
    client.open_configured(title.as_bytes(), icon, size)?;
    let mut drawing: Option<Mapping> = None;
    let mut next_keepalive = 0;
    let mut menu_open = false;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }

        let publish = {
            let mut window = client.state.borrow_mut();
            for i in 0..window.pending.len() {
                let (index, value) = window.pending[i];
                if path_for(&mut path, index)
                    .and_then(|()| score::record(&path, value))
                    .is_err()
                {
                    window.score_error[index] = true;
                }
            }
            window.pending.clear();
            if window.closed {
                return Ok(());
            }
            if core::mem::take(&mut window.refresh_scores) {
                let files = match window.game {
                    Game::Checkers(_) => 0..1,
                    Game::Mines(_) => 1..SCORE_FILES.len(),
                };
                for index in files {
                    let mut scores = Scores::new(index == 0);
                    match path_for(&mut path, index).and_then(|()| scores.load(&path)) {
                        Ok(()) => window.scores[index] = scores,
                        Err(_) => window.score_error[index] = true,
                    }
                }
            }
            if let Game::Mines(board) = &window.game {
                let elapsed = board.elapsed(now) / SECOND;
                if elapsed != window.last_seconds {
                    window.last_seconds = elapsed;
                    window.dirty |= !window.show_scores;
                }
            }
            if core::mem::take(&mut window.dirty) {
                let (w, h) = window.size;
                if drawing.as_ref().is_none_or(|frame| frame.size / 4 < w * h) {
                    drawing = Some(Mapping::new(w * h * 4)?);
                }
                let frame = drawing.as_mut().unwrap();
                // SAFETY: this thread owns the live mapping and the frame covers w * h pixels.
                let pixels =
                    unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
                pixels.fill(BACKGROUND);
                let mut paint = Paint {
                    pixels,
                    size: window.size,
                    font: &mut font,
                };
                if window.show_scores {
                    paint.scores(&window)?;
                } else {
                    match &window.game {
                        Game::Checkers(board) => paint.checkers(&window, board)?,
                        Game::Mines(board) => paint.mines(&window, board)?,
                    }
                }
                window.menu.paint(window.menus(), pixels, w, h, &mut font)?;
                Some((w, h, &*pixels))
            } else {
                None
            }
        };
        let open = client.state.borrow().menu.is_open();
        if open != menu_open {
            client.set_menu_state(open)?;
            menu_open = open;
        }
        if let Some((w, h, pixels)) = publish {
            match client.present(w, h, |i| pixels[i]) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                Err(_) if client.state.borrow().closed => {}
                result => result?,
            }
            continue;
        }
        let failed = core::mem::take(&mut client.state.borrow_mut().score_error);
        if failed.contains(&true) {
            ui_dialogs::error_message(&client, &mut font, title, "Score storage is unavailable.")?;
            continue;
        }
        let timed = {
            let window = client.state.borrow();
            !window.show_scores
                && matches!(&window.game, Game::Mines(board) if matches!(board.phase, Phase::Playing { .. }))
        };
        if timed {
            if !client.poll_event()? {
                sleep(20_000_000)?;
            }
        } else {
            client.wait_event()?;
        }
    }
}

entry!(board_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: entry owns this startup record and waits for the game worker.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if result.is_err() {
        log(b"board game: could not open, update or present the window\n");
    }
    // SAFETY: run has released its thread-local resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 {
        return 2;
    }
    match thread_with_stack(board_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: entry retains the startup record and owns the worker join handle.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("board game", info)
}
