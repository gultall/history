//! Native structured editor for lossless JSON and JSONC documents.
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
#[path = "json_editor/document.rs"]
mod document;
#[path = "json_editor/form.rs"]
mod form;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/editor_save.rs"]
mod save;
#[path = "lib/staged_file.rs"]
mod staged_file;
mod ui_dialogs;
use ui_dialogs::textbox;
mod path_field;
#[path = "json_editor/view.rs"]
mod view;

use app_menu::{BAR_HEIGHT, Input, Item, Menu, MenuBar, Shortcut};
use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use document::{Document, Kind};
use form::{Edit, Field, Focus, Form, Transition};
use gultall_syscall as p;
use gultall_text::Font;

const TITLE: &[u8] = b"JSON Editor";
const ICON: &[u8] = include_bytes!("../config/icons/json-editor.png");
const WIDTH: usize = 674;
const HEIGHT: usize = 400;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Browse,
    Toggle,
    Edit,
    Rename,
    Add,
    Insert,
    MoveUp,
    MoveDown,
    Remove,
    Exit,
}

const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "JSON Editor",
        crate::app_menu::metadata!(
            "View and edit structured JSON data.",
            "../build/about-json-editor.rgba"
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
                icon: crate::app_menu::MenuIcon::New,
                label: "New",
                action: Some(Action::New),
                shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
            },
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
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Modify…",
                action: Some(Action::Edit),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Rename…",
                action: Some(Action::Rename),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::New,
                label: "Add…",
                action: Some(Action::Add),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Insert Before…",
                action: Some(Action::Insert),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Move Up",
                action: Some(Action::MoveUp),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Move Down",
                action: Some(Action::MoveDown),
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Trash,
                label: "Delete…",
                action: Some(Action::Remove),
                shortcut: None,
            },
        ],
    },
    Menu {
        about: None,
        label: "View",
        parent: None,
        mnemonic: b'v',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Generic,
            label: "Expand / Collapse",
            action: Some(Action::Toggle),
            shortcut: None,
        }],
    },
];

#[derive(Clone, Copy)]
enum Dialog {
    Open,
    SaveAs(Option<Transition>),
    Unsaved(Transition),
    Remove(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Tree,
    Table,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Tree(usize),
    Disclosure(usize),
    Property(usize),
    EmptyTable,
    Accept,
    Cancel,
    Focus(Focus),
    Type(Kind),
    Boolean(bool),
    Context(usize),
}

struct Snapshot {
    doc: Document,
    selected: usize,
    container: usize,
    pane: Pane,
}

struct Context {
    at: (usize, usize),
    items: [Option<Action>; 7],
    count: usize,
    selected: usize,
    top: usize,
}

impl Context {
    fn new(at: (usize, usize)) -> Self {
        Self {
            at,
            items: [None; 7],
            count: 0,
            selected: 0,
            top: 0,
        }
    }

    fn add(&mut self, available: bool, action: Action) {
        if available {
            self.items[self.count] = Some(action);
            self.count += 1;
        }
    }
}

struct Window {
    textbox: textbox::Input,
    doc: Option<Document>,
    path: Buffer<u8>,
    original: Buffer<u8>,
    home: Option<Buffer<u8>>,
    selected: usize,
    container: usize,
    pane: Pane,
    top: usize,
    table_top: usize,
    history: Buffer<Snapshot>,
    context: Option<Context>,
    right_pressed: bool,
    prompt: Option<Form>,
    dialog: Option<Dialog>,
    menu: MenuBar,
    modified: bool,
    repaint: bool,
    closed: bool,
    modifiers: u8,
    locks: u64,
    pressed: Option<Target>,
    last_click: Option<(Target, u64)>,
    status: &'static str,
    error: Option<(i64, &'static str)>,
    width: usize,
    height: usize,
}

impl Window {
    fn new(home: Option<Buffer<u8>>) -> Self {
        Self {
            textbox: textbox::Input::default(),
            doc: None,
            path: Buffer::new(),
            original: Buffer::new(),
            home,
            selected: 0,
            container: 0,
            pane: Pane::Tree,
            top: 0,
            table_top: 0,
            history: Buffer::new(),
            context: None,
            right_pressed: false,
            prompt: None,
            dialog: None,
            menu: MenuBar::new(),
            modified: false,
            repaint: true,
            closed: false,
            modifiers: 0,
            locks: 0,
            pressed: None,
            last_click: None,
            status: "Create a document with File → New or open an existing file.",
            error: None,
            width: WIDTH,
            height: HEIGHT,
        }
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
        let mut bytes = Buffer::new();
        bytes.append(&original)?;
        let doc = Document::parse(bytes, path.ends_with(b".jsonc"))?;
        self.install_document(doc, path, original);
        Ok(())
    }

