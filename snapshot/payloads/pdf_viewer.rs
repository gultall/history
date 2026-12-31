#![no_std]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

mod app_menu;
mod clipboard_client;
mod clipboard_wire;
use buffer as storage;
#[path = "lib/buffer.rs"]
mod buffer;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
mod ui_dialogs;

use app_menu::{BAR_HEIGHT, Input, Item, Menu, MenuBar, Shortcut, fill, point};
use buffer::Buffer;
use core::fmt::{self, Write};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};

// One speculative viewport in each direction, at most 16 MiB combined.
const NEARBY_PIXELS: usize = 2 * 1024 * 1024;
const WIDTH: usize = 640;
const HEIGHT: usize = 480;
const TITLE: &[u8] = b"PDF Viewer";
const ICON: &[u8] = include_bytes!("../config/icons/pdf-viewer.png");
const WORKSPACE: u32 = 0x00171b24;
const TEXT: u32 = 0x00e6ecf6;
const MUTED: u32 = 0x00aab6c8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Exit,
    Open,
    Page,
    Actual,
    Reader,
    ZoomIn,
    ZoomOut,
    Jump,
    Previous,
    Next,
}

const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "PDF Viewer",
        crate::app_menu::metadata!(
            "Read and navigate local PDF documents.",
            "../build/about-pdf-viewer.rgba"
        ),
        Action::Exit,
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Folder,
            label: "Open…",
            action: Some(Action::Open),
            shortcut: Some(Shortcut::ctrl(24, false, "Ctrl+O")),
        }],
    },
    Menu {
        about: None,
        label: "Go",
        parent: None,
        mnemonic: b'g',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Generic,
            label: "Go to Page…",
            action: Some(Action::Jump),
            shortcut: Some(Shortcut::ctrl(34, false, "Ctrl+G")),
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
                label: "Reader View",
                action: Some(Action::Reader),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Page View",
                action: Some(Action::Page),
                shortcut: Some(Shortcut::alt(13, false, "Alt+=")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Zoom In",
                action: Some(Action::ZoomIn),
                shortcut: Some(Shortcut::alt(13, true, "Alt++")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Zoom Out",
                action: Some(Action::ZoomOut),
                shortcut: Some(Shortcut::alt(12, false, "Alt+-")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Actual Size",
                action: Some(Action::Actual),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Previous Page",
                action: Some(Action::Previous),
                shortcut: Some(Shortcut::alt(105, false, "Alt+Left")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Next Page",
                action: Some(Action::Next),
                shortcut: Some(Shortcut::alt(106, false, "Alt+Right")),
            },
        ],
    },
];
#[path = "pdf_viewer/load.rs"]
mod load;
#[path = "pdf_viewer/protocol.rs"]
mod protocol;
#[path = "pdf_viewer/scroll.rs"]
mod scroll;
use load::{Document, Frame, Request};
use protocol::{FIT_PAGE, FIT_WIDTH, View};
#[path = "pdf_viewer/movement.rs"]
mod movement;

const MIN_ZOOM: usize = 10;
const MAX_ZOOM: usize = 400;

fn buttons(width: usize) -> impl Iterator<Item = (PixelRect, Action, &'static str)> {
    let left = width.saturating_sub(222).max(78);
    [
        (6, 32, Action::ZoomOut, "−"),
        (42, 32, Action::ZoomIn, "+"),
        (left, 112, Action::Reader, "Reader View"),
        (left + 116, 100, Action::Page, "Page View"),
    ]
    .into_iter()
    .map(|(x, width, action, label)| {
        (
            PixelRect {
                x,
                y: BAR_HEIGHT + 4,
                width,
                height: 25,
            },
            action,
            label,
        )
    })
}
struct Viewer {
    size: (usize, usize),
    menu: MenuBar,
    opened_path: Buffer<u8>,
    document: Option<Document>,
    refresh: bool,
    frames: Buffer<Frame>,
    nearby: [Option<Frame>; 2],
    prefetch: Option<usize>,
    prefetch_failed: bool,
    continuous: bool,
    extending: isize,
    turn: Option<u32>,
    travel: isize,
    movement: movement::Movement,
    tick: u64,
    motion_end: u64,
    blocked: bool,
    page: u32,
    pending: Option<Request>,
    loading: bool,
    browse: bool,
    error: Option<i64>,
    zoom: Option<usize>,
    pan: (usize, usize),
    drag: Option<(i32, i32)>,
    pressed: Option<Action>,
    jump: Option<u32>,
    dirty: bool,
    closed: bool,
}
impl Viewer {
    fn new(path: Option<Buffer<u8>>) -> Self {
        Self {
            size: (WIDTH, HEIGHT),
            menu: MenuBar::new(),
            opened_path: Buffer::new(),
            document: None,
            refresh: false,
            frames: Buffer::new(),
            nearby: [None, None],
            prefetch: None,
            prefetch_failed: false,
            continuous: true,
            extending: 0,
            turn: None,
            travel: 0,
            movement: movement::Movement::default(),
            tick: 0,
            motion_end: 0,
            blocked: false,
            page: 0,
            pending: path.map(Request::open),
            loading: false,
            browse: false,
            error: None,
            zoom: None,
            pan: (0, 0),
            drag: None,
            pressed: None,
            jump: None,
            dirty: true,
            closed: false,
        }
    }
    fn busy(&self) -> bool {
        self.pending.is_some() || (self.loading && self.prefetch.is_none() && self.extending == 0)
    }
    fn enabled(&self, action: Action) -> bool {
        if action == Action::Exit {
            return true;
        }
        if self.pending.is_some() || (self.loading && self.prefetch.is_none()) {
            return false;
        }
        if matches!(action, Action::Open | Action::Reader | Action::Page) {
            return true;
        }
        self.current().is_some_and(|frame| match action {
            Action::Previous => self.page > 1,
            Action::Next => self.page < frame.count,
            // Fit can fall outside the manual range. Compare the exact
            // scale so clamping a step can never reverse its direction.
            Action::ZoomIn | Action::ZoomOut => self.view().layout(frame.points).is_some_and(|l| {
                if action == Action::ZoomIn {
                    l.scale < MAX_ZOOM as f64 / 100.
                } else {
                    l.scale > MIN_ZOOM as f64 / 100.
                }
            }),
            _ => true,
        })
    }
    fn go(&mut self, page: u32) {
        if !self.enabled(Action::Jump) {
            return;
        }
        if page == 0 || self.current().is_none_or(|f| page > f.count) {
            self.error = Some(-34)
        } else if page != self.page
            || self.pan.1 != 0
            || self.current().is_some_and(|f| f.top != self.inset(f))
        {
            self.stop_scroll();
            self.pending = Some(Request::page(View {
                page,
                pan: (0, 0),
                ..self.view()
            }));
        }
        self.jump = None;
        self.dirty = true;
    }
    fn fit(&self) -> u32 {
        if self.continuous { FIT_WIDTH } else { FIT_PAGE }
    }
    fn view(&self) -> View {
        View {
            page: self.page,
            percent: self.zoom.map_or_else(|| self.fit(), |v| v as u32),
            pan: self.pan,
            viewport: self.viewport(),
        }
    }
    fn finish(&mut self, request: Request, result: Result<Frame>) {
        self.loading = false;
        self.document = request.document;
        if let Some(slot) = self.prefetch.take() {
            // Speculation must never replace the visible frame, show a
            // dialog or spin on a damaged neighbor. Demand can retry it.
            match result {
                Ok(frame) => self.nearby[slot] = Some(frame),
                Err(_) => self.prefetch_failed = true,
            }
            return;
        }
        self.dirty = true;
        let direction = core::mem::take(&mut self.extending);
        match result {
            Ok(frame) => {
                if let Some(path) = request.path {
                    self.nearby = [None, None];
                    self.opened_path = path;
                    self.zoom = None;
                } else if direction == 0 && frame.view.page != self.page {
                    let slot = usize::from(frame.view.page < self.page);
                    if let Some(i) = self
                        .frames
                        .iter()
                        .position(|f| f.view.page == self.page && f.pixels().len() <= NEARBY_PIXELS)
                    {
                        self.nearby[slot] = Some(self.frames.swap_remove(i));
                    }
                }
                self.prefetch_failed = false;
                self.blocked = false;
                let resized = frame.view.viewport != self.viewport();
                let pan = self.pan;
                self.append(frame, direction);
                if resized || self.refresh {
                    if direction != 0 {
                        self.pan.0 = pan.0;
                    }
                    self.refresh = true;
                }
            }
            Err(error) => {
                if let Some(frame) = self.current() {
                    let percent = frame.view.percent;
                    self.zoom = match percent {
                        FIT_WIDTH | FIT_PAGE => {
                            self.continuous = percent == FIT_WIDTH;
                            None
                        }
                        _ => Some(percent as usize),
                    };
                    self.track();
                }
                self.stop_scroll();
                self.blocked = true;
                self.refresh = false;
                self.error = Some(error);
            }
        }
    }
    fn speculate(&mut self) {
        if self.prefetch_failed
            || self.dirty
            || self.blocked
            || self.travel != 0
            || self.turn.is_some()
            || self.jump.is_some()
            || self.menu.is_open()
            || self.browse
            || self.error.is_some()
            || self.drag.is_some()
        {
            return;
        }
        let Some(current) = self.current() else {
            return;
        };
        let (w, h) = current.view.viewport;
        if w.saturating_mul(h) > NEARBY_PIXELS {
            return;
        }
        for (slot, direction) in [(1, 1), (0, -1)] {
            let Some(view) = current.neighbor(direction, true) else {
                continue;
            };
            if self
                .frames
                .iter()
                .chain(self.nearby.iter().flatten())
                .any(|f| f.matches(view))
            {
                continue;
            }
            self.prefetch = Some(slot);
            self.nearby[slot] = None;
            self.pending = Some(Request::page(view));
            break;
        }
    }
    fn schedule(&mut self, now: u64) {
        if self.loading {
            return;
        }
        let fit = self.fit();
        let view = self.view();
        let refresh = core::mem::take(&mut self.refresh);
        if let Some(request) = &mut self.pending {
            request.view.viewport = view.viewport;
            if request.path.is_some() {
                request.view.percent = fit;
            }
            self.stop_scroll();
        } else if refresh && !self.frames.is_empty() {
            // A diagonal drag can change both axes in one event. Keep the
            // vertical distance queued while replacing the horizontal slice.
            if self.turn.is_some() {
                self.stop_scroll();
            }
            self.pending = Some(Request::page(view));
        } else if let Some((direction, view)) = self.advance(now) {
            self.extending = direction;
            self.pending = Some(Request::page(view));
        }
        if self.pending.is_none() {
            self.speculate();
        }
        if let Some(request) = &mut self.pending {
            request.document = self.document.take();
            if request
                .path
                .as_ref()
                .is_none_or(|path| path[..] == self.opened_path[..])
                && let Some(slot) = self
                    .nearby
                    .iter_mut()
                    .find(|slot| slot.as_ref().is_some_and(|f| f.matches(request.view)))
            {
                request.cached = slot.take();
            }
        }
        if self.pending.is_some()
            && self.prefetch.is_none()
            && let Err(error) = self.frames.reserve_additional(1)
        {
            let request = self.pending.take().unwrap();
            self.finish(request, Err(error));
        }
    }
    fn submit(&mut self, open: &mut Option<load::Worker>, reply: u64) {
        if !self.loading
            && let Some(request) = &self.pending
        {
            let cached = request.cached.is_some();
            match load::Worker::submit(open, &mut self.pending, reply) {
                Ok(()) => {
                    self.loading = true;
                    // On a hit only a revision check remains. Avoid a full
                    // intermediate upload of the old page and busy status.
                    if cached {
                        self.dirty = false;
                    } else if self.extending == 0 && self.prefetch.is_none() {
                        self.dirty = true;
                    }
                }
                Err(error) => {
                    if let Some(request) = self.pending.take() {
                        self.finish(request, Err(error))
                    }
                }
            }
        }
    }
    fn viewport(&self) -> (usize, usize) {
        (
            self.size.0.saturating_sub(12).max(1),
            self.size.1.saturating_sub(92).max(1),
        )
    }
    fn dimensions(&self, frame: &Frame) -> (usize, usize) {
        self.view().layout(frame.points).map_or((1, 1), |l| l.full)
    }
    fn percent(&self, frame: &Frame) -> usize {
        self.view()
            .layout(frame.points)
            .map_or(0, |l| (100. * l.scale + 0.5) as usize)
    }
    fn pan_by(&mut self, dx: isize, dy: isize) {
        if self.busy() {
            return;
        }
        if dx != 0
            && let Some(frame) = self.current()
        {
            let x = self
                .pan
                .0
                .saturating_add_signed(dx)
                .min(self.dimensions(frame).0.saturating_sub(self.viewport().0));
            if x != self.pan.0 {
                self.pan.0 = x;
                self.refresh = true;
            }
        }
        if dy != 0 {
            self.scroll(dy);
        }
    }
    fn action(&mut self, action: Action) {
        if !self.enabled(action) {
            return;
        }
        self.jump = None;
        self.dirty = true;
        self.refresh |= matches!(
            action,
            Action::Page | Action::Actual | Action::ZoomIn | Action::ZoomOut | Action::Reader
        );
        if self.refresh {
            self.stop_scroll();
        }
        match action {
            Action::Open => self.browse = true,
            Action::Exit => self.closed = true,
            Action::Previous => self.go(self.page - 1),
            Action::Next => self.go(self.page + 1),
            Action::Jump => self.jump = Some(0),
            Action::Reader | Action::Page => {
                self.continuous = action == Action::Reader;
                self.zoom = None;
                self.pan = (0, 0)
            }
            _ => {
                let Some(frame) = self.current() else { return };
                let (w, h) = self.dimensions(frame);
                let points = frame.points;
                let old = self.percent(frame);
                self.zoom = Some(
                    match action {
                        Action::ZoomIn => old.saturating_mul(5) / 4 + 1,
                        Action::ZoomOut => old.saturating_mul(4) / 5,
                        _ => 100,
                    }
                    .clamp(MIN_ZOOM, MAX_ZOOM),
                );
                let (nw, nh) = self.view().layout(points).map_or((1, 1), |l| l.full);
                let (vw, vh) = self.viewport();
                self.pan = (
                    anchored_pan(vw, w, nw, self.pan.0, vw / 2),
                    anchored_pan(vh, h, nh, self.pan.1, vh / 2),
                );
            }
        }
    }
    fn key(&mut self, code: u64, value: u64) {
        if !matches!(value, 1 | 2) {
            return;
        }
        if let Some(n) = self.jump {
            self.dirty = true;
            match code {
                1 => self.jump = None,
                14 => self.jump = Some(n / 10),
                28 | 96 => self.go(n),
                2..=11 => {
                    self.jump = Some(
                        n.saturating_mul(10)
                            .saturating_add(((code - 1) % 10) as u32),
                    )
                }
                _ => {}
            }
            return;
        }
        match code {
            103 => self.vertical(-1, movement::Input::Arrow),
            108 => self.vertical(1, movement::Input::Arrow),
            105 => self.pan_by(-36, 0),
            106 => self.pan_by(36, 0),
            104 => self.action(Action::Previous),
            109 => self.action(Action::Next),
            102 => self.go(1),
            107 => {
                if let Some(f) = self.current() {
                    self.go(f.count)
                }
            }
            12 => self.action(Action::ZoomOut),
            13 => self.action(Action::ZoomIn),
            _ => {}
        }
    }
    fn button(&mut self, packed: u64, down: bool) {
        self.dirty = true;
        self.drag = None;
        let hit = buttons(self.size.0)
            .find(|(r, _, _)| {
                point(packed).is_some_and(|(x, y)| {
                    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
                })
            })
            .map(|(_, a, _)| a);
        if down {
            self.jump = None;
            self.pressed = hit.filter(|&a| self.enabled(a));
            if point(packed).is_some_and(|(_, y)| y >= 63 && y < self.size.1.saturating_sub(29)) {
                self.drag = Some(signed_point(packed))
            }
        } else if let Some(action) = self.pressed.take()
            && hit == Some(action)
        {
            self.action(action)
        }
    }
}
fn signed_point(packed: u64) -> (i32, i32) {
    (packed as u32 as i32, (packed >> 32) as i32)
}

fn anchored_pan(viewport: usize, old: usize, new: usize, pan: usize, anchor: usize) -> usize {
    let inset = viewport.saturating_sub(old) / 2;
    let before = (anchor.saturating_sub(inset) + pan).min(old - 1);
    let after = (before as u128 * new as u128 / old as u128) as usize;
    after
        .saturating_sub(anchor)
        .min(new.saturating_sub(viewport))
}
impl WindowEvents for Viewer {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == clipboard_client::COMPLETED {
            return Ok(());
        }
        let old = self.menu;
        let mut menu = self.menu;
        let input =
            menu.event_with_items(MENUS, self.size, op, a, b, |action| self.enabled(*action));
        self.menu = menu;
        self.dirty |= !old.same_view(&self.menu);
        match input {
            Input::Action(action) => {
                self.action(action);
                return Ok(());
            }
            Input::Consumed => {
                self.drag = None;
                self.dirty |= self.pressed.take().is_some();
                return Ok(());
            }
            Input::Pass => {}
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0
                    && b > 0
                    && a <= i32::MAX as u64
                    && b <= i32::MAX as u64
                    && a * b <= isize::MAX as u64 / 4 =>
            {
                let size = (a as usize, b as usize);
                self.refresh |= self.size != size;
                self.size = size;
                self.stop_scroll();
                self.drag = None;
                self.dirty = true;
            }
            WINDOW_RESET => {
                self.pressed = None;
                self.dirty = true;
                self.drag = None;
            }
            WINDOW_LOCK_STATE => {}
            WINDOW_CLOSE => self.action(Action::Exit),
            WINDOW_KEY => self.key(a, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => self.button(a, b >> 32 == 1),
            WINDOW_MOTION if let Some((x, y)) = self.drag => {
                let next = signed_point(a);
                self.drag = Some(next);
                self.pan_by(x as isize - next.0 as isize, y as isize - next.1 as isize);
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                self.vertical(-((b >> 32) as i32 as isize), movement::Input::Wheel);
            }
            _ => {}
        }
        Ok(())
    }
}

struct Line {
    bytes: [u8; 256],
    used: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            bytes: [0; 256],
            used: 0,
        }
    }
    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.used]).unwrap_or("")
    }
}

