#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

mod app_menu;
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
#[path = "stickers/catalog.rs"]
mod catalog;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[allow(dead_code)]
#[path = "lib/fs.rs"]
mod fs;
#[allow(dead_code)]
#[path = "lib/image.rs"]
mod image;
#[path = "stickers/page.rs"]
mod page;
#[path = "lib/png_encode.rs"]
mod png_encode;
#[path = "lib/png_save.rs"]
mod save;
mod ui_dialogs;
use ui_dialogs::{dialog_paint, textbox};
#[allow(dead_code)]
mod path_field;
#[path = "lib/ui/text_field.rs"]
mod text_field;
use path_field::Field;
#[allow(dead_code)]
#[path = "lib/ui_font.rs"]
mod ui_font;
#[path = "stickers/view.rs"]
mod view;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut, fill, point};
use buffer::Buffer;
use catalog::{Picture, WORDS};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use page::*;
use view::{Layout, draw};

const APP: &[u8] = b"Stickers";
const ICON: &[u8] = include_bytes!("../config/icons/stickers.png");
const COLORS: [u32; 6] = [0x26304f, 0xdc2544, 0xeb7200, 0x03875c, 0x146ace, 0x8737c6];
const SLOTS: usize = 6;
const GUIDE: &str = "Drag a sticker here, or click a sticker and then the page.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Exit,
    New,
    Save,
    Undo,
    CopyPiece,
    Paste,
    Delete,
    Flip,
    Grow,
    Shrink,
    Text,
    Color(u32),
    Scene(Scene),
    Next,
    Prev,
    Tile(usize),
}
use Action::{
    Color, CopyPiece, Delete, Exit, Flip, Grow, New, Next, Paste, Prev, Save, Shrink, Text, Tile,
    Undo,
};
const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "Stickers",
        crate::app_menu::metadata!(
            "Arrange pictures and words on a page.",
            "../build/about-stickers.rgba"
        ),
        Exit,
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::New,
                label: "New",
                action: Some(New),
                shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save PNG…",
                action: Some(Save),
                shortcut: Some(Shortcut::ctrl(31, false, "Ctrl+S")),
            },
        ],
    },
    Menu {
        about: None,
        label: "Edit",
        parent: None,
        mnemonic: b'e',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::Undo,
                label: "Undo",
                action: Some(Undo),
                shortcut: Some(Shortcut::ctrl(44, false, "Ctrl+Z")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Copy,
                label: "Copy",
                action: Some(CopyPiece),
                shortcut: Some(Shortcut::ctrl(46, false, "Ctrl+C")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Paste,
                label: "Paste",
                action: Some(Paste),
                shortcut: Some(Shortcut::ctrl(47, false, "Ctrl+V")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Trash,
                label: "Delete",
                action: Some(Delete),
                shortcut: None,
            },
        ],
    },
];

#[derive(Clone, Copy)]
struct Drag {
    index: Option<usize>,
    piece: Piece,
    offset: Point,
    preview: Option<Piece>,
}

struct Window {
    layout: Layout,
    menu: MenuBar,
    dirty: bool,
    closed: bool,
    action: Option<Action>,
    pressed: Option<Action>,
    page: Page,
    copied: Option<Piece>,
    pictures: Buffer<Picture>,
    first: usize,
    color: u32,
    draft: Option<Field>,
    clipboard: textbox::Input,
    export: Option<Piece>,
    pending: Option<Piece>,
    drag: Option<Drag>,
    shift: u8,
    locks: u64,
    note: &'static str,
    problem: Option<&'static str>,
    paper: Mapping,
    tools: image::Image,
}

impl Window {
    fn new(pictures: Buffer<Picture>, skipped: bool) -> Result<Self> {
        Ok(Self {
            layout: Layout {
                width: 752,
                height: 490,
            },
            menu: MenuBar::new(),
            dirty: true,
            closed: false,
            action: None,
            pressed: None,
            page: Page::new(),
            copied: None,
            pictures,
            first: 0,
            color: COLORS[0],
            draft: None,
            clipboard: textbox::Input::default(),
            export: None,
            pending: None,
            drag: None,
            shift: 0,
            locks: 0,
            note: GUIDE,
            problem: skipped.then_some("Some stickers could not be loaded."),
            paper: Mapping::new(W * H * 4)?,
            tools: image::Image::first_frame(include_bytes!("../config/stickers/tools.png"))?,
        })
    }

