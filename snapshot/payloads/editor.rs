#![cfg_attr(not(test), no_std)]
// The host harness exercises document, menu, and clipboard logic without native entry.
#![cfg_attr(test, allow(dead_code))]

#[path = "lib/app_font.rs"]
mod app_font;
mod app_menu;
#[path = "lib/ui/window_tabs.rs"]
mod tabs;
const BAR_HEIGHT: usize = app_menu::BAR_HEIGHT + tabs::HEIGHT;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
mod editor_buffer;
#[path = "editor/save.rs"]
mod editor_save;
#[path = "lib/emoji_art.rs"]
mod emoji_art;
#[path = "lib/emoji_catalog.rs"]
mod emoji_catalog;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod emoji_fs;
#[path = "lib/emoji_picker.rs"]
mod emoji_picker;
#[path = "editor/grammar.rs"]
mod grammar;
#[path = "lib/markdown_preview.rs"]
mod markdown_preview;
mod path_field;
#[path = "editor/preview.rs"]
mod preview;
#[path = "editor/regex.rs"]
mod regex;
mod scrollbar;
#[path = "editor/settings.rs"]
mod settings;
#[path = "lib/staged_file.rs"]
mod staged_file;
#[path = "lib/buffer.rs"]
mod storage;
#[path = "editor/syntax.rs"]
mod syntax;
#[path = "lib/ui/text_field.rs"]
mod text_field;
mod ui_dialogs;
use ui_dialogs::dialog_paint;
use ui_dialogs::textbox;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use editor_buffer::{Buffer, History, Position, next_column};
use gultall_settings::{Personal, Settings, save_override};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use scrollbar::Scrollbar;
use storage as buffer;
use storage::Buffer as ByteBuffer;

const FONT_SIZE: u32 = 16;
const DEFAULT_TAB_WIDTH: usize = 4;
const MAX_TAB_WIDTH: u64 = 32;
const SETTINGS_FILE: &[u8] = b"editor.jsonc";
const TAB_WIDTH_KEY: &str = "tab_width";
const FONT_KEYS: &[&str] = &[
    TAB_WIDTH_KEY,
    "font",
    "bold_font",
    "italic_font",
    "bold_italic_font",
];
const PAD: usize = 6;
const STATUS_ROWS: usize = 2;
const PAPER: u32 = 0x00161d28;
const INK: u32 = 0x00edf1f5;

#[derive(Clone, Copy)]
struct Geometry {
    width: usize,
    height: usize,
    cell: usize,
    line: usize,
    baseline: i64,
}

impl Geometry {
    fn area(self) -> usize {
        self.height
            .saturating_sub(BAR_HEIGHT + STATUS_ROWS * self.line)
    }

    fn columns(self) -> usize {
        (self.width.saturating_sub(scrollbar::WIDTH + PAD * 2) / self.cell).max(1)
    }