impl Write for Line {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let Some(dest) = self.bytes.get_mut(self.used..self.used + value.len()) else {
            return Err(fmt::Error);
        };
        dest.copy_from_slice(value.as_bytes());
        self.used += value.len();
        Ok(())
    }
}

fn path_line(path: &[u8], max_chars: usize, tail: bool) -> Line {
    let chars = || path_chars(path, false);
    let count = chars().count();
    let clipped = count > max_chars;
    let mut output = Line::new();
    if clipped && tail {
        let _ = output.write_char('…');
    }
    let skip = if tail {
        count.saturating_sub(max_chars)
    } else {
        0
    };
    for ch in chars().skip(skip).take(max_chars) {
        if output.write_char(ch).is_err() {
            break;
        }
    }
    if clipped && !tail {
        let _ = output.write_char('…');
    }
    output
}

fn draw_page(view: &Viewer, frame: &Frame, pixels: &mut [u32]) {
    let (vw, vh) = view.viewport();
    let ox = 6 + vw.saturating_sub(frame.width) / 2;
    let oy = 63 + frame.top.max(0) as usize;
    let skip = (-frame.top).max(0) as usize;
    let src = frame.pixels();
    let cols = frame.width.min(vw).min(view.size.0.saturating_sub(ox));
    if cols == 0 {
        return;
    }
    for y in 0..frame
        .height
        .saturating_sub(skip)
        .min((63 + vh).min(view.size.1).saturating_sub(oy))
    {
        let dst = (oy + y) * view.size.0 + ox;
        let start = (skip + y) * frame.width;
        pixels[dst..dst + cols].copy_from_slice(&src[start..start + cols]);
    }
}
// During a scroll the menu, toolbar, margins and status remain unchanged
// until the center crosses into a different page. Include every frame
// width so the outgoing page is cleared even across portrait/landscape.
fn scroll_rect(view: &Viewer) -> Option<PixelRect> {
    let (vw, vh) = view.viewport();
    let width = view.frames.iter().map(|f| f.width).max()?.min(vw);
    let x = 6 + (vw - width) / 2;
    let rect = PixelRect {
        x,
        y: 63,
        width,
        height: vh,
    };
    (rect.fits(view.size.0, view.size.1) && view.size.1 >= 93).then_some(rect)
}