    fn new_document(&mut self) -> Result<()> {
        let mut original = Buffer::new();
        original.append(b"{}\n")?;
        let mut bytes = Buffer::new();
        bytes.append(&original)?;
        let doc = Document::parse(bytes, false)?;
        self.install_document(doc, Buffer::new(), original);
        Ok(())
    }

    fn install_document(&mut self, doc: Document, path: Buffer<u8>, original: Buffer<u8>) {
        self.path = path;
        self.doc = Some(doc);
        self.original = original;
        self.selected = 0;
        self.container = 0;
        self.pane = Pane::Tree;
        self.top = 0;
        self.table_top = 0;
        self.history.clear();
        self.last_click = None;
        self.modified = false;
        self.status = "";
    }

    fn show_dialog(&mut self, dialog: Dialog) {
        self.menu = MenuBar::new();
        self.dialog = Some(dialog);
        self.status = "";
        self.repaint = true;
    }

    fn save(&mut self) -> Result<()> {
        let doc = self.doc.as_ref().ok_or(-22)?;
        if !self.modified {
            self.status = "No unsaved changes.";
            return Ok(());
        }
        let mut completed = Buffer::new();
        completed.append(doc.bytes())?;
        // Document mutations reparse before publication, so completed is a
        // validated snapshot. Allocate its new baseline before touching disk.
        save::replace(&self.path, &self.original, &completed)?;
        self.original = completed;
        self.modified = false;
        self.status = "Saved.";
        Ok(())
    }

    fn save_as(&mut self, selected: &[u8], replace: Option<&[u8]>) -> Result<()> {
        let path = self.resolve(selected)?;
        if *path == *self.path && replace.is_some() {
            return self.save();
        }
        let doc = self.doc.as_ref().ok_or(-22)?;
        let next = doc.snapshot(path.ends_with(b".jsonc"))?;
        let mut original = Buffer::new();
        original.append(next.bytes())?;
        if let Some(previous) = replace {
            save::replace(&path, previous, &original)?;
        } else {
            save::create(&path, &original)?;
        }
        // Changing syntax mode invalidates history containing JSONC-only states.
        if self.path.ends_with(b".jsonc") != path.ends_with(b".jsonc") {
            self.history.clear();
        }
        self.path = path;
        self.doc = Some(next);
        self.original = original;
        self.modified = false;
        self.status = "Saved.";
        Ok(())
    }

    fn action(&mut self, action: Action) -> Result<()> {
        self.context = None;
        if self.prompt.is_some() {
            if action == Action::Exit {
                self.cancel();
            } else {
                return Ok(());
            }
        }
        self.error = None;
        self.last_click = None;
        match action {
            Action::New => self.request_transition(Transition::New)?,
            Action::Open => self.request_transition(Transition::Open)?,
            Action::Exit => self.request_transition(Transition::Exit)?,
            Action::Save if self.doc.is_some() && self.path.is_empty() => {
                self.show_dialog(Dialog::SaveAs(None))
            }
            Action::Save => self.save()?,
            Action::SaveAs if self.doc.is_some() => self.show_dialog(Dialog::SaveAs(None)),
            Action::SaveAs => {}
            Action::Undo => {
                if let Some(prior) = self.history.pop() {
                    self.doc = Some(prior.doc);
                    self.selected = prior.selected;
                    self.container = prior.container;
                    self.pane = prior.pane;
                    self.changed();
                    self.status = "Undone.";
                }
            }
            _ => self.tree_action(action)?,
        }
        Ok(())
    }

