//! Read-only native TrueType specimen and Unicode coverage viewer.
#![cfg_attr(not(test), no_std)]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

mod app_menu;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
mod scrollbar;
#[path = "lib/buffer.rs"]
mod storage;
use storage as buffer;
mod path_field;
use path_field::Field;
mod ui_dialogs;
use ui_dialogs::textbox;
#[path = "font_viewer/view.rs"]
mod view;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut};
use core::fmt::Write;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, FontFiles};
use scrollbar::Scrollbar;
use storage::Buffer;
use view::{Frame, Hit, Layout, Line, contains};

const TITLE: &[u8] = b"Font Viewer";
const SANS: &[u8] = b"/usr/fonts/LiberationSans-Regular.ttf";
const WORK: usize = 8 * 1024 * 1024;
const CACHE: usize = 512 * 1024;
const SIZES: &[u32] = &[12, 16, 20, 24, 32, 40, 48, 56, 64];
const COLUMNS: usize = 16;
const CODE_POINTS: usize = 0x110000;

#[derive(Clone, Copy)]
enum Command {
    Close,
    Open,
    Smaller,
    Larger,
    Copy,
}

const BLOCKS: &[(u32, &str)] = include!("../vendor/unicode-blocks/items.rs");

const MENUS: &[Menu<Command>] = &[
    crate::app_menu::application!(
        "Font Viewer",
        crate::app_menu::metadata!(
            "Browse typefaces and preview glyphs.",
            "../build/about-font-viewer.rgba"
        ),
        Command::Close,
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Folder,
            label: "Open…",
            action: Some(Command::Open),
            shortcut: Some(Shortcut::ctrl(24, false, "Ctrl+O")),
        }],
    },
    Menu {
        about: None,
        label: "Edit",
        parent: None,
        mnemonic: b'e',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Copy,
            label: "Copy",
            action: Some(Command::Copy),
            shortcut: Some(Shortcut::ctrl(46, false, "Ctrl+C")),
        }],
    },
    Menu {
        about: None,
        label: "View",
        parent: None,
        mnemonic: b'v',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Smaller Sample",
                action: Some(Command::Smaller),
                shortcut: Some(Shortcut::ctrl(12, false, "Ctrl+-")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Larger Sample",
                action: Some(Command::Larger),
                shortcut: Some(Shortcut::ctrl(13, false, "Ctrl+=")),
            },
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Fonts,
    Blocks,
    Glyphs,
}

impl Pane {
    const ALL: [Self; 3] = [Self::Fonts, Self::Blocks, Self::Glyphs];