fn paint_document(view: &Viewer, pixels: &mut [u32]) {
    for frame in view.frames.iter() {
        draw_page(view, frame, pixels);
    }
}
fn paint(view: &Viewer, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let (w, h) = view.size;
    pixels.fill(WORKSPACE);
    fill(pixels, w, (0, BAR_HEIGHT, w, 33), 0x243449);
    for (rect, action, label) in buttons(w) {
        ui_font::Button {
            primary: matches!(
                (view.continuous, action),
                (true, Action::Reader) | (false, Action::Page)
            ),
            pressed: view.pressed == Some(action),
            disabled: view.extending == 0 && !view.enabled(action),
            focused: false,
        }
        .draw(pixels, (w, h), font, rect, label)?;
    }
    let mut status = Line::new();
    if let Some(f) = view.current() {
        paint_document(view, pixels);
        let _ = write!(
            status,
            "Page {} of {}     {}%    ",
            view.page,
            f.count,
            view.percent(f)
        );
        if view.zoom.is_none() {
            let _ = status.write_str(if view.continuous {
                "Fit width   "
            } else {
                "Fit page   "
            });
        }
        let _ =
            status.write_str(path_line(&view.opened_path, w.saturating_sub(216) / 8, true).text());
    } else {
        let _ = status.write_str("Open a PDF with Ctrl+O.");
    }
    if view.busy() {
        status = Line::new();
        let _ = status.write_str("Rendering page…");
    }
    if let Some(n) = view.jump {
        status = Line::new();
        let _ = status.write_str("Go to page   ");
        if n != 0 {
            let _ = write!(status, "{n}");
        }
        let _ = status.write_str("|    Enter to go     Esc to cancel");
    }
    if h >= 92 {
        fill(
            pixels,
            w,
            (0, h - 24, w, 24),
            if view.jump.is_some() {
                0x305fa6
            } else {
                0x203046
            },
        );
        Surface::new(pixels, w, h, w)?.draw_line(
            font,
            14,
            (8, h as i64 - 7),
            status.text(),
            if view.busy() { MUTED } else { TEXT },
        )?;
    }
    view.menu.paint_marked(
        MENUS,
        pixels,
        (w, h),
        font,
        |a| view.enabled(*a),
        |a| match a {
            Action::Reader => app_menu::Mark::Radio(view.continuous),
            Action::Page => app_menu::Mark::Radio(!view.continuous),
            _ => app_menu::Mark::None,
        },
    )
}
fn run(startup: &p::Startup, paths: Option<Buffer<u8>>) -> Result<()> {
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let view = Viewer::new(paths);
    let client = Client::connect_fitted(directory.0, view)?;
    let mut open = None;
    // Overlap initial file access and helper startup with the window
    // handshake and font setup. Configure can still request a new size.
    {
        let mut view = client.state.borrow_mut();
        if view.pending.is_some() {
            view.schedule(p::monotonic_time());
            view.submit(&mut open, client.event_sender());
        }
    }
    client.open_configured(TITLE, ICON, (WIDTH, HEIGHT))?;
    // SAFETY: native entry retains the validated startup environment.
    let font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains all counted startup strings through join.
    unsafe { environment.from_startup(startup) }?;
    let result = event_loop(
        &client,
        &watchdog,
        &mut open,
        font,
        environment.get(b"HOME")?,
    );
    // Shut down the window before waiting for an admitted VFS read to return.
    // The worker can still post its result until the join below.
    if let Some(updates) = &client.updates {
        shutdown(updates.0);
    }
    drop(open);
    result
}