    fn tree_action(&mut self, action: Action) -> Result<()> {
        let Some(doc) = &mut self.doc else {
            return Ok(());
        };
        let index = self.selected;
        let node = &doc.nodes[index];
        match action {
            Action::Toggle | Action::Browse if node.kind.close().is_some() => {
                if action == Action::Browse {
                    self.browse(index);
                } else {
                    doc.nodes[index].expanded = !node.expanded;
                    self.follow();
                }
                return Ok(());
            }
            Action::MoveUp | Action::MoveDown => {
                let down = action == Action::MoveDown;
                if doc.neighbor(index, down).is_some() {
                    self.mutate(|doc| doc.move_item(index, down))?;
                }
                return Ok(());
            }
            Action::Remove if node.parent.is_some() => {
                self.show_dialog(Dialog::Remove(index));
                return Ok(());
            }
            _ => {}
        }
        let mut scratch = Buffer::new();
        let edit_value =
            |kind, text, choose_type| form::Value::initial(kind, text, choose_type).map(Some);
        let form = match action {
            Action::Edit if node.kind.close().is_none() => {
                let text = match node.kind {
                    Kind::String => doc.decoded(node.value.clone(), &mut scratch)?,
                    Kind::Null => "",
                    _ => doc.text(node.value.clone()),
                };
                Form::new(
                    Edit::Value(index),
                    None,
                    edit_value(node.kind, text.as_bytes(), node.kind == Kind::Null)?,
                )?
            }
            Action::Rename if let Some(span) = &node.key => Form::new(
                Edit::Rename(index),
                Some(doc.decoded(span.clone(), &mut scratch)?.as_bytes()),
                None,
            )?,
            Action::Add => {
                let parent = if node.kind.close().is_some() {
                    index
                } else {
                    self.container
                };
                let kind = doc.nodes[parent].kind;
                if kind.close().is_none() {
                    return Ok(());
                }
                let key = (kind == Kind::Object).then_some(&b""[..]);
                Form::new(Edit::Add(parent), key, edit_value(Kind::Null, b"", true)?)?
            }
            Action::Insert
                if let Some(parent) = node.parent
                    && doc.nodes[parent].kind == Kind::Array =>
            {
                Form::new(
                    Edit::Insert(parent, index),
                    None,
                    edit_value(Kind::Null, b"", true)?,
                )?
            }
            _ => return Ok(()),
        };
        self.menu = MenuBar::new();
        self.prompt = Some(form);
        self.status = "";
        Ok(())
    }

    fn accept(&mut self) -> Result<()> {
        let Some(form) = self.prompt.take() else {
            return Ok(());
        };
        self.error = None;
        if let Err(error) = self.apply(&form) {
            self.prompt = Some(form);
            return Err(error);
        }
        Ok(())
    }

    fn request_transition(&mut self, transition: Transition) -> Result<()> {
        if self.modified {
            self.show_dialog(Dialog::Unsaved(transition));
            Ok(())
        } else {
            self.continue_to(transition)
        }
    }

    fn continue_to(&mut self, transition: Transition) -> Result<()> {
        match transition {
            Transition::New => self.new_document(),
            Transition::Open => {
                self.show_dialog(Dialog::Open);
                Ok(())
            }
            Transition::Exit => {
                self.closed = true;
                Ok(())
            }
        }
    }

    fn save_before_leaving(&mut self, transition: Transition) -> Result<()> {
        if self.path.is_empty() {
            self.show_dialog(Dialog::SaveAs(Some(transition)));
            return Ok(());
        }
        self.save()?;
        self.continue_to(transition)
    }

    fn apply(&mut self, form: &Form) -> Result<()> {
        let name = form.name.as_ref().map(|field| &*field.bytes);
        let value = form.value.as_ref().map(form::Value::encode).transpose()?;
        let key = name.map(document::quote).transpose()?;
        self.mutate(|doc| match form.edit {
            Edit::Value(index) => {
                let node = &doc.nodes[index];
                let value = value.as_ref().unwrap();
                let form_value = form.value.as_ref().unwrap();
                let mut scratch = Buffer::new();
                // Accepting an untouched decoded string must retain its escapes.
                let unchanged = node.kind == Kind::String
                    && form_value.kind == Kind::String
                    && doc.decoded(node.value.clone(), &mut scratch)?.as_bytes()
                        == &*form_value.text.bytes;
                if !unchanged {
                    doc.edit(index, value)?;
                }
                Ok(index)
            }
            Edit::Rename(index) => {
                let mut scratch = Buffer::new();
                let span = doc.nodes[index].key.clone().ok_or(-22)?;
                if doc.decoded(span, &mut scratch)?.as_bytes() != name.unwrap() {
                    doc.rename(index, key.as_deref().unwrap())?;
                }
                Ok(index)
            }
            Edit::Add(parent) => {
                doc.insert(parent, None, key.as_deref(), value.as_deref().unwrap())
            }
            Edit::Insert(parent, child) => {
                doc.insert(parent, Some(child), None, value.as_deref().unwrap())
            }
        })
    }