    fn theme(&self, i: usize) -> &str {
        self.pictures
            .get(i)
            .and_then(|p| core::str::from_utf8(&p.theme).ok())
            .unwrap_or("Words")
    }
    fn count(&self) -> usize {
        self.pictures.len() + WORDS.len()
    }
    fn sheet_end(&self, first: usize) -> usize {
        let mut i = first + 1;
        while i < self.count() && i < first + SLOTS && self.theme(i) == self.theme(first) {
            i += 1
        }
        i
    }
    fn browse(&mut self, next: bool) {
        let mut first = 0;
        if next {
            first = self.sheet_end(self.first) % self.count()
        } else {
            let end = if self.first == 0 {
                self.count()
            } else {
                self.first
            };
            while self.sheet_end(first) < end {
                first = self.sheet_end(first)
            }
        }
        self.first = first;
        self.pending = None;
    }
    fn word(&self, caption: Caption) -> Piece {
        Piece::new(
            Kind::Word(caption, self.color),
            caption.text().len() * 39 + 14,
            84,
        )
    }
    fn tile(&self, i: usize) -> Piece {
        if let Some(pic) = self.pictures.get(i) {
            let (w, h) = pic.image.size();
            Piece::new(Kind::Picture(i, false), w, h)
        } else {
            let mut caption = Caption::default();
            for c in WORDS[i - self.pictures.len()].bytes() {
                caption.push(c)
            }
            self.word(caption)
        }
    }
    fn cancel(&mut self) {
        self.pending = None;
        self.drag = None;
        self.pressed = None;
        self.draft = None;
        self.note = GUIDE;
    }
    fn edit(&mut self, change: impl FnOnce(Piece) -> Piece) -> Result<()> {
        if let Some(piece) = self.pending {
            self.pending = Some(change(piece))
        } else if let Some(i) = self.page.selected {
            let p = self.page.pieces[i];
            let new = change(p);
            if new != p {
                self.page.record(Some(i), new)?
            }
        }
        Ok(())
    }

    fn edit_availability(&self) -> impl Fn(&Action) -> bool + use<> {
        let can_copy = self.page.selected.is_some() && self.drag.is_none();
        let drafting = self.draft.is_some();
        let selected = self
            .draft
            .as_ref()
            .is_some_and(|f| !f.selection().is_empty());
        let can_paste = (self.copied.is_some() || drafting) && self.drag.is_none();
        move |action| match action {
            CopyPiece => can_copy || selected,
            Paste => can_paste,
            _ => true,
        }
    }