fn event_loop(
    client: &Client<Viewer>,
    watchdog: &Watchdog,
    open: &mut Option<load::Worker>,
    mut font: Font,
    home: Option<&[u8]>,
) -> Result<()> {
    let mut next_keepalive = 0;
    let mut menu_published = false;
    let mut drawing = Mapping::new(WIDTH * HEIGHT * 4)?;

    loop {
        watchdog.check()?;
        if client.state.borrow().closed {
            return Ok(());
        }
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let menu = client.state.borrow().menu.is_open();
        if menu != menu_published {
            client.set_menu_state(menu)?;
            menu_published = menu;
            continue;
        }
        let browse = core::mem::take(&mut client.state.borrow_mut().browse);
        if browse {
            let mut path = Buffer::new();
            let copied = path.append(&client.state.borrow().opened_path);
            if let Err(error) = copied {
                ui_dialogs::file_error(client, &mut font, "Open PDF", error)?;
                continue;
            }
            let (directory, _) = ui_dialogs::split(&path);
            match ui_dialogs::pick(
                client,
                &mut font,
                "Open PDF",
                ui_dialogs::Mode::OpenFiltered(&[gultall_ui::Filter {
                    label: "PDF documents (*.pdf)",
                    extensions: &[b"pdf"],
                }]),
                home,
                directory,
                b"",
            ) {
                Ok(Some(selection)) => {
                    let mut next = Buffer::new();
                    if let Err(error) = next.append(selection.path()) {
                        ui_dialogs::file_error(client, &mut font, "Open PDF", error)?;
                        continue;
                    }
                    let mut view = client.state.borrow_mut();
                    view.pending = Some(Request::open(next));
                }
                Ok(None) => {}
                Err(error) => ui_dialogs::file_error(client, &mut font, "Open PDF", error)?,
            }
        }
        let mut view = client.state.borrow_mut();
        if let Some((request, result)) = open.as_mut().and_then(load::Worker::take) {
            view.finish(request, result);
        }
        let scroll_only = !view.dirty
            && !view.loading
            && !menu
            && view.jump.is_none()
            && (view.travel != 0 || view.turn.is_some());
        let previous_page = view.page;
        view.schedule(now);
        view.submit(open, client.event_sender());
        if let Some(error) = view.error.take() {
            drop(view);
            let detail = match error {
                -22 | -5 | -32 => {
                    Some("This PDF is damaged or unsupported. The page could not be rendered.")
                }
                -116 => Some("The PDF changed on disk. Reopen it to see the new version."),
                -34 => Some("Enter a page number within this document."),
                _ => None,
            };
            if let Some(detail) = detail {
                ui_dialogs::error_message(client, &mut font, "PDF Viewer", detail)?
            } else {
                ui_dialogs::file_error(client, &mut font, "Open PDF", error)?
            }
            continue;
        }
        if !core::mem::take(&mut view.dirty) {
            let animate = (view.travel != 0 || view.turn.is_some()) && !view.loading;
            let tick = view.tick;
            drop(view);
            if animate {
                if !client.poll_event()? {
                    sleep(
                        tick.saturating_sub(p::monotonic_time())
                            .clamp(100_000, 4_000_000),
                    )?;
                }
            } else {
                client.wait_event()?;
            }
            continue;
        }

        let (width, height) = view.size;
        let count = width * height;
        if drawing.size / 4 < count {
            drawing = Mapping::new(count * 4)?;
        }
        // SAFETY: drawing is private and owned by this continuation, and its
        // current mapping covers the complete checked window geometry.
        let pixels =
            unsafe { core::slice::from_raw_parts_mut(drawing.ptr.cast::<u32>().as_ptr(), count) };
        let patch = if scroll_only && !view.loading && view.page == previous_page {
            scroll_rect(&view)
        } else {
            None
        };
        if let Some(r) = patch {
            fill(pixels, width, (r.x, r.y, r.width, r.height), WORKSPACE);
            paint_document(&view, pixels);
        } else {
            paint(&view, pixels, &mut font)?;
        }
        drop(view);

        let result = if let Some(r) = patch {
            client.patch(r, |i| {
                pixels[(r.y + i / r.width) * width + r.x + i % r.width]
            })
        } else {
            client.present(width, height, |i| pixels[i])
        };
        match result {
            Err(_) if client.state.borrow().closed => return Ok(()),
            Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
            Err(-22) if client.state.borrow().size != (width, height) => continue,
            result => result?,
        }
    }
}