    fn rows(self) -> usize {
        (self.area() / self.line).max(1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Edit,
    Browse(Action),
    Pending(Action, bool, bool),
    ConfirmClose,
    ConfirmTab(usize),
    ConfirmNew,
    Settings,
    Emoji,
}

impl Mode {
    fn pending(self) -> bool {
        matches!(self, Self::Pending(..))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Exit,
    NewTab,
    CloseTab,
    New,
    Open,
    Save,
    SaveAs,
    Settings,
    Undo,
    InsertEmoji,
    SelectAll,
    Cut,
    Copy,
    Paste,
    Highlight,
    MarkdownPreview,
    Syntax(Option<syntax::Language>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingClipboard {
    command: Command,
    revision: u64,
    selection: (usize, usize),
}

const MENUS: &[Menu<Command>] = &[
    crate::app_menu::application!(
        "Editor",
        crate::app_menu::metadata!(
            "Edit text, source code and Markdown.",
            "../build/about-editor.rgba"
        ),
        Command::Exit,
        Item {
            icon: crate::app_menu::MenuIcon::Settings,
            label: "Settings…",
            action: Some(Command::Settings),
            shortcut: None,
        },
        Item {
            icon: crate::app_menu::MenuIcon::New,
            label: "New Tab",
            action: Some(Command::NewTab),
            shortcut: Some(Shortcut::ctrl(20, false, "Ctrl+T"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Exit,
            label: "Close Tab",
            action: Some(Command::CloseTab),
            shortcut: Some(Shortcut::ctrl(17, false, "Ctrl+W"))
        },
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
                action: Some(Command::New),
                shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Folder,
                label: "Open…",
                action: Some(Command::Open),
                shortcut: Some(Shortcut::ctrl(24, false, "Ctrl+O")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save",
                action: Some(Command::Save),
                shortcut: Some(Shortcut::ctrl(31, false, "Ctrl+S")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save As…",
                action: Some(Command::SaveAs),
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
                action: Some(Command::Undo),
                shortcut: Some(Shortcut::ctrl(44, false, "Ctrl+Z")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Cut,
                label: "Cut",
                action: Some(Command::Cut),
                shortcut: Some(Shortcut::ctrl(45, false, "Ctrl+X")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Copy,
                label: "Copy",
                action: Some(Command::Copy),
                shortcut: Some(Shortcut::ctrl(46, false, "Ctrl+C")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Paste,
                label: "Paste",
                action: Some(Command::Paste),
                shortcut: Some(Shortcut::ctrl(47, false, "Ctrl+V")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Select All",
                action: Some(Command::SelectAll),
                shortcut: Some(Shortcut::ctrl(30, false, "Ctrl+A")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Insert Emoji…",
                action: Some(Command::InsertEmoji),
                shortcut: None,
            },
        ],
    },
    Menu {
        about: None,
        label: "View",
        parent: None,
        mnemonic: b'v',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Markdown Preview",
                action: Some(Command::MarkdownPreview),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Highlight",
                action: Some(Command::Highlight),
                shortcut: None,
            },
        ],
    },
    Menu {
        about: None,
        label: "Highlight",
        parent: Some((3, 1)),
        mnemonic: 0,
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Automatic",
                action: Some(Command::Syntax(None)),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Plain Text",
                action: Some(Command::Syntax(Some(syntax::Language::Plain))),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "C",
                action: Some(Command::Syntax(Some(syntax::Language::C))),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "JSON",
                action: Some(Command::Syntax(Some(syntax::Language::Json))),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Lua",
                action: Some(Command::Syntax(Some(syntax::Language::Lua))),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Python",
                action: Some(Command::Syntax(Some(syntax::Language::Python))),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "JavaScript",
                action: Some(Command::Syntax(Some(syntax::Language::JavaScript))),
                shortcut: None,
            },
        ],
    },
];

type Event = (u64, u64, u64);

// Surface replies share a FIFO with window events. Finish the reply before
// doing file I/O, but replay the intervening events after the file action.
struct DeferredEvents {
    storage: Mapping,
    len: usize,
    lost: Option<i64>,
    size: Option<Event>,
    focus: Option<Event>,
    locks: Option<Event>,
    close: Option<Event>,
}

impl DeferredEvents {
    fn new() -> Result<Self> {
        Ok(Self {
            storage: Mapping::new(4096)?,
            len: 0,
            lost: None,
            size: None,
            focus: None,
            locks: None,
            close: None,
        })
    }

    fn entries(&mut self) -> &mut [Event] {
        // SAFETY: the mapping is aligned, writable, and zero-initialized.
        // Its exclusive borrow covers the slice. All Event bit patterns are valid.
        unsafe {
            core::slice::from_raw_parts_mut(
                self.storage.ptr.as_ptr().cast(),
                self.storage.size / size_of::<Event>(),
            )
        }
    }

    fn push(&mut self, event: Event) {
        if self.lost.is_none() && self.len == self.storage.size / size_of::<Event>() {
            match self
                .storage
                .size
                .checked_mul(2)
                .ok_or(-75)
                .and_then(Mapping::new)
            {
                Ok(storage) => {
                    let old = core::mem::replace(&mut self.storage, storage);
                    let len = self.len;
                    // SAFETY: the old mapping contains len initialized entries
                    // and the replacement mapping holds at least that many.
                    let prior =
                        unsafe { core::slice::from_raw_parts(old.ptr.as_ptr().cast(), len) };
                    self.entries()[..len].copy_from_slice(prior);
                }
                Err(error) => self.lost = Some(error),
            }
        }
        if self.lost.is_none() {
            let index = self.len;
            self.entries()[index] = event;
            self.len += 1;
            return;
        }
        // Retain the delivered prefix and the latest control messages so
        // exhaustion cannot leave the client with stale focus or geometry.
        match event.0 {
            WINDOW_CONFIGURE => self.size = Some(event),
            WINDOW_RESET => {
                self.focus = Some(event);
                self.locks = None;
            }
            WINDOW_LOCK_STATE => self.locks = Some(event),
            WINDOW_CLOSE => self.close = Some(event),
            _ => {}
        }
    }
}

struct Document {
    doc: Buffer,
    anchor: (usize, usize),
    row: usize,
    left: usize,
    scroll: Scrollbar,
    path: ByteBuffer<u8>,
    history: History,
    mark: Option<usize>,
    preview: preview::Preview,
    syntax: syntax::Syntax,
    pending_preview: Option<preview::Job>,
}
struct Editor {
    page: Document,
    pages: tabs::Pages<Document>,
    geo: Geometry,
    tab_width: usize,
    home: Option<ByteBuffer<u8>>,
    menu: MenuBar,
    text_menu: textbox::DocumentMenu,
    mode: Mode,
    // Keep native bytes across Open and Save. Only an accepted file action
    // transfers the input path to the document.
    input: ByteBuffer<u8>,
    message: &'static str,
    error: Option<i64>,
    held: u8,
    locks: u64,
    focused: bool,
    closed: bool,
    dirty: bool,
    deferred: DeferredEvents,
    file_failure: Option<(Action, i64)>,
    selecting: bool,
    revision: u64,
    clipboard_action: Option<PendingClipboard>,
}

impl Document {
    fn new() -> Result<Self> {
        Ok(Self {
            doc: Buffer::new()?,
            row: 0,
            left: 0,
            anchor: (0, 0),
            scroll: Scrollbar::default(),
            path: ByteBuffer::new(),
            history: History::new(),
            mark: None,
            preview: Default::default(),
            syntax: Default::default(),
            pending_preview: None,
        })
    }
}

impl Editor {
    fn page_at(&self, i: usize) -> &Document {
        self.pages.other(i).unwrap_or(&self.page)
    }
    fn switched(&mut self) {
        self.supersede_selection();
        self.selecting = false;
        self.page.scroll.event(WINDOW_RESET, 0, 0, 0, 0);
        self.page.preview.event(WINDOW_RESET, 0, 0, 0, 0, 0);
        self.extent();
        self.dirty = true;
        self.message = "";
    }
    fn new_tab(&mut self) {
        if self.mode != Mode::Edit {
            return;
        }
        match self.pages.reserve().and_then(|()| Document::new()) {
            Ok(page) => {
                self.pages.append(core::mem::replace(&mut self.page, page));
                self.switched();
                self.message = "New document";
            }
            Err(error) => {
                self.error = Some(error);
                self.message = "Could not create a new tab";
                self.dirty = true;
            }
        }
    }
    fn close_tab(&mut self, i: usize) {
        if i == self.pages.active {
            if let Some(next) = self.pages.remove_active() {
                self.page = next;
                self.switched();
            } else {
                self.closed = true;
            }
        } else {
            self.pages.remove_other(i);
        }
        self.dirty = true;
    }
    fn tab_action(&mut self, action: tabs::Action) {
        if self.mode != Mode::Edit {
            return;
        }
        match action {
            tabs::Action::New => self.new_tab(),
            tabs::Action::Select(i) if i != self.pages.active => {
                self.pages.select(i, &mut self.page);
                self.switched();
            }
            tabs::Action::Close(i) if self.page_at(i).history.modified() => {
                self.supersede_selection();
                self.mode = Mode::ConfirmTab(i);
            }
            tabs::Action::Close(i) => self.close_tab(i),
            _ => {}
        }
    }

    fn selection(&self) -> (usize, usize) {
        let caret = self.page.doc.caret;
        let mark = self.page.mark.unwrap_or(caret);
        (caret.min(mark), caret.max(mark))
    }

    fn supersede_selection(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.clipboard_action = None;
    }

    fn queue_clipboard(&mut self, command: Command) {
        if self.mode != Mode::Edit || !self.focused {
            return;
        }
        let selection = self.selection();
        if matches!(command, Command::Cut | Command::Copy) && selection.0 == selection.1 {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.clipboard_action = Some(PendingClipboard {
            command,
            revision: self.revision,
            selection,
        });
    }

    fn replace_selection(&mut self, text: &str) -> Result<()> {
        let (start, end) = self.selection();
        self.replace(start, end, text)
    }

    fn replace(&mut self, start: usize, end: usize, text: &str) -> Result<()> {
        if start == end && text.is_empty() {
            return Ok(());
        }
        let position = Position {
            caret: self.page.doc.caret,
            mark: self.page.mark,
            row: self.page.row,
        };
        let preceding = self
            .page
            .doc
            .range(start, position.caret)
            .iter()
            .map(|part| part.iter().filter(|&&byte| byte == b'\n').count())
            .sum::<usize>();
        self.page
            .history
            .replace(&mut self.page.doc, position, start..end, text)?;
        self.page.mark = None;
        self.selecting = false;
        self.page.row = position.row - preceding + text.bytes().filter(|&b| b == b'\n').count();
        let inserted_end = self.page.doc.caret;
        self.page.doc.snap_forward();
        self.page.row += self
            .page
            .doc
            .range(inserted_end, self.page.doc.caret)
            .iter()
            .map(|part| part.iter().filter(|&&byte| byte == b'\n').count())
            .sum::<usize>();
        self.changed(start);
        self.follow();
        Ok(())
    }

    fn undo(&mut self) {
        if let Some((start, position)) = self.page.history.undo(&mut self.page.doc) {
            self.page.mark = position.mark;
            self.page.row = position.row;
            self.selecting = false;
            self.changed(start);
            self.follow();
        }
    }

    fn clipboard_status(&mut self, result: Result<()>, message: &'static str) {
        self.error = result.err();
        self.message = match self.error {
            None => message,
            Some(-61) => "Clipboard is empty",
            Some(-95) => "Clipboard has no text",
            Some(clipboard_client::UNCERTAIN) => "Clipboard may have received the selection",
            Some(_) => "Clipboard action failed",
        };
        self.dirty = true;
    }

    fn take_clipboard_action(
        &mut self,
    ) -> Result<Option<(PendingClipboard, clipboard_client::Action)>> {
        let Some(request) = self.clipboard_action.take() else {
            return Ok(None);
        };
        if self.mode != Mode::Edit || !self.focused || request.revision != self.revision {
            return Ok(None);
        }
        let (start, end) = self.selection();
        match request.command {
            Command::Paste if (start, end) == request.selection => Ok(Some((
                request,
                clipboard_client::Action::Fetch(&[clipboard_wire::TEXT]),
            ))),
            Command::Cut | Command::Copy if start < end && (start, end) == request.selection => {
                let mut bytes = ByteBuffer::new();
                let mime = clipboard_wire::TEXT;
                let length = end - start;
                bytes.reserve(16 + mime.len() + length)?;
                bytes.append(&(mime.len() as u64).to_le_bytes())?;
                bytes.append(&(length as u64).to_le_bytes())?;
                bytes.append(mime)?;
                for part in self.page.doc.range(start, end) {
                    bytes.append(part)?;
                }
                Ok(Some((request, clipboard_client::Action::Publish(bytes))))
            }
            _ => Ok(None),
        }
    }

    fn finish_clipboard(
        &mut self,
        request: PendingClipboard,
        outcome: Result<clipboard_client::Response>,
    ) {
        match outcome {
            Ok(clipboard_client::Response::Committed)
                if matches!(request.command, Command::Cut)
                    && self.mode == Mode::Edit
                    && request.revision == self.revision
                    && self.selection() == request.selection =>
            {
                let result = self.replace_selection("");
                self.clipboard_status(result, "Cut");
            }
            Ok(clipboard_client::Response::Committed) => self.clipboard_status(Ok(()), "Copied"),
            Ok(clipboard_client::Response::Selected(selection))
                if self.mode == Mode::Edit
                    && request.revision == self.revision
                    && self.selection() == request.selection =>
            {
                let result = core::str::from_utf8(&selection.data)
                    .map_err(|_| -84)
                    .and_then(|text| {
                        if text.is_empty() {
                            Ok(())
                        } else {
                            self.replace_selection(text)
                        }
                    });
                self.clipboard_status(result, "Pasted");
            }
            Ok(clipboard_client::Response::Selected(_)) => {}
            Ok(_) => unreachable!(),
            Err(error) => self.clipboard_status(Err(error), ""),
        }
    }

    fn source_width(&self) -> usize {
        self.page.preview.source_width(self.geo.width)
    }

    fn source_columns(&self) -> usize {
        Geometry {
            width: self.source_width(),
            ..self.geo
        }
        .columns()
    }

    fn extent(&mut self) {
        self.page
            .scroll
            .set_extent(self.page.doc.lines, self.geo.rows());
    }

    fn follow(&mut self) {
        self.extent();
        let rows = self.geo.rows();
        let column = self.page.doc.column(
            self.page.doc.line_start(self.page.doc.caret),
            self.page.doc.caret,
            self.tab_width,
        );
        self.page.left = self
            .page
            .left
            .clamp(column.saturating_sub(self.source_columns() - 1), column);
        self.page.scroll.top = self
            .page
            .scroll
            .top
            .clamp(self.page.row.saturating_sub(rows - 1), self.page.row)
            .min(self.page.scroll.end());
    }

    fn locate(&mut self, row: usize) -> usize {
        let (mut line, mut at) = self.page.anchor;
        if row < line / 2 {
            (line, at) = (0, 0);
        }
        if line > row {
            let [left, right] = self.page.doc.range(0, at - 1);
            at = left
                .iter()
                .chain(right)
                .rev()
                .enumerate()
                .filter(|&(_, &byte)| byte == b'\n')
                .nth(line - row - 1)
                .map_or(0, |(back, _)| at - 1 - back);
        } else if line < row {
            let [left, right] = self.page.doc.range(at, self.page.doc.len());
            at = left
                .iter()
                .chain(right)
                .enumerate()
                .filter(|&(_, &byte)| byte == b'\n')
                .nth(row - line - 1)
                .map_or(self.page.doc.len(), |(forward, _)| at + forward + 1);
        }
        self.page.anchor = (row, at);
        at
    }

    fn begin_path(&mut self, action: Action) {
        self.error = None;
        self.input.clear();
        self.mode = Mode::Browse(action);
    }

    fn new_document(&mut self) {
        self.mode = Mode::Edit;
        self.supersede_selection();
        match Buffer::new() {
            Ok(buffer) => {
                self.page.doc = buffer;
                self.page.mark = None;
                self.selecting = false;
                self.page.path.clear();
                self.page.preview.reset(false);
                self.page.syntax.select(&[], None);
                self.input.clear();
                self.page.anchor = (0, 0);
                self.page.scroll = Scrollbar::default();
                self.page.row = 0;
                self.page.left = 0;
                self.page.history = History::new();
                self.error = None;
                self.message = "New document";
                self.follow();
            }
            Err(error) => {
                self.error = Some(error);
                self.message = "New document failed";
            }
        }
    }

    fn command(&mut self, action: Command) {
        self.dirty = true;
        if !matches!(action, Command::Cut | Command::Copy | Command::Paste) {
            self.supersede_selection();
        }
        if matches!(action, Command::Exit) {
            if (0..self.pages.position().1).any(|i| self.page_at(i).history.modified()) {
                self.mode = Mode::ConfirmClose;
            } else {
                self.closed = true;
            }
            return;
        }
        if self.mode != Mode::Edit {
            return;
        }
        match action {
            Command::Exit => unreachable!(),
            Command::NewTab => self.new_tab(),
            Command::CloseTab => self.tab_action(tabs::Action::Close(self.pages.active)),
            Command::New if self.page.history.modified() => self.mode = Mode::ConfirmNew,
            Command::New => self.new_document(),
            Command::Open => self.begin_path(Action::Open),
            Command::Save if !self.page.path.is_empty() => {
                self.mode = Mode::Pending(Action::Save, false, false)
            }
            Command::Save | Command::SaveAs => self.begin_path(Action::Save),
            Command::Cut | Command::Copy | Command::Paste => self.queue_clipboard(action),
            Command::Undo => self.undo(),
            Command::SelectAll => {
                self.page.mark = Some(0);
                self.page.doc.move_to(self.page.doc.len());
                self.page.row = self.page.doc.lines - 1;
                self.follow();
            }
            Command::InsertEmoji => self.mode = Mode::Emoji,
            Command::Settings => self.mode = Mode::Settings,
            Command::Highlight => unreachable!(),
            Command::Syntax(language) => self.page.syntax.select(&self.page.path, language),
            Command::MarkdownPreview => {
                self.page.preview.toggle();
                self.follow();
            }
        }
    }

    fn execute(&mut self, progress: impl FnMut() -> Result<()>) {
        let Mode::Pending(action, new_path, overwrite) = self.mode else {
            return;
        };
        self.mode = Mode::Edit;
        let path: &[u8] = if new_path {
            &self.input
        } else {
            &self.page.path
        };
        let result = match action {
            Action::Open => Buffer::load(path, progress).map(|doc| {
                self.page.doc = doc;
                self.page.history = History::new();
                self.page.mark = None;
                self.supersede_selection();
                self.page.anchor = (0, 0);
                self.page.scroll = Scrollbar::default();
                self.page.row = 0;
                self.page.left = 0;
                self.follow();
                self.message = "Opened";
            }),
            Action::Save => self
                .page
                .doc
                .save(path, new_path.then_some(overwrite), progress)
                .map(|()| self.message = "Saved"),
        };
        match result {
            Ok(()) => {
                if new_path {
                    let was_markdown = preview::markdown_path(&self.page.path);
                    core::mem::swap(&mut self.page.path, &mut self.input);
                    let markdown = preview::markdown_path(&self.page.path);
                    if action == Action::Open {
                        self.page.syntax.select(&self.page.path, None);
                    } else {
                        self.page.syntax.renamed(&self.page.path);
                    }
                    if action == Action::Open || was_markdown != markdown {
                        self.page.preview.reset(markdown);
                        self.follow();
                    }
                }
                self.error = None;
                self.page.history.saved();
            }
            Err(error) => {
                self.error = None;
                self.file_failure = Some((action, error));
                self.message = "";
            }
        }
        self.dirty = true;
    }

    fn settle(&mut self, progress: &mut impl FnMut() -> Result<()>) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        let len = core::mem::take(&mut self.deferred.len);
        for index in 0..len {
            self.execute(&mut *progress);
            let (op, a, b) = self.deferred.entries()[index];
            self.apply_event(op, a, b)?;
            if self.closed {
                return Ok(());
            }
        }
        self.execute(progress);
        if let Some(error) = self.deferred.lost.take() {
            let focus = self.deferred.focus.take().unwrap_or((
                WINDOW_RESET,
                u64::from(self.focused),
                self.locks,
            ));
            for (op, a, b) in [
                self.deferred.size.take(),
                Some(focus),
                self.deferred.locks.take(),
                self.deferred.close.take(),
            ]
            .into_iter()
            .flatten()
            {
                self.apply_event(op, a, b)?;
            }
            self.error = Some(error);
            self.message = "Input queue exhausted";
            self.dirty = true;
        }
        Ok(())
    }

    fn key(&mut self, code: u64, value: u64) {
        if desktop::PROFILE && code == 45 && value == 1 {
            desktop::profile("editor-input", desktop::profile_time());
        }
        let modifier = match code {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            56 => 16,
            100 => 32,
            125 => 64,
            126 => 128,
            _ => 0,
        };
        if modifier != 0 {
            if value == 0 {
                self.held &= !modifier;
            } else {
                self.held |= modifier;
            }
            return;
        }
        if !self.focused || value == 0 {
            return;
        }
        let shift = self.held & 3 != 0;
        let ctrl = self.held & 12 != 0;
        if self.held & 240 != 0 {
            return;
        }
        self.dirty = true;
        match self.mode {
            Mode::Browse(_)
            | Mode::ConfirmTab(_)
            | Mode::ConfirmClose
            | Mode::ConfirmNew
            | Mode::Pending(..)
            | Mode::Settings
            | Mode::Emoji => return,
            Mode::Edit => {}
        }
        let moving = matches!(code, 102..=109);
        if moving {
            if shift {
                self.page.mark.get_or_insert(self.page.doc.caret);
            } else {
                self.page.mark = None;
            }
            self.supersede_selection();
        }
        if ctrl {
            if value == 1 {
                match code {
                    102 => {
                        self.page.doc.move_to(0);
                        self.page.row = 0;
                        self.follow();
                    }
                    107 => {
                        self.page.doc.move_to(self.page.doc.len());
                        self.page.row = self.page.doc.lines - 1;
                        self.follow();
                    }
                    _ => {}
                }
            }
            return;
        }
        self.edit(code, shift);
    }

    fn edit(&mut self, code: u64, shift: bool) {
        let old = self.page.doc.caret;
        let byte = match code {
            15 => Some(b'\t'),
            28 | 96 => Some(b'\n'),
            _ => printable_with_locks(code, shift, self.locks),
        };
        if let Some(byte) = byte {
            let mut raw = [0; 4];
            if let Err(error) = self.replace_selection(char::from(byte).encode_utf8(&mut raw)) {
                self.error = Some(error);
                self.message = "Edit failed";
            }
            return;
        } else {
            match code {
                14 | 111 => {
                    let (start, end) = self.selection();
                    let (start, end) = if start != end {
                        (start, end)
                    } else if code == 14 {
                        (self.page.doc.previous(old), old)
                    } else {
                        (old, self.page.doc.next(old))
                    };
                    if let Err(error) = self.replace(start, end, "") {
                        self.error = Some(error);
                        self.message = "Edit failed";
                    }
                    return;
                }
                105 => {
                    let previous = self.page.doc.previous(old);
                    self.page.row -=
                        usize::from(previous != old && self.page.doc.line_break(previous));
                    self.page.doc.move_to(previous);
                }
                106 => {
                    self.page.row += usize::from(self.page.doc.line_break(old));
                    self.page.doc.move_to(self.page.doc.next(old));
                }
                102 => self.page.doc.move_to(self.page.doc.line_start(old)),
                107 => self.page.doc.move_to(self.page.doc.line_end(old)),
                103 | 104 | 108 | 109 => {
                    let column =
                        self.page
                            .doc
                            .column(self.page.doc.line_start(old), old, self.tab_width);
                    let step = if matches!(code, 104 | 109) {
                        self.geo.rows()
                    } else {
                        1
                    };
                    self.page.row = if matches!(code, 103 | 104) {
                        self.page.row.saturating_sub(step)
                    } else {
                        (self.page.row + step).min(self.page.doc.lines - 1)
                    };
                    let start = self.locate(self.page.row);
                    self.page.doc.move_to(self.page.doc.nearest_column(
                        start,
                        column,
                        self.tab_width,
                    ));
                }
                _ => return,
            }
        }
        self.follow();
    }

    fn changed(&mut self, at: usize) {
        self.supersede_selection();
        self.page.preview.changed();
        self.page.syntax.changed(at);
        if at < self.page.anchor.1 {
            self.page.anchor = (0, 0);
        }
        self.error = None;
        self.message = "";
    }

    fn draw(
        &mut self,
        frame: &mut [u32],
        fonts: &mut markdown_preview::Fonts<'_>,
        ui: &mut Font,
        emoji: &emoji_art::Art,
    ) -> Result<()> {
        let g = self.geo;
        let font = &mut fonts.regular;
        frame.fill(PAPER);
        let viewport = &mut frame[g.width * BAR_HEIGHT.min(g.height)..];
        let mut start = self.locate(self.page.scroll.top);
        let source_width = self.source_width();
        let columns = self.source_columns();
        let text_w = source_width.saturating_sub(PAD + scrollbar::WIDTH);
        let (selection_start, selection_end) = self.selection();
        for row in 0..g.rows().min(self.page.doc.lines - self.page.scroll.top) {
            let line_start = start;
            let (mut at, mut column) =
                self.page
                    .doc
                    .at_column(start, self.page.left, self.tab_width);
            let baseline = (row * g.line) as i64 + g.baseline;
            let end = self.page.left.saturating_add(columns);
            if selection_start < selection_end {
                let line_end = self.page.doc.line_end(line_start);
                let begin = selection_start.max(line_start);
                let last = selection_end.min(line_end);
                let newline = selection_start <= line_end
                    && line_end < selection_end
                    && line_end < self.page.doc.len();
                if begin < last || newline {
                    let left = self.page.doc.column(line_start, begin, self.tab_width);
                    let right = self.page.doc.column(line_start, last, self.tab_width)
                        + usize::from(newline);
                    let x = (PAD + left.saturating_sub(self.page.left) * g.cell).min(text_w);
                    let end_x = (PAD + right.saturating_sub(self.page.left) * g.cell).min(text_w);
                    if x < end_x {
                        for y in row * g.line..((row + 1) * g.line).min(g.area()) {
                            viewport[y * g.width + x..y * g.width + end_x].fill(0x00345279);
                        }
                    }
                }
            }
            let mut surface = Surface::new(viewport, text_w, g.area(), g.width)?;
            let mut boundaries = self.page.doc.boundaries(at);
            while column < end {
                let x = column
                    .checked_sub(self.page.left)
                    .map(|c| (PAD + c * g.cell) as i64);
                if let Some(x) = x
                    && self.focused
                    && self.page.doc.caret == at
                    && self.mode == Mode::Edit
                {
                    let glyph = font.glyph(FONT_SIZE, '_')?;
                    surface.draw_glyph(x, baseline + 2, &glyph, 0x009cc4ff);
                }
                let Some((scalar, _)) = self.page.doc.scalar(at) else {
                    break;
                };
                if self.page.doc.line_break(at) {
                    break;
                }
                let next = boundaries.next().unwrap_or(self.page.doc.len());
                if let Some(x) = x
                    && !matches!(scalar, ' ' | '\t' | '\r')
                {
                    let id = emoji_catalog::across(self.page.doc.range(at, next));
                    if !emoji.draw(id, &mut surface, x, (row * g.line) as i64, g.cell, g.line) {
                        let scalar = if scalar.is_control() {
                            '\u{fffd}'
                        } else {
                            scalar
                        };
                        let glyph = font.glyph(FONT_SIZE, scalar)?;
                        let color = if (selection_start..selection_end).contains(&at) {
                            INK
                        } else {
                            self.page
                                .syntax
                                .color(self.page.scroll.top + row, at - line_start)
                                .unwrap_or(INK)
                        };
                        surface.draw_glyph(x, baseline, &glyph, color);
                    }
                }
                column = next_column(column, scalar == '\t', self.tab_width);
                at = next;
            }
            // A very long line only needs its terminator when another row is visible.
            if row + 1 < g.rows() {
                start = self
                    .page
                    .doc
                    .next(self.page.doc.line_end(at.max(line_start)));
            }
        }
        self.page
            .scroll
            .draw_region(viewport, g.width, source_width, g.area());
        if source_width < g.width
            && g.area() > 0
            && self
                .page
                .preview
                .paint(
                    &mut viewport[source_width..],
                    g.width,
                    g.width - source_width,
                    g.area(),
                    fonts,
                )
                .is_err()
        {
            self.page.preview.paint_failed();
        }
        let status = &mut viewport[g.area() * g.width..];
        let status_height = status.len() / g.width;
        status.fill(0x00262930);
        let mut status = Surface::new(status, g.width, status_height, g.width)?;
        let baseline = g.baseline + g.line as i64;
        let mut label = StatusLine::new();
        use core::fmt::Write;
        let path: &[u8] = if self.page.path.is_empty() {
            b"Untitled"
        } else {
            &self.page.path
        };
        let keep = (g.columns() / 3).min((label.bytes.len() - 96) / 4);
        let tail = path_chars(path, true).count().saturating_sub(keep);
        for ch in path_chars(path, true).skip(tail) {
            let _ = label.write_char(ch);
        }
        let mark = if self.page.history.modified() {
            "*"
        } else {
            ""
        };
        let _ = write!(
            label,
            "{mark}  Ln {}  {}  {}",
            self.page.row + 1,
            self.page.syntax.label(),
            if self.error.is_some() {
                ""
            } else {
                self.message
            }
        );
        status.draw_line(ui, 14, (PAD as i64, baseline), label.text(), INK)?;
        tabs::draw(
            frame,
            (g.width, g.height),
            app_menu::BAR_HEIGHT,
            ui,
            self.pages.position(),
            |i| {
                let page = self.page_at(i);
                (
                    if page.path.is_empty() {
                        b"Untitled"
                    } else {
                        &page.path
                    },
                    page.history.modified(),
                )
            },
        )?;
        self.menu.paint_marked(
            MENUS,
            frame,
            (g.width, g.height),
            ui,
            |_| true,
            |command| match command {
                Command::MarkdownPreview => app_menu::Mark::Check(self.page.preview.shown),
                Command::Syntax(choice) => {
                    app_menu::Mark::Radio(*choice == self.page.syntax.override_language)
                }
                _ => app_menu::Mark::None,
            },
        )?;
        self.text_menu.draw(frame, (g.width, g.height), ui)?;
        self.dirty = false;
        Ok(())
    }
}

struct StatusLine {
    bytes: [u8; 256],
    len: usize,
}

impl StatusLine {
    fn new() -> Self {
        Self {
            bytes: [0; 256],
            len: 0,
        }
    }
    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
}

impl core::fmt::Write for StatusLine {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.len + s.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl WindowEvents for Editor {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if self.mode.pending() {
            self.deferred.push((op, a, b));
            return Ok(());
        }
        self.apply_event(op, a, b)
    }
}

impl Editor {
    fn pointer_caret(&mut self, offset: u64) {
        let x = offset as u32 as i32;
        let y = (offset >> 32) as i32;
        if self.geo.area() == 0 {
            return;
        }
        let row = (y.max(0) as usize).min(self.geo.area() - 1) / self.geo.line;
        let row = (self.page.scroll.top + row).min(self.page.doc.lines - 1);
        let start = self.locate(row);
        let column = self
            .page
            .left
            .saturating_add((x.max(0) as usize).saturating_sub(PAD) / self.geo.cell);
        self.page.row = row;
        self.page
            .doc
            .move_to(self.page.doc.nearest_column(start, column, self.tab_width));
        self.supersede_selection();
        self.follow();
        self.dirty = true;
    }

    fn apply_event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == WINDOW_INVOKE_ACTION {
            // A gesture can arrive after Save was requested but before we
            // retire the action list. Leave the entire pending edit intact.
            if a == 1 && self.mode == Mode::Edit {
                self.command(Command::NewTab);
            }
            return Ok(());
        }
        if matches!(op, clipboard_client::COMPLETED | preview::COMPLETED) {
            return Ok(());
        }
        self.pages.bar.observe(op, a, b);
        if op == WINDOW_CLICK_INTERVAL {
            return Ok(());
        }
        let was_open = self.text_menu.is_open();
        if let Some(command) = self.text_menu.event(op, a, b) {
            self.dirty = true;
            match command {
                Some(textbox::Command::Cut) => self.command(Command::Cut),
                Some(textbox::Command::Copy) => self.command(Command::Copy),
                Some(textbox::Command::Paste) => self.command(Command::Paste),
                Some(textbox::Command::SelectAll) => self.command(Command::SelectAll),
                _ => {}
            }
            return Ok(());
        }
        self.dirty |= was_open != self.text_menu.is_open();
        let previous = self.menu;
        let input = self
            .menu
            .event(MENUS, (self.geo.width, self.geo.height), op, a, b);
        self.dirty |= !self.menu.same_view(&previous);
        if op == WINDOW_BUTTON && b >> 32 == 1 && !matches!(input, app_menu::Input::Pass) {
            self.pages.bar.cancel();
        }
        match input {
            Input::Action(command) => {
                self.command(command);
                return Ok(());
            }
            Input::Consumed => return Ok(()),
            Input::Pass => {}
        }
        if let Some(action) = self.pages.bar.event(
            (self.geo.width, app_menu::BAR_HEIGHT),
            self.pages.position(),
            self.menu.ctrl_only(),
            (op, a, b),
        ) {
            self.tab_action(action);
            return Ok(());
        }
        let source_width = self.source_width();
        if self.mode == Mode::Edit
            && textbox::Input::context_press(op, b)
            && let Some((x, y)) = app_menu::point(a)
            && x < source_width.saturating_sub(scrollbar::WIDTH)
            && (BAR_HEIGHT..BAR_HEIGHT + self.geo.area()).contains(&y)
        {
            let (start, end) = self.selection();
            self.selecting = false;
            self.text_menu
                .open(a, (self.geo.width, self.geo.height), start != end);
            self.dirty = true;
            return Ok(());
        }
        let a = app_menu::document_position(op, app_menu::document_position(op, a));
        let (preview_used, preview_changed) = if (self.page.scroll.dragging() || self.selecting)
            && matches!(op, WINDOW_MOTION | WINDOW_BUTTON)
        {
            (false, false)
        } else {
            self.page.preview.event(
                op,
                a,
                b,
                source_width,
                self.geo.width - source_width,
                self.geo.area(),
            )
        };
        let before = self.page.scroll;
        let used = preview_used
            || self
                .page
                .scroll
                .event(op, a, b, source_width, self.geo.area());
        self.dirty |= preview_changed;
        self.dirty |= before != self.page.scroll;
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.geo.width = a as usize;
                self.geo.height = b as usize;
                self.follow();
                self.dirty = true;
            }
            WINDOW_RESET if a <= 1 && b <= 3 => {
                self.held = 0;
                self.selecting = false;
                if a == 0 {
                    self.supersede_selection();
                }
                self.focused = a == 1;
                if self.focused {
                    self.locks = b;
                }
                self.dirty = true;
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.locks = a,
            WINDOW_KEY if a < 768 && b <= 2 => self.key(a, b),
            WINDOW_CLOSE if a == 0 && b == 0 => self.command(Command::Exit),
            WINDOW_BUTTON
                if !used && self.mode == Mode::Edit && b == u64::from(p::BTN_LEFT) | (1 << 32) =>
            {
                self.page.mark = Some(self.page.doc.caret);
                self.selecting = true;
                self.pointer_caret(a);
                if self.held & 3 == 0 {
                    self.page.mark = Some(self.page.doc.caret);
                }
            }
            WINDOW_MOTION if self.selecting && self.mode == Mode::Edit => self.pointer_caret(a),
            WINDOW_BUTTON
                if b == u64::from(p::BTN_LEFT) && self.selecting && self.mode == Mode::Edit =>
            {
                self.pointer_caret(a);
                self.selecting = false;
            }
            WINDOW_BUTTON | WINDOW_WHEEL | WINDOW_MOTION => {}
            _ => return Err(-5),
        }
        Ok(())
    }
}

struct Frame {
    pixels: Mapping,
    prior: Mapping,
    width: usize,
    height: usize,
    committed: bool,
}

fn pixels(map: &mut Mapping, width: usize, height: usize) -> &mut [u32] {
    // SAFETY: each owner holds an aligned live mapping sized for all pixels;
    // the exclusive input borrow prevents concurrent use.
    unsafe { core::slice::from_raw_parts_mut(map.ptr.as_ptr().cast(), width * height) }
}

impl Frame {
    fn new(g: Geometry) -> Result<Self> {
        Ok(Self {
            pixels: Mapping::new(g.width * g.height * 4)?,
            prior: Mapping::new(g.width * g.height * 4)?,
            width: g.width,
            height: g.height,
            committed: false,
        })
    }

    fn present(
        &mut self,
        client: &Client<Editor>,
        fonts: &mut markdown_preview::Fonts<'_>,
        ui: &mut Font,
        emoji: &emoji_art::Art,
    ) -> Result<()> {
        let (width, height) = (self.width, self.height);
        let next = pixels(&mut self.pixels, width, height);
        let draw = desktop::profile_time();
        client.state.borrow_mut().draw(next, fonts, ui, emoji)?;
        desktop::profile("editor-draw", draw);
        let publish = desktop::profile_time();
        if self.committed {
            let old = pixels(&mut self.prior, width, height);
            let mut damage: Option<PixelRect> = None;
            for (y, (before, after)) in old
                .chunks_exact(width)
                .zip(next.chunks_exact(width))
                .enumerate()
            {
                if let Some(start) = before.iter().zip(after).position(|(a, b)| a != b) {
                    let end = before.iter().zip(after).rposition(|(a, b)| a != b).unwrap();
                    let row = PixelRect {
                        x: start,
                        y,
                        width: end + 1 - start,
                        height: 1,
                    };
                    damage = Some(damage.map_or(row, |bounds| bounds.union(row)));
                }
            }
            if let Some(rect) = damage {
                if rect.width * rect.height * 3 >= width * height * 2 {
                    client.present(width, height, |i| next[i])?;
                } else {
                    client.patch(rect, |i| {
                        next[(rect.y + i / rect.width) * width + rect.x + i % rect.width]
                    })?;
                }
            }
        } else {
            client.present(width, height, |i| next[i])?;
        }
        desktop::profile("editor-publish", publish);
        core::mem::swap(&mut self.pixels, &mut self.prior);
        self.committed = true;
        Ok(())
    }
}

fn environment(startup: &p::Startup) -> Result<p::Environment> {
    let mut environment = p::Environment::new();
    // SAFETY: called with the entry shim's live kernel startup record.
    unsafe { environment.from_startup(startup) }?;
    Ok(environment)
}

fn preferences(home: &[u8]) -> Personal<'_> {
    Personal {
        home,
        keys: FONT_KEYS,
    }
}

fn checked_width(width: u64) -> Result<usize> {
    if (1..=MAX_TAB_WIDTH).contains(&width) {
        Ok(width as usize)
    } else {
        Err(-22)
    }
}

fn tab_width(settings: Option<&Settings>) -> Result<usize> {
    settings
        .map(|settings| settings.unsigned(TAB_WIDTH_KEY))
        .transpose()?
        .flatten()
        .map_or(Ok(DEFAULT_TAB_WIDTH), checked_width)
}

fn load_tab_width(home: Option<&[u8]>) -> Result<usize> {
    tab_width(app_font::settings(SETTINGS_FILE, home, FONT_KEYS)?.as_ref())
}

fn save_tab_width(home: &[u8], width: Option<usize>) -> Result<()> {
    use core::fmt::Write;
    let mut number = StatusLine::new();
    let value = if let Some(width) = width {
        write!(number, "{width}").map_err(|_| -75)?;
        Some(number.text().as_bytes())
    } else {
        None
    };
    save_override(SETTINGS_FILE, preferences(home), TAB_WIDTH_KEY, value)
}

fn editor_title(path: &[u8]) -> desktop::WindowTitle {
    let name = path.rsplit(|&b| b == b'/').next().unwrap();
    desktop::WindowTitle::with_suffix(name, " — Editor", "Editor")
}

enum EditorDialog {
    Action(Mode),
    Error((Action, i64)),
}

impl EditorDialog {
    fn run(self, client: &Client<Editor>, font: &mut Font, emoji: &emoji_art::Art) -> Result<()> {
        use ui_dialogs::{Buttons, Choice, Icon, Message, Mode as PickerMode};
        let mode = match self {
            Self::Error((action, error)) => {
                let title = if action == Action::Open {
                    "Open failed"
                } else {
                    "Save failed"
                };
                if action == Action::Open && error == -84 {
                    ui_dialogs::message(
                        client,
                        font,
                        Message::new(
                            title,
                            &["Editor opens UTF-8 text.", "This file is not valid UTF-8."],
                            Icon::Warning,
                            Buttons::Ok,
                            Choice::Ok,
                        )?,
                    )?;
                    return Ok(());
                }
                if action == Action::Save && error == -95 {
                    ui_dialogs::message(
                        client,
                        font,
                        Message::new(
                            title,
                            &[
                                "Safe replacement is unavailable for this file.",
                                "Use Save As with a new name.",
                            ],
                            Icon::Warning,
                            Buttons::Ok,
                            Choice::Ok,
                        )?,
                    )?;
                    return Ok(());
                }
                return ui_dialogs::file_error(client, font, title, error);
            }
            Self::Action(mode) => mode,
        };
        let confirm = |font: &mut Font, text: &str| {
            ui_dialogs::message(
                client,
                font,
                Message::new(
                    "Editor",
                    &[text],
                    Icon::Warning,
                    Buttons::DiscardCancel,
                    Choice::Cancel,
                )?,
            )
            .map(|choice| choice == Some(Choice::Discard))
        };
        match mode {
            Mode::Settings => settings::run(client, font)?,
            Mode::Emoji => {
                let result = emoji_picker::pick(client, font, emoji);
                let mut state = client.state.borrow_mut();
                if state.mode == Mode::Emoji {
                    state.mode = Mode::Edit;
                    if let Some(sequence) = result? {
                        state.replace_selection(sequence)?;
                    }
                }
            }
            Mode::Browse(action) => {
                let (home, path, modified) = {
                    let state = client.state.borrow();
                    let mut home = ByteBuffer::new();
                    home.append(state.home.as_deref().unwrap_or_default())?;
                    let mut path = ByteBuffer::new();
                    path.append(&state.page.path)?;
                    (home, path, state.page.history.modified())
                };
                let (dir, name) = ui_dialogs::split(&path);
                let (picker, title, initial) = match action {
                    Action::Open => (
                        PickerMode::OpenFiltered(&[gultall_ui::Filter {
                            label: "Text and Markdown (*.txt, *.md, *.markdown)",
                            extensions: &[b"txt", b"md", b"markdown"],
                        }]),
                        "Open File",
                        &b""[..],
                    ),
                    Action::Save => (
                        if preview::markdown_path(&path) {
                            PickerMode::Save("Markdown document (*.md)", "md")
                        } else {
                            PickerMode::Save("Text document (*.txt)", "txt")
                        },
                        if path.is_empty() {
                            "Save File"
                        } else {
                            "Save As"
                        },
                        name,
                    ),
                };
                if let Some(selected) =
                    ui_dialogs::pick(client, font, title, picker, Some(&home), dir, initial)?
                    && (action != Action::Open
                        || !modified
                        || confirm(font, "Discard unsaved edits and open this file?")?)
                {
                    let mut state = client.state.borrow_mut();
                    state.input.clear();
                    state.input.append(selected.path())?;
                    state.mode = Mode::Pending(action, true, selected.overwrite());
                }
            }
            Mode::ConfirmClose | Mode::ConfirmTab(_) => {
                let count = client.state.borrow().pages.position().1;
                for i in 0..count {
                    if matches!(mode,Mode::ConfirmTab(target) if target!=i)
                        || !client.state.borrow().page_at(i).history.modified()
                    {
                        continue;
                    }
                    if !confirm(font, tabs::Caption::discard(i).as_str())? {
                        return Ok(());
                    }
                }
                let mut state = client.state.borrow_mut();
                if let Mode::ConfirmTab(i) = mode {
                    state.close_tab(i);
                } else {
                    state.closed = true;
                }
            }
            Mode::ConfirmNew => {
                if confirm(font, "Discard unsaved edits and start a new file?")? {
                    client.state.borrow_mut().new_document();
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    desktop::profile("editor-worker", desktop::profile_time());
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let environment = environment(startup)?;
    let home = environment
        .get(b"HOME")?
        .filter(|home| !home.is_empty())
        .map(|home| {
            let mut owned = ByteBuffer::new();
            owned.append(home)?;
            Ok::<_, i64>(owned)
        })
        .transpose()?;
    let resources = desktop::profile_time();
    let mut ui = ui_font::open(home.as_deref(), 2 * 1024 * 1024, 256 * 1024)?;
    desktop::profile("editor-ui-font", resources);
    let open_emoji = desktop::profile_time();
    let emoji = emoji_art::Art::open();
    desktop::profile("editor-emoji", open_emoji);
    let settings = desktop::profile_time();
    let preferences = app_font::settings(SETTINGS_FILE, home.as_deref(), FONT_KEYS);
    desktop::profile("editor-font-settings", settings);
    let width = preferences
        .as_ref()
        .map_err(|&error| error)
        .and_then(|settings| tab_width(settings.as_ref()));
    let path = |key| {
        preferences
            .as_ref()
            .map_err(|&error| error)
            .and_then(|settings| app_font::path(settings.as_ref(), key))
    };
    let shared = app_font::Shared::load(home.as_deref());
    let regular_font = desktop::profile_time();
    let (regular, cells, shipped) = app_font::regular(
        app_font::resolve_regular(path("font"), shared.as_ref().map_err(|&error| error)),
        FONT_SIZE,
        b"editor: invalid font setting, using JetBrains Mono NL\n",
    )?;
    desktop::profile("editor-regular-font", regular_font);
    let style = |key, bundled: &'static [u8]| match path(key) {
        Ok(Some(path)) => Some(path),
        Ok(None) if shipped => Some(bundled),
        Ok(None) | Err(_) => None,
    };
    let mut fonts = markdown_preview::Fonts::new(
        regular,
        &emoji,
        FONT_SIZE,
        cells,
        [
            style("bold_font", b"/usr/fonts/JetBrainsMonoNL-Bold.ttf"),
            style("italic_font", b"/usr/fonts/JetBrainsMonoNL-Italic.ttf"),
            style(
                "bold_italic_font",
                b"/usr/fonts/JetBrainsMonoNL-BoldItalic.ttf",
            ),
        ],
    );
    desktop::profile("editor-resources", resources);
    let geo = Geometry {
        width: 512,
        height: 260 + app_menu::BAR_HEIGHT,
        cell: cells.width,
        line: cells.height,
        baseline: cells.baseline as i64,
    };
    let mut editor = Editor {
        page: Document::new()?,
        pages: Default::default(),
        geo,
        tab_width: width.unwrap_or(DEFAULT_TAB_WIDTH),
        home,
        menu: MenuBar::new(),
        text_menu: Default::default(),
        mode: Mode::Edit,
        input: ByteBuffer::new(),
        message: if width.is_ok() {
            "New document"
        } else {
            "Settings error (using tab width 4)"
        },
        error: width.err(),
        held: 0,
        locks: 0,
        focused: false,
        closed: false,
        dirty: true,
        deferred: DeferredEvents::new()?,
        file_failure: None,
        selecting: false,
        revision: 0,
        clipboard_action: None,
    };
    // SAFETY: the generated command entry retains validated positional arguments
    // in its own live argv until the editor continuation joins.
    if let Some(path) = unsafe { argument(startup, 1) } {
        match editor.input.append(path) {
            Ok(()) => editor.mode = Mode::Pending(Action::Open, true, false),
            Err(error) => {
                editor.message = "Open failed";
                editor.error = Some(error);
            }
        }
    }
    editor.extent();
    let client = Client::connect_with_tab_repeat(directory.0, editor)?;
    client.open_with_icon(b"Editor", include_bytes!("../config/icons/editor.png"))?;
    const TASK_ACTIONS: &[(u64, &str)] = &[(1, "New Document")];
    client.set_task_actions(TASK_ACTIONS)?;
    let mut title = editor_title(&[]);
    let mut frame = Frame::new(geo)?;
    let mut menu_published = false;
    let mut next_keepalive = 0;

    let mut pending_clipboard: Option<(clipboard_client::Job, PendingClipboard)> = None;
    let mut keepalive = || {
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        Ok(())
    };
    loop {
        watchdog.check()?;
        keepalive()?;
        let menu_open = {
            let mut state = client.state.borrow_mut();
            if pending_clipboard.is_none()
                && state.clipboard_action.is_none()
                && state
                    .text_menu
                    .poll(client.updates.as_ref().ok_or(-5)?.0, client.event_sender())
            {
                state.dirty = true;
            }
            state.menu.is_open() || state.text_menu.is_open()
        };
        if menu_open != menu_published {
            client.set_menu_state(menu_open)?;
            menu_published = menu_open;
            continue;
        }
        if frame.committed {
            let problem = {
                let mut state = client.state.borrow_mut();
                if state.error.take().is_some() {
                    Some(core::mem::take(&mut state.message))
                } else {
                    state.page.preview.take_error()
                }
            };
            if let Some(detail) = problem {
                ui_dialogs::error_message(&client, &mut ui, "Editor", detail)?;
                continue;
            }
        }
        let modal = {
            let mut state = client.state.borrow_mut();
            state.settle(&mut keepalive)?;
            // An owned dialog needs a live parent surface. Startup operands
            // can fail before the first frame gives the compositor one.
            let failure = frame.committed.then(|| state.file_failure.take()).flatten();
            failure
                .map(EditorDialog::Error)
                .or_else(|| match state.mode {
                    Mode::Emoji
                    | Mode::Browse(_)
                    | Mode::ConfirmTab(_)
                    | Mode::ConfirmClose
                    | Mode::ConfirmNew
                    | Mode::Settings => Some(EditorDialog::Action(state.mode)),
                    _ => None,
                })
        };
        if let Some(dialog) = modal {
            // Retire in-flight task menu gestures before any dialog IPC.
            // Optional menu updates must never abort a user's save.
            if client.set_task_actions(&[]).is_err() {
                log(b"editor: cannot hide taskbar actions\n");
            }
            // Parent events may arrive during presentation and dialog IPC.
            // Keep the originating page and all dirty indexes stable until
            // the request finishes, including when the dialog fails.
            let requested = match dialog {
                EditorDialog::Action(mode) => Some(mode),
                EditorDialog::Error(_) => None,
            };
            if requested.is_some() {
                // The owned dialog keeps the parent's last frame visible.
                // Publish the closed menu before showing any owned dialog.
                let geometry = client.state.borrow().geo;
                if (geometry.width, geometry.height) == (frame.width, frame.height)
                    && frame.present(&client, &mut fonts, &mut ui, &emoji).is_err()
                {
                    client.state.borrow_mut().dirty = true;
                }
            }
            let result = dialog.run(&client, &mut ui, &emoji);
            let mut state = client.state.borrow_mut();
            if requested == Some(state.mode) {
                state.mode = Mode::Edit;
            }
            if let Err(error) = result {
                state.error = Some(error);
                state.message = "Dialog failed";
                state.dirty = true;
            }
            let closed = state.closed;
            drop(state);
            if !closed && client.set_task_actions(TASK_ACTIONS).is_err() {
                log(b"editor: cannot restore taskbar actions\n");
            }
            continue;
        }
        {
            let mut state = client.state.borrow_mut();
            match state.take_clipboard_action() {
                Ok(Some((request, action))) => {
                    drop(pending_clipboard.take());
                    let start = clipboard_client::Job::start(
                        client.updates.as_ref().ok_or(-5)?.0,
                        client.event_sender(),
                        action,
                    );
                    match start {
                        Ok(job) => pending_clipboard = Some((job, request)),
                        Err(error) => state.clipboard_status(Err(error), ""),
                    }
                }
                Ok(None) => {}
                Err(error) => state.clipboard_status(Err(error), ""),
            }
            if pending_clipboard
                .as_ref()
                .is_some_and(|(job, _)| job.ready())
            {
                let (job, request) = pending_clipboard.take().unwrap();
                state.finish_clipboard(request, job.finish());
            }
        }
        let (geometry, dirty, next_title, syntax_pending) = {
            let mut state = client.state.borrow_mut();
            if state.closed {
                return Ok(());
            }
            let width = state.geo.width - state.source_width();
            let state = &mut *state;
            state.dirty |= state.page.preview.update(
                &mut state.page.pending_preview,
                &state.page.doc,
                width,
                client.event_sender(),
            );
            let (syntax_dirty, syntax_pending) =
                state
                    .page
                    .syntax
                    .update(&state.page.doc, state.page.scroll.top, state.geo.rows());
            state.dirty |= syntax_dirty;
            (
                state.geo,
                state.dirty,
                editor_title(&state.page.path),
                syntax_pending,
            )
        };
        if title != next_title {
            client.set_title(next_title.text())?;
            title = next_title;
        }
        let resized = (geometry.width, geometry.height) != (frame.width, frame.height);
        if resized {
            match Frame::new(geometry) {
                Ok(next) => frame = next,
                Err(-12) => {
                    client.wait_event()?;
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        if dirty || resized {
            match frame.present(&client, &mut fonts, &mut ui, &emoji) {
                Ok(()) => {}
                Err(-12) => {
                    let wait = {
                        let mut state = client.state.borrow_mut();
                        state.dirty = true;
                        !state.closed && !state.mode.pending()
                    };
                    if wait {
                        client.wait_event()?;
                    }
                }
                Err(-22)
                    if {
                        let state = client.state.borrow();
                        let geo = state.geo;
                        state.mode.pending()
                            || (geo.width, geo.height) != (frame.width, frame.height)
                    } => {}
                Err(error) => return Err(error),
            }
        } else if syntax_pending {
            if !client.poll_event()? {
                p::nanosleep(1_000_000);
            }
        } else {
            client.wait_event()?;
        }
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("editor", info)
}

#[cfg(not(test))]
entry!(editor_entry, editor_main);
#[cfg(not(test))]
extern "C" fn editor_main(startup: u64) -> ! {
    // SAFETY: native entry validated this startup record and retains it through join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result
        && error != -125
    {
        use core::fmt::Write;
        let mut line = StatusLine::new();
        let _ = writeln!(line, "editor: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: all resources owned by run have been dropped.
    unsafe { p::thread_exit(u64::from(!matches!(result, Ok(()) | Err(-125)))) }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn editor_launch(startup: &p::Startup) -> i32 {
    if startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(editor_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: owned completion remains live through the join.
        Ok(handle) => unsafe { p::thread_join(handle.0) as i32 },
        Err(_) => 1,
    }
}

// The generated command entry validates the options before dispatching here.
#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn editor_tab_preference(startup: &p::Startup, inherit: bool, width: u64) -> i32 {
    use core::fmt::Write;
    if !inherit && checked_width(width).is_err() {
        log(b"editor: tab width must be between 1 and 32\n");
        return 2;
    }
    let result = (|| {
        let environment = environment(startup)?;
        let home = environment
            .get(b"HOME")?
            .filter(|home| !home.is_empty())
            .ok_or(-2)?;
        save_tab_width(home, (!inherit).then_some(width as usize))
    })();
    if let Err(error) = result {
        let mut line = StatusLine::new();
        let _ = writeln!(line, "editor: save tab preference: error {error}");
        log(line.text().as_bytes());
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_editor() -> Editor {
        let mut editor = Editor {
            page: Document::new().unwrap(),
            pages: Default::default(),
            geo: Geometry {
                width: 512,
                height: 260 + app_menu::BAR_HEIGHT,
                cell: 10,
                line: 18,
                baseline: 14,
            },
            tab_width: DEFAULT_TAB_WIDTH,
            home: None,
            menu: MenuBar::new(),
            text_menu: Default::default(),
            mode: Mode::Edit,
            input: ByteBuffer::new(),
            message: "",
            error: None,
            held: 0,
            locks: 0,
            focused: true,
            closed: false,
            dirty: false,
            deferred: DeferredEvents::new().unwrap(),
            file_failure: None,
            selecting: false,
            revision: 0,
            clipboard_action: None,
        };
        editor.extent();
        editor
    }

    #[test]
    fn locate_scans_forward_and_back_across_gap_and_crlf() {
        let mut editor = test_editor();
        let text = "a\r\nβ\n\nlast\n";
        editor.page.doc.replace(0, 0, text).unwrap();
        editor.page.doc.move_to("a\r\nβ".len());
        let starts = [0, 3, 6, 7, text.len()];
        for row in [3, 2, 4, 1, 0, 4] {
            assert_eq!(editor.locate(row), starts[row]);
        }
    }

    fn doc_bytes(editor: &Editor) -> std::vec::Vec<u8> {
        let mut out = std::vec::Vec::new();
        for part in editor.page.doc.range(0, editor.page.doc.len()) {
            out.extend_from_slice(part);
        }
        out
    }

    fn publish_text(action: clipboard_client::Action) -> std::vec::Vec<u8> {
        let clipboard_client::Action::Publish(bytes) = action else {
            panic!("expected clipboard Publish action");
        };
        let raw = &*bytes;
        let mime_len = u64::from_le_bytes(raw[0..8].try_into().unwrap()) as usize;
        let payload_len = u64::from_le_bytes(raw[8..16].try_into().unwrap()) as usize;
        assert_eq!(&raw[16..16 + mime_len], clipboard_wire::TEXT);
        raw[16 + mime_len..16 + mime_len + payload_len].to_vec()
    }

    fn selection_response(text: &[u8]) -> clipboard_client::Response {
        let mut data = ByteBuffer::new();
        data.append(text).unwrap();
        clipboard_client::Response::Selected(clipboard_client::Selection {
            entry: 1,
            revision: 1,
            mime: clipboard_wire::TEXT,
            data,
        })
    }

    fn press_ctrl(editor: &mut Editor, code: u64) {
        editor.event(WINDOW_KEY, 29, 1).unwrap();
        editor.event(WINDOW_KEY, code, 1).unwrap();
        editor.event(WINDOW_KEY, code, 0).unwrap();
        editor.event(WINDOW_KEY, 29, 0).unwrap();
    }

    #[test]
    fn task_action_cannot_retarget_a_pending_dialog() {
        let mut editor = test_editor();
        editor.replace(0, 0, "draft").unwrap();
        editor.command(Command::Save);
        let revision = editor.revision;
        editor.event(WINDOW_INVOKE_ACTION, 1, 1).unwrap();
        assert!(editor.mode == Mode::Browse(Action::Save));
        assert_eq!(editor.revision, revision);
        assert_eq!(editor.pages.position(), (0, 1));
        assert_eq!(doc_bytes(&editor), b"draft");
        editor.mode = Mode::Edit;
        editor.event(WINDOW_INVOKE_ACTION, 1, 3).unwrap();
        assert_eq!(editor.pages.position(), (1, 2));
        assert!(doc_bytes(&editor).is_empty());
    }

    #[test]
    fn tabs_keep_undo_and_dirty_background_documents() {
        let mut editor = test_editor();
        editor.replace(0, 0, "first").unwrap();
        press_ctrl(&mut editor, 20);
        editor.replace(0, 0, "second").unwrap();
        press_ctrl(&mut editor, 104);
        assert_eq!(doc_bytes(&editor), b"first");
        press_ctrl(&mut editor, 44);
        assert!(doc_bytes(&editor).is_empty());
        editor.command(Command::Exit);
        assert!(!editor.closed && editor.mode == Mode::ConfirmClose);
        editor.mode = Mode::Edit;
        editor.tab_action(tabs::Action::Close(1));
        assert!(editor.mode == Mode::ConfirmTab(1));
        for mode in [Mode::ConfirmTab(1), Mode::Browse(Action::Save)] {
            editor.mode = mode;
            press_ctrl(&mut editor, 20);
            press_ctrl(&mut editor, 104);
            assert_eq!(editor.pages.position(), (0, 2));
            assert!(editor.mode == mode);
        }
        editor.mode = Mode::Edit;
        press_ctrl(&mut editor, 109);
        assert_eq!(doc_bytes(&editor), b"second");
        press_ctrl(&mut editor, 44);
        press_ctrl(&mut editor, 17);
        assert_eq!(editor.pages.position(), (0, 1));
    }

    #[test]
    fn document_context_preserves_select_all_and_dismisses_on_reset() {
        let mut editor = test_editor();
        editor.replace(0, 0, "water").unwrap();
        press_ctrl(&mut editor, 30);
        assert_eq!(editor.selection(), (0, 5));
        let right = u64::from(p::BTN_LEFT + 1) | 1 << 32;
        editor.event(WINDOW_BUTTON, 80 | 60 << 32, right).unwrap();
        assert!(editor.text_menu.is_open());
        assert_eq!(editor.selection(), (0, 5));
        editor.event(WINDOW_RESET, 0, 0).unwrap();
        assert!(!editor.text_menu.is_open());
    }

    #[test]
    fn highlight_focus_preview_and_language_selection_are_independent() {
        let mut editor = test_editor();
        editor.page.path.append(b"unit.c").unwrap();
        editor.page.syntax.select(&editor.page.path, None);
        let press = |editor: &mut Editor, code| {
            editor.event(WINDOW_KEY, code, 1).unwrap();
            editor.event(WINDOW_KEY, code, 0).unwrap();
        };
        let view = |editor: &mut Editor| {
            editor.event(WINDOW_KEY, 56, 1).unwrap();
            press(editor, 47);
            editor.event(WINDOW_KEY, 56, 0).unwrap();
        };
        view(&mut editor);
        press(&mut editor, 28);
        assert!(editor.page.preview.shown);
        view(&mut editor);
        for code in [108, 106, 108, 28] {
            press(&mut editor, code);
        }
        assert_eq!(
            editor.page.syntax.override_language,
            Some(syntax::Language::Plain)
        );
        view(&mut editor);
        for code in [108, 106, 1] {
            press(&mut editor, code);
        }
        assert!(editor.menu.is_open());
        press(&mut editor, 1);
        assert!(!editor.menu.is_open());
        assert_eq!(
            editor.page.syntax.override_language,
            Some(syntax::Language::Plain)
        );
        view(&mut editor);
        for code in [108, 106, 28] {
            press(&mut editor, code);
        }
        assert_eq!(editor.page.syntax.override_language, None);
        assert!(editor.page.preview.shown);
    }

    fn open_edit_menu_item(editor: &mut Editor, downs: usize) {
        editor.event(WINDOW_KEY, 56, 1).unwrap(); // Left Alt
        editor.event(WINDOW_KEY, 18, 1).unwrap(); // 'e' -> Edit menu
        editor.event(WINDOW_KEY, 18, 0).unwrap();
        editor.event(WINDOW_KEY, 56, 0).unwrap();
        assert!(editor.menu.is_open());
        for _ in 0..downs {
            editor.event(WINDOW_KEY, 108, 1).unwrap(); // Down
            editor.event(WINDOW_KEY, 108, 0).unwrap();
        }
        editor.event(WINDOW_KEY, 28, 1).unwrap(); // Enter
        editor.event(WINDOW_KEY, 28, 0).unwrap();
        assert!(!editor.menu.is_open());
    }

    /// Set up "apple" replaced by "x", with "x" selected and saved.
    fn setup_apple_replaced_with_x() -> Editor {
        let mut editor = test_editor();
        editor.replace(0, 0, "apple").unwrap();
        editor.page.history.saved();
        editor.page.mark = Some(0);
        editor.page.doc.move_to(5);
        editor.replace_selection("x").unwrap();
        editor.page.mark = Some(0);
        editor.page.doc.move_to(1);
        editor.page.history.saved();
        assert_eq!(doc_bytes(&editor), b"x");
        assert_eq!(editor.selection(), (0, 1));
        assert!(!editor.page.history.modified());
        editor
    }

    #[test]
    fn queued_cut_superseded_by_undo_before_dispatch() {
        // Edit -> Cut from menu, then Ctrl+Z before clipboard dispatch (R-M40c-05).
        let mut editor = setup_apple_replaced_with_x();
        open_edit_menu_item(&mut editor, 1); // Edit -> Cut
        press_ctrl(&mut editor, 44); // Ctrl+Z (Undo)
        assert!(editor.take_clipboard_action().unwrap().is_none());
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));
        assert!(editor.page.history.modified());

        // Same sequence via Ctrl+X shortcut followed by Ctrl+Z before dispatch.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 45); // Ctrl+X (Cut)
        press_ctrl(&mut editor, 44); // Ctrl+Z (Undo)
        assert!(editor.take_clipboard_action().unwrap().is_none());
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));
    }

    #[test]
    fn queued_paste_and_copy_superseded_by_undo_before_dispatch() {
        // Edit -> Paste then Ctrl+Z before dispatch must not fetch or overwrite "apple".
        let mut editor = setup_apple_replaced_with_x();
        open_edit_menu_item(&mut editor, 3); // Edit -> Paste
        press_ctrl(&mut editor, 44); // Ctrl+Z (Undo)
        assert!(editor.take_clipboard_action().unwrap().is_none());
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));

        // Ctrl+V then Ctrl+Z before dispatch.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 47); // Ctrl+V (Paste)
        press_ctrl(&mut editor, 44); // Ctrl+Z (Undo)
        assert!(editor.take_clipboard_action().unwrap().is_none());
        assert_eq!(doc_bytes(&editor), b"apple");

        // Edit -> Copy then Ctrl+Z before dispatch must not publish restored "apple".
        let mut editor = setup_apple_replaced_with_x();
        open_edit_menu_item(&mut editor, 2); // Edit -> Copy
        press_ctrl(&mut editor, 44); // Ctrl+Z (Undo)
        assert!(editor.take_clipboard_action().unwrap().is_none());
        assert_eq!(doc_bytes(&editor), b"apple");
    }

    #[test]
    fn in_flight_cut_and_paste_superseded_by_undo_before_completion() {
        // Cut dispatched while "x" is selected, then Undo restores "apple" before ack.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 45); // Ctrl+X
        let (request, action) = editor.take_clipboard_action().unwrap().unwrap();
        assert_eq!(publish_text(action), b"x");

        press_ctrl(&mut editor, 44); // Ctrl+Z restores "apple" while Cut is in flight
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));

        // Cut acknowledgment must not delete the restored "apple".
        editor.finish_clipboard(request, Ok(clipboard_client::Response::Committed));
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));

        // Paste dispatched, then Undo arrives before clipboard reply.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 47); // Ctrl+V
        let (request, _) = editor.take_clipboard_action().unwrap().unwrap();
        press_ctrl(&mut editor, 44); // Ctrl+Z restores "apple"
        editor.finish_clipboard(request, Ok(selection_response(b"stale")));
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));
    }

    #[test]
    fn acknowledged_cut_then_undo_restores_cut_selection() {
        // Menu Edit -> Cut commits and deletes "x"; Undo restores "x", then "apple".
        let mut editor = setup_apple_replaced_with_x();
        open_edit_menu_item(&mut editor, 1); // Edit -> Cut
        let (request, action) = editor.take_clipboard_action().unwrap().unwrap();
        assert_eq!(publish_text(action), b"x");
        editor.finish_clipboard(request, Ok(clipboard_client::Response::Committed));
        assert_eq!(doc_bytes(&editor), b"");
        assert_eq!(editor.message, "Cut");

        press_ctrl(&mut editor, 44); // Undo Cut -> restores "x"
        assert_eq!(doc_bytes(&editor), b"x");
        assert_eq!(editor.selection(), (0, 1));
        assert!(!editor.page.history.modified());

        press_ctrl(&mut editor, 44); // Undo replacement -> restores "apple"
        assert_eq!(doc_bytes(&editor), b"apple");
        assert_eq!(editor.selection(), (0, 5));
    }

    #[test]
    fn benign_resize_preserves_queued_cut_and_navigation_or_blur_retires_it() {
        // Resize does not retire a pending Cut.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 45); // Ctrl+X
        editor.event(WINDOW_CONFIGURE, 640, 400).unwrap();
        let (request, action) = editor.take_clipboard_action().unwrap().unwrap();
        assert_eq!(publish_text(action), b"x");
        editor.finish_clipboard(request, Ok(clipboard_client::Response::Committed));
        assert_eq!(doc_bytes(&editor), b"");

        // Navigation retires a queued Cut.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 45); // Ctrl+X
        editor.event(WINDOW_KEY, 105, 1).unwrap(); // Left arrow
        assert!(editor.take_clipboard_action().unwrap().is_none());

        // Focus loss retires a queued Paste.
        let mut editor = setup_apple_replaced_with_x();
        press_ctrl(&mut editor, 47); // Ctrl+V
        editor.event(WINDOW_RESET, 0, 0).unwrap();
        assert!(editor.take_clipboard_action().unwrap().is_none());
    }
}