    fn mutate(&mut self, operation: impl FnOnce(&mut Document) -> Result<usize>) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(-22)?;
        self.history.reserve_additional(1)?;
        let prior = doc.undo_snapshot()?;
        let index = operation(doc)?;
        if doc.bytes() != prior.bytes() {
            self.history.push(Snapshot {
                doc: prior,
                selected: self.selected,
                container: self.container,
                pane: self.pane,
            });
        }
        self.selected = index;
        if let Some(parent) = doc.nodes[index].parent {
            self.container = parent;
            self.pane = Pane::Table;
        } else {
            self.container = 0;
            self.pane = Pane::Tree;
        }
        self.changed();
        Ok(())
    }

    fn changed(&mut self) {
        self.modified = self
            .doc
            .as_ref()
            .is_some_and(|doc| doc.bytes() != &*self.original);
        self.status = "";
        self.follow();
    }

    fn cancel(&mut self) {
        self.prompt = None;
        self.error = None;
        self.status = "";
        self.follow();
    }

    fn tree(&self) -> impl Iterator<Item = (usize, usize)> {
        self.doc.iter().flat_map(|doc| {
            doc.rows()
                .filter(move |&(index, _)| index == 0 || doc.nodes[index].kind.close().is_some())
        })
    }

    fn table(&self) -> impl Iterator<Item = usize> {
        self.doc.iter().flat_map(|doc| {
            let scalar = doc.nodes[self.container].kind.close().is_none();
            scalar
                .then_some(self.container)
                .into_iter()
                .chain(doc.children(self.container))
        })
    }

    fn follow(&mut self) {
        let layout = self.layout();
        let tree_rank = self.tree().position(|(node, _)| node == self.container);
        let table_rank = self.table().position(|node| node == self.selected);
        if let Some(rank) = tree_rank {
            self.top = self.top.clamp(
                (rank + 1).saturating_sub(layout.rows(Pane::Tree).max(1)),
                rank,
            );
        }
        if let Some(rank) = table_rank {
            self.table_top = self.table_top.clamp(
                (rank + 1).saturating_sub(layout.rows(Pane::Table).max(1)),
                rank,
            );
        } else {
            self.table_top = 0;
        }
    }

    fn browse(&mut self, index: usize) {
        self.container = index;
        self.selected = index;
        self.pane = Pane::Tree;
        self.table_top = 0;
        let doc = self.doc.as_mut().unwrap();
        let mut parent = doc.nodes[index].parent;
        while let Some(node) = parent {
            doc.nodes[node].expanded = true;
            parent = doc.nodes[node].parent;
        }
        self.follow();
    }

    fn primary(&mut self) -> Result<()> {
        let Some(doc) = &self.doc else {
            self.show_dialog(Dialog::Open);
            return Ok(());
        };
        let action = if doc.nodes[self.selected].kind.close().is_none() {
            Action::Edit
        } else if self.pane == Pane::Tree {
            Action::Toggle
        } else {
            Action::Browse
        };
        self.action(action)
    }

    fn report(&mut self, result: Result<()>, context: &'static str) {
        if let Err(err) = result {
            self.status = "";
            self.error = Some((err, context));
        }
        self.repaint = true;
    }

