//! Native binary viewer and overwrite editor.
#![cfg_attr(not(test), no_std)]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

mod app_menu;
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "hex_editor/document.rs"]
mod document;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/editor_save.rs"]
mod save;
mod scrollbar;
#[path = "lib/staged_file.rs"]
mod staged_file;
mod ui_dialogs;
use ui_dialogs::textbox;
mod path_field;
#[path = "hex_editor/view.rs"]
mod view;

use app_menu::{BAR_HEIGHT, Input, Item, Menu, MenuBar, Shortcut};
use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use document::Document;
use gultall_syscall as p;
use gultall_text::Font;
use path_field::Field;

const TITLE: &[u8] = b"Hex Editor";
const ICON: &[u8] = include_bytes!("../config/icons/hex-editor.png");
const WIDTH: usize = 690;
const HEIGHT: usize = 400;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Save,
    SaveAs,
    Exit,
    Undo,
    Copy,
    Paste,
    SelectAll,
    Hex,
    Ascii,
    Go,
    Next,
}
const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "Hex Editor",
        crate::app_menu::metadata!(
            "Inspect and edit bytes in binary files.",
            "../build/about-hex-editor.rgba"
        ),
        Action::Exit,
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::Folder,
                label: "Open…",
                action: Some(Action::Open),
                shortcut: Some(Shortcut::ctrl(24, false, "Ctrl+O")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save",
                action: Some(Action::Save),
                shortcut: Some(Shortcut::ctrl(31, false, "Ctrl+S")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save As…",
                action: Some(Action::SaveAs),
                shortcut: Some(Shortcut::ctrl(31, true, "Ctrl+Shift+S")),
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
                action: Some(Action::Undo),
                shortcut: Some(Shortcut::ctrl(44, false, "Ctrl+Z")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Copy,
                label: "Copy",
                action: Some(Action::Copy),
                shortcut: Some(Shortcut::ctrl(46, false, "Ctrl+C")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Paste,
                label: "Paste",
                action: Some(Action::Paste),
                shortcut: Some(Shortcut::ctrl(47, false, "Ctrl+V")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Select All",
                action: Some(Action::SelectAll),
                shortcut: Some(Shortcut::ctrl(30, false, "Ctrl+A")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Find Hex…",
                action: Some(Action::Hex),
                shortcut: Some(Shortcut::ctrl(33, false, "Ctrl+F")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Find ASCII…",
                action: Some(Action::Ascii),
                shortcut: Some(Shortcut::ctrl(33, true, "Ctrl+Shift+F")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Find Next",
                action: Some(Action::Next),
                shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Go to Offset…",
                action: Some(Action::Go),
                shortcut: Some(Shortcut::ctrl(34, false, "Ctrl+G")),
            },
        ],
    },
];
#[derive(Clone, Copy)]
enum Dialog {
    Open,
    SaveAs,
    Unsaved(Action),
}
struct Window {
    home: Option<Buffer<u8>>,
    path: Buffer<u8>,
    doc: Document,
    ascii: bool,
    high: Option<u8>,
    pattern: Buffer<u8>,
    copied: Buffer<u8>,
    query: Option<Action>,
    field: Field,
    status: &'static str,
    scroll: scrollbar::Scrollbar,
    menu: MenuBar,
    textbox: textbox::Input,
    width: usize,
    height: usize,
    locks: u64,
    alt: bool,
    repaint: bool,
    closed: bool,
    dialog: Option<Dialog>,
    error: Option<(i64, &'static str)>,
}
impl Window {
    fn new(home: Option<Buffer<u8>>) -> Result<Self> {
        Ok(Self {
            home,
            path: Buffer::new(),
            doc: Document::new(Buffer::new())?,
            ascii: false,
            high: None,
            pattern: Buffer::new(),
            copied: Buffer::new(),
            query: None,
            field: Field::empty(),
            status: "",
            scroll: Default::default(),
            menu: MenuBar::new(),
            textbox: Default::default(),
            width: WIDTH,
            height: HEIGHT,
            locks: 0,
            alt: false,
            repaint: true,
            closed: false,
            dialog: None,
            error: None,
        })
    }
    fn resolve(&self, input: &[u8]) -> Result<Buffer<u8>> {
        if input.is_empty() {
            return Err(-22);
        }
        let mut path = Buffer::new();
        if let Some(rest) = input.strip_prefix(b"~/") {
            path.append(self.home.as_deref().ok_or(-2)?)?;
            path.append(b"/")?;
            path.append(rest)?;
        } else {
            path.append(input)?;
        }
        Ok(path)
    }

    fn open(&mut self, input: &[u8]) -> Result<()> {
        let path = self.resolve(input)?;
        let original = fs::read_file(&path)?;

        self.doc = Document::new(original)?;
        self.path = path;
        self.ascii = false;
        self.high = None;
        self.pattern.clear();
        self.scroll = Default::default();
        self.follow();
        self.status = "";
        Ok(())
    }
    fn save_as(&mut self, selected: &[u8], previous: Option<&[u8]>) -> Result<()> {
        let path = self.resolve(selected)?;
        if let Some(previous) = previous {
            let baseline = if *path == *self.path {
                &self.doc.original[..]
            } else {
                previous
            };
            save::replace(&path, baseline, &self.doc.bytes)?;
        } else {
            save::create(&path, &self.doc.bytes)?;
        }
        self.path = path;
        self.doc.saved();
        self.status = "Saved";
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        if self.doc.dirty() {
            save::replace(&self.path, &self.doc.original, &self.doc.bytes)?;
            self.doc.saved();
            self.status = "Saved";
        } else {
            self.status = "No changes";
        }
        Ok(())
    }
    fn proceed(&mut self, action: Action) {
        if action == Action::Exit {
            self.closed = true;
        } else {
            self.dialog = Some(Dialog::Open);
        }
    }
    fn follow(&mut self) {
        let layout = self.layout();
        let cols = layout.cols();
        let rows = layout.rows().max(1);
        self.scroll
            .set_extent(self.doc.bytes.len().div_ceil(cols), rows);
        let line = self.doc.cursor / cols;
        self.scroll.top = self.scroll.top.clamp((line + 1).saturating_sub(rows), line);
    }
    fn find(&mut self) {
        if !self.doc.find(&self.pattern) {
            self.status = "No match";
        } else {
            self.status = "Match";
            self.follow();
        }
    }
    fn action(&mut self, action: Action) -> Result<()> {
        use Action::*;
        self.high = None;
        self.status = "";
        self.query = None;
        self.textbox.invalidate();
        match action {
            Open | Exit if self.doc.dirty() => self.dialog = Some(Dialog::Unsaved(action)),
            Open | Exit => self.proceed(action),
            _ if self.path.is_empty() => self.status = "Open a file first",
            Save => self.save()?,
            SaveAs => self.dialog = Some(Dialog::SaveAs),
            Undo => {
                self.doc.undo();
                self.follow();
            }
            Hex | Ascii | Go => {
                self.field = Field::new(b"")?;
                self.query = Some(action);
            }
            Next => self.find(),
            SelectAll => {
                self.doc.select(0, false);
                self.doc.anchor = self.doc.bytes.len().saturating_sub(1);
                self.follow();
            }
            Copy => {
                let bytes = &self.doc.bytes[self.doc.selection()];
                self.copied.clear();
                if self.ascii {
                    if !bytes.iter().all(|b| matches!(b, 32..=126)) {
                        self.status = "Use Hex to copy nonprinting bytes";
                        return Ok(());
                    }
                    self.copied.append(bytes)?;
                } else {
                    self.copied
                        .reserve(bytes.len().checked_mul(3).ok_or(-12)?)?;
                    for &b in bytes {
                        if !self.copied.is_empty() {
                            self.copied.push(b' ');
                        }
                        self.copied.push(DIGITS[(b >> 4) as usize]);
                        self.copied.push(DIGITS[(b & 15) as usize]);
                    }
                }
                self.textbox.request = Some(textbox::Command::Copy);
            }
            Paste => self.textbox.request = Some(textbox::Command::Paste),
        }
        Ok(())
    }
    fn submit(&mut self, query: Action) -> Result<()> {
        if query == Action::Go {
            let at = document::offset(&self.field.bytes, self.doc.bytes.len())?;
            self.doc.select(at, false);
            self.follow();
        } else {
            self.pattern = document::parse(&self.field.bytes, query == Action::Ascii)?;
            self.find();
        }
        self.query = None;
        Ok(())
    }
    fn key(&mut self, code: u64, value: u64) -> Result<()> {
        if matches!(code, 56 | 100) {
            self.alt = value != 0;
        }
        if value == 0 || self.alt {
            return Ok(());
        }
        let (shift, ctrl) = self.textbox.shift_ctrl();
        self.status = "";
        if let Some(query) = self.query {
            match code {
                1 => self.query = None,
                28 | 96 => self.submit(query)?,
                _ => self
                    .field
                    .key_limited(code, shift, ctrl, self.locks, usize::MAX)?,
            }
            return Ok(());
        }
        if self.doc.bytes.is_empty() {
            return Ok(());
        }
        let cols = self.layout().cols();
        let page = cols * self.layout().rows().max(1);
        let at = self.doc.cursor;
        let next = match code {
            102 if ctrl => 0,
            107 if ctrl => usize::MAX,
            102 => at - at % cols,
            107 => at - at % cols + cols - 1,
            103 => at.saturating_sub(cols),
            108 => at + cols,
            104 => at.saturating_sub(page),
            109 => at + page,
            105 => at.saturating_sub(1),
            106 => at + 1,
            15 if value == 1 => {
                self.ascii = !self.ascii;
                self.high = None;
                self.follow();
                return Ok(());
            }
            1 | 14 => {
                self.high = None;
                return Ok(());
            }
            _ => {
                if !ctrl && let Some(b) = printable_with_locks(code, shift, self.locks) {
                    let byte = if self.ascii {
                        b
                    } else {
                        let Some(n) = (b as char).to_digit(16) else {
                            return Ok(());
                        };
                        let Some(h) = self.high.take() else {
                            self.high = Some(n as u8);
                            self.follow();
                            return Ok(());
                        };
                        h << 4 | n as u8
                    };
                    self.doc.overwrite_at(at, &[byte])?;
                    self.follow();
                }
                return Ok(());
            }
        };
        self.high = None;
        self.doc.select(next, shift);
        self.follow();
        Ok(())
    }
    fn report(&mut self, result: Result<()>, context: &'static str) {
        if let Err(err) = result {
            self.status = "";
            self.error = Some((err, context));
        }
        self.repaint = true;
    }
}
const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == textbox::COMPLETED
            || textbox::Host::text_event(self, op, a, b, self.query.is_some())
        {
            self.repaint = true;
            return Ok(());
        }
        let before = self.menu;
        let input = if self.query.is_none()
            || self.menu.is_open()
            || op != WINDOW_KEY
            || matches!(a, 29 | 42 | 54 | 56 | 97 | 100)
        {
            self.menu.event(MENUS, (self.width, self.height), op, a, b)
        } else {
            self.menu.track_suppressed_key(a, b);
            Input::Pass
        };
        self.repaint |= !before.same_view(&self.menu);
        match input {
            Input::Consumed => return Ok(()),
            Input::Action(action) => {
                let r = self.action(action);
                self.report(r, "Command failed");
                return Ok(());
            }
            Input::Pass => {}
        }
        let layout = self.layout();
        let shifted = a.wrapping_sub((view::BODY as u64) << 32);
        if self
            .scroll
            .event(op, shifted, b, self.width, layout.body_height())
        {
            self.repaint = true;
            return Ok(());
        }
        if self.query.is_some()
            && self
                .field
                .pointer_event(layout.field(), 6, self.textbox.shift_ctrl().0, (op, a, b))
        {
            if textbox::Input::context_press(op, b) {
                textbox::Host::open_text_menu(self, a, (self.width, self.height));
            }
            self.repaint = true;
            return Ok(());
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.width = a as usize;
                self.height = b as usize;
                self.follow();
                self.repaint = true;
            }
            WINDOW_RESET => {
                self.alt = false;
                if a == 1 {
                    self.locks = b & 3;
                }
            }
            WINDOW_BUTTON_CANCEL => {
                self.scroll
                    .event(WINDOW_RESET, 0, 0, self.width, layout.body_height());
            }
            WINDOW_LOCK_STATE => self.locks = a & 3,
            WINDOW_CLOSE => self.action(Action::Exit)?,
            WINDOW_KEY => {
                let result = self.key(a, b);
                if result == Err(-22) && self.query.is_some() {
                    self.status = "Invalid input";
                    self.repaint = true;
                } else if b != 0 {
                    self.report(result, "Edit failed");
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) && b >> 32 == 1 => {
                if let Some((index, ascii)) = layout.hit(a, self.scroll.top)
                    && index < self.doc.bytes.len()
                {
                    self.ascii = ascii;
                    self.doc.select(index, self.textbox.shift_ctrl().0);
                    self.high = None;
                    self.query = None;
                    self.status = "";
                    self.repaint = true;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
fn show_dialog(client: &Client<Window>, font: &mut Font, dialog: Dialog) -> Result<()> {
    use ui_dialogs::{Buttons, Choice, Icon, Message, Mode, Picker};
    match dialog {
        Dialog::Open | Dialog::SaveAs => {
            let (home, path) = {
                let state = client.state.borrow();
                let mut home = Buffer::new();
                home.append(state.home.as_deref().unwrap_or_default())?;
                let mut path = Buffer::new();
                path.append(&state.path)?;
                (home, path)
            };
            let (directory, name) = ui_dialogs::split(&path);
            match dialog {
                Dialog::Open => {
                    if let Some(selection) = ui_dialogs::pick(
                        client,
                        font,
                        "Open file",
                        Mode::Open,
                        Some(&home),
                        directory,
                        b"",
                    )? {
                        client.state.borrow_mut().open(selection.path())?;
                    }
                }
                Dialog::SaveAs => {
                    let picker = Picker::new(
                        "Save As",
                        Mode::Save("Binary file (*.bin)", "bin"),
                        Some(&home),
                        directory,
                        name,
                        ui_dialogs::lease(client),
                    )?;
                    if let Some((selection, original)) =
                        ui_dialogs::pick_prepared(client, font, picker, |path| {
                            fs::read_file(path).map(Some)
                        })?
                    {
                        let mut state = client.state.borrow_mut();
                        state.save_as(selection.path(), original.as_deref())?;
                    }
                }
                _ => unreachable!(),
            }
        }
        Dialog::Unsaved(transition) => {
            let message = Message::new(
                "Unsaved changes",
                &["Save changes to this document before continuing?"],
                Icon::Warning,
                Buttons::SaveDiscardCancel,
                Choice::Save,
            )?;
            let choice = ui_dialogs::message(client, font, message)?;
            let mut state = client.state.borrow_mut();
            match choice {
                Some(Choice::Save) => {
                    state.save()?;
                    state.proceed(transition)
                }
                Some(Choice::Discard) => state.proceed(transition),
                _ => {}
            }
        }
    }
    client.state.borrow_mut().repaint = true;
    Ok(())
}
impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.textbox
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        Some((
            if self.query.is_some() {
                &self.field.bytes[self.field.selection()]
            } else {
                &self.copied
            },
            usize::MAX,
        ))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        if self.query.is_some() {
            return self.field.apply_clipboard(text, usize::MAX);
        }
        let data = document::parse(text, self.ascii)?;
        self.doc.overwrite_at(self.doc.selection().start, &data)?;
        self.follow();
        Ok(())
    }
    fn text_select_all(&mut self) {
        self.field.select_all();
    }
    fn text_finished(&mut self, result: Result<()>) {
        self.report(result, "Check clipboard format and remaining space");
    }
}
fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: the native entry keeps validated startup arrays live through join.
    unsafe { environment.from_startup(startup) }?;
    let home = environment
        .get(b"HOME")?
        .map(|value| {
            let mut owned = Buffer::new();
            owned.append(value)?;
            Ok::<_, i64>(owned)
        })
        .transpose()?;
    let mut state = Window::new(home)?;
    // SAFETY: the native entry retains the immutable startup record through join.
    let first = unsafe { argument(startup, 1) };
    let path = if first == Some(b"--") {
        // SAFETY: same startup mapping; argument checks the given index.
        unsafe { argument(startup, 2) }
    } else {
        first
    };
    if let Some(path) = path {
        let result = state.open(path);
        state.report(result, "Could not open document.");
    }
    let watchdog = Watchdog::start()?;
    let client = Client::connect_options(
        directory.0,
        state,
        MANAGED_CONNECTION,
        CONNECTION_LOCK_STATE | CONNECTION_CLICK_TIMING | CONNECTION_BUTTON_CANCEL,
    )?;
    client.open_with_icon(TITLE, ICON)?;
    // SAFETY: native entry retains the validated startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 512 * 1024) }?;
    let mut frame = None;
    let mut next_keepalive = 0;
    let mut textbox = None;
    let mut menu_published = false;
    loop {
        watchdog.check()?;
        textbox::step(&client, &mut textbox);
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let menu_open = {
            let state = client.state.borrow();
            state.menu.is_open()
        };
        if menu_open != menu_published {
            client.set_menu_state(menu_open)?;
            menu_published = menu_open;
            continue;
        }
        let dialog = client.state.borrow_mut().dialog.take();
        if let Some(dialog) = dialog {
            if let Err(error) = show_dialog(&client, &mut font, dialog) {
                let title = if matches!(dialog, Dialog::Open) {
                    "Open document"
                } else {
                    "Hex Editor"
                };
                ui_dialogs::file_error(&client, &mut font, title, error)?;
            }
            continue;
        }
        let (repaint, width, height) = {
            let mut state = client.state.borrow_mut();
            if state.closed {
                return Ok(());
            }
            (
                core::mem::take(&mut state.repaint),
                state.width,
                state.height,
            )
        };
        if repaint {
            if frame
                .as_ref()
                .is_none_or(|frame: &view::Frame| frame.size() != (width, height))
            {
                frame = Some(view::Frame::new(width, height)?);
            }
            match frame.as_mut().unwrap().present(&client, &mut font) {
                Err(-22)
                    if {
                        let state = client.state.borrow();
                        (state.width, state.height) != (width, height)
                    } =>
                {
                    continue;
                }
                result => result?,
            }
        }
        // The compositor accepts an owned window only after its parent is visible.
        let failure = client.state.borrow_mut().error.take();
        if let Some((error, detail)) = failure {
            match error {
                -22 => ui_dialogs::error_message(&client, &mut font, "Hex Editor", detail)?,
                -116 => ui_dialogs::error_message(
                    &client,
                    &mut font,
                    "Hex Editor",
                    "The file has changed on disk.",
                )?,
                -95 => ui_dialogs::error_message(
                    &client,
                    &mut font,
                    "Hex Editor",
                    "This operation requires a native filesystem.",
                )?,
                _ => ui_dialogs::file_error(&client, &mut font, detail, error)?,
            }
            continue;
        }
        if !client.state.borrow().repaint && !client.state.borrow().closed {
            client.wait_event()?;
        }
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("hex-editor", info)
}

entry!(window_entry, window_main);
extern "C" fn window_main(startup: u64) -> ! {
    // SAFETY: native entry retains the kernel-provided record throughout join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        use core::fmt::Write;
        let mut line = view::Line::<80>::new();
        let _ = writeln!(line, "hex-editor: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: the window and all its resources have been released.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: the native entry validated the immutable startup record.
    let first = unsafe { argument(startup, 1) };
    let max = if first == Some(b"--") { 3 } else { 2 };
    if !(1..=max).contains(&startup.argc) || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(window_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion owns the child and remains live until it joins.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use textbox::Host;

    fn fixture() -> Window {
        let mut w = Window::new(None).unwrap();
        w.path.append(b"/test").unwrap();
        w.doc = Document::new(document::parse(b"ELF!", true).unwrap()).unwrap();
        w
    }
    fn tap(w: &mut Window, code: u64) {
        for value in [1, 0] {
            w.event(WINDOW_KEY, code, value).unwrap();
        }
    }
    #[test]
    fn find_releases_shortcut_before_first_hex_edit() {
        let mut w = fixture();
        w.event(WINDOW_KEY, 29, 1).unwrap();
        tap(&mut w, 33);
        w.event(WINDOW_KEY, 29, 0).unwrap();
        for key in [5, 6, 28, 33] {
            tap(&mut w, key);
        }
        assert_eq!(w.high, Some(15));
        assert!(!w.doc.dirty());
        tap(&mut w, 33);
        assert_eq!(&*w.doc.bytes, b"\xffLF!");
        w.event(WINDOW_CLOSE, 0, 0).unwrap();
        assert!(matches!(w.dialog, Some(Dialog::Unsaved(Action::Exit))));
        assert!(!w.closed);
    }
    #[test]
    fn paste_is_atomic_and_undo_restores_the_entire_selection() {
        let mut w = fixture();
        w.action(Action::SelectAll).unwrap();
        w.action(Action::Copy).unwrap();
        assert_eq!(&*w.copied, b"45 4C 46 21");
        for bad in [b"12 zz".as_slice(), b"1234567890"] {
            assert!(w.text_replace(bad).is_err());
            assert_eq!(&*w.doc.bytes, b"ELF!");
        }
        w.text_replace(b"00 ff").unwrap();
        assert_eq!(&*w.doc.bytes, b"\x00\xffF!");
        w.action(Action::Undo).unwrap();
        assert!(!w.doc.dirty());
        tap(&mut w, 15);
        tap(&mut w, 30);
        assert_eq!(&*w.doc.bytes, b"aLF!");
    }
    #[test]
    fn direct_typing_targets_the_active_byte_but_paste_starts_at_the_low_end() {
        for (anchor, arrow, at) in [(0, 106, 1), (2, 105, 1)] {
            let mut w = fixture();
            w.doc.select(anchor, false);
            w.event(WINDOW_KEY, 42, 1).unwrap();
            tap(&mut w, arrow);
            w.event(WINDOW_KEY, 42, 0).unwrap();
            tap(&mut w, 33);
            assert_eq!((w.doc.cursor, w.high), (at, Some(15)));
            tap(&mut w, 33);
            assert_eq!(&*w.doc.bytes, b"E\xffF!");
            w.action(Action::Undo).unwrap();
            w.doc.anchor = anchor;
            tap(&mut w, 15);
            tap(&mut w, 30);
            assert_eq!(&*w.doc.bytes, b"EaF!");
            w.action(Action::Undo).unwrap();
            w.doc.anchor = anchor;
            w.text_replace(b"XY").unwrap();
            assert_eq!(&w.doc.bytes[anchor.min(at)..][..2], b"XY");
        }
    }

    #[test]
    fn navigation_reflows_and_clamps_partial_rows() {
        let mut w = fixture();
        let mut bytes = Buffer::new();
        bytes.append(&[0; 1001]).unwrap();
        w.doc = Document::new(bytes).unwrap();
        w.event(WINDOW_CONFIGURE, 450, 200).unwrap();
        assert_eq!(w.layout().cols(), 8);
        tap(&mut w, 109);
        assert!(w.scroll.top > 0);
        w.doc.select(1000, false);
        w.event(WINDOW_CONFIGURE, 690, 400).unwrap();
        assert_eq!(w.scroll.top, w.scroll.end());
        let row = w.layout().rows() - 1;
        let point = |x| ((view::BODY as u64 + row as u64 * 21) << 32) | x;
        assert_eq!(
            w.layout().hit(point(483 + 8 * 11), w.scroll.top),
            Some((1000, true))
        );
        assert_eq!(
            w.layout().hit(point(89 + 8 * 24), w.scroll.top),
            Some((1000, false))
        );
    }
}