    fn columns(self) -> usize {
        if self == Self::Glyphs { COLUMNS } else { 1 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Pane(Pane),
    Sample,
    Unicode,
}

impl Focus {
    const ORDER: [Self; 5] = [
        Self::Pane(Pane::Fonts),
        Self::Pane(Pane::Blocks),
        Self::Pane(Pane::Glyphs),
        Self::Sample,
        Self::Unicode,
    ];

    fn tab(self, back: bool) -> Self {
        let position = Self::ORDER.iter().position(|focus| *focus == self).unwrap();
        let len = Self::ORDER.len();
        Self::ORDER[(position + if back { len - 1 } else { 1 }) % len]
    }
}

#[derive(Default)]
struct Panel {
    scroll: Scrollbar,
    selected: usize,
}

impl Panel {
    fn reveal(&mut self, index: usize, columns: usize, rows: usize) {
        let row = index / columns;
        self.scroll.top = self
            .scroll
            .top
            .clamp(row.saturating_sub(rows - 1), row)
            .min(self.scroll.end());
        self.selected = index;
    }

    fn follow_scroll(&mut self, old_top: usize, columns: usize, count: usize) {
        if old_top != self.scroll.top {
            let offset = self.selected.saturating_sub(old_top * columns);
            self.selected = (self.scroll.top * columns + offset).min(count.saturating_sub(1));
        }
    }
}

struct SelectedFont {
    path: Buffer<u8>,
    face: Font,
}

impl SelectedFont {
    fn open(path: &[u8]) -> Result<Self> {
        let face = Font::open(path, WORK, CACHE).map_err(i64::from)?;
        let mut name = Buffer::new();
        name.append(path)?;
        Ok(Self { path: name, face })
    }
}

enum Open {
    Path(Buffer<u8>),
    Catalog(usize),
}

struct Window {
    textbox: textbox::Input,
    layout: Layout,
    catalog: Option<FontFiles>,
    file_count: usize,
    panels: [Panel; 3],
    scrollbar_grab: Option<Pane>,
    sample: Field,
    unicode: Field,
    focus: Focus,
    focused: bool,
    modifiers: u8,
    locks: u64,
    size: usize,
    current: Option<SelectedFont>,
    pending: Option<Open>,
    browse: bool,
    copy: Option<char>,
    error: Option<(&'static str, i64)>,
    pressed: Option<Hit>,
    last_glyph: Option<(usize, u64)>,
    double_click_ns: u64,
    menu: MenuBar,
    closed: bool,
    dirty: bool,
}

fn code_point(bytes: &[u8]) -> Option<u32> {
    let text = core::str::from_utf8(bytes).ok()?.trim();
    let hex = text
        .strip_prefix("U+")
        .or_else(|| text.strip_prefix("u+"))
        .unwrap_or(text);
    if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .filter(|&point| point < CODE_POINTS as u32)
}

fn block_start(bytes: &[u8]) -> Option<u32> {
    let query = core::str::from_utf8(bytes).ok()?;
    fn normalized(name: &str) -> impl Iterator<Item = u8> + '_ {
        name.bytes()
            .filter(|byte| !byte.is_ascii_whitespace() && !matches!(byte, b'-' | b'_'))
            .map(|byte| byte.to_ascii_lowercase())
    }
    normalized(query).next()?;
    let query = if normalized(query).eq(b"emoji".iter().copied()) {
        "Emoticons"
    } else {
        query
    };
    let mut prefixes = BLOCKS.iter().filter_map(|&(point, label)| {
        let mut name = normalized(label);
        normalized(query)
            .all(|byte| name.next() == Some(byte))
            .then(|| (point, name.next().is_none()))
    });
    let (first, exact) = prefixes.next()?;
    if exact {
        return Some(first);
    }
    let mut unique = Some(first);
    for (point, exact) in prefixes {
        if exact {
            return Some(point);
        }
        unique = None;
    }
    unique
}

impl Window {
    fn new() -> Result<Self> {
        let (catalog, mut error) = match FontFiles::read() {
            Ok(catalog) => (Some(catalog), None),
            Err(error) => (
                None,
                Some(("Cannot list installed fonts", i64::from(error))),
            ),
        };
        let file_count = catalog.as_ref().map_or(0, |files| files.paths().count());
        let size = 3;
        let default = match SelectedFont::open(SANS) {
            Ok(font) => Some(font),
            Err(code) => {
                error = Some(("Cannot open initial font", code));
                None
            }
        };
        let mut window = Self {
            textbox: textbox::Input::default(),
            layout: Layout {
                width: 704,
                height: 455,
            },
            catalog,
            file_count,
            panels: core::array::from_fn(|_| Panel::default()),
            scrollbar_grab: None,
            sample: Field::new("Sphinx of black quartz, judge my vow. 0O 1Il é Ω".as_bytes())?,
            unicode: Field::new(b"U+0041")?,
            focus: Focus::Sample,
            focused: false,
            modifiers: 0,
            locks: 0,
            size,
            current: default,
            pending: None,
            browse: false,
            copy: None,
            error,
            pressed: None,
            last_glyph: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            menu: MenuBar::new(),
            closed: false,
            dirty: true,
        };
        window.panels[Pane::Glyphs as usize].selected = 'A' as usize;
        window.resize_panels();
        if window.current.is_some() {
            window.select_font_path(SANS);
        }
        Ok(window)
    }

    fn count(&self, pane: Pane) -> usize {
        match pane {
            Pane::Fonts => self.file_count,
            Pane::Blocks => BLOCKS.len(),
            Pane::Glyphs => CODE_POINTS,
        }
    }

    fn resize_panels(&mut self) {
        for pane in Pane::ALL {
            let rows = self.layout.rows(pane).max(1);
            let lines = self.count(pane).div_ceil(pane.columns());
            let panel = &mut self.panels[pane as usize];
            panel.scroll.set_extent(lines, rows);
            if pane == Pane::Glyphs {
                panel.reveal(panel.selected, pane.columns(), rows);
            }
        }
    }

    fn font_path(&self, index: usize) -> Option<&[u8]> {
        self.catalog.as_ref()?.paths().nth(index)
    }

    fn select_font_path(&mut self, path: &[u8]) {
        let index = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.paths().position(|entry| entry == path));
        if let Some(index) = index {
            let rows = self.layout.rows(Pane::Fonts).max(1);
            self.panels[Pane::Fonts as usize].reveal(index, 1, rows);
        }
    }

    fn queue_path(&mut self, path: &[u8]) -> Result<()> {
        let mut snapshot = Buffer::new();
        snapshot.append(path)?;
        self.pending = Some(Open::Path(snapshot));
        Ok(())
    }

    fn try_open(&mut self, request: Open) {
        let result = (|| {
            let path = match &request {
                Open::Path(snapshot) => &**snapshot,
                Open::Catalog(index) => self.font_path(*index).ok_or(-2)?,
            };
            let mut candidate = SelectedFont::open(path)?;
            candidate
                .face
                .metrics(SIZES[self.size])
                .map_err(i64::from)?;
            Ok(candidate)
        })();
        match result {
            Ok(font) => {
                if let Open::Path(path) = request {
                    self.select_font_path(&path);
                }
                self.current = Some(font);
                self.error = None;
            }
            Err(error) => self.error = Some(("Cannot open font", error)),
        }
        self.dirty = true;
    }

    fn mapped_selection(&mut self) -> Option<char> {
        let scalar = char::from_u32(self.panels[Pane::Glyphs as usize].selected as u32)?;
        self.current.as_mut()?.face.covers(scalar).then_some(scalar)
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Close => self.closed = true,
            Command::Copy => self.copy = self.mapped_selection(),
            Command::Open => self.browse = true,
            Command::Smaller => self.size = self.size.saturating_sub(1),
            Command::Larger => self.size = (self.size + 1).min(SIZES.len() - 1),
        }
        self.dirty = true;
    }