entry!(viewer_entry, worker);

extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: the caller keeps the kernel startup record and strings alive
    // while joining this worker.
    let startup = unsafe { &*(startup as *const p::Startup) };
    // SAFETY: the same kernel-provided startup lifetime covers the arguments.
    let first = unsafe { argument(startup, 1) };
    let paths = (|| {
        let operands = if first == Some(b"--") { 2 } else { 1 };
        if startup.argc > operands + 1 {
            return Err(-22);
        }
        if startup.argc <= operands {
            return Ok(None);
        }
        // SAFETY: the kernel startup record lives until the caller joins this worker.
        let path = unsafe { argument(startup, operands) }.ok_or(-22)?;
        if operands == 1 && path.starts_with(b"-") {
            return Err(-22);
        }
        let mut copy = Buffer::new();
        copy.append(path)?;
        Ok(Some(copy))
    })();
    if matches!(paths, Err(-22)) {
        log(b"usage: pdf-viewer [--] [PATH]\n");
        // SAFETY: the parser has already dropped any partial list.
        unsafe { p::thread_exit(2) }
    }
    let result = paths.and_then(|paths| run(startup, paths));
    if result.is_err() {
        log(b"pdf-viewer: could not open or update the window\n");
    }
    // SAFETY: run has returned and released its owned resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(viewer_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: this owns the completion handle until synchronous join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("pdf-viewer", info)
}