    fn activate(&mut self, a: Action) -> Result<()> {
        self.note = GUIDE;
        if let Some(field) = &mut self.draft {
            match a {
                Undo => return field.key(44, false, true, 0),
                CopyPiece | Paste => {
                    self.clipboard.invalidate();
                    self.clipboard.request = Some(if a == Paste {
                        textbox::Command::Paste
                    } else {
                        textbox::Command::Copy
                    });
                    return Ok(());
                }
                _ => {}
            }
        }
        match a {
            Exit | Save | New => self.action = Some(a),
            Undo => {
                let placing = self.draft.is_some() || self.pending.is_some();
                self.cancel();
                if !placing {
                    self.page.undo()
                }
            }
            CopyPiece => {
                if let Some(index) = self.page.selected {
                    self.copied = Some(self.page.pieces[index]);
                    self.export = self.copied;
                }
            }
            Paste => {
                if let Some(piece) = self.copied {
                    // Each paste advances the position. Wrap at the page edge
                    // so the next copy stays fully on the page.
                    let advance = |position: i32, limit: i32| {
                        if position == limit {
                            0
                        } else {
                            (position + 24).min(limit)
                        }
                    };
                    let piece = piece.at((
                        advance(piece.x, W as i32 - piece.w),
                        advance(piece.y, H as i32 - piece.h),
                    ));
                    self.page.record(None, piece)?;
                    self.copied = Some(piece);
                    self.cancel();
                    if let Kind::Word(_, color) = piece.kind {
                        self.color = color;
                    }
                }
            }
            Next | Prev => self.browse(a == Next),
            Action::Scene(scene) => self.page.background(scene)?,
            Delete => {
                if self.draft.take().is_none() && self.pending.take().is_none() {
                    self.page.delete()?
                }
            }
            Grow | Shrink => self.edit(|p| p.resize(a == Grow))?,
            Flip => self.edit(|mut p| {
                if let Kind::Picture(_, ref mut flipped) = p.kind {
                    *flipped = !*flipped
                }
                p
            })?,
            Text => {
                self.pending = None;
                self.page.selected = None;
                if let Some(field) = self.draft.take() {
                    let mut c = Caption::default();
                    for &byte in field.bytes.iter() {
                        c.push(byte);
                    }
                    if !c.text().trim().is_empty() {
                        self.pending = Some(self.word(c))
                    }
                } else {
                    self.draft = Some(Field::empty())
                }
            }
            Color(color) => {
                self.color = color;
                self.edit(|mut p| {
                    if let Kind::Word(c, _) = p.kind {
                        p.kind = Kind::Word(c, color)
                    }
                    p
                })?
            }
            Tile(i) => {
                self.draft = None;
                self.page.selected = None;
                self.pending = Some(self.tile(i))
            }
        }
        Ok(())
    }
    fn down(&mut self, packed: u64) -> Result<()> {
        let Some(at) = point(packed) else {
            return Ok(());
        };
        let target = self.layout.hit(self, at);
        self.pressed = target;
        if let Some(Tile(i)) = target {
            self.activate(Tile(i))?;
            let piece = self.pending.unwrap();
            self.drag = Some(Drag {
                index: None,
                piece,
                offset: (piece.w / 2, piece.h / 2),
                preview: None,
            });
        } else if let Some(pos) = self.layout.page_at(at) {
            self.note = GUIDE;
            if self.draft.is_some() {
                self.activate(Text)?
            }
            if let Some(piece) = self.pending {
                self.drag = Some(Drag {
                    index: None,
                    piece,
                    offset: (piece.w / 2, piece.h / 2),
                    preview: Some(piece.centered(pos)),
                });
            } else {
                self.page.selected = self
                    .page
                    .pieces
                    .iter()
                    .rposition(|p| p.hit(pos, &self.pictures));
                if let Some(i) = self.page.selected {
                    let piece = self.page.pieces[i];
                    if let Kind::Word(_, color) = piece.kind {
                        self.color = color;
                    }
                    self.drag = Some(Drag {
                        index: Some(i),
                        piece,
                        offset: (pos.0 - piece.x, pos.1 - piece.y),
                        preview: Some(piece),
                    });
                }
            }
        }
        Ok(())
    }
    fn pointer(&mut self, packed: u64, release: bool) -> Result<()> {
        let at = point(packed);
        if let Some(d) = &mut self.drag {
            d.preview = at
                .and_then(|p| self.layout.page_at(p))
                .map(|(x, y)| d.piece.at((x - d.offset.0, y - d.offset.1)));
        }
        if release {
            let pressed = self.pressed.take();
            if let Some(d) = self.drag.take() {
                if let Some(piece) = d.preview {
                    self.page.record(d.index, piece)?;
                    self.pending = None;
                }
            } else if let Some(a) = pressed
                && at.and_then(|p| self.layout.hit(self, p)) == Some(a)
            {
                self.activate(a)?;
            }
        }
        Ok(())
    }
    fn key(&mut self, code: u64) -> Result<()> {
        if code == 1 {
            self.cancel();
            self.page.selected = None
        } else if self.drag.is_some() {
            return Ok(());
        } else if let Some(c) = &mut self.draft {
            match code {
                28 | 96 => self.activate(Text)?,
                _ => {
                    let (shift, ctrl) = self.clipboard.shift_ctrl();
                    match c.key_limited(code, shift, ctrl, self.locks, 32) {
                        Ok(()) | Err(-36) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
        } else {
            let step = if self.shift == 0 { 6 } else { 24 };
            match code {
                14 | 111 => self.activate(Delete)?,
                103 => self.edit(|p| p.at((p.x, p.y - step)))?,
                108 => self.edit(|p| p.at((p.x, p.y + step)))?,
                105 => self.edit(|p| p.at((p.x - step, p.y)))?,
                106 => self.edit(|p| p.at((p.x + step, p.y)))?,
                _ => {}
            }
        }
        Ok(())
    }
    fn input(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == WINDOW_KEY && matches!(a, 42 | 54) {
            let bit = if a == 42 { 1 } else { 2 };
            if b == 0 {
                self.shift &= !bit
            } else {
                self.shift |= bit
            }
        }
        let editing = self.draft.is_some() && !self.menu.is_open();
        if op == textbox::COMPLETED || textbox::Host::text_event(self, op, a, b, editing) {
            self.dirty = true;
            return Ok(());
        }
        if editing {
            let bounds = self.layout.caption();
            if textbox::Input::context_press(op, b)
                && point(a).is_some_and(|(x, y)| dialog_paint::contains(bounds, x, y))
            {
                textbox::Host::open_text_menu(self, a, (self.layout.width, self.layout.height));
                self.dirty = true;
                return Ok(());
            }
            if self
                .draft
                .as_mut()
                .unwrap()
                .pointer_event(bounds, 7, self.shift != 0, (op, a, b))
            {
                self.dirty = true;
                return Ok(());
            }
        }
        let before = self.menu;
        let enabled = self.edit_availability();
        let input = self.menu.event_with_items(
            MENUS,
            (self.layout.width, self.layout.height),
            op,
            a,
            b,
            enabled,
        );
        self.dirty |= !self.menu.same_view(&before);
        if !matches!(input, Input::Pass) {
            self.drag = None;
            self.pressed = None;
            if let Input::Action(action) = input {
                self.dirty = true;
                self.activate(action)?
            }
            return Ok(());
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.layout = Layout {
                    width: a as usize,
                    height: b as usize,
                };
                self.drag = None;
                self.pressed = None;
            }
            WINDOW_RESET => {
                self.drag = None;
                self.pressed = None;
                self.shift = 0;
                if a == 1 {
                    self.locks = b & 3
                }
            }
            WINDOW_LOCK_STATE if a <= 3 => self.locks = a,
            WINDOW_CLOSE => self.action = Some(Exit),
            WINDOW_KEY if b == 1 || b == 2 => self.key(a)?,
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                if b >> 32 == 1 {
                    self.down(a)?
                } else {
                    self.pointer(a, true)?
                }
            }
            WINDOW_MOTION if self.drag.is_some() => self.pointer(a, false)?,
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}
impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = self.draft.as_ref()?;
        Some((&field.bytes[field.selection()], 32))
    }
    fn text_select_all(&mut self) {
        if let Some(field) = &mut self.draft {
            field.select_all();
        }
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        if !text.iter().all(|b| (32..=126).contains(b)) {
            return Err(-22);
        }
        self.draft.as_mut().ok_or(-22)?.apply_clipboard(text, 32)
    }
    fn text_finished(&mut self, result: Result<()>) {
        if result.is_err() {
            self.problem = Some("Clipboard edit failed. Use up to 32 printable ASCII characters.");
        }
        self.dirty = true;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if self.input(op, a, b).is_err() {
            self.drag = None;
            self.pressed = None;
            self.problem = Some("Not enough memory for that edit.");
            self.dirty = true;
        }
        Ok(())
    }
}
fn perform(client: &Client<Window>, font: &mut Font, home: &[u8], action: Action) -> Result<()> {
    use ui_dialogs::{Buttons, Choice, Icon, Message, Mode};
    if action == Save {
        if let Some(choice) = ui_dialogs::pick(
            client,
            font,
            "Save PNG",
            Mode::Save("PNG image (*.png)", "png"),
            Some(home),
            None,
            b"",
        )? {
            let mut s = client.state.borrow_mut();
            view::compose(&mut s, font, false)?;
            save::save(
                (W, H),
                pixels(&mut s.paper, W * H),
                choice.path(),
                Some(choice.overwrite()),
            )?;
            s.page.saved();
            s.note = "PNG saved!";
        }
    } else {
        let unsaved = {
            let s = client.state.borrow();
            s.page.changed()
                || s.draft.as_ref().is_some_and(|c| !c.bytes.is_empty())
                || matches!(
                    s.pending,
                    Some(Piece {
                        kind: Kind::Word(..),
                        ..
                    })
                )
        };
        if unsaved {
            let lines = [if action == New {
                "Discard unsaved changes and start a new picture?"
            } else {
                "Discard unsaved changes and close Stickers?"
            }];
            let msg = Message::new(
                "Stickers",
                &lines,
                Icon::Question,
                Buttons::DiscardCancel,
                Choice::Cancel,
            )?;
            if ui_dialogs::message(client, font, msg)? != Some(Choice::Discard) {
                return Ok(());
            }
        }
        let mut s = client.state.borrow_mut();
        if action == Exit {
            s.closed = true
        } else {
            s.cancel();
            s.page = Page::new()
        }
    }
    Ok(())
}
struct Frame {
    layout: Layout,
    work: Mapping,
    prior: Mapping,
    committed: bool,
}

fn pixels(map: &mut Mapping, count: usize) -> &mut [u32] {
    assert!(count <= map.size / size_of::<u32>());
    // SAFETY: exclusively borrowed, page-aligned mapping with room for count words.
    unsafe { core::slice::from_raw_parts_mut(map.ptr.as_ptr().cast(), count) }
}

impl Frame {
    fn new(layout: Layout) -> Result<Self> {
        let bytes = layout.width * layout.height * size_of::<u32>();
        Ok(Self {
            layout,
            work: Mapping::new(bytes)?,
            prior: Mapping::new(bytes)?,
            committed: false,
        })
    }