    fn jump(&mut self) {
        if let Some(point) =
            code_point(&self.unicode.bytes).or_else(|| block_start(&self.unicode.bytes))
        {
            self.jump_to(point);
            self.focus = Focus::Pane(Pane::Glyphs);
        } else {
            self.error = Some(("Enter a code point or an unambiguous Unicode block name", 0));
        }
    }

    fn jump_to(&mut self, point: u32) {
        let panel = &mut self.panels[Pane::Glyphs as usize];
        panel.scroll.top = (point as usize / COLUMNS).min(panel.scroll.end());
        panel.selected = point as usize;
        self.pressed = None;
        self.error = None;
        let mut line = Line::default();
        let _ = write!(line, "U+{point:04X}");
        if let Err(error) = self.unicode.bytes.reserve(line.text().len()) {
            self.error = Some(("Cannot update jump field", error));
        } else {
            self.unicode.clear();
            for byte in line.text().bytes() {
                self.unicode.bytes.push(byte);
            }
            self.unicode.cursor.place(self.unicode.bytes.len(), false);
        }
    }

    fn choose(&mut self, pane: Pane) {
        let index = self.panels[pane as usize].selected;
        match pane {
            Pane::Fonts if index < self.file_count => self.pending = Some(Open::Catalog(index)),
            Pane::Blocks => self.jump_to(BLOCKS[index].0),
            _ => {}
        }
    }

