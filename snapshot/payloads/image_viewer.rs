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
#[path = "lib/image.rs"]
mod image;
#[path = "image_viewer/load.rs"]
mod load;
#[path = "lib/png_encode.rs"]
mod png_encode;
#[path = "image_viewer/timer.rs"]
mod timer;
mod ui_dialogs;

use app_menu::{BAR_HEIGHT, Input, Item, Menu, MenuBar, Shortcut, fill, point};
use buffer::Buffer;
use core::fmt::{self, Write};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use image::Image;

const WIDTH: usize = 624;
const HEIGHT: usize = 420;
const TITLE: &[u8] = b"Image Viewer";
const ICON: &[u8] = include_bytes!("../config/icons/image-viewer.png");
const WORKSPACE: u32 = 0x00171b24;
const TEXT: u32 = 0x00e6ecf6;
const MUTED: u32 = 0x00aab6c8;

const ONE: u64 = 1 << 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Exit,
    Open,
    Fit,
    Actual,
    ZoomIn,
    ZoomOut,
    Copy,
    Previous,
    Next,
}

const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "Image Viewer",
        crate::app_menu::metadata!(
            "View images and animated GIFs.",
            "../build/about-image-viewer.rgba"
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
        label: "Edit",
        parent: None,
        mnemonic: b'e',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Copy,
            label: "Copy",
            action: Some(Action::Copy),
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
                label: "Fit to Window",
                action: Some(Action::Fit),
                shortcut: Some(Shortcut::alt(13, false, "Alt+=")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Actual Size",
                action: Some(Action::Actual),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Previous Image",
                action: Some(Action::Previous),
                shortcut: Some(Shortcut::alt(105, false, "Alt+Left")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Next Image",
                action: Some(Action::Next),
                shortcut: Some(Shortcut::alt(106, false, "Alt+Right")),
            },
        ],
    },
];

#[derive(Clone, Copy)]
struct Rect(usize, usize, usize, usize);

impl Rect {
    fn contains(self, (x, y): (usize, usize)) -> bool {
        (self.0..self.0 + self.2).contains(&x) && (self.1..self.1 + self.3).contains(&y)
    }

    fn area(self) -> (usize, usize, usize, usize) {
        (self.0, self.1, self.2, self.3)
    }
}

struct Layout {
    viewport: Rect,
}