    fn present(&mut self, client: &Client<Window>, font: &mut Font) -> Result<()> {
        let Layout { width, height } = self.layout;
        let next = pixels(&mut self.work, width * height);
        draw(&mut client.state.borrow_mut(), next, font)?;
        if self.committed {
            if let Some(rect) = frame_damage(pixels(&mut self.prior, width * height), next, width) {
                client.patch(rect, |i| {
                    next[(rect.y + i / rect.width) * width + rect.x + i % rect.width]
                })?;
            }
        } else {
            client.present(width, height, |i| next[i])?;
            self.committed = true;
        }
        core::mem::swap(&mut self.work, &mut self.prior);
        Ok(())
    }
}

fn encode_clipboard(width: u32, height: u32, pixels: &[u8]) -> Result<Buffer<u8>> {
    let png = png_encode::Png::from_premultiplied_bgra(width, height, pixels)?;
    let mut item = Buffer::new();
    clipboard_client::append_representation(&mut item, clipboard_wire::PNG, png.bytes())?;
    Ok(item)
}

fn export_piece(
    client: &Client<Window>,
    font: &mut Font,
    piece: Piece,
) -> Result<clipboard_client::Job> {
    let pixels = view::snapshot(&mut client.state.borrow_mut(), font, piece)?;
    clipboard_client::Job::start(
        client.updates.as_ref().ok_or(-5)?.0,
        client.event_sender(),
        clipboard_client::Action::Encode {
            width: piece.w as u32,
            height: piece.h as u32,
            pixels,
            encode: encode_clipboard,
        },
    )
}

fn event_loop(
    client: &Client<Window>,
    watchdog: &Watchdog,
    home: &[u8],
    font: &mut Font,
) -> Result<()> {
    let mut frame = None;
    let mut text_job = None;
    let mut image_job = None;
    let mut menu_published = false;
    let mut next_keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        textbox::step(client, &mut text_job);
        let export = client.state.borrow_mut().export.take();
        if let Some(piece) = export {
            drop(image_job.take());
            match export_piece(client, font, piece) {
                Ok(job) => image_job = Some(job),
                Err(error) => ui_dialogs::file_error(client, font, "Copy sticker", error)?,
            }
        }
        if image_job.as_ref().is_some_and(clipboard_client::Job::ready) {
            match image_job.take().unwrap().finish() {
                Ok(_) => {
                    let mut s = client.state.borrow_mut();
                    s.note = "Copied! Press Ctrl+V to paste.";
                    s.dirty = true;
                }
                Err(error) => ui_dialogs::file_error(client, font, "Copy sticker", error)?,
            }
        }
        let action = client.state.borrow_mut().action.take();
        if let Some(action) = action {
            if let Err(error) = perform(client, font, home, action) {
                ui_dialogs::file_error(client, font, "Stickers", error)?;
            }
            client.state.borrow_mut().dirty = true;
            continue;
        }
        let (layout, menu_open, dirty, closed) = {
            let state = client.state.borrow();
            (
                state.layout,
                state.menu.is_open(),
                state.dirty,
                state.closed,
            )
        };
        if closed {
            return Ok(());
        }
        if menu_open != menu_published {
            client.set_menu_state(menu_open)?;
            menu_published = menu_open;
            continue;
        }
        if dirty {
            client.state.borrow_mut().dirty = false;
            if frame
                .as_ref()
                .is_none_or(|frame: &Frame| frame.layout != layout)
            {
                frame = Some(Frame::new(layout)?);
            }
            let serial = client.configure_serial();
            match frame.as_mut().unwrap().present(client, font) {
                Err(STALE_CONFIGURE) => {
                    frame = None;
                    client.state.borrow_mut().dirty = true;
                    if client.configure_serial() == serial {
                        client.wait_event()?;
                    }
                    continue;
                }
                Err(-22) if layout != client.state.borrow().layout => continue,
                result => result?,
            }
            continue;
        }
        // The owned alert needs a published parent, including at startup.
        let problem = client.state.borrow_mut().problem.take();
        if let Some(detail) = problem {
            ui_dialogs::error_message(client, font, "Stickers", detail)?;
            continue;
        }
        client.wait_event()?;
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let mut env = p::Environment::new();
    // SAFETY: the startup mapping remains live until the worker joins.
    unsafe { env.from_startup(startup) }?;
    let home = env.get(b"HOME")?.unwrap_or(b"/");
    let (pictures, skipped) = catalog::load(home)?;
    let window = Window::new(pictures, skipped)?;
    let size = (window.layout.width, window.layout.height);
    let client = Client::connect_fitted(directory.0, window)?;
    // SAFETY: native entry retains the validated startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    client.open_configured(APP, ICON, size)?;
    match event_loop(&client, &watchdog, home, &mut font) {
        Err(-125) if client.state.borrow().closed => Ok(()),
        result => result,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("stickers", info)
}

#[cfg(not(test))]
entry!(stickers_entry, stickers_main);
#[cfg(not(test))]
extern "C" fn stickers_main(startup: u64) -> ! {
    // SAFETY: native entry retains the validated startup record until join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if result.is_err() {
        log(b"Stickers: could not open or update window\n");
    }
    // SAFETY: the worker has released its window, mappings and handles.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(stickers_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion handle remains live through join.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(x: u64, y: u64) -> u64 {
        x | (y << 32)
    }
    fn click(s: &mut Window, pos: u64) {
        let left = u64::from(p::BTN_LEFT);
        s.input(WINDOW_BUTTON, pos, left | 1 << 32).unwrap();
        s.input(WINDOW_BUTTON, pos, left).unwrap();
    }
    #[test]
    fn copy_paste_keeps_the_transformed_piece_and_creates_independent_edits() {
        let mut pics = Buffer::new();
        pics.reserve(1).unwrap();
        pics.push(catalog::test_picture());
        let mut s = Window::new(pics, false).unwrap();
        let shortcut = |s: &mut Window, key| {
            for (code, value) in [(29, 1), (key, 1), (key, 0), (29, 0)] {
                s.input(WINDOW_KEY, code, value).unwrap();
            }
        };
        shortcut(&mut s, 47);
        assert!(s.page.pieces.is_empty());
        click(&mut s, at(43, 182));
        click(&mut s, at(410, 238));
        s.activate(Grow).unwrap();
        s.activate(Flip).unwrap();
        let copied = s.page.pieces[0];
        assert!(matches!(copied.kind, Kind::Picture(0, true)));
        shortcut(&mut s, 46);
        assert!(s.export == Some(copied));
        s.activate(Shrink).unwrap();
        let original = s.page.pieces[0];

        shortcut(&mut s, 47);
        shortcut(&mut s, 47);
        assert!(s.page.pieces[1] == copied.at((copied.x + 24, copied.y + 24)));
        assert!(s.page.pieces[2] == copied.at((copied.x + 48, copied.y + 48)));
        assert_eq!(s.page.selected, Some(2));
        shortcut(&mut s, 44);
        assert_eq!(s.page.pieces.len(), 2);
        assert!(s.page.pieces[0] == original);
    }