    fn activate(&mut self, hit: Hit) {
        match hit {
            Hit::Field(focus) => self.focus = focus,
            Hit::Cell(pane, index) => {
                self.focus = Focus::Pane(pane);
                let panel = &mut self.panels[pane as usize];
                panel.selected = panel.scroll.top * pane.columns() + index;
                self.choose(pane);
            }
            Hit::Open => self.command(Command::Open),
            Hit::Smaller => self.command(Command::Smaller),
            Hit::Larger => self.command(Command::Larger),
            Hit::Go => self.jump(),
        }
        self.dirty = true;
    }

    fn scroll(&mut self, pane: Pane, delta: isize) {
        let panel = &mut self.panels[pane as usize];
        let old = panel.scroll.top;
        panel.scroll.step(delta);
        if pane == Pane::Glyphs {
            panel.follow_scroll(old, COLUMNS, CODE_POINTS);
        }
        self.pressed = None;
        self.dirty = true;
    }

    fn panel_key(&mut self, pane: Pane, key: u64, value: u64) {
        let count = self.count(pane);
        if count == 0 {
            return;
        }
        let rows = self.layout.rows(pane).max(1);
        let columns = pane.columns();
        match key {
            104 | 109 => {
                self.scroll(
                    pane,
                    if key == 109 {
                        rows as isize
                    } else {
                        -(rows as isize)
                    },
                );
                return;
            }
            28 | 96 if value == 1 => self.choose(pane),
            102 | 103 | 107 | 108 | 105 | 106 => {
                let panel = &mut self.panels[pane as usize];
                let index = match key {
                    102 => 0,
                    107 => count - 1,
                    103 => panel.selected.saturating_sub(columns),
                    108 => panel.selected.saturating_add(columns),
                    105 | 106 if pane != Pane::Glyphs => return,
                    105 => panel.selected.saturating_sub(1),
                    _ => panel.selected.saturating_add(1),
                }
                .min(count - 1);
                let changed = index != panel.selected;
                panel.reveal(index, columns, rows);
                if changed {
                    self.choose(pane);
                }
            }
            _ => return,
        }
        self.pressed = None;
        self.dirty = true;
    }

    fn scrollbar_event(&mut self, pane: Pane, op: u64, x: i32, y: i32, b: u64) {
        let area = self.layout.body(pane);
        let point =
            u64::from((x - area.x as i32) as u32) | (u64::from((y - area.y as i32) as u32) << 32);
        let panel = &mut self.panels[pane as usize];
        let old = panel.scroll.top;
        panel.scroll.event(op, point, b, area.width, area.height);
        if pane == Pane::Glyphs {
            panel.follow_scroll(old, COLUMNS, CODE_POINTS);
        }
        self.dirty = true;
    }

    fn cancel_scrollbar(&mut self) {
        if let Some(pane) = self.scrollbar_grab.take() {
            self.panels[pane as usize]
                .scroll
                .event(WINDOW_RESET, 0, 0, 0, 0);
        }
    }