    fn key(&mut self, code: u64, value: u64) -> Result<()> {
        let modifier = match code {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            56 => 16,
            100 => 32,
            _ => 0,
        };
        if modifier != 0 {
            if value == 0 {
                self.modifiers &= !modifier;
            } else {
                self.modifiers |= modifier;
            }
            return Ok(());
        }
        if value == 0 || self.modifiers & 48 != 0 {
            return Ok(());
        }
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        if let Some(context) = &mut self.context {
            if value == 1 {
                match code {
                    1 => self.context = None,
                    28 | 96 => {
                        let row = context.selected;
                        self.click(Target::Context(row))?;
                    }
                    103 | 108 => {
                        let offset = if code == 103 { context.count - 1 } else { 1 };
                        context.selected = (context.selected + offset) % context.count;
                        let visible = view::Layout::context_rows(self.height, context.count);
                        context.top = context.top.clamp(
                            (context.selected + 1).saturating_sub(visible),
                            context.selected,
                        );
                    }
                    _ => {}
                }
            }
            return Ok(());
        }
        if let Some(form) = &mut self.prompt {
            match code {
                1 if value == 1 => self.cancel(),
                28 | 96 if value == 1 => self.accept()?,
                _ => form.key(code, shift, ctrl, self.locks)?,
            }
            return Ok(());
        }
        match code {
            15 if value == 1 => {
                if self.pane == Pane::Table {
                    self.pane = Pane::Tree;
                    self.selected = self.container;
                } else {
                    let first = self.table().next();
                    if let Some(index) = first {
                        self.selected = index;
                        self.pane = Pane::Table;
                    }
                }
                self.follow();
            }
            28 | 96 if value == 1 => self.primary()?,
            57 if value == 1 && self.pane == Pane::Tree => self.action(Action::Toggle)?,
            60 if value == 1 => self.action(Action::Rename)?,
            111 if value == 1 => self.action(Action::Remove)?,
            105 | 106 if self.pane == Pane::Tree => {
                if let Some(doc) = &mut self.doc {
                    let node = &mut doc.nodes[self.container];
                    if code == 105 && !node.expanded {
                        if let Some(parent) = node.parent {
                            self.browse(parent);
                        }
                    } else if node.kind.close().is_some() {
                        node.expanded = code == 106;
                    }
                }
            }
            102 | 103 | 104 | 107 | 108 | 109 => {
                let mut rows = match self.pane {
                    Pane::Tree => self.tree().count(),
                    Pane::Table => self.table().count(),
                };
                if rows == 0 {
                    return Ok(());
                }
                rows -= 1;
                let rank = match self.pane {
                    Pane::Tree => self.tree().position(|(index, _)| index == self.container),
                    Pane::Table => self.table().position(|index| index == self.selected),
                }
                .unwrap_or(0);
                let page = self.layout().rows(self.pane).max(1);
                let next = match code {
                    102 => 0,
                    103 => rank.saturating_sub(1),
                    104 => rank.saturating_sub(page),
                    107 => rows,
                    108 => rank + 1,
                    _ => rank.saturating_add(page),
                }
                .min(rows);
                if self.pane == Pane::Tree {
                    let index = self.tree().nth(next).unwrap().0;
                    self.browse(index);
                } else {
                    let index = self.table().nth(next).unwrap();
                    self.selected = index;
                    self.follow();
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn context_at(&mut self, point: (i32, i32)) {
        let Some(target) = self.hit(point) else {
            return;
        };
        match target {
            Target::Tree(index) | Target::Disclosure(index) => self.browse(index),
            Target::Property(index) => {
                self.pane = Pane::Table;
                self.selected = index;
            }
            Target::EmptyTable => {
                self.pane = Pane::Tree;
                self.selected = self.container;
            }
            _ => return,
        }
        let doc = self.doc.as_ref().unwrap();
        let node = &doc.nodes[self.selected];
        let container = node.kind.close().is_some();
        let has_parent = node.parent.is_some();
        let array_item = node
            .parent
            .is_some_and(|parent| doc.nodes[parent].kind == Kind::Array);
        let mut context = Context::new((point.0 as usize, point.1 as usize));
        if target != Target::EmptyTable {
            context.add(
                container,
                if self.pane == Pane::Tree {
                    Action::Toggle
                } else {
                    Action::Browse
                },
            );
            context.add(!container, Action::Edit);
            context.add(node.key.is_some(), Action::Rename);
            context.add(array_item, Action::Insert);
            context.add(doc.neighbor(self.selected, false).is_some(), Action::MoveUp);
            context.add(
                doc.neighbor(self.selected, true).is_some(),
                Action::MoveDown,
            );
        }
        context.add(container, Action::Add);
        context.add(target != Target::EmptyTable && has_parent, Action::Remove);
        self.last_click = None;
        self.context = (context.count != 0).then_some(context);
    }

    fn click(&mut self, target: Target) -> Result<()> {
        match target {
            Target::Accept => self.accept()?,
            Target::Cancel => self.cancel(),
            Target::Focus(focus) => {
                if let Some(form) = &mut self.prompt {
                    form.focus = focus;
                }
            }
            Target::Type(kind) => {
                if let Some(form) = &mut self.prompt {
                    form.select_type(kind);
                }
            }
            Target::Boolean(value) => {
                if let Some(form) = &mut self.prompt {
                    form.select_boolean(value);
                }
            }
            Target::Context(row) => {
                if let Some(context) = self.context.take() {
                    self.action(context.items[row].unwrap())?;
                }
            }
            Target::Disclosure(index) => {
                self.browse(index);
                self.action(Action::Toggle)?;
            }
            Target::Tree(index) | Target::Property(index) => {
                if matches!(target, Target::Tree(_)) {
                    self.browse(index);
                } else {
                    self.pane = Pane::Table;
                    self.selected = index;
                }
                let now = p::monotonic_time();
                if self.last_click.take().is_some_and(|(row, tick)| {
                    row == target && now.saturating_sub(tick) < 450_000_000
                }) {
                    self.primary()?;
                } else {
                    self.last_click = Some((target, now));
                }
            }
            Target::EmptyTable => {
                self.pane = Pane::Tree;
                self.selected = self.container;
                self.last_click = None;
            }
        }
        Ok(())
    }

    fn report_input(&mut self, result: Result<()>) {
        if result == Err(-22)
            && matches!(&self.prompt, Some(form) if form.value.as_ref().is_some_and(|value| value.kind == Kind::Number))
        {
            self.report(result, "Enter a valid number.");
            return;
        }
        self.report(result, "Invalid edit.");
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == textbox::COMPLETED
            || textbox::Host::text_event(
                self,
                op,
                a,
                b,
                self.context.is_none() && self.prompt.as_ref().and_then(Form::field).is_some(),
            )
        {
            self.repaint = true;
            return Ok(());
        }

        let previous = self.menu;
        let is_modifier = op == WINDOW_KEY && matches!(a, 29 | 42 | 54 | 56 | 97 | 100);
        let input =
            if self.prompt.is_none() && self.context.is_none() || is_modifier || op == WINDOW_RESET
            {
                self.menu.event(MENUS, (self.width, self.height), op, a, b)
            } else {
                Input::Pass
            };
        self.repaint |= !self.menu.same_view(&previous);
        match input {
            Input::Consumed => {
                self.pressed = None;
                return Ok(());
            }
            Input::Action(action) => {
                let result = self.action(action);
                let label = if action == Action::Save {
                    "Save failed."
                } else {
                    "Action failed."
                };
                self.report(result, label);
                return Ok(());
            }
            Input::Pass => {}
        }
        let point = (a as i32, (a >> 32) as i32);
        let layout = self.layout();
        if self.context.is_none()
            && let Some(form) = &mut self.prompt
        {
            let shift = self.modifiers & 3 != 0;
            if let Some(field) = &mut form.name
                && field.pointer_event(
                    layout.field(false),
                    6,
                    form.focus == Focus::Name && shift,
                    (op, a, b),
                )
            {
                form.focus = Focus::Name;
                self.textbox.invalidate();
                if textbox::Input::context_press(op, b) {
                    textbox::Host::open_text_menu(self, a, (self.width, self.height));
                }
                self.pressed = None;
                self.repaint = true;
                return Ok(());
            }
            if let Some(value) = &mut form.value
                && matches!(value.kind, Kind::String | Kind::Number)
                && value.text.pointer_event(
                    layout.field(true),
                    6,
                    form.focus == Focus::Value && shift,
                    (op, a, b),
                )
            {
                form.focus = Focus::Value;
                self.textbox.invalidate();
                if textbox::Input::context_press(op, b) {
                    textbox::Host::open_text_menu(self, a, (self.width, self.height));
                }
                self.pressed = None;
                self.repaint = true;
                return Ok(());
            }
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.width = a as usize;
                self.height = b as usize;
                self.pressed = None;
                self.right_pressed = false;
                self.context = None;
                self.follow();
                self.repaint = true;
            }
            WINDOW_RESET => {
                self.pressed = None;
                self.right_pressed = false;
                self.last_click = None;
                self.repaint |= self.context.take().is_some();
                self.modifiers = 0;
                if a == 1 {
                    self.locks = b & 3;
                }
            }
            WINDOW_BUTTON_CANCEL => {
                if a & 1 != 0 {
                    self.pressed = None;
                }
                if a & 2 != 0 {
                    self.right_pressed = false;
                }
            }
            WINDOW_MENU_DISMISS => {
                self.repaint |= self.context.take().is_some();
                self.pressed = None;
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.locks = a,
            WINDOW_CLOSE => {
                let result = self.action(Action::Exit);
                self.report(result, "Close failed.");
            }
            WINDOW_KEY => {
                let result = self.key(a, b);
                if b != 0 {
                    self.report_input(result);
                }
            }
            WINDOW_MOTION if self.context.is_some() => {
                if let Some(Target::Context(index)) = self.hit(point) {
                    self.context.as_mut().unwrap().selected = index;
                    self.repaint = true;
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = self.hit(point);
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if hit.is_none() {
                        self.repaint |= self.context.take().is_some();
                    }
                } else if let Some(target) = self.pressed.take()
                    && hit == Some(target)
                {
                    let result = self.click(target);
                    self.report_input(result);
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) + 1 && self.prompt.is_none() => {
                if b >> 32 == 1 {
                    self.context = None;
                    self.right_pressed = self.hit(point).is_some();
                    self.repaint = true;
                } else if core::mem::take(&mut self.right_pressed) {
                    self.context_at(point);
                    self.repaint = true;
                }
            }
            WINDOW_WHEEL if self.prompt.is_none() && b as u32 == u32::from(p::REL_WHEEL) => {
                let delta = -((b >> 32) as i32 as isize);
                if let Some(context) = &mut self.context {
                    let visible = view::Layout::context_rows(self.height, context.count);
                    context.top = context
                        .top
                        .saturating_add_signed(delta)
                        .min(context.count.saturating_sub(visible));
                    context.selected = context
                        .selected
                        .clamp(context.top, context.top + visible - 1);
                } else if let Some(pane) = self.layout().pane_at(point) {
                    let rows = self.layout().rows(pane);
                    let count = if pane == Pane::Tree {
                        self.tree().count()
                    } else {
                        self.table().count()
                    };
                    let top = if pane == Pane::Tree {
                        &mut self.top
                    } else {
                        &mut self.table_top
                    };
                    *top = top
                        .saturating_add_signed(delta)
                        .min(count.saturating_sub(rows.max(1)));
                }
                self.last_click = None;
                self.repaint = true;
            }
            _ => {}
        }
        Ok(())
    }
}

fn show_dialog(client: &Client<Window>, font: &mut Font, dialog: Dialog) -> Result<()> {
    use ui_dialogs::{Buttons, Choice, Icon, Message, Mode, Picker};
    match dialog {
        Dialog::Open | Dialog::SaveAs(_) => {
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
                        "Open JSON",
                        Mode::OpenFiltered(&[gultall_ui::Filter {
                            label: "JSON documents (*.json, *.jsonc)",
                            extensions: &[b"json", b"jsonc"],
                        }]),
                        Some(&home),
                        directory,
                        b"",
                    )? {
                        client.state.borrow_mut().open(selection.path())?;
                    }
                }
                Dialog::SaveAs(after) => {
                    let picker = Picker::new(
                        "Save JSON",
                        Mode::Save("JSON or JSONC document (*.json, *.jsonc)", "json"),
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
                        if let Some(transition) = after {
                            state.continue_to(transition)?;
                        }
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
                Some(Choice::Save) => state.save_before_leaving(transition)?,
                Some(Choice::Discard) => state.continue_to(transition)?,
                _ => {}
            }
        }
        Dialog::Remove(index) => {
            let message = Message::new(
                "Delete item",
                &["Delete the selected item and its contents?"],
                Icon::Warning,
                Buttons::YesNo,
                Choice::No,
            )?;
            if ui_dialogs::message(client, font, message)? == Some(Choice::Yes) {
                let mut state = client.state.borrow_mut();
                let parent = state.doc.as_ref().ok_or(-22)?.nodes[index]
                    .parent
                    .ok_or(-22)?;
                state.mutate(|doc| doc.remove(index))?;
                state.browse(parent);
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
        let field = self.prompt.as_ref()?.field()?;
        Some((&field.bytes[field.selection()], usize::MAX))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let field = match self.prompt.as_mut().and_then(Form::field_mut) {
            Some(field) => field,
            None => return Ok(()),
        };
        field.apply_clipboard(text, usize::MAX)
    }
    fn text_select_all(&mut self) {
        if let Some(field) = self.prompt.as_mut().and_then(Form::field_mut) {
            field.select_all();
        }
    }
    fn text_finished(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.report(Err(error), "Clipboard action failed.");
        }
        self.repaint = true;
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
    let mut state = Window::new(home);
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
            state.menu.is_open() || state.context.is_some()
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
                    "JSON Editor"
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
                -22 => ui_dialogs::error_message(&client, &mut font, "JSON Editor", detail)?,
                -116 => ui_dialogs::error_message(
                    &client,
                    &mut font,
                    "JSON Editor",
                    "The file has changed on disk.",
                )?,
                -95 => ui_dialogs::error_message(
                    &client,
                    &mut font,
                    "JSON Editor",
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
    panic_log("json-editor", info)
}

entry!(window_entry, window_main);
extern "C" fn window_main(startup: u64) -> ! {
    // SAFETY: native entry retains the kernel-provided record throughout join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        use core::fmt::Write;
        let mut line = view::Line::<80>::new();
        let _ = writeln!(line, "json-editor: {error}");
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

    fn window(input: &[u8]) -> Window {
        let mut window = Window::new(None);
        window.original.append(input).unwrap();
        let mut source = Buffer::new();
        source.append(input).unwrap();
        window.doc = Some(Document::parse(source, true).unwrap());
        window
    }

    #[test]
    fn panes_list_containers_and_direct_properties_with_local_context_actions() {
        let mut window = window(br#"{"items":[1,2],"flag":true}"#);
        assert_eq!(window.tree().collect::<Vec<_>>(), [(0, 0), (1, 1)]);
        assert_eq!(window.table().collect::<Vec<_>>(), [1, 4]);
        window.context_at((30, 72));
        let root = window.context.take().unwrap();
        assert!(!root.items.contains(&Some(Action::Remove)));
        window.context_at((300, 210));
        let empty = window.context.take().unwrap();
        assert_eq!(empty.count, 1);
        assert!(empty.items[0] == Some(Action::Add));
        window.browse(1);
        window.context_at((300, 97));
        let item = window.context.as_ref().unwrap();
        assert!(!item.items.contains(&Some(Action::MoveUp)));
        let down = item
            .items
            .iter()
            .position(|&action| action == Some(Action::MoveDown))
            .unwrap();
        window.click(Target::Context(down)).unwrap();
        assert_eq!(
            window.doc.as_ref().unwrap().bytes(),
            br#"{"items":[2,1],"flag":true}"#
        );
        assert!(window.modified);
        window.action(Action::Undo).unwrap();
        assert_eq!(window.doc.as_ref().unwrap().bytes(), &*window.original);
        assert!(!window.modified);
        assert_eq!(window.container, 1);
    }

    #[test]
    fn canceling_the_first_save_keeps_the_untitled_document() {
        let mut window = Window::new(None);
        window.action(Action::New).unwrap();
        assert!(window.path.is_empty());
        assert_eq!(window.doc.as_ref().unwrap().bytes(), b"{}\n");
        window.action(Action::Save).unwrap();
        assert!(matches!(window.dialog.take(), Some(Dialog::SaveAs(None))));

        window
            .mutate(|doc| doc.insert(0, None, Some(br#""name""#), b"true"))
            .unwrap();
        window.action(Action::New).unwrap();
        assert!(matches!(
            window.dialog.take(),
            Some(Dialog::Unsaved(Transition::New))
        ));
        window.save_before_leaving(Transition::New).unwrap();
        assert!(matches!(
            window.dialog.take(),
            Some(Dialog::SaveAs(Some(Transition::New)))
        ));
        assert!(window.modified);
        assert_eq!(window.doc.as_ref().unwrap().bytes(), b"{\"name\": true}\n");
        window.continue_to(Transition::New).unwrap();
        assert_eq!(window.doc.as_ref().unwrap().bytes(), b"{}\n");
        assert!(window.history.is_empty());
    }

    #[test]
    fn accepting_an_untouched_string_keeps_its_original_escape_spelling() {
        let mut window = window(br#""\u0061""#);
        window.action(Action::Edit).unwrap();
        window.accept().unwrap();
        assert_eq!(window.doc.as_ref().unwrap().bytes(), br#""\u0061""#);
        assert!(window.history.is_empty());
    }

    #[test]
    fn button_cancel_clears_only_lost_button_state_without_completing_clicks() {
        let mut window = window(br#"{"items":[1,2],"flag":true}"#);
        let pos = u64::from(30u32) | (u64::from(72u32) << 32);
        let left = u64::from(p::BTN_LEFT);
        let right = u64::from(p::BTN_LEFT + 1);

        // Hold right then left; dropping right clears right_pressed without opening
        // the context menu, while keeping left pressed.
        window.event(WINDOW_BUTTON, pos, right | (1 << 32)).unwrap();
        window.event(WINDOW_BUTTON, pos, left | (1 << 32)).unwrap();
        assert!(window.right_pressed);
        assert!(window.pressed.is_some());
        window.event(WINDOW_BUTTON_CANCEL, 2, 0).unwrap();
        assert!(!window.right_pressed);
        assert!(window.pressed.is_some());
        assert!(window.context.is_none());

        // Hold right again; dropping left clears pressed without clicking, while
        // keeping right_pressed so releasing right opens the context menu.
        window.event(WINDOW_BUTTON, pos, right | (1 << 32)).unwrap();
        window.event(WINDOW_BUTTON_CANCEL, 1, 0).unwrap();
        assert!(window.pressed.is_none());
        assert!(window.right_pressed);
        window.event(WINDOW_BUTTON, pos, right).unwrap();
        assert!(window.context.is_some());
    }
}