    #[test]
    fn caption_paste_selection_and_undo_do_not_replace_the_piece_clipboard() {
        use textbox::Host;
        let mut s = Window::new(Buffer::new(), false).unwrap();
        click(&mut s, at(43, 182));
        click(&mut s, at(410, 238));
        s.activate(CopyPiece).unwrap();
        let original = s.copied;
        s.activate(Text).unwrap();
        s.text_replace(b"elk").unwrap();
        s.text_select_all();
        assert!(s.text_replace(b"two\nlines").is_err());
        assert!(s.text_replace(&[b'a'; 33]).is_err());
        assert_eq!(s.text_selection().unwrap().0, b"elk");
        s.text_replace(b"moose").unwrap();
        s.activate(Undo).unwrap();
        assert_eq!(s.text_selection().unwrap().0, b"elk");
        s.activate(Text).unwrap();
        assert!(matches!(s.pending.unwrap().kind,Kind::Word(c,_) if c.text()=="elk"));
        assert!(s.copied == original && s.export == original);
    }

    #[test]
    fn words_placement_drag_reset_and_keyboard() {
        let mut s = Window::new(Buffer::new(), false).unwrap();
        click(&mut s, at(43, 182));
        assert!(s.pending.is_some() && s.page.pieces.is_empty());
        click(&mut s, at(410, 238));
        let original = s.page.pieces[0];
        assert!(matches!(original.kind,Kind::Word(c,_) if c.text()=="Eric"));
        s.down(at(410, 238)).unwrap();
        s.pointer(at(607, 220), false).unwrap();
        s.input(WINDOW_RESET, 0, 0).unwrap();
        s.pointer(at(607, 220), true).unwrap();
        assert!(s.page.pieces[0] == original);
        s.key(106).unwrap();
        assert_eq!(s.page.pieces[0].x, original.x + 6);
        s.activate(Flip).unwrap();
        s.activate(Undo).unwrap();
        assert!(s.page.pieces[0] == original);
        s.activate(Text).unwrap();
        for code in [46, 30, 20, 28] {
            s.key(code).unwrap()
        }
        click(&mut s, at(495, 215));
        assert!(matches!(s.page.pieces[1].kind,Kind::Word(c,_) if c.text()=="cat"));
    }
    #[test]
    fn overlapping_copies_select_the_front_piece_and_survive_resize() {
        let mut s = Window::new(Buffer::new(), false).unwrap();
        for i in 0..2 {
            s.activate(Tile(i)).unwrap();
            click(&mut s, at(435, 242));
        }
        let back = s.page.pieces[0];
        let front = s.page.pieces[1];
        click(&mut s, at(435, 242));
        s.activate(Delete).unwrap();
        assert!(s.page.pieces[..] == [back]);
        s.activate(Undo).unwrap();
        assert!(s.page.pieces[..] == [back, front]);
        s.input(WINDOW_CONFIGURE, 640, 420).unwrap();
        assert!(s.page.pieces[..] == [back, front]);
        s.activate(Action::Scene(Scene::Snow)).unwrap();
        s.activate(Undo).unwrap();
        assert!(s.page.scene == Scene::Paper && s.page.pieces[..] == [back, front]);
    }