impl Layout {
    fn new((w, h): (usize, usize)) -> Self {
        let top = BAR_HEIGHT + 6;
        Self {
            viewport: Rect(6, top, w.saturating_sub(12), h.saturating_sub(top + 42)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fit,
    Scale(u64),
}

impl Mode {
    fn dimensions(self, (iw, ih): (usize, usize), viewport: (usize, usize)) -> (usize, usize) {
        match self {
            Self::Fit => fitting_size((iw, ih), viewport),
            Self::Scale(scale) => {
                let scale_axis = |axis: usize| {
                    ((axis as u128 * u128::from(scale) / u128::from(ONE)) as usize).max(1)
                };
                (scale_axis(iw), scale_axis(ih))
            }
        }
    }
}

fn encode_clipboard(width: u32, height: u32, pixels: &[u8]) -> Result<Buffer<u8>> {
    let png = png_encode::Png::from_premultiplied_bgra(width, height, pixels)?;
    let mut item = Buffer::new();
    clipboard_client::append_representation(&mut item, clipboard_wire::PNG, png.bytes())?;
    Ok(item)
}

fn copy_frame(image: &Image) -> Result<clipboard_client::Action> {
    let (width, height) = image.size();
    let frame = image.pixels();
    let mut pixels = Buffer::new();
    // SAFETY: the decoder owns this contiguous initialized u32 slice. Its
    // frame cannot advance while this action borrows the image.
    let bytes =
        unsafe { core::slice::from_raw_parts(frame.as_ptr().cast::<u8>(), size_of_val(frame)) };
    pixels.append(bytes)?;
    Ok(clipboard_client::Action::Encode {
        width: width as u32,
        height: height as u32,
        pixels,
        encode: encode_clipboard,
    })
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

struct Viewer {
    size: (usize, usize),
    menu: MenuBar,
    paths: Buffer<Buffer<u8>>,
    selected: usize,
    picked: Option<Buffer<u8>>,
    opened_path: Buffer<u8>,
    image: Option<Image>,
    copy: Option<Result<clipboard_client::Action>>,
    mode: Mode,
    pan: (usize, usize),
    drag: Option<(i32, i32)>,
    open_requested: bool,
    browse: bool,
    loading: bool,
    error: Option<&'static str>,
    deadline: Option<u64>,
    frame_due: bool,
    arm_after_present: bool,
    dirty: bool,
    closed: bool,
}

impl Viewer {
    fn new(paths: Buffer<Buffer<u8>>) -> Self {
        let open_requested = !paths.is_empty();
        Self {
            size: (WIDTH, HEIGHT),
            menu: MenuBar::new(),
            paths,
            selected: 0,
            picked: None,
            opened_path: Buffer::new(),
            image: None,
            copy: None,
            mode: Mode::Fit,
            pan: (0, 0),
            drag: None,
            open_requested,
            browse: false,
            loading: false,
            error: None,
            deadline: None,
            frame_due: false,
            arm_after_present: false,
            dirty: true,
            closed: false,
        }
    }

    fn layout(&self) -> Layout {
        Layout::new(self.size)
    }

    fn enabled(&self, action: Action) -> bool {
        match action {
            Action::Copy => self.image.is_some(),
            Action::Open => !self.loading && !self.open_requested,
            Action::Previous => !self.loading && !self.open_requested && self.selected > 0,
            Action::Next => {
                !self.loading && !self.open_requested && self.selected + 1 < self.paths.len()
            }
            _ => true,
        }
    }

    fn requested_path(&self) -> &[u8] {
        self.picked
            .as_deref()
            .unwrap_or_else(|| &self.paths[self.selected])
    }

    fn action(&mut self, action: Action) {
        if !self.enabled(action) {
            return;
        }
        match action {
            Action::Exit => self.closed = true,
            Action::Copy => self.copy = self.image.as_ref().map(copy_frame),
            Action::Open => self.browse = true,
            Action::Previous | Action::Next => {
                if action == Action::Previous {
                    self.selected -= 1;
                } else {
                    self.selected += 1;
                }
                self.open_requested = true;
            }
            Action::Fit | Action::Actual => {
                self.mode = if action == Action::Fit {
                    Mode::Fit
                } else {
                    Mode::Scale(ONE)
                };
                self.pan = (0, 0);
            }
            Action::ZoomIn | Action::ZoomOut => {
                let Rect(_, _, w, h) = self.layout().viewport;
                self.zoom(
                    if action == Action::ZoomIn { 1 } else { -1 },
                    (w / 2, h / 2),
                );
            }
        }
        self.pan_by(0, 0);
        self.drag = None;
        self.dirty = true;
    }

    fn pan_by(&mut self, dx: isize, dy: isize) {
        if let Some(image) = &self.image
            && matches!(self.mode, Mode::Scale(_))
        {
            let Rect(_, _, w, h) = self.layout().viewport;
            let (iw, ih) = self.mode.dimensions(image.size(), (w, h));
            let next = (
                self.pan
                    .0
                    .saturating_add_signed(dx)
                    .min(iw.saturating_sub(w)),
                self.pan
                    .1
                    .saturating_add_signed(dy)
                    .min(ih.saturating_sub(h)),
            );
            self.dirty |= next != self.pan;
            self.pan = next;
        }
    }

    fn zoom(&mut self, steps: i32, anchor: (usize, usize)) {
        let Some(image) = &self.image else { return };
        let Rect(_, _, w, h) = self.layout().viewport;
        if steps == 0 || w == 0 || h == 0 {
            return;
        }
        let (iw, ih) = image.size();
        let fit = ((w as u64 * ONE / iw as u64).min(h as u64 * ONE / ih as u64)).max(1);
        let scale = match self.mode {
            Mode::Fit => fit,
            Mode::Scale(scale) => scale,
        };
        let (min, max) = (
            (ONE / 64).min(fit).min(scale),
            (ONE * 16).max(fit).max(scale),
        );
        let mut next = scale;
        for _ in 0..steps.unsigned_abs() {
            let candidate = if steps > 0 {
                (u128::from(next) * 5 / 4).max(u128::from(next) + 1)
            } else {
                u128::from(next) * 4 / 5
            };
            let candidate = candidate.clamp(u128::from(min), u128::from(max)) as u64;
            if next == candidate {
                break;
            }
            next = candidate;
        }
        if next == scale {
            return;
        }
        let old = self.mode.dimensions((iw, ih), (w, h));
        self.mode = Mode::Scale(next);
        let new = self.mode.dimensions((iw, ih), (w, h));
        self.pan = (
            anchored_pan(w, old.0, new.0, self.pan.0, anchor.0),
            anchored_pan(h, old.1, new.1, self.pan.1, anchor.1),
        );
        self.dirty = true;
    }

    fn key(&mut self, code: u64, value: u64) {
        if !matches!(value, 1 | 2) {
            return;
        }
        match code {
            103 => self.pan_by(0, -24),
            105 => self.pan_by(-24, 0),
            106 => self.pan_by(24, 0),
            108 => self.pan_by(0, 24),
            _ => {}
        }
    }

    fn finish_open(&mut self, result: Result<Image>) {
        self.loading = false;
        let loaded = result.and_then(|image| {
            let mut display = Buffer::new();
            display.append(self.requested_path())?;
            if let Some(path) = self.picked.take() {
                self.paths.reserve(1)?;
                self.paths.clear();
                self.paths.push(path);
                self.selected = 0;
            }
            Ok((image, display))
        });
        self.picked = None;
        match loaded {
            Ok((image, path)) => {
                self.image = Some(image);
                self.opened_path = path;
                self.error = None;
                self.pan = (0, 0);
                self.deadline = None;
                self.frame_due = false;
                self.arm_after_present = true;
            }
            Err(error) => {
                self.error = Some(match error {
                    -2 => "Image file was not found.",
                    -13 | -1 => "Permission denied while opening the image.",
                    -12 => "There is not enough memory to open this image.",
                    -27 => "Image exceeds the viewer’s decoding limits.",
                    -95 => "Unsupported image format. Choose PNG, JPEG, BMP, GIF or WebP.",
                    -74 => "The image is damaged or uses an unsupported encoding.",
                    _ => "Could not read the image file.",
                })
            }
        }
        self.dirty = true;
    }

    fn advance(&mut self) {
        self.frame_due = false;
        self.deadline = None;
        if let Some(image) = &mut self.image {
            match image.advance() {
                Ok(next) => {
                    self.arm_after_present = next;
                    self.dirty |= next;
                }
                Err(-12) => {
                    self.image = None;
                    self.error = Some("Not enough memory to continue GIF playback.");
                    self.dirty = true;
                }
                Err(_) => {
                    self.image = None;
                    self.error = Some("Could not decode the next GIF frame.");
                    self.dirty = true;
                }
            }
        }
    }

    fn button(&mut self, packed: u64, pressed: bool) {
        if !pressed {
            self.drag = None;
        } else if self.image.is_some()
            && matches!(self.mode, Mode::Scale(_))
            && point(packed).is_some_and(|at| self.layout().viewport.contains(at))
        {
            self.drag = Some(signed_point(packed));
        }
    }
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
                self.size = (a as usize, b as usize);
                self.pan_by(0, 0);
                self.drag = None;
                self.dirty = true;
            }
            WINDOW_RESET => {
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
                let viewport = self.layout().viewport;
                if let Some((x, y)) = point(a).filter(|&at| viewport.contains(at)) {
                    self.zoom((b >> 32) as i32, (x - viewport.0, y - viewport.1));
                    self.drag = None;
                }
            }
            timer::FRAME_DUE if self.deadline == Some(a) => self.frame_due = true,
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

fn fitting_size((iw, ih): (usize, usize), (w, h): (usize, usize)) -> (usize, usize) {
    if w * ih <= h * iw {
        (w, (w * ih / iw).max(1))
    } else {
        ((h * iw / ih).max(1), h)
    }
}

fn composite(pixel: u32, background: u32) -> u32 {
    let alpha = pixel >> 24;
    if alpha == 255 {
        return pixel & 0x00ffffff;
    }
    let over = |shift: u32| {
        let value = (pixel >> shift) & 255;
        let under = (background >> shift) & 255;
        (value + (under * (255 - alpha) + 127) / 255) << shift
    };
    over(16) | over(8) | over(0)
}

fn draw_image(pixels: &mut [u32], stride: usize, viewport: Rect, image: &Image, view: &Viewer) {
    let Rect(x, y, w, h) = viewport;
    let (iw, ih) = image.size();
    if w == 0 || h == 0 || iw == 0 || ih == 0 {
        return;
    }
    let source = image.pixels();
    let (sw, sh) = view.mode.dimensions((iw, ih), (w, h));
    let (dw, dh) = (sw.min(w), sh.min(h));
    let (left, top) = ((w - dw) / 2 + x, (h - dh) / 2 + y);
    let pan_x = view.pan.0.min(sw - dw);
    let pan_y = view.pan.1.min(sh - dh);
    let sample = |value: usize, original: usize, scaled: usize| {
        (value as u128 * original as u128 / scaled as u128) as usize
    };
    for row in 0..dh {
        let sy = sample(row + pan_y, ih, sh);
        let dst = (top + row) * stride + left;
        for col in 0..dw {
            let sx = sample(col + pan_x, iw, sw);
            let background = if (row / 8 + col / 8) % 2 == 0 {
                0x006b7484
            } else {
                0x00484f5d
            };
            pixels[dst + col] = composite(source[sy * iw + sx], background);
        }
    }
}

fn paint(view: &Viewer, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let (w, h) = view.size;
    let layout = view.layout();
    pixels.fill(WORKSPACE);
    fill(pixels, w, layout.viewport.area(), 0x000e1219);
    if let Some(image) = &view.image {
        draw_image(pixels, w, layout.viewport, image, view);
    }
    let mut status = Line::new();
    let mut surface = Surface::new(pixels, w, h, w)?;
    if let Some(image) = &view.image {
        let (iw, ih) = image.size();
        let _ = write!(status, "{iw} × {ih} px    ");
        match view.mode {
            Mode::Fit => status.write_str("Fit to window"),
            Mode::Scale(ONE) => status.write_str("Actual size"),
            Mode::Scale(scale) => write!(
                status,
                "{}%",
                (u128::from(scale) * 100 + u128::from(ONE / 2)) / u128::from(ONE)
            ),
        }
        .ok();
        surface.draw_line(
            font,
            14,
            (7, h.saturating_sub(24) as i64),
            status.text(),
            TEXT,
        )?;
    }
    let path = path_line(&view.opened_path, w.saturating_sub(24) / 8, false);
    let (note, color) = if view.loading {
        ("Opening image…", MUTED)
    } else if view.image.is_some() {
        (path.text(), MUTED)
    } else {
        ("Open a PNG, JPEG, BMP, GIF or WebP image.", MUTED)
    };
    if h > BAR_HEIGHT + 42 {
        surface.draw_line(font, 13, (7, h.saturating_sub(7) as i64), note, color)?;
    }
    view.menu
        .paint_with_items(MENUS, pixels, w, h, font, |action| view.enabled(*action))
}

fn run(startup: &p::Startup, paths: Buffer<Buffer<u8>>) -> Result<()> {
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let view = Viewer::new(paths);
    let client = Client::connect_with_bulk_locks(directory.0, view)?;
    client.open_with_icon(TITLE, ICON)?;
    let mut open = None;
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
    open: &mut Option<load::Job>,
    mut font: Font,
    home: Option<&[u8]>,
) -> Result<()> {
    let signal = timer::Signal::new(client.event_sender())?;
    let _timer = timer::Worker::start(&signal)?;
    let mut next_keepalive = 0;
    let mut menu_published = false;
    let mut drawing = Mapping::new(WIDTH * HEIGHT * 4)?;

    let mut clipboard: Option<clipboard_client::Job> = None;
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
            path.append(&client.state.borrow().opened_path)?;
            let (directory, _) = ui_dialogs::split(&path);
            match ui_dialogs::pick(
                client,
                &mut font,
                "Open Image",
                ui_dialogs::Mode::OpenFiltered(&[
                    gultall_ui::Filter {
                        label: "Supported images (*.jpg, *.jpeg, *.png, *.bmp, *.gif, *.webp)",
                        extensions: &[b"jpg", b"jpeg", b"png", b"bmp", b"gif", b"webp"],
                    },
                    gultall_ui::Filter {
                        label: "JPEG images (*.jpg, *.jpeg)",
                        extensions: &[b"jpg", b"jpeg"],
                    },
                ]),
                home,
                directory,
                b"",
            ) {
                Ok(Some(selection)) => {
                    let mut next = Buffer::new();
                    next.append(selection.path())?;
                    let mut view = client.state.borrow_mut();
                    view.picked = Some(next);
                    view.open_requested = true;
                }
                Ok(None) => {}
                Err(error) => ui_dialogs::file_error(client, &mut font, "Open Image", error)?,
            }
        }
        let copy = client.state.borrow_mut().copy.take();
        if let Some(action) = copy {
            drop(clipboard.take());
            let result = action.and_then(|action| {
                clipboard_client::Job::start(
                    client.updates.as_ref().ok_or(-5)?.0,
                    client.event_sender(),
                    action,
                )
            });
            match result {
                Ok(job) => clipboard = Some(job),
                Err(error) => ui_dialogs::file_error(client, &mut font, "Copy image", error)?,
            }
        }
        if clipboard.as_ref().is_some_and(clipboard_client::Job::ready)
            && let Err(error) = clipboard.take().unwrap().finish()
        {
            ui_dialogs::file_error(client, &mut font, "Copy image", error)?;
        }
        let mut view = client.state.borrow_mut();
        if let Some(result) = open.as_mut().and_then(load::Job::take) {
            *open = None;
            view.finish_open(result);
        }
        if core::mem::take(&mut view.open_requested) {
            match load::Job::start(view.requested_path(), client.event_sender()) {
                Ok(job) => {
                    *open = Some(job);
                    view.loading = true;
                    view.dirty = true;
                }
                Err(error) => view.finish_open(Err(error)),
            }
        }
        if view.frame_due {
            view.advance();
        }
        if let Some(detail) = view.error.take() {
            drop(view);
            ui_dialogs::error_message(client, &mut font, "Image Viewer", detail)?;
            continue;
        }
        if !core::mem::take(&mut view.dirty) {
            drop(view);
            client.wait_event()?;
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
        paint(&view, pixels, &mut font)?;
        drop(view);

        match client.present(width, height, |i| pixels[i]) {
            Err(_) if client.state.borrow().closed => return Ok(()),
            Err(-22) if client.state.borrow().size != (width, height) => continue,
            result => result?,
        }
        let mut view = client.state.borrow_mut();
        if core::mem::take(&mut view.arm_after_present) {
            view.deadline = view
                .image
                .as_ref()
                .and_then(Image::delay_ns)
                .map(|delay| p::monotonic_time().saturating_add(delay));
            signal.arm(view.deadline)?;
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
        let mut paths = Buffer::new();
        for index in operands..startup.argc {
            // SAFETY: the kernel-provided startup lifetime covers the arguments.
            let path = unsafe { argument(startup, index) }.ok_or(-22)?;
            if operands == 1 && path.starts_with(b"-") {
                return Err(-22);
            }
            let mut copy = Buffer::new();
            copy.append(path)?;
            paths.reserve_additional(1)?;
            paths.push(copy);
        }
        Ok(paths)
    })();
    if matches!(paths, Err(-22)) {
        log(b"usage: image-viewer [--] [PATH...]\n");
        // SAFETY: the parser has already dropped any partial list.
        unsafe { p::thread_exit(2) }
    }
    let result = paths.and_then(|paths| run(startup, paths));
    if result.is_err() {
        log(b"image-viewer: could not open or update the window\n");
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
    panic_log("image-viewer", info)
}