    fn key(&mut self, key: u64, value: u64) {
        let mask = match key {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            56 => 16,
            100 => 32,
            _ => 0,
        };
        if mask != 0 {
            if value == 0 {
                self.modifiers &= !mask;
            }
            if value == 1 {
                self.modifiers |= mask;
            }
            return;
        }
        if !matches!(value, 1 | 2) || self.modifiers & 48 != 0 {
            return;
        }
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        if key == 15 && !ctrl {
            self.focus = self.focus.tab(shift);
        } else if let Focus::Pane(pane) = self.focus {
            if !ctrl {
                self.panel_key(pane, key, value);
            }
            return;
        } else if self.focus == Focus::Unicode && matches!(key, 104 | 109) && !ctrl {
            self.panel_key(Pane::Glyphs, key, value);
            return;
        } else if key == 28 && value == 1 {
            match self.focus {
                Focus::Unicode => self.jump(),
                _ => return,
            }
        } else {
            let field = match self.focus {
                Focus::Sample => &mut self.sample,
                Focus::Unicode => &mut self.unicode,
                Focus::Pane(_) => unreachable!(),
            };
            if let Err(error) = field.key(key, shift, ctrl, self.locks) {
                self.error = Some(("Cannot edit field", error));
            }
        }
        self.dirty = true;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == WINDOW_CLICK_INTERVAL && self.double_click_ns != a {
            self.double_click_ns = a;
            self.last_glyph = None;
        }
        if matches!(
            op,
            WINDOW_CONFIGURE | WINDOW_RESET | WINDOW_WHEEL | WINDOW_KEY
        ) || (op == WINDOW_BUTTON && b as u32 != u32::from(p::BTN_LEFT))
        {
            self.last_glyph = None;
        }
        if op == textbox::COMPLETED
            || textbox::Host::text_event(
                self,
                op,
                a,
                b,
                self.focused
                    && !self.menu.is_open()
                    && matches!(self.focus, Focus::Sample | Focus::Unicode),
            )
        {
            self.dirty = true;
            return Ok(());
        }

        if op == clipboard_client::COMPLETED {
            return Ok(());
        }
        // Track key releases even when a menu owns keyboard navigation.
        if op == WINDOW_KEY && matches!(a, 42 | 54 | 29 | 97 | 56 | 100) {
            self.key(a, b);
        }
        let previous = self.menu;
        let copy_enabled = self.mapped_selection().is_some();
        let input = self.menu.event_with_items(
            MENUS,
            (self.layout.width, self.layout.height),
            op,
            a,
            b,
            |command| !matches!(command, Command::Copy) || copy_enabled,
        );
        self.dirty |= !self.menu.same_view(&previous);
        match input {
            Input::Action(command) => {
                self.command(command);
                return Ok(());
            }
            Input::Consumed => {
                self.last_glyph = None;
                self.pressed = None;
                return Ok(());
            }
            Input::Pass => {}
        }
        let position = app_menu::document_position(op, a);
        for focus in [Focus::Unicode, Focus::Sample] {
            let field = if focus == Focus::Unicode {
                &mut self.unicode
            } else {
                &mut self.sample
            };
            if field.pointer_event(
                self.layout.control(Hit::Field(focus)),
                5,
                self.focus == focus && self.modifiers & 3 != 0,
                (op, position, b),
            ) {
                self.last_glyph = None;
                self.focus = focus;
                self.textbox.invalidate();
                if textbox::Input::context_press(op, b) {
                    textbox::Host::open_text_menu(self, a, (self.layout.width, self.layout.height));
                }
                self.pressed = None;
                self.dirty = true;
                return Ok(());
            }
        }
        let x = position as u32 as i32;
        let y = (position >> 32) as i32;
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.layout = Layout {
                    width: a as usize,
                    height: b as usize,
                };
                self.cancel_scrollbar();
                self.resize_panels();
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.command(Command::Close),
            WINDOW_RESET => {
                self.focused = a == 1;
                if self.focused {
                    self.locks = b & 3;
                }
                self.modifiers = 0;
                self.cancel_scrollbar();
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.locks = a,
            WINDOW_KEY if !matches!(a, 42 | 54 | 29 | 97 | 56 | 100) => self.key(a, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                if b >> 32 == 1 {
                    self.pressed = None;
                    if let Some(pane) = Pane::ALL
                        .into_iter()
                        .find(|&pane| contains(self.layout.scrollbar(pane), x, y))
                    {
                        self.focus = Focus::Pane(pane);
                        self.pressed = None;
                        self.scrollbar_grab = Some(pane);
                        self.scrollbar_event(pane, op, x, y, b);
                    } else {
                        self.pressed = self.layout.hit(x, y, self.file_count);
                    }
                    if !matches!(self.pressed, Some(Hit::Cell(Pane::Glyphs, _))) {
                        self.last_glyph = None;
                    }
                } else if let Some(pane) = self.scrollbar_grab.take() {
                    self.scrollbar_event(pane, op, x, y, b);
                } else {
                    let target = self.layout.hit(x, y, self.file_count);
                    if let Some(hit) = self.pressed.take().filter(|&hit| Some(hit) == target) {
                        self.activate(hit);
                        if let Hit::Cell(Pane::Glyphs, _) = hit {
                            let point = self.panels[Pane::Glyphs as usize].selected;
                            let now = p::monotonic_time();
                            if self.last_glyph.take().is_some_and(|(previous, time)| {
                                previous == point
                                    && now.saturating_sub(time) <= self.double_click_ns
                            }) {
                                if let Some(ch) = self.mapped_selection() {
                                    let end = self.sample.bytes.len();
                                    if let Err(error) = self.sample.replace(
                                        end..end,
                                        ch.encode_utf8(&mut [0; 4]).as_bytes(),
                                        usize::MAX,
                                    ) {
                                        self.error = Some(("Cannot append glyph", error));
                                    }
                                }
                            } else {
                                self.last_glyph = Some((point, now));
                            }
                        }
                    } else if let Some(pane) = Pane::ALL
                        .into_iter()
                        .find(|&pane| contains(self.layout.body(pane), x, y))
                    {
                        self.focus = Focus::Pane(pane);
                        self.dirty = true;
                    }
                }
            }
            WINDOW_MOTION if let Some(pane) = self.scrollbar_grab => {
                self.scrollbar_event(pane, op, x, y, b);
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                if let Some(pane) = Pane::ALL
                    .into_iter()
                    .find(|&pane| contains(self.layout.body(pane), x, y))
                {
                    let delta = -((b >> 32) as i32 as isize);
                    self.scroll(pane, delta * if pane == Pane::Glyphs { 3 } else { 1 });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.textbox
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = match self.focus {
            Focus::Sample => &self.sample,
            Focus::Unicode => &self.unicode,
            _ => return None,
        };
        Some((&field.bytes[field.selection()], usize::MAX))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let field = match self.focus {
            Focus::Sample => &mut self.sample,
            Focus::Unicode => &mut self.unicode,
            _ => return Ok(()),
        };
        field.apply_clipboard(text, usize::MAX)
    }
    fn text_select_all(&mut self) {
        match self.focus {
            Focus::Sample => self.sample.select_all(),
            Focus::Unicode => self.unicode.select_all(),
            _ => {}
        }
    }
    fn text_finished(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.error = Some(("Clipboard action failed", error));
        }
        self.dirty = true;
    }
}

fn event_loop(
    client: &Client<Window>,
    watchdog: &Watchdog,
    mut ui: Font,
    home: Option<&[u8]>,
) -> Result<()> {
    let mut frame: Option<Frame> = None;
    let mut keepalive = 0;
    let mut textbox = None;
    let mut menu_open = false;
    let mut copy: Option<clipboard_client::Job> = None;
    let mut last_render_failure = None;
    loop {
        watchdog.check()?;
        textbox::step(client, &mut textbox);
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let menu = client.state.borrow().menu.is_open();
        if menu != menu_open {
            client.set_menu_state(menu)?;
            menu_open = menu;
            continue;
        }
        let browse = core::mem::take(&mut client.state.borrow_mut().browse);
        if browse {
            let mut path = Buffer::new();
            if let Some(current) = &client.state.borrow().current {
                path.append(&current.path)?;
            }
            let (directory, _) = ui_dialogs::split(&path);
            match ui_dialogs::pick(
                client,
                &mut ui,
                "Open Font",
                ui_dialogs::Mode::OpenFiltered(&[gultall_ui::Filter {
                    label: "TrueType fonts (*.ttf)",
                    extensions: &[b"ttf"],
                }]),
                home,
                directory,
                b"",
            ) {
                Ok(Some(selection)) => client.state.borrow_mut().queue_path(selection.path())?,
                Ok(None) => {}
                Err(error) => ui_dialogs::file_error(client, &mut ui, "Open Font", error)?,
            }
        }
        let selected_copy = client.state.borrow_mut().copy.take();
        if let Some(scalar) = selected_copy {
            drop(copy.take());
            let mut text = [0; 4];
            let mut item = Buffer::new();
            let result = clipboard_client::append_representation(
                &mut item,
                clipboard_wire::TEXT,
                scalar.encode_utf8(&mut text).as_bytes(),
            )
            .and_then(|()| {
                clipboard_client::Job::start(
                    client.updates.as_ref().ok_or(-5)?.0,
                    client.event_sender(),
                    clipboard_client::Action::Publish(item),
                )
            });
            match result {
                Ok(job) => copy = Some(job),
                Err(error) => ui_dialogs::file_error(client, &mut ui, "Copy glyph", error)?,
            }
        }
        if copy.as_ref().is_some_and(clipboard_client::Job::ready)
            && let Err(error) = copy.take().unwrap().finish()
        {
            ui_dialogs::file_error(client, &mut ui, "Copy glyph", error)?;
        }
        let draw = {
            let mut state = client.state.borrow_mut();
            if state.closed {
                return Ok(());
            }
            if let Some(request) = state.pending.take() {
                state.try_open(request);
            }
            if state.dirty {
                state.dirty = false;
                if frame
                    .as_ref()
                    .is_none_or(|frame| frame.layout != state.layout)
                {
                    frame = Some(Frame::new(state.layout)?);
                }
                frame.as_mut().unwrap().draw(&mut state, &mut ui)?;
                true
            } else {
                false
            }
        };
        if draw {
            let failure = client.state.borrow_mut().error.take();
            let frame = frame.as_mut().unwrap();
            match frame.present(client) {
                Err(-22) if frame.layout != client.state.borrow().layout => {}
                result => result?,
            }
            // A dialog dismissal triggers a repaint. Report a persistent
            // rasterization failure only once until a frame succeeds.
            if let Some((message, code)) = failure
                && last_render_failure != failure
            {
                let reason = match code {
                    0 => message,
                    -12 => "The font exceeds available memory.",
                    -22 => "The path or font size is invalid.",
                    -74 => "The font is malformed or unsupported.",
                    _ => "",
                };
                if reason.is_empty() {
                    ui_dialogs::file_error(client, &mut ui, message, code)?;
                } else {
                    ui_dialogs::error_message(
                        client,
                        &mut ui,
                        if code == 0 { "Font Viewer" } else { message },
                        reason,
                    )?;
                }
            }
            last_render_failure =
                failure.filter(|(message, _)| message.starts_with("Cannot render"));
            continue;
        }
        client.wait_event()?;
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    // SAFETY: native entry and its join keep the immutable startup live.
    let path = unsafe { argument(startup, 1) };
    let directory = application_directory(startup)?;
    // SAFETY: native entry retains the validated startup environment.
    let ui = unsafe { ui_font::from_startup(startup, WORK, CACHE) }?;
    let mut state = Window::new()?;
    if let Some(path) = path {
        state.queue_path(path)?;
    }
    let watchdog = Watchdog::start()?;
    let client = Client::connect_with_locks(directory.0, state)?;
    client.open_with_icon(TITLE, include_bytes!("../config/icons/font-viewer.png"))?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the counted startup environment through join.
    unsafe { environment.from_startup(startup) }?;
    let result = event_loop(&client, &watchdog, ui, environment.get(b"HOME")?);
    if let Some(updates) = &client.updates {
        shutdown(updates.0);
    }
    result
}

entry!(font_viewer_entry, font_viewer_main);

extern "C" fn font_viewer_main(startup: u64) -> ! {
    // SAFETY: entry retains the validated startup until this thread terminates.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        let mut line = Line::default();
        let _ = writeln!(line, "font-viewer: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: all window, watchdog and font objects have already retired.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("font-viewer", info)
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if !(1..=2).contains(&startup.argc) || startup.grant_count > 1 {
        log(b"usage: font-viewer [PATH]\n");
        return 2;
    }
    match thread_with_stack(font_viewer_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion handle remains live and startup outlives join.
        Ok(worker) => unsafe { p::thread_join(worker.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_point_navigation_preserves_boundaries() {
        assert_eq!(code_point(b"U+03a9"), Some(0x03a9));
        assert_eq!(code_point(b"u+10FFFF"), Some(CODE_POINTS as u32 - 1));
        assert_eq!(code_point(b"u+D800"), Some(0xd800));
        assert_eq!(char::from_u32(0xd800), None);
        assert_eq!(code_point(b"U+110000"), None);
        assert_eq!(code_point(b"+0041"), None);
        assert_eq!(code_point(b"U+"), None);
    }

    #[test]
    fn named_blocks_use_exact_names_aliases_and_unique_prefixes() {
        assert_eq!(BLOCKS.len(), 346);
        assert_eq!(block_start(b" Greek_and-Coptic "), Some(0x370));
        assert_eq!(block_start(b"Cyrillic"), Some(0x400));
        assert_eq!(block_start(b"emoti"), Some(0x1f600));
        assert_eq!(block_start(b"emoji"), Some(0x1f600));
        assert_eq!(block_start(b"Latin"), None);
        assert_eq!(block_start(b"\t_-"), None);
    }

    #[test]
    fn row_scroll_page_and_selection_share_a_bounded_viewport() {
        let mut panel = Panel::default();
        panel.scroll.set_extent(CODE_POINTS / COLUMNS, 8);
        panel.reveal(0x3a9, COLUMNS, 8);
        assert_eq!(panel.scroll.top * COLUMNS, 0x330);
        let old = panel.scroll.top;
        panel.scroll.step(3);
        panel.follow_scroll(old, COLUMNS, CODE_POINTS);
        assert_eq!(panel.selected, 0x3d9);
        panel.reveal(CODE_POINTS - 1, COLUMNS, 8);
        assert_eq!(panel.scroll.top, panel.scroll.end());
        panel.reveal(0, COLUMNS, 8);
        assert_eq!((panel.scroll.top, panel.selected), (0, 0));
    }

    #[test]
    fn field_preserves_utf8_and_counted_path_bytes() {
        let mut field = Field::new(b"a\xc3\xa9\xff").unwrap();
        field.key(105, false, false, 0).unwrap();
        field.key(14, false, false, 0).unwrap();
        assert_eq!(&*field.bytes, b"a\xff");
        field.key(30, false, true, 0).unwrap();
        field.key(16, false, false, 0).unwrap();
        assert_eq!(&*field.bytes, b"q");
    }

    #[test]
    fn pane_hit_targets_exclude_scrollbars_and_empty_rows() {
        let layout = Layout {
            width: 704,
            height: 455,
        };
        for pane in Pane::ALL {
            let cell = layout.control(Hit::Cell(pane, 0));
            assert!(matches!(layout.hit(cell.x as i32, cell.y as i32, 4),
                Some(Hit::Cell(found, 0)) if found == pane));
            let bar = layout.scrollbar(pane);
            assert!(layout.hit(bar.x as i32, bar.y as i32, 4).is_none());
        }
        let empty = layout.control(Hit::Cell(Pane::Fonts, 4));
        assert!(layout.hit(empty.x as i32, empty.y as i32, 4).is_none());
        let compact = Layout {
            width: 94,
            height: 30,
        };
        assert_eq!(compact.rows(Pane::Glyphs), 0);
        assert!(compact.hit(12, 60, 4).is_none());
    }
}