    #[test]
    fn undo_stack_and_save_point() {
        let mut page = Page::new();
        let a = Piece::new(Kind::Picture(0, false), 64, 64);
        let b = a.at((90, 90));
        page.record(None, a).unwrap();
        page.record(None, b).unwrap();
        page.saved();
        let moved = a.resize(true).at((9999, 9999));
        assert_eq!((moved.x + moved.w, moved.y + moved.h), (960, 600));
        page.record(Some(0), moved).unwrap();
        assert!(page.pieces[..] == [b, moved]);
        page.delete().unwrap();
        page.background(Scene::Road).unwrap();
        for _ in 0..3 {
            page.undo()
        }
        assert!(page.scene == Scene::Paper && page.pieces[..] == [a, b] && !page.changed());
        page.undo();
        page.record(None, moved).unwrap();
        assert!(page.changed());
    }
    #[test]
    fn alpha_and_flipped_hit_testing() {
        let mut pics = Buffer::new();
        pics.reserve(1).unwrap();
        let pic = catalog::test_picture();
        pics.push(pic);
        let piece = Piece::new(Kind::Picture(0, false), 200, 200);
        assert!(!piece.hit((1, 1), &pics));
        assert!(piece.hit((90, 90), &pics));
        let flipped = Piece {
            kind: Kind::Picture(0, true),
            ..piece
        };
        for x in 0..180 {
            assert_eq!(piece.hit((x, 57), &pics), flipped.hit((179 - x, 57), &pics));
        }
        let mut s = Window::new(pics, false).unwrap();
        s.down(at(40, 170)).unwrap();
        s.pointer(at(412, 223), true).unwrap();
        s.activate(Flip).unwrap();
        assert!(s.page.pieces[0].kind == Kind::Picture(0, true));
    }
}
