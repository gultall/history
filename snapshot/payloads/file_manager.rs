//! Managed File Manager. The window owns navigation, selection and dialogs.
//! Directory scans, transfers, and icon decoding have separate worker state.
#![cfg_attr(not(test), no_std)]
mod app_menu;
#[path = "appearance/settings.rs"]
#[allow(dead_code)]
mod appearance_settings;
#[path = "lib/buffer.rs"]
mod buffer;
mod checkbox;
#[path = "lib/ui/window_tabs.rs"]
mod tabs;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
mod desktop_geometry;
use desktop_geometry::Point;
mod associations;
#[path = "file_manager/band.rs"]
mod band;
#[path = "file_manager/band_paint.rs"]
mod band_paint;
#[cfg(test)]
#[path = "file_manager/band_tests.rs"]
mod band_tests;
#[allow(dead_code)] // The shell uses the other desktop-entry operations.
mod desktop_items;
#[path = "file_manager/dialogs.rs"]
mod dialogs;
#[path = "file_manager/drag.rs"]
mod drag;
mod file_actions;
mod file_ui;
mod folder_actions;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "file_manager/icons.rs"]
mod icons;
#[path = "lib/image.rs"]
#[allow(dead_code)]
mod image;
#[path = "../core/src/jsonc.rs"]
#[allow(dead_code)]
mod jsonc;
mod launcher_descriptor;
#[path = "file_manager/layout.rs"]
mod layout;
#[path = "file_manager/previews.rs"]
mod previews;
mod program_icon;
#[path = "lib/system_report.rs"]
#[allow(dead_code)]
mod system_report;
#[path = "lib/thumbnail.rs"]
mod thumbnail;

#[path = "file_manager/defaults.rs"]
mod defaults;
use defaults::Defaults;
#[path = "file_manager/model.rs"]
mod model;
#[path = "file_manager/names.rs"]
mod names;
mod path_field;
#[path = "file_manager/permissions.rs"]
mod permissions;
#[path = "file_manager/properties.rs"]
mod properties;
mod scrollbar;
#[path = "file_manager/trash.rs"]
mod trash;
#[path = "file_manager/tree.rs"]
mod tree;
mod ui_dialogs;
use ui_dialogs::textbox;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;
#[path = "file_manager/view.rs"]
mod view;
#[path = "file_manager/watch.rs"]
mod watch;
#[path = "file_manager/work.rs"]
mod work;

use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use file_actions::{Action, basename, parent};
use file_ui::{Input, OpenWith, Popup};
use folder_actions::{Folder, Preference, Quarantine};
use gultall_syscall as p;
use icons::{Choice, Thumb};
use launcher_descriptor::{append, bytes};
use model::Listing;
use path_field::Field;
use properties::Properties;
use work::{Job, Output, Task};

const TITLE: &[u8] = b"File Manager";
const ICON: &[u8] = include_bytes!("../config/icons/file-manager.png");
const TRASH_ICON: &[u8] = include_bytes!("../config/icons/desktop-trash-small.png");
const _: () = assert!(TRASH_ICON.len() + b"Trash".len() + HEADER <= PACKET);
const SIZE: (usize, usize) = (704, 424);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Back,
    Forward,
    Up,
    NewWindow,
    NewTab,
    CloseTab,
    NewFolder,
    Refresh,
    Hidden,
    Settings,
    Icons,
    List,
    Address,
    AddressList,
    AddressEntry(usize),
    Go,
    CloseWindow,
    ClipboardCut,
    ClipboardCopy,
    ClipboardPaste,
    SelectAll,
    TreeOpen(tree::Item),
    TreeToggle(tree::Item),
    DeviceOpen(gultall_ui::DeviceKey),
    DeviceEject(gultall_ui::DeviceKey),
    DevicesPrev,
    DevicesNext,
    EmptyTrash,
    Row(usize),
}

const APPLICATION: app_menu::Menu<Button> = app_menu::application!(
    "File Manager",
    crate::app_menu::metadata!(
        "Browse files, folders and devices.",
        "../build/about-file-manager.rgba"
    ),
    Button::CloseWindow,
    menu_item(
        "Settings…",
        Button::Settings,
        app_menu::Shortcut::ctrl(51, false, "Ctrl+,"),
    ),
    menu_item(
        "New Tab",
        Button::NewTab,
        app_menu::Shortcut::ctrl(20, false, "Ctrl+T")
    ),
    menu_item(
        "Close Tab",
        Button::CloseTab,
        app_menu::Shortcut::ctrl(17, false, "Ctrl+W")
    ),
);
const MENUS: &[app_menu::Menu<Button>] = &[
    APPLICATION,
    app_menu::Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[
            menu_item(
                "New Window",
                Button::NewWindow,
                app_menu::Shortcut::ctrl(49, false, "Ctrl+N"),
            ),
            menu_item(
                "New Folder...",
                Button::NewFolder,
                app_menu::Shortcut::ctrl(49, true, "Ctrl+Shift+N"),
            ),
        ],
    },
    app_menu::Menu {
        about: None,
        label: "Edit",
        parent: None,
        mnemonic: b'e',
        items: &[
            menu_item(
                "Cut",
                Button::ClipboardCut,
                app_menu::Shortcut::ctrl(45, false, "Ctrl+X"),
            ),
            menu_item(
                "Copy",
                Button::ClipboardCopy,
                app_menu::Shortcut::ctrl(46, false, "Ctrl+C"),
            ),
            menu_item(
                "Paste",
                Button::ClipboardPaste,
                app_menu::Shortcut::ctrl(47, false, "Ctrl+V"),
            ),
            menu_item(
                "Select All",
                Button::SelectAll,
                app_menu::Shortcut::ctrl(30, false, "Ctrl+A"),
            ),
        ],
    },
    app_menu::Menu {
        about: None,
        label: "View",
        parent: None,
        mnemonic: b'v',
        items: &[
            app_menu::Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Refresh",
                action: Some(Button::Refresh),
                shortcut: None,
            },
            menu_item(
                "List",
                Button::List,
                app_menu::Shortcut::ctrl(2, false, "Ctrl+1"),
            ),
            menu_item(
                "Icons",
                Button::Icons,
                app_menu::Shortcut::ctrl(3, false, "Ctrl+2"),
            ),
            menu_item(
                "Show Hidden Files",
                Button::Hidden,
                app_menu::Shortcut::ctrl(35, false, "Ctrl+H"),
            ),
        ],
    },
    app_menu::Menu {
        about: None,
        label: "Go",
        parent: None,
        mnemonic: b'g',
        items: &[
            menu_item(
                "Back",
                Button::Back,
                app_menu::Shortcut::alt(105, false, "Alt+Left"),
            ),
            menu_item(
                "Forward",
                Button::Forward,
                app_menu::Shortcut::alt(106, false, "Alt+Right"),
            ),
            menu_item(
                "Up",
                Button::Up,
                app_menu::Shortcut::alt(103, false, "Alt+Up"),
            ),
            menu_item(
                "Address Bar",
                Button::Address,
                app_menu::Shortcut::ctrl(38, false, "Ctrl+L"),
            ),
        ],
    },
];

const TRASH_MENUS: &[app_menu::Menu<Button>] = &[
    APPLICATION,
    app_menu::Menu {
        about: None,
        label: "Trash",
        parent: None,
        mnemonic: b't',
        items: &[app_menu::Item {
            icon: crate::app_menu::MenuIcon::Trash,
            label: "Empty",
            action: Some(Button::EmptyTrash),
            shortcut: None,
        }],
    },
];

const fn menu_item(
    label: &'static str,
    action: Button,
    shortcut: app_menu::Shortcut<'static>,
) -> app_menu::Item<'static, Button> {
    use app_menu::MenuIcon;
    app_menu::Item {
        icon: match action {
            Button::Settings => MenuIcon::Settings,
            Button::NewFolder => MenuIcon::Folder,
            Button::NewWindow => MenuIcon::New,
            Button::ClipboardCut => MenuIcon::Cut,
            Button::ClipboardCopy => MenuIcon::Copy,
            Button::ClipboardPaste => MenuIcon::Paste,
            Button::Back => MenuIcon::Undo,
            _ => MenuIcon::Generic,
        },
        label,
        action: Some(action),
        shortcut: Some(shortcut),
    }
}

struct AddressList {
    selected: usize,
    top: usize,
}

impl AddressList {
    fn step(&mut self, delta: isize, count: usize, page: usize) {
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
        self.top = self.top.clamp(
            (self.selected + 1).saturating_sub(page.max(1)),
            self.selected,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Copy,
    Move,
    Rename,
    Delete,
    NewFolder,
}

impl Edit {
    fn title(self) -> &'static str {
        match self {
            Self::Copy => "Copy To",
            Self::Move => "Move To",
            Self::Rename => "Rename",
            Self::Delete => "Delete",
            Self::NewFolder => "New Folder",
        }
    }
}

struct Prompt {
    delete_targets: Buffer<(Buffer<u8>, u64)>,
    operation: Edit,
    source: Buffer<u8>,
    kind: u64,
    field: Option<Field>,
    error: Option<i64>,
    pressed: Option<bool>,
    keys: dialogs::Keys,
}

#[derive(Clone, Copy)]
enum History {
    New,
    Existing(usize),
    Refresh,
}
enum Foreground {
    List(History),
    Transfer(Transfer),
    TrashList,
    TrashWatch,
    TrashMove(Buffer<u8>, u64),
    TrashRestoreOriginal(trash::Entry),
    TrashRestoreAlternate(trash::Entry, Buffer<u8>),
    Mutation,
}

enum TrashDialog {
    Restore(trash::Entry, i64),
    Delete(Buffer<trash::Entry>, bool),
    Unavailable(Buffer<u8>, u64, i64),
    Uncertain(trash::Entry, Option<Buffer<u8>>),
}

struct Transfer {
    source: Buffer<u8>,
    destination: Buffer<u8>,
    kind: u64,
    moving: bool,
    claimed: bool,
}

struct QueuedTransfer {
    guard: Option<model::TransferGuard>,
    source: Buffer<u8>,
    destination: Buffer<u8>,
    expected_kind: Option<u64>,
    moving: bool,
    claimed: bool,
}

enum ClipboardRequest {
    Publish(Buffer<u8>),
    Paste,
    CheckFolder(u64),
}

enum ClipboardOperation {
    Publish,
    FetchFile(Buffer<u8>, u64),
    CheckFolder(u64),
    Claim(Buffer<QueuedTransfer>, u64),
}

struct TransferError {
    transfer: Transfer,
    code: i64,
    partial: bool,
}

enum IconRequest {
    Registry,
    Stock,
    Text,
    Choice(usize),
    Global(usize, usize),
    Local(usize),
}

#[derive(Clone, Copy)]
enum Visual {
    Unseen,
    Stock,
    Global(usize),
    Local(usize),
}
struct GlobalIcon {
    id: Buffer<u8>,
    // None records a failed lookup for this cache epoch.
    thumbnail: Option<Thumb>,
}

struct FolderTab {
    address: Field,
    editing: bool,
    history: Buffer<Buffer<u8>>,
    current: usize,
    listing: Listing,
    directory_watch: watch::DirectoryWatch,
    trash: Option<Buffer<trash::Entry>>,
    tree: tree::Tree,
    devices_top: usize,
    selected: Option<usize>,
    selection: Buffer<usize>,
    selection_anchor: Option<usize>,
    top: usize,
    hidden: bool,
    order: model::Order,
    layout: layout::Layout,
    work: Option<(Job, Foreground)>,
    next_directory: Option<(Buffer<u8>, History)>,
    icon_work: Option<(Job, IconRequest, u64)>,
    epoch: u64,
    registry: Option<Result<associations::Registry>>,
    visuals: Buffer<Visual>,
    global_icons: Buffer<GlobalIcon>,
    local_icons: Buffer<Thumb>,
    note: Option<&'static str>,
    size_at_suspend: (usize, usize),
}
struct Window {
    previews: previews::Pool,
    page: FolderTab,
    pages: tabs::Pages<FolderTab>,
    size: (usize, usize),
    env: p::Environment,
    session: Handle,
    home: Buffer<u8>,
    address_list: Option<AddressList>,
    menu: app_menu::MenuBar,
    trash_dialog: Option<TrashDialog>,
    devices: gultall_ui::RemovableDevices,
    next_devices_poll: u64,
    device_status: Option<(&'static str, bool)>,
    preference_file: gultall_settings::FileChanges<1>,
    overrides: Defaults,
    settings_requested: bool,
    popup: Option<Popup>,
    action_menu: Option<Popup>,
    action_folder: Option<Folder>,
    action_prompt: Option<Folder>,
    open_with: Option<OpenWith>,
    properties: Option<Properties>,
    prompt: Option<Prompt>,
    pressed: Option<Button>,
    double_click_ns: u64,
    last_click: Option<(usize, usize, usize, u64)>,
    modifiers: u8,
    locks: u64,
    wake: u64,
    navigation_epoch: u64,
    stock: Option<Thumb>,
    text: Option<Thumb>,
    stock_attempted: bool,
    text_attempted: bool,
    error: Option<i64>,
    clipboard: Option<ClipboardRequest>,
    folder_popup_sequence: u64,
    textbox: textbox::Input,
    transfer_queue: Buffer<QueuedTransfer>,
    conflict_default: Option<work::ChoiceOnConflict>,
    transfer_error: Option<TransferError>,
    closed: bool,
    dirty: bool,
    band: Option<band::Band>,
    drag: drag::Drag,
    desktop_operation: bool,
    desktop_activation: bool,
}

impl FolderTab {
    fn new(home: &[u8], path: &[u8], defaults: Defaults) -> Result<Self> {
        let mut layout = layout::Layout::new();
        layout.enabled = defaults.icons;
        Ok(Self {
            size_at_suspend: SIZE,
            address: Field::new(path)?,
            tree: tree::Tree::new(home)?,
            devices_top: 0,
            hidden: defaults.hidden,
            order: defaults.order,
            editing: false,
            history: Buffer::new(),
            current: 0,
            listing: Listing::empty(),
            directory_watch: watch::DirectoryWatch::new(),
            trash: None,
            selected: None,
            selection: Buffer::new(),
            selection_anchor: None,
            top: 0,
            layout,
            work: None,
            next_directory: None,
            icon_work: None,
            epoch: 0,
            registry: None,
            visuals: Buffer::new(),
            global_icons: Buffer::new(),
            local_icons: Buffer::new(),
            note: None,
        })
    }
    fn label(&self) -> &[u8] {
        if self.trash.is_some() {
            return b"Trash";
        }
        match self.history.get(self.current).map(|path| &**path) {
            None => b"Loading",
            Some(b"/") => b"Root",
            Some(path) => path,
        }
    }
}

// The active tab owns the ordinary folder controls and scan jobs. Inactive
// jobs retain their own reply storage and never install into another tab.
impl Window {
    fn tab_action(&mut self, action: tabs::Action) -> Result<()> {
        if matches!(action, tabs::Action::Consumed)
            || action == tabs::Action::Select(self.pages.active)
        {
            return Ok(());
        }
        // Keep mutation, conflict and drag transactions attached to their
        // visible destination. Ordinary listing and preview jobs can run on.
        if self.page.work.as_ref().is_some_and(|(_, fg)| {
            !matches!(
                fg,
                Foreground::List(_) | Foreground::TrashWatch | Foreground::TrashList
            )
        }) || self.drag.in_progress()
            || self.transfer_error.is_some()
            || self.trash_dialog.is_some()
            || !self.transfer_queue.is_empty()
            || self.desktop_operation
        {
            return Err(-16);
        }
        let prefs = Defaults {
            previews: self.previews.policy,
            icons: self.page.layout.enabled,
            hidden: self.page.hidden,
            order: self.page.order,
        };
        self.previews.reset();
        self.page.size_at_suspend = self.size;
        match action {
            tabs::Action::New => {
                self.pages.reserve()?;
                let path = self.directory();
                let mut tab = FolderTab::new(&self.home, path, prefs)?;
                if self.page.trash.is_some() {
                    tab.trash = Some(Buffer::new());
                    tab.work = Some((
                        Job::start(Task::TrashList, self.wake)?,
                        Foreground::TrashList,
                    ));
                } else {
                    tab.history.reserve(1)?;
                    tab.history.push(bytes(&[path])?);
                    tab.work = Some((
                        Job::start(
                            Task::Listing {
                                path: bytes(&[path])?,
                                hidden: prefs.hidden,
                                order: prefs.order,
                                displayed: false,
                            },
                            self.wake,
                        )?,
                        Foreground::List(History::Existing(0)),
                    ));
                }
                self.pages.append(core::mem::replace(&mut self.page, tab));
            }
            tabs::Action::Select(i) => self.pages.select(i, &mut self.page),
            tabs::Action::Close(i) if i != self.pages.active => {
                self.pages.remove_other(i);
                self.dirty = true;
                return Ok(());
            }
            tabs::Action::Close(_) => {
                if let Some(next) = self.pages.remove_active() {
                    self.page = next;
                } else {
                    self.closed = true;
                    return Ok(());
                }
            }
            tabs::Action::Consumed => return Ok(()),
        }
        self.textbox.invalidate();
        self.clipboard = None;
        self.navigation_epoch = self.navigation_epoch.wrapping_add(1);
        self.folder_popup_sequence = self.folder_popup_sequence.wrapping_add(1);
        self.page.address.pointer.cancel();
        self.address_list = None;
        self.pressed = None;
        self.last_click = None;
        self.device_status = None;
        self.dismiss_popup();
        self.drag.clear();
        self.dirty = true;
        self.next_devices_poll = 0;
        self.preference_file.retry();
        if self.page.layout.enabled != prefs.icons || self.page.size_at_suspend != self.size {
            self.set_view(prefs.icons);
            self.page.top = self.page.top.min(
                self.page
                    .listing
                    .rows
                    .len()
                    .saturating_sub(view::rows(self.size, self.page.trash.is_some())),
            );
        }
        if self.overrides.hidden && self.page.hidden != prefs.hidden {
            self.toggle_hidden()?;
        }
        Ok(())
    }

    fn new(env: p::Environment, session: Handle) -> Result<Self> {
        let home = env
            .get(b"HOME")?
            .filter(|path| path.starts_with(b"/"))
            .unwrap_or(b"/");
        let home = model::resolve_directory(home)?;
        let defaults = Defaults::load(&home).unwrap_or_default();

        Ok(Self {
            page: FolderTab::new(&home, &home, defaults)?,
            previews: previews::Pool::new(defaults.previews),
            pages: Default::default(),
            size: SIZE,
            env,
            session,
            address_list: None,
            menu: app_menu::MenuBar::new(),
            devices: gultall_ui::RemovableDevices::scan()
                .unwrap_or_else(|_| gultall_ui::RemovableDevices::empty()),
            next_devices_poll: 0,
            device_status: None,
            home,
            trash_dialog: None,
            preference_file: gultall_settings::FileChanges::new(),
            overrides: Defaults::default(),
            settings_requested: false,

            popup: None,
            action_menu: None,
            action_folder: None,
            action_prompt: None,
            open_with: None,
            properties: None,
            prompt: None,
            pressed: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            last_click: None,
            modifiers: 0,
            locks: 0,
            wake: 0,
            navigation_epoch: 0,
            stock: None,
            text: None,
            stock_attempted: false,
            text_attempted: false,
            error: None,
            clipboard: None,
            folder_popup_sequence: 0,
            textbox: textbox::Input::default(),
            transfer_queue: Buffer::new(),
            conflict_default: None,
            transfer_error: None,
            closed: false,
            dirty: true,
            band: None,
            drag: drag::Drag::default(),
            desktop_operation: false,
            desktop_activation: false,
        })
    }

    fn directory(&self) -> &[u8] {
        self.page
            .history
            .get(self.page.current)
            .map_or(&self.home, |path| path)
    }

    fn navigate(&mut self, path: Buffer<u8>, mode: History) -> Result<()> {
        self.dismiss_popup();
        self.drag.clear();
        self.address_list = None;
        if let Some((job, request)) = &self.page.work {
            if matches!(request, Foreground::List(_)) {
                if !matches!(mode, History::Refresh) {
                    self.navigation_epoch = self.navigation_epoch.wrapping_add(1);
                }
                self.page.next_directory = Some((path, mode));
                job.cancel();
                return Ok(());
            }
            return Err(-16);
        }
        if matches!(mode, History::New) {
            self.page.history.reserve_additional(1)?;
        }
        self.page.work = Some((
            Job::start(
                Task::Listing {
                    path,
                    hidden: self.page.hidden,
                    displayed: false,
                    order: self.page.order,
                },
                self.wake,
            )?,
            Foreground::List(mode),
        ));
        self.page.note = Some("Opening folder...");
        self.error = None;
        self.device_status = None;
        if !matches!(mode, History::Refresh) {
            self.navigation_epoch = self.navigation_epoch.wrapping_add(1);
            self.page.editing = false;
            self.transfer_queue.clear();
        }
        self.dirty = true;
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        if self.page.trash.is_some() {
            self.start_mutation(Task::TrashList, Foreground::TrashList)
        } else {
            self.navigate(bytes(&[self.directory()])?, History::Refresh)
        }
    }

    fn watch_trash(&mut self) {
        if self.page.trash.is_some()
            && self.page.work.is_none()
            && self.pressed.is_none()
            && self.popup.is_none()
            && self.trash_dialog.is_none()
            && let Ok(job) = Job::start(Task::TrashList, self.wake)
        {
            self.page.work = Some((job, Foreground::TrashWatch));
        }
    }

    fn start_mutation(&mut self, task: Task, pending: Foreground) -> Result<()> {
        if let Some((_, active)) = &self.page.work {
            if !matches!(active, Foreground::TrashWatch) {
                return Err(-16);
            }
            drop(self.page.work.take());
        }
        self.page.work = Some((Job::start(task, self.wake)?, pending));
        self.error = None;
        self.device_status = None;
        self.page.note = Some("Working...");
        self.dirty = true;
        Ok(())
    }

    fn install_list(
        &mut self,
        listing: Listing,
        path: Buffer<u8>,
        mode: History,
        watch: Option<watch::Subscription>,
    ) -> Result<()> {
        // A refresh can finish while the user types the next address.
        let address = (!self.page.editing)
            .then(|| Field::new(&path))
            .transpose()?;
        let _ = if matches!(mode, History::Refresh) && *path == *self.directory() {
            self.page.tree.refresh()
        } else {
            self.page.tree.navigate(&path)
        };
        self.pressed = None;
        match mode {
            History::New => {
                if self.page.history.is_empty() || *path != *self.directory() {
                    while self.page.history.len() > self.page.current + 1 {
                        self.page.history.pop();
                    }
                    self.page.current = self.page.history.len();
                    self.page.history.push(path);
                }
            }
            History::Existing(index) => {
                self.page.current = index;
                if let Some(slot) = self.page.history.get_mut(index) {
                    *slot = path;
                }
            }
            History::Refresh => {
                if let Some(slot) = self.page.history.get_mut(self.page.current) {
                    *slot = path;
                }
            }
        }
        if let Some(address) = address {
            self.page.address = address;
        }
        self.cancel_band();
        self.page.directory_watch.install(watch);
        if matches!(mode, History::Refresh) {
            self.remap_selection(&listing);
            self.page.top = self.page.top.min(
                listing
                    .rows
                    .len()
                    .saturating_sub(view::rows(self.size, false)),
            );
        } else {
            self.clear_selection();
            self.page.layout.scroll = 0;
            self.page.top = 0;
        }
        self.page.listing = listing;
        self.reset_icons();
        Ok(())
    }

    fn reset_icons(&mut self) {
        self.previews.reset();
        self.arrange();
        self.page.epoch = self.page.epoch.wrapping_add(1);
        self.page.local_icons.clear();
        self.page.registry = None;
        self.page.visuals.clear();
        if self
            .page
            .visuals
            .reserve(self.page.listing.rows.len())
            .is_ok()
        {
            for _ in self.page.listing.rows.iter() {
                self.page.visuals.push(Visual::Unseen);
            }
        }
        self.dirty = true;
    }

    fn icon_start(&mut self, task: Task, request: IconRequest) -> Result<()> {
        self.page.icon_work = Some((Job::start(task, self.wake)?, request, self.page.epoch));
        Ok(())
    }

    fn visible_icon(&self, i: usize) -> bool {
        if self.page.layout.enabled {
            self.tile(i).is_some()
        } else {
            (self.page.top..self.page.top + view::rows(self.size, self.page.trash.is_some()))
                .contains(&i)
        }
    }

    fn request_icon(&mut self) -> Result<()> {
        if self.page.icon_work.is_some() || self.page.work.is_some() {
            return Ok(());
        }
        if !self.stock_attempted {
            self.stock_attempted = true;
            return self.icon_start(Task::Global(bytes(&[b"folder"])?), IconRequest::Stock);
        }
        if !self.text_attempted {
            self.text_attempted = true;
            return self.icon_start(Task::Global(bytes(&[b"text-file"])?), IconRequest::Text);
        }
        if self.page.registry.is_none() {
            let home = self
                .env
                .get(b"HOME")?
                .map(|path| bytes(&[path]))
                .transpose()?;
            return self.icon_start(
                Task::Registry(home, self.page.global_icons.is_empty()),
                IconRequest::Registry,
            );
        }
        if let Some(index) = (0..self.page.visuals.len()).find(|&i| {
            self.visible_icon(i)
                && matches!(self.page.visuals[i], Visual::Unseen)
                && matches!(
                    self.page.listing.rows[i].kind,
                    p::FS_DIRECTORY_KIND | p::FS_FILE_KIND
                )
        }) {
            // Mark before launch so an allocation error is a stable fallback.
            self.page.visuals[index] = Visual::Stock;
            let path = model::child(self.directory(), self.page.listing.name(index))?;
            if self.page.listing.rows[index].kind == p::FS_DIRECTORY_KIND {
                self.icon_start(Task::Choice(path), IconRequest::Choice(index))?;
            } else {
                let registry = self.page.registry.as_ref().and_then(|r| r.as_ref().ok());
                let art = icons::artwork(registry, &path)
                    .map(|id| bytes(&[id]))
                    .transpose()?;
                self.icon_start(Task::File(path, art), IconRequest::Choice(index))?;
            }
        }
        Ok(())
    }

    fn collect_icons(&mut self) -> Result<()> {
        let Some(output) = self
            .page
            .icon_work
            .as_mut()
            .and_then(|(job, _, _)| job.take())
        else {
            return self.request_icon();
        };
        let (_, request, epoch) = self.page.icon_work.take().unwrap();
        let current = epoch == self.page.epoch;
        match (request, output) {
            (IconRequest::Registry, Ok(Output::Registry(db, icons))) if current => {
                if self.page.global_icons.is_empty() {
                    self.page.global_icons = icons;
                }
                self.page.registry = Some(Ok(db))
            }
            (IconRequest::Registry, Err(code)) if current => self.page.registry = Some(Err(code)),
            (IconRequest::Stock, Ok(Output::Icon(icon))) => self.stock = Some(icon),
            (IconRequest::Text, Ok(Output::Icon(icon))) => self.text = Some(icon),
            (IconRequest::Choice(index), Ok(Output::Choice(Choice::Local(name)))) if current => {
                let folder = model::child(self.directory(), self.page.listing.name(index))?;
                self.icon_start(Task::Local(folder, name), IconRequest::Local(index))?;
            }
            (IconRequest::Choice(index), Ok(Output::Choice(Choice::Global(id)))) if current => {
                if *id == *b"folder" && self.page.listing.rows[index].kind == p::FS_DIRECTORY_KIND {
                    return self.request_icon();
                }
                if let Some(cache) = self
                    .page
                    .global_icons
                    .iter()
                    .position(|entry| *entry.id == *id)
                {
                    self.page.visuals[index] = Visual::Global(cache);
                } else {
                    let key = bytes(&[&id])?;
                    let cache = self.page.global_icons.len();
                    append(
                        &mut self.page.global_icons,
                        GlobalIcon {
                            id: key,
                            thumbnail: None,
                        },
                    )?;
                    self.icon_start(Task::Global(id), IconRequest::Global(index, cache))?;
                }
            }
            (IconRequest::Global(index, cache), Ok(Output::Icon(icon))) => {
                self.page.global_icons[cache].thumbnail = Some(icon);
                if current {
                    self.page.visuals[index] = Visual::Global(cache);
                }
            }
            (IconRequest::Local(index) | IconRequest::Choice(index), Ok(Output::Icon(icon)))
                if current =>
            {
                let local = self.page.local_icons.len();
                append(&mut self.page.local_icons, icon)?;
                self.page.visuals[index] = Visual::Local(local);
            }
            _ => {}
        }
        self.dirty = true;
        self.request_icon()
    }

    fn collect(&mut self) {
        if let Some(outcome) = self.page.work.as_mut().and_then(|(job, _)| job.take()) {
            let (_, pending) = self.page.work.take().unwrap();
            if matches!(pending, Foreground::TrashWatch) {
                if let Ok(Output::TrashList(listing, entries)) = outcome
                    && self.pressed.is_none()
                    && self.popup.is_none()
                    && self.trash_dialog.is_none()
                    && let Some(current) = &self.page.trash
                    && (current.len() != entries.len()
                        || current
                            .iter()
                            .zip(entries.iter())
                            .any(|(a, b)| !a.same_item(b)))
                {
                    self.page.selected = self.page.selected.and_then(|index| {
                        let selected = current.get(index)?;
                        entries.iter().position(|entry| entry.same_item(selected))
                    });
                    self.page.selection.clear();
                    if let Some(index) = self.page.selected
                        && self.page.selection.reserve_additional(1).is_ok()
                    {
                        self.page.selection.push(index);
                    }
                    self.page.selection_anchor = self.page.selected;
                    self.page.top = self.page.top.min(
                        entries
                            .len()
                            .saturating_sub(view::rows(self.size, self.page.trash.is_some())),
                    );
                    self.page.listing = listing;
                    self.page.trash = Some(entries);
                    self.dirty = true;
                }
                return;
            }
            self.page.note = None;
            self.error = if let Some((path, mode)) = self.page.next_directory.take() {
                self.navigate(path, mode).err()
            } else {
                match (pending, outcome) {
                    (Foreground::List(mode), Ok(Output::Listing(path, listing, watch))) => {
                        self.install_list(listing, path, mode, watch).err()
                    }
                    (Foreground::Transfer(_), Ok(Output::Transfer)) => {
                        if !self.transfer_queue.is_empty() {
                            self.advance_transfer_queue();
                            None
                        } else {
                            self.refresh().err()
                        }
                    }
                    (Foreground::TrashList, Ok(Output::TrashList(listing, entries))) => {
                        self.page.listing = listing;
                        self.page.trash = Some(entries);
                        self.clear_selection();
                        self.page.top = 0;
                        self.error
                    }
                    (
                        Foreground::TrashMove(..)
                        | Foreground::TrashRestoreOriginal(_)
                        | Foreground::TrashRestoreAlternate(..)
                        | Foreground::Mutation,
                        Ok(Output::Transfer),
                    ) => {
                        if self.desktop_operation {
                            self.closed = true;
                            None
                        } else {
                            self.refresh().err()
                        }
                    }
                    (Foreground::TrashMove(path, kind), Ok(Output::TrashUnavailable(error))) => {
                        self.trash_dialog = Some(TrashDialog::Unavailable(path, kind, error));
                        None
                    }
                    (Foreground::TrashRestoreOriginal(entry), Err(error)) if error != -117 => {
                        self.trash_dialog = Some(TrashDialog::Restore(entry, error));
                        None
                    }
                    (Foreground::TrashRestoreOriginal(entry), Err(-117)) => {
                        self.trash_dialog = Some(TrashDialog::Uncertain(entry, None));
                        None
                    }
                    (Foreground::TrashRestoreAlternate(entry, destination), Err(-117)) => {
                        self.trash_dialog = Some(TrashDialog::Uncertain(entry, Some(destination)));
                        None
                    }
                    (Foreground::Mutation | Foreground::TrashRestoreAlternate(..), Err(error)) => {
                        let _ = self.refresh();
                        Some(error)
                    }
                    (Foreground::Transfer(_), Err(-125)) => {
                        self.transfer_queue.clear();
                        self.refresh().err()
                    }
                    (Foreground::Transfer(transfer), Err(code)) => {
                        let partial =
                            code != -18 && (code != -17 || transfer.kind == p::FS_DIRECTORY_KIND);
                        self.transfer_error = Some(TransferError {
                            transfer,
                            code,
                            partial,
                        });
                        None
                    }
                    (_, Err(error)) => Some(error),
                    _ => Some(-5),
                }
            };
            self.dirty = true;
        }
        if self
            .page
            .tree
            .update(
                self.wake,
                self.page.hidden,
                view::tree_page(self.size, self.devices.len()),
            )
            .unwrap_or(false)
        {
            if matches!(
                self.pressed,
                Some(Button::TreeOpen(_) | Button::TreeToggle(_))
            ) {
                self.pressed = None;
            }
            self.dirty = true;
        }
        // Artwork errors always leave the stock image or built-in glyph.
        let _ = self.collect_icons();
        let _ = self.collect_previews();
    }

    fn is_selected(&self, index: usize) -> bool {
        self.page.selection.contains(&index)
    }

    fn clear_selection(&mut self) {
        self.page.selected = None;
        self.page.selection.clear();
        self.page.selection_anchor = None;
    }

    fn focus_row(&mut self, index: usize) {
        self.page.selected = Some(index);
        if self.page.layout.enabled {
            self.page.layout.reveal(index, self.icon_page());
        }
        if self.page.work.is_none() {
            self.page.note = None;
        }
        let page = view::rows(self.size, self.page.trash.is_some()).max(1);
        self.page.top = self.page.top.clamp((index + 1).saturating_sub(page), index);
        self.page.editing = false;
        self.error = None;
        self.device_status = None;
    }

    fn insert_selected(&mut self, index: usize) {
        if self.page.selection.contains(&index) {
            return;
        }
        if self.page.selection.reserve_additional(1).is_err() {
            return;
        }
        self.page.selection.push(index);
        self.page.selection.sort_unstable();
    }

    fn select(&mut self, index: usize) {
        if index >= self.page.listing.rows.len() {
            return;
        }
        self.page.selection.clear();
        self.insert_selected(index);
        self.page.selection_anchor = Some(index);
        self.focus_row(index);
    }

    fn toggle_select(&mut self, index: usize) {
        if index >= self.page.listing.rows.len() {
            return;
        }
        if let Some(pos) = self.page.selection.iter().position(|&item| item == index) {
            let mut next = Buffer::new();
            if next
                .reserve(self.page.selection.len().saturating_sub(1))
                .is_ok()
            {
                for (i, &item) in self.page.selection.iter().enumerate() {
                    if i != pos {
                        next.push(item);
                    }
                }
                self.page.selection = next;
            }
            if self.page.selected == Some(index) {
                self.page.selected = self.page.selection.last().copied();
            }
            if self.page.selection.is_empty() {
                self.page.selection_anchor = None;
            }
        } else {
            self.insert_selected(index);
            self.page.selection_anchor = Some(index);
            self.focus_row(index);
        }
    }

    fn range_select(&mut self, index: usize, additive: bool) {
        if index >= self.page.listing.rows.len() {
            return;
        }
        let anchor = self
            .page
            .selection_anchor
            .or(self.page.selected)
            .unwrap_or(index);
        let (lo, hi) = (anchor.min(index), anchor.max(index));
        if !additive {
            self.page.selection.clear();
        }
        for row in lo..=hi {
            self.insert_selected(row);
        }
        self.page.selection_anchor = Some(anchor);
        self.focus_row(index);
    }

    fn select_all(&mut self) {
        self.page.selection.clear();
        let count = self.page.listing.rows.len();
        if count == 0 {
            self.clear_selection();
            return;
        }
        if self.page.selection.reserve(count).is_ok() {
            for row in 0..count {
                self.page.selection.push(row);
            }
        }
        if self.page.selected.is_none_or(|i| i >= count) {
            self.page.selected = Some(0);
        }
        self.page.selection_anchor = Some(0);
        self.page.editing = false;
        self.error = None;
        self.device_status = None;
    }

    fn remap_selection(&mut self, next: &Listing) {
        let mut mapped = Buffer::new();
        for &old_index in self.page.selection.iter() {
            if old_index < self.page.listing.rows.len()
                && let Some(candidate) = (0..next.rows.len())
                    .find(|&candidate| self.page.listing.same_row(old_index, next, candidate))
                && !mapped.contains(&candidate)
                && mapped.reserve_additional(1).is_ok()
            {
                mapped.push(candidate);
            }
        }
        mapped.sort_unstable();
        self.page.selection = mapped;
        self.page.selected = self
            .page
            .selected
            .and_then(|old_index| {
                (old_index < self.page.listing.rows.len())
                    .then(|| {
                        (0..next.rows.len()).find(|&candidate| {
                            self.page.listing.same_row(old_index, next, candidate)
                        })
                    })
                    .flatten()
            })
            .or_else(|| self.page.selection.first().copied());
        self.page.selection_anchor = self
            .page
            .selection_anchor
            .and_then(|old_index| {
                (old_index < self.page.listing.rows.len())
                    .then(|| {
                        (0..next.rows.len()).find(|&candidate| {
                            self.page.listing.same_row(old_index, next, candidate)
                        })
                    })
                    .flatten()
            })
            .or(self.page.selected);
    }

    fn start_transfer_queue(&mut self, mut queue: Buffer<QueuedTransfer>) {
        queue.reverse();
        self.conflict_default = None;
        self.transfer_queue = queue;
        self.advance_transfer_queue();
    }

    fn resume_transfer_queue(&mut self) {
        if !self.transfer_queue.is_empty() {
            self.advance_transfer_queue();
        } else if self.page.work.is_none() {
            let _ = self.refresh();
        }
    }

    fn pop_transfer_queue(&mut self) -> Option<QueuedTransfer> {
        self.transfer_queue.pop()
    }

    fn advance_transfer_queue(&mut self) {
        let Some(item) = self.pop_transfer_queue() else {
            return;
        };
        let mut transfer = Transfer {
            source: item.source,
            destination: item.destination,
            kind: item.expected_kind.unwrap_or_default(),
            moving: item.moving,
            claimed: item.claimed,
        };
        let checked = model::kind(&transfer.source).and_then(|actual| {
            if item.expected_kind.is_some_and(|kind| kind != actual) {
                return Err(-116);
            }
            if !matches!(actual, p::FS_DIRECTORY_KIND | p::FS_FILE_KIND) {
                return Err(-95);
            }
            Ok(actual)
        });
        match checked {
            Ok(actual) => {
                transfer.kind = actual;
                self.dispatch_transfer_checked(transfer, item.guard);
            }
            Err(code) => {
                self.transfer_error = Some(TransferError {
                    transfer,
                    code,
                    partial: false,
                });
                self.dirty = true;
            }
        }
    }

    fn handle_device_scan_failure(&mut self) {
        if self.device_status.take().is_some() {
            self.dirty = true;
        }
    }

    fn apply_scanned_devices_state(
        &mut self,
        scanned: gultall_ui::RemovableDevices,
    ) -> (bool, bool) {
        if self.devices.same_as(&scanned) {
            return (false, false);
        }
        let was_on_device = self.devices.active_index(self.directory()).is_some();
        let still_on_device = scanned.active_index(self.directory()).is_some();
        self.devices = scanned;
        let page = view::devices_page(self.size, self.devices.len());
        self.page.devices_top = self
            .page
            .devices_top
            .min(self.devices.len().saturating_sub(page));
        self.device_status = None;
        if matches!(
            self.pressed,
            Some(
                Button::DeviceOpen(_)
                    | Button::DeviceEject(_)
                    | Button::DevicesPrev
                    | Button::DevicesNext
            )
        ) {
            self.pressed = None;
        }
        self.page
            .tree
            .clamp(view::tree_page(self.size, self.devices.len()));
        self.dirty = true;
        (true, was_on_device && !still_on_device)
    }

    fn poll_devices(&mut self, now: u64) {
        const DEVICE_POLL_NS: u64 = 500_000_000;
        if self.page.trash.is_some() || now < self.next_devices_poll {
            return;
        }
        self.next_devices_poll = now.saturating_add(DEVICE_POLL_NS);
        if self.idle_for_refresh()
            && let Ok(path) = bytes(&[&self.home, b"/etc/", defaults::FILE])
            && self.preference_file.changed([&path]).unwrap_or(false)
        {
            match Defaults::load(&self.home) {
                Ok(defaults) => {
                    self.previews.apply(defaults.previews);
                    if !self.overrides.icons && defaults.icons != self.page.layout.enabled {
                        self.set_view(defaults.icons);
                    }
                    let hidden = if self.overrides.hidden {
                        self.page.hidden
                    } else {
                        defaults.hidden
                    };
                    let old = (self.page.hidden, self.page.order);
                    if (hidden, defaults.order) != old {
                        (self.page.hidden, self.page.order) = (hidden, defaults.order);
                        if let Err(error) = self.refresh() {
                            (self.page.hidden, self.page.order) = old;
                            self.preference_file.retry();
                            self.error = Some(error);
                        }
                    }
                }
                Err(_) => self.preference_file.retry(),
            }
        }
        let scanned = match gultall_ui::RemovableDevices::scan() {
            Ok(scanned) => scanned,
            Err(_) => {
                self.handle_device_scan_failure();
                return;
            }
        };
        let (_, left_device) = self.apply_scanned_devices_state(scanned);
        if left_device && self.page.work.is_none() {
            let _ = model::chdir(&self.home);
            if let Ok(home) = bytes(&[&self.home]) {
                let _ = self.navigate(home, History::New);
            }
        }
    }

    fn apply_eject_result(
        &mut self,
        key: gultall_ui::DeviceKey,
        outcome: gultall_ui::EjectOutcome,
        scanned: Result<gultall_ui::RemovableDevices>,
    ) -> gultall_ui::EjectOutcome {
        self.next_devices_poll = 0;
        let outcome =
            gultall_ui::reconcile_eject_outcome(outcome, key, scanned.as_ref().map_err(|&e| e));
        if let Ok(scanned) = scanned {
            self.devices = scanned;
            let page = view::devices_page(self.size, self.devices.len());
            self.page.devices_top = self
                .page
                .devices_top
                .min(self.devices.len().saturating_sub(page));
            self.page
                .tree
                .clamp(view::tree_page(self.size, self.devices.len()));
        }
        match outcome {
            gultall_ui::EjectOutcome::SafeToRemove => {
                self.error = None;
                self.page.note = None;
                self.device_status = Some(("Safe to remove drive.", false));
            }
            gultall_ui::EjectOutcome::UnmountedMoreRemaining => {
                self.error = None;
                self.page.note = None;
                self.device_status =
                    Some(("Volume unmounted. Other volumes remain mounted.", false));
            }
            gultall_ui::EjectOutcome::UnmountedStatusUnknown => {
                self.error = None;
                self.page.note = None;
                self.device_status = Some((
                    "Volume unmounted. Could not confirm remaining volumes.",
                    false,
                ));
            }
            gultall_ui::EjectOutcome::Removed => {
                self.error = None;
                self.page.note = None;
                self.device_status = Some(("Device is no longer present.", true));
            }
            gultall_ui::EjectOutcome::Busy => {
                self.error = None;
                self.page.note = None;
                self.device_status =
                    Some(("Volume is busy. Close open files and try again.", true));
            }
            gultall_ui::EjectOutcome::Denied => {
                self.error = None;
                self.page.note = None;
                self.device_status = Some(("Permission denied to eject volume.", true));
            }
            gultall_ui::EjectOutcome::Failed(code) => {
                self.page.note = None;
                self.device_status = None;
                self.error = Some(code);
            }
        }
        self.dirty = true;
        outcome
    }

    fn eject_device(&mut self, key: gultall_ui::DeviceKey) -> Result<()> {
        if self.page.work.is_some() {
            return Err(-16);
        }
        let Some(item) = self.devices.find_by_key(key) else {
            return Ok(());
        };
        let on_target = item.matches_path(self.directory());
        let device = bytes(&[item.device()])?;
        let disk = bytes(&[item.disk()])?;
        if on_target {
            // Release our own directory watch and cwd so this window does not
            // make the volume busy during unmount.
            self.page.directory_watch.stop();
            let _ = model::chdir(&self.home);
        }
        let outcome = gultall_ui::eject_device(key, &device, &disk)?;
        let scanned = gultall_ui::RemovableDevices::scan();
        let outcome = self.apply_eject_result(key, outcome, scanned);
        if on_target {
            match outcome {
                gultall_ui::EjectOutcome::SafeToRemove
                | gultall_ui::EjectOutcome::UnmountedMoreRemaining
                | gultall_ui::EjectOutcome::UnmountedStatusUnknown
                | gultall_ui::EjectOutcome::Removed => {
                    let saved_status = self.device_status;
                    let home = bytes(&[&self.home])?;
                    self.navigate(home, History::New)?;
                    self.device_status = saved_status;
                }
                gultall_ui::EjectOutcome::Busy
                | gultall_ui::EjectOutcome::Denied
                | gultall_ui::EjectOutcome::Failed(_) => {
                    let _ = self.refresh();
                }
            }
        }
        Ok(())
    }

    fn operand(&self) -> Result<(Buffer<u8>, u64)> {
        let index = self.page.selected.ok_or(-22)?;
        Ok((
            model::child(self.directory(), self.page.listing.name(index))?,
            self.page.listing.rows[index].kind,
        ))
    }

    fn dismiss_popup(&mut self) {
        self.popup = None;
        self.action_menu = None;
        self.action_folder = None;
    }

    fn context(&mut self, at: (usize, usize)) -> Result<()> {
        self.dismiss_popup();
        if self.page.trash.is_some() {
            self.popup = Some(Popup::trash(at));
            return Ok(());
        }
        let (path, kind) = self.operand()?;
        self.popup = Some(Popup::for_entry(at, &path, kind, false));
        if kind == p::FS_DIRECTORY_KIND {
            let folder = Folder::open_for_browsing(&path)?;
            let count = folder.actions().count();
            if count != 0 {
                self.popup = self
                    .popup
                    .take()
                    .map(|popup| popup.with_folder_actions(count));
                self.action_folder = Some(folder);
            }
        }
        Ok(())
    }

    fn double_click(&mut self) -> Result<()> {
        if self.page.trash.is_some() {
            return Ok(());
        }
        let (path, _) = self.operand()?;
        let (path, kind) = model::follow(path)?;
        self.activate_path(path, kind)
    }

    fn activate_path(&mut self, path: Buffer<u8>, kind: u64) -> Result<()> {
        if kind != p::FS_DIRECTORY_KIND {
            let chooser = file_actions::open(&path, false, self.session.0, &self.env)?;
            self.open_with = chooser.map(|chooser| OpenWith::new(chooser, &self.env));
            return Ok(());
        }
        let preference = folder_actions::preference(self.env.get(b"HOME")?)?;
        if preference == Preference::Never {
            return self.navigate(path, History::New);
        }
        let folder = Folder::open_for_browsing(&path)?;
        let Some(action) = folder.actions().find(|action| action.default) else {
            return self.navigate(path, History::New);
        };
        if folder.quarantine()? == Quarantine::Marked {
            return self.navigate(path, History::New);
        }
        match preference {
            Preference::Never => self.navigate(path, History::New),
            Preference::Fixed if !folder.fixed_media()? => self.navigate(path, History::New),
            Preference::Ask => {
                self.action_prompt = Some(folder);
                Ok(())
            }
            Preference::Fixed | Preference::Always => folder.launch(action, &self.env).map(drop),
        }
    }

    fn action(&mut self, action: Action) -> Result<()> {
        if let Some(entries) = &self.page.trash {
            let entry = entries
                .get(self.page.selected.ok_or(-2)?)
                .ok_or(-2)?
                .copy()?;
            return match action {
                Action::RestoreTrash => self.start_mutation(
                    Task::TrashRestore(entry.copy()?, None),
                    Foreground::TrashRestoreOriginal(entry),
                ),
                Action::DeleteTrash => {
                    let mut selection = Buffer::new();
                    append(&mut selection, entry)?;
                    self.trash_dialog = Some(TrashDialog::Delete(selection, false));
                    Ok(())
                }
                _ => Ok(()),
            };
        }
        match action {
            Action::FolderNew => return self.button(Button::NewFolder),
            Action::FolderPaste => return self.button(Button::ClipboardPaste),
            _ => {}
        }
        let (path, kind) = self.operand()?;
        match action {
            Action::Open if kind == p::FS_DIRECTORY_KIND => self.navigate(path, History::New),
            Action::Run if kind == p::FS_FILE_KIND => {
                file_actions::run(&path, self.session.0, &self.env)
            }
            Action::Open | Action::OpenWith if kind == p::FS_FILE_KIND => {
                let chooser = file_actions::open(
                    &path,
                    action == Action::OpenWith,
                    self.session.0,
                    &self.env,
                )?;
                self.open_with = chooser.map(|chooser| OpenWith::new(chooser, &self.env));
                Ok(())
            }
            Action::OpenContaining => self.navigate(bytes(&[parent(&path)])?, History::New),
            Action::TerminalHere => {
                let path = if kind == p::FS_DIRECTORY_KIND {
                    &path
                } else {
                    parent(&path)
                };
                file_actions::launch(b"/bin/terminal", path, self.session.0, &self.env)
            }
            Action::Properties => {
                self.properties = Some(Properties::new(path, kind, self.session.0));
                Ok(())
            }
            Action::ClipboardCut | Action::ClipboardCopy | Action::CopyPath => {
                let mut paths: Buffer<(Buffer<u8>, u64)> = Buffer::new();
                if self.page.selection.len() > 1 {
                    for &index in self.page.selection.iter() {
                        if index < self.page.listing.rows.len() {
                            let item_path =
                                model::child(self.directory(), self.page.listing.name(index))?;
                            append(&mut paths, (item_path, self.page.listing.rows[index].kind))?;
                        }
                    }
                } else {
                    append(&mut paths, (path, kind))?;
                }
                let mut refs: Buffer<(&[u8], u64)> = Buffer::new();
                refs.reserve(paths.len())?;
                for (item_path, item_kind) in paths.iter() {
                    refs.push((item_path, *item_kind));
                }
                self.clipboard = Some(ClipboardRequest::Publish(file_actions::clipboard_items(
                    &refs, action,
                )?));
                Ok(())
            }
            Action::Copy => self.ask(Edit::Copy, path, kind),
            Action::Move => self.ask(Edit::Move, path, kind),
            Action::Rename => self.ask(Edit::Rename, path, kind),
            Action::Trash => self.start_mutation(
                Task::TrashItem(bytes(&[&path])?, kind),
                Foreground::TrashMove(path, kind),
            ),
            Action::Delete => self.ask_delete(path, kind),
            _ => Err(-22),
        }
    }

    fn ask_delete(&mut self, path: Buffer<u8>, kind: u64) -> Result<()> {
        // Snapshot exactly the selected names before opening the
        // modal. Directory refreshes cannot retarget confirmation.
        let mut targets = Buffer::new();
        if self.page.selection.len() > 1 {
            targets.reserve(self.page.selection.len())?;
            for &index in self.page.selection.iter() {
                let row = self.page.listing.rows.get(index).ok_or(-2)?;
                targets.push((
                    model::child(self.directory(), self.page.listing.name(index))?,
                    row.kind,
                ));
            }
        }
        self.ask(Edit::Delete, path, kind)?;
        self.prompt.as_mut().unwrap().delete_targets = targets;
        Ok(())
    }

    fn ask(&mut self, operation: Edit, source: Buffer<u8>, kind: u64) -> Result<()> {
        if self.page.work.is_some() {
            return Err(-16);
        }
        let field = match operation {
            Edit::Delete => None,
            Edit::Copy | Edit::Move => Some(Field::new(self.directory())?),
            Edit::Rename => Some(Field::new(basename(&source))?),
            Edit::NewFolder => Some(Field::new(b"")?),
        };
        self.prompt = Some(Prompt {
            delete_targets: Buffer::new(),
            operation,
            source,
            kind,
            field,
            error: None,
            pressed: None,
            keys: dialogs::Keys::default(),
        });
        Ok(())
    }

    fn confirm(&mut self, prompt: &mut Prompt) -> Result<()> {
        let field = prompt.field.as_ref().map_or(&b""[..], |field| &field.bytes);
        let directory = prompt.kind == p::FS_DIRECTORY_KIND;
        match prompt.operation {
            Edit::Copy | Edit::Move => unreachable!(),
            Edit::Rename | Edit::NewFolder => {
                if !model::component(field) {
                    return Err(-22);
                }
                let path = model::child(self.directory(), field)?;
                if prompt.operation == Edit::NewFolder {
                    model::mkdir(&path)?;
                } else {
                    model::rename(&prompt.source, &path, directory)?;
                }
                self.refresh()?;
            }
            Edit::Delete => {
                let mut targets = core::mem::replace(&mut prompt.delete_targets, Buffer::new());
                if targets.is_empty() {
                    append(&mut targets, (bytes(&[&prompt.source])?, prompt.kind))?;
                }
                self.start_mutation(Task::Delete(targets), Foreground::Mutation)?;
            }
        }
        Ok(())
    }

    fn dispatch_transfer(&mut self, transfer: Transfer) {
        self.conflict_default = None;
        self.dispatch_transfer_checked(transfer, None);
    }

    fn dispatch_transfer_checked(
        &mut self,
        transfer: Transfer,
        guard: Option<model::TransferGuard>,
    ) {
        let job = (|| -> Result<Job> {
            if self.page.work.is_some() {
                return Err(-16);
            }
            Job::start(
                Task::Transfer {
                    source: bytes(&[&transfer.source])?,
                    destination: bytes(&[&transfer.destination])?,
                    kind: transfer.kind,
                    moving: transfer.moving,
                    default: self.conflict_default,
                    guard,
                },
                self.wake,
            )
        })();
        match job {
            Ok(job) => {
                self.page.note = Some(if transfer.moving {
                    "Moving..."
                } else {
                    "Copying..."
                });
                self.page.work = Some((job, Foreground::Transfer(transfer)));
            }
            Err(code) => {
                self.transfer_error = Some(TransferError {
                    transfer,
                    code,
                    partial: false,
                })
            }
        }
        self.error = None;
        self.dirty = true;
    }

    fn clipboard_start(
        &self,
        request: ClipboardRequest,
    ) -> Result<(clipboard_client::Action, ClipboardOperation)> {
        use clipboard_client::Action as Call;
        Ok(match request {
            ClipboardRequest::Publish(item) => (Call::Publish(item), ClipboardOperation::Publish),
            ClipboardRequest::CheckFolder(request) => (
                Call::Fetch(&[clipboard_wire::FILE_TRANSFER, clipboard_wire::URI_LIST]),
                ClipboardOperation::CheckFolder(request),
            ),
            ClipboardRequest::Paste => {
                if self.page.work.is_some() {
                    return Err(-16);
                }
                (
                    Call::Fetch(&[clipboard_wire::FILE_TRANSFER, clipboard_wire::URI_LIST]),
                    ClipboardOperation::FetchFile(
                        bytes(&[self.directory()])?,
                        self.navigation_epoch,
                    ),
                )
            }
        })
    }

    fn toggle_hidden(&mut self) -> Result<()> {
        self.page.hidden = !self.page.hidden;
        if let Err(error) = self.refresh() {
            self.page.hidden = !self.page.hidden;
            return Err(error);
        }
        Ok(())
    }

    fn set_view(&mut self, icons: bool) {
        self.cancel_band();
        self.page.layout.enabled = icons;
        self.arrange();
        self.last_click = None;
        if let Some(i) = self.page.selected {
            self.focus_row(i);
        }
        self.dirty = true;
    }

    fn button(&mut self, button: Button) -> Result<()> {
        match button {
            Button::ClipboardCut if !self.page.editing => self.action(Action::ClipboardCut),
            Button::ClipboardCopy if !self.page.editing => self.action(Action::ClipboardCopy),
            Button::ClipboardCut | Button::ClipboardCopy | Button::ClipboardPaste
                if self.page.editing =>
            {
                self.textbox.invalidate();
                self.textbox.request = Some(match button {
                    Button::ClipboardCut => textbox::Command::Cut,
                    Button::ClipboardCopy => textbox::Command::Copy,
                    _ => textbox::Command::Paste,
                });
                Ok(())
            }
            Button::ClipboardCut | Button::ClipboardCopy => unreachable!(),
            Button::ClipboardPaste => {
                self.clipboard = Some(ClipboardRequest::Paste);
                Ok(())
            }
            Button::SelectAll if self.page.editing => {
                self.page.address.key(30, false, true, self.locks)
            }
            Button::SelectAll if self.page.trash.is_none() => {
                self.select_all();
                Ok(())
            }
            Button::SelectAll => Ok(()),
            Button::Back | Button::Forward => {
                let index = if button == Button::Back {
                    self.page.current.checked_sub(1)
                } else {
                    self.page.current.checked_add(1)
                };
                if let Some((index, path)) =
                    index.and_then(|i| self.page.history.get(i).map(|path| (i, path)))
                {
                    self.navigate(bytes(&[path])?, History::Existing(index))?;
                }
                Ok(())
            }
            Button::Up => self.navigate(bytes(&[parent(self.directory())])?, History::New),
            Button::NewTab => self.tab_action(tabs::Action::New),
            Button::CloseTab => self.tab_action(tabs::Action::Close(self.pages.active)),
            Button::NewWindow => file_actions::launch(
                b"/bin/file-manager",
                self.directory(),
                self.session.0,
                &self.env,
            ),
            Button::NewFolder => self.ask(Edit::NewFolder, Buffer::new(), p::FS_DIRECTORY_KIND),
            Button::Settings => {
                self.settings_requested = true;
                Ok(())
            }
            Button::Hidden => {
                self.toggle_hidden()?;
                self.overrides.hidden = true;
                Ok(())
            }
            Button::Icons | Button::List => {
                self.overrides.icons = true;
                self.set_view(button == Button::Icons);
                Ok(())
            }
            Button::Refresh => self.refresh(),
            Button::Address => {
                self.page.editing = true;
                self.page.address.select_all();
                Ok(())
            }
            Button::AddressList => {
                self.address_list = if self.address_list.is_none()
                    && !self.page.history.is_empty()
                    && view::history_page(self.size) != 0
                {
                    Some(AddressList {
                        selected: 0,
                        top: 0,
                    })
                } else {
                    None
                };
                Ok(())
            }
            Button::AddressEntry(slot) => {
                let index = self.page.history.len().checked_sub(slot + 1).ok_or(-22)?;
                let path = bytes(&[&self.page.history[index]])?;
                self.navigate(path, History::Existing(index))
            }
            Button::CloseWindow => {
                self.closed = true;
                Ok(())
            }
            Button::Go => self.navigate(
                model::absolute(&self.page.address.bytes, self.directory(), &self.home)?,
                History::New,
            ),
            Button::TreeOpen(item) => self.navigate(self.page.tree.path(item)?, History::New),
            Button::TreeToggle(item) => self.page.tree.toggle(item),
            Button::DeviceOpen(key) => {
                let Some(item) = self.devices.find_by_key(key) else {
                    return Ok(());
                };
                let path = bytes(&[item.mount_path()])?;
                self.navigate(path, History::New)
            }
            Button::DeviceEject(key) => self.eject_device(key),
            Button::DevicesPrev => {
                self.page.devices_top = self.page.devices_top.saturating_sub(1);
                Ok(())
            }
            Button::DevicesNext => {
                let page = view::devices_page(self.size, self.devices.len());
                self.page.devices_top = self
                    .page
                    .devices_top
                    .saturating_add(1)
                    .min(self.devices.len().saturating_sub(page));
                Ok(())
            }
            Button::EmptyTrash => {
                let Some(rows) = &self.page.trash else {
                    return Err(-22);
                };
                if rows.is_empty() {
                    return Ok(());
                }
                let mut entries = Buffer::new();
                entries.reserve(rows.len())?;
                for row in rows.iter() {
                    entries.push(row.copy()?);
                }
                if self.modifiers & 3 != 0 {
                    self.start_mutation(Task::TrashDelete(entries), Foreground::Mutation)?;
                } else {
                    self.trash_dialog = Some(TrashDialog::Delete(entries, true));
                }
                Ok(())
            }
            Button::Row(index) => {
                if self.page.trash.is_none() && (self.modifiers & 3) != 0 {
                    self.range_select(index, (self.modifiers & 12) != 0);
                } else if self.page.trash.is_none() && (self.modifiers & 12) != 0 {
                    self.toggle_select(index);
                } else {
                    self.select(index);
                }
                Ok(())
            }
        }
    }

    fn key(&mut self, code: u64, value: u64) -> Result<()> {
        if value == 0 {
            return Ok(());
        }
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        let alt = self.modifiers & 48 != 0;
        if self.page.trash.is_some() && alt && code == 62 {
            self.closed = true;
            return Ok(());
        }
        if self.page.trash.is_some()
            && !matches!(code, 63 | 111 | 127 | 103 | 108 | 102 | 107 | 104 | 109)
        {
            return Ok(());
        }
        match code {
            1 => {
                self.page.editing = false;
                self.page.address = Field::new(self.directory())?;
            }
            15 => self.page.editing = !self.page.editing,
            108 if alt => self.button(Button::AddressList)?,
            63 => self.button(Button::Refresh)?,
            28 if self.page.editing => self.button(Button::Go)?,
            _ if self.page.editing => self.page.address.key(code, shift, ctrl, self.locks)?,
            28 if self.page.selected.is_some() => self.action(Action::Open)?,
            14 => self.button(Button::Up)?,
            60 if self.page.selected.is_some() => self.action(Action::Rename)?,
            111 if self.page.selected.is_some() => self.action(if self.page.trash.is_some() {
                Action::DeleteTrash
            } else if shift {
                Action::Delete
            } else {
                Action::Trash
            })?,
            127 if self.page.selected.is_some() => {
                self.context((view::side(self.size), 108))?;
            }
            102..=109
                if !self.page.listing.rows.is_empty()
                    && (self.page.layout.enabled || !matches!(code, 105 | 106)) =>
            {
                let end = self.page.listing.rows.len() - 1;
                let at = self.page.selected.unwrap_or(0);
                let page = view::rows(self.size, self.page.trash.is_some()).max(1);
                let next = match (code, self.page.selected) {
                    (102, _) | (103 | 108, None) => 0,
                    (107, _) => end,
                    (105 | 106, None) => 0,
                    (103 | 108 | 105 | 106, Some(i)) if self.page.layout.enabled => {
                        self.page.layout.neighbor(i, code)
                    }
                    (103, _) => at.saturating_sub(1),
                    (108, _) => (at + 1).min(end),
                    (104, _) => at.saturating_sub(page),
                    _ => (at + page).min(end),
                };
                if shift && self.page.trash.is_none() {
                    self.range_select(next, false);
                } else {
                    self.select(next);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn click(&mut self, x: usize, y: usize, n: u32, pressed: bool) -> Result<()> {
        let hit = view::hit(self, x, y);
        if n == u32::from(p::BTN_LEFT + 1) {
            if pressed && self.prompt.is_none() {
                if let Some(Button::Row(index)) = hit {
                    if !self.is_selected(index) {
                        self.select(index);
                    } else {
                        self.focus_row(index);
                    }
                    self.last_click = None;
                    self.context((x, y))?;
                } else if view::files_pane(self, x, y) {
                    self.dismiss_popup();
                    self.last_click = None;
                    self.page.editing = false;
                    self.folder_popup_sequence = self.folder_popup_sequence.wrapping_add(1);
                    let request = self.folder_popup_sequence;
                    self.popup = Some(Popup::folder_background((x, y), request));
                    self.clipboard = Some(ClipboardRequest::CheckFolder(request));
                }
            }
            return Ok(());
        }
        if n != u32::from(p::BTN_LEFT) {
            return Ok(());
        }
        if pressed {
            self.pressed = hit;
            if hit.is_none()
                && self.address_list.is_none()
                && self.prompt.is_none()
                && file_ui::contains(view::selection_pane(self), x, y)
            {
                self.start_band(x, y);
            }
            return Ok(());
        }
        let Some(button) = self.pressed.take().filter(|button| Some(*button) == hit) else {
            return Ok(());
        };
        self.button(button)?;
        let last = self.last_click.take();
        if let Button::Row(index) = button {
            let now = p::monotonic_time();
            if last.is_some_and(|(last, lx, ly, then)| {
                last == index
                    && lx.abs_diff(x) <= 5
                    && ly.abs_diff(y) <= 5
                    && now.saturating_sub(then) <= self.double_click_ns
            }) {
                self.double_click()?;
            } else {
                self.last_click = Some((index, x, y, now));
            }
        }
        Ok(())
    }

    fn update_modifiers(&mut self, code: u64, value: u64) {
        let bit = match code {
            42 => 1,
            54 => 2,
            29 => 4,
            97 => 8,
            56 => 16,
            100 => 32,
            _ => return,
        };
        if value == 0 {
            self.modifiers &= !bit;
        } else {
            self.modifiers |= bit;
        }
    }

    fn menus(&self) -> &'static [app_menu::Menu<Button>] {
        if self.page.trash.is_some() {
            TRASH_MENUS
        } else {
            MENUS
        }
    }

    fn can_empty_trash(&self) -> bool {
        !self.page.listing.rows.is_empty()
            && self
                .page
                .work
                .as_ref()
                .is_none_or(|(_, job)| matches!(job, Foreground::TrashWatch))
    }

    fn input(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if let Some(list) = &mut self.address_list {
            match (op, a, b) {
                (WINDOW_KEY, 1, 1) => self.address_list = None,
                (WINDOW_KEY, 28, 1) => {
                    let selected = list.selected;
                    self.button(Button::AddressEntry(selected))?;
                }
                (WINDOW_KEY, code @ (103 | 108), 1 | 2) => list.step(
                    if code == 103 { -1 } else { 1 },
                    self.page.history.len(),
                    view::history_page(self.size),
                ),
                (WINDOW_WHEEL, _, _) if b as u32 == u32::from(p::REL_WHEEL) => list.step(
                    -((b >> 32) as i32 as isize),
                    self.page.history.len(),
                    view::history_page(self.size),
                ),
                (WINDOW_BUTTON, _, _) if b as u32 == u32::from(p::BTN_LEFT) => {
                    if let Some((x, y)) = file_ui::point(a)
                        && view::hit(self, x, y).is_some()
                    {
                        self.click(x, y, b as u32, b >> 32 == 1)?;
                    } else {
                        self.address_list = None;
                        self.pressed = None;
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if let Some(submenu) = &mut self.action_menu {
            match submenu.event(self.size, op, a, b) {
                Input::None => {}
                Input::Cancel if op == WINDOW_KEY => self.action_menu = None,
                Input::Cancel => self.dismiss_popup(),
                Input::Choose(Action::RunFolder(index)) => {
                    let folder = self.action_folder.take().ok_or(-116)?;
                    self.dismiss_popup();
                    let action = folder.actions().nth(index).ok_or(-116)?;
                    drop(folder.launch(action, &self.env)?);
                }
                Input::Choose(_) => return Err(-22),
            }
        } else if let Some(popup) = &mut self.popup {
            match popup.event(self.size, op, a, b) {
                Input::None => {}
                Input::Cancel => self.dismiss_popup(),
                Input::Choose(Action::FolderActions) => {
                    self.action_menu = Some(popup.submenu(self.size))
                }
                Input::Choose(action) => {
                    self.dismiss_popup();
                    self.action(action)?;
                }
            }
        } else {
            match op {
                WINDOW_KEY => self.key(a, b)?,
                WINDOW_BUTTON => {
                    if let Some((x, y)) = file_ui::point(a) {
                        self.click(x, y, b as u32, b >> 32 == 1)?;
                    } else {
                        self.pressed = None;
                    }
                }
                WINDOW_WHEEL if self.prompt.is_none() && b as u32 == u32::from(p::REL_WHEEL) => {
                    let delta = -((b >> 32) as i32 as isize);
                    let device_count = self.devices.len();
                    if self.page.trash.is_none()
                        && !self.compact_icons()
                        && file_ui::point(a).is_some_and(|(x, y)| {
                            view::devices_contains(self.size, device_count, x, y)
                        })
                    {
                        let page = view::devices_page(self.size, device_count);
                        self.page.devices_top = self
                            .page
                            .devices_top
                            .saturating_add_signed(delta)
                            .min(device_count.saturating_sub(page));
                        return Ok(());
                    }
                    if self.page.trash.is_none()
                        && !self.compact_icons()
                        && file_ui::point(a).is_some_and(|(x, y)| {
                            view::tree_contains(self.size, device_count, x, y)
                        })
                    {
                        self.page
                            .tree
                            .scroll(delta, view::tree_page(self.size, device_count));
                        return Ok(());
                    }
                    self.scroll_files(delta);
                    self.last_click = None;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn file_destination(&mut self, serial: u64, flags: u64, body: &[u8]) -> Result<()> {
        self.receive_file_destination(serial, flags, body);
        Ok(())
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        self.pages.bar.observe(op, a, b);
        if op == WINDOW_INVOKE_ACTION {
            let target = match a {
                1 => self.home.as_ref(),
                2 => b"--trash".as_slice(),
                _ => return Err(-22),
            };
            if let Err(error) =
                file_actions::launch(b"/bin/file-manager", target, self.session.0, &self.env)
            {
                self.error = Some(error);
                self.dirty = true;
            }
            return Ok(());
        }
        if op == WINDOW_CLICK_INTERVAL {
            if self.double_click_ns != a {
                self.last_click = None;
                self.double_click_ns = a;
            }
            return Ok(());
        }
        if self.band.is_some() && self.band_event(op, a, b) {
            return Ok(());
        }
        if op == WINDOW_FILE_PRESS {
            self.drag.clear();
            self.event(WINDOW_BUTTON, a, u64::from(p::BTN_LEFT) | (1 << 32))?;
            self.remember_file_press(a, b);
            return Ok(());
        }
        if self.file_drag_event(op, a, b) {
            return Ok(());
        }
        if op == WINDOW_DESKTOP_DROP {
            if self.page.trash.is_none()
                && let Some(Button::Row(index)) = self.pressed.take()
            {
                let name = self.page.listing.name(index);
                let source = model::child(self.directory(), name)?;
                let kind = self.page.listing.rows[index].kind;
                if matches!(
                    kind,
                    p::FS_FILE_KIND | p::FS_DIRECTORY_KIND | p::FS_SYMLINK_KIND
                ) {
                    let task = Task::DesktopLink(
                        bytes(&[&self.home])?,
                        source,
                        bytes(&[name])?,
                        Point {
                            x: a as i32,
                            y: (a >> 32) as i32,
                        },
                        Point {
                            x: b as i32,
                            y: (b >> 32) as i32,
                        },
                    );
                    self.error = self.start_mutation(task, Foreground::Mutation).err();
                    self.dirty = true;
                }
            }
            return Ok(());
        }
        let overlay = self.prompt.is_some()
            || self.properties.is_some()
            || self.open_with.is_some()
            || self.popup.is_some()
            || self.address_list.is_some();
        if op == textbox::COMPLETED
            || textbox::Host::text_event(
                self,
                op,
                a,
                b,
                self.page.editing && !overlay && !self.menu.is_open(),
            )
        {
            self.dirty = true;
            return Ok(());
        }
        if self.page.trash.is_none()
            && (!self.compact_icons() || self.page.editing)
            && !overlay
            && !self.menu.is_open()
        {
            let (area, padding) = view::address_field(self.size);
            if self.page.address.pointer_event(
                area,
                padding,
                self.page.editing && self.modifiers & 3 != 0,
                (op, a, b),
            ) {
                self.page.editing = true;
                self.textbox.invalidate();
                if textbox::Input::context_press(op, b) {
                    textbox::Host::open_text_menu(self, a, self.size);
                }
                self.pressed = None;
                self.dirty = true;
                return Ok(());
            }
        } else if matches!(op, WINDOW_RESET | WINDOW_CONFIGURE) {
            self.page.address.pointer.cancel();
        }
        if op == WINDOW_KEY {
            self.update_modifiers(a, b);
        }
        if overlay && op == WINDOW_KEY {
            self.menu.track_suppressed_key(a, b);
        } else if (!overlay
            && !(self.hide_icon_menu_bar() && !self.menu.is_open() && op == WINDOW_BUTTON))
            || matches!(
                op,
                WINDOW_CLOSE | WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_MENU_DISMISS
            )
        {
            let old = self.menu;
            let menus = self.menus();
            let can_empty = self.can_empty_trash();
            let input = self
                .menu
                .event_with_items(menus, self.size, op, a, b, |item| {
                    *item != Button::EmptyTrash || can_empty
                });
            self.dirty |= !old.same_view(&self.menu);
            if op == WINDOW_BUTTON && b >> 32 == 1 && !matches!(input, app_menu::Input::Pass) {
                self.pages.bar.cancel();
            }
            match input {
                app_menu::Input::Action(button) => {
                    self.pressed = None;
                    self.error = self.button(button).err();
                    self.dirty = true;
                    return Ok(());
                }
                app_menu::Input::Consumed if op != WINDOW_MENU_DISMISS => {
                    self.pressed = None;
                    return Ok(());
                }
                _ => {}
            }
        }
        if !overlay
            && let Some(action) = self.pages.bar.event(
                (self.size.0, self.tab_top()),
                self.pages.position(),
                self.menu.ctrl_only(),
                (op, a, b),
            )
        {
            if let Err(error) = self.tab_action(action) {
                self.error = Some(error);
                self.dirty = true;
            }
            return Ok(());
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_MENU_DISMISS => self.address_list = None,
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.arrange();
                self.dismiss_popup();
                if let Some(list) = &mut self.address_list {
                    list.step(0, self.page.history.len(), view::history_page(self.size));
                }
                if view::history_page(self.size) == 0 {
                    self.address_list = None;
                }
                let device_count = self.devices.len();
                let device_page = view::devices_page(self.size, device_count);
                self.page.devices_top = self
                    .page
                    .devices_top
                    .min(device_count.saturating_sub(device_page));
                self.page
                    .tree
                    .clamp(view::tree_page(self.size, device_count));
                self.page.top = self.page.top.min(
                    self.page
                        .listing
                        .rows
                        .len()
                        .saturating_sub(view::rows(self.size, self.page.trash.is_some())),
                );
                self.pressed = None;
                self.last_click = None;
            }
            WINDOW_RESET => {
                self.pressed = None;
                self.last_click = None;
                self.modifiers = 0;
                self.dismiss_popup();
                self.address_list = None;
                if a == 1 {
                    self.locks = b & 3;
                }
            }
            WINDOW_LOCK_STATE => self.locks = a & 3,
            WINDOW_MOTION if self.popup.is_some() => {
                self.input(op, a, b)?;
            }
            WINDOW_KEY | WINDOW_BUTTON | WINDOW_WHEEL => {
                if let Err(error) = self.input(op, a, b) {
                    self.error = Some(error);
                }
            }
            0x100 => {}
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.textbox
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.page.editing.then(|| {
            (
                &self.page.address.bytes[self.page.address.selection()],
                usize::MAX,
            )
        })
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        if self.page.editing {
            self.page.address.apply_clipboard(text, usize::MAX)?;
        }
        Ok(())
    }
    fn text_select_all(&mut self) {
        self.page.address.select_all();
    }
    fn text_finished(&mut self, result: Result<()>) {
        self.error = result.err();
        self.dirty = true;
    }
}

fn report_clipboard_error(
    client: &Client<Window>,
    font: &mut gultall_text::Font,
    title: &str,
    code: i64,
) -> Result<()> {
    if ui_dialogs::file_error(client, font, title, code).is_err() {
        if client.state.borrow().closed {
            return Ok(());
        }
        client.keepalive(p::monotonic_time())?;
        let mut state = client.state.borrow_mut();
        state.error = Some(code);
        state.dirty = true;
    }
    Ok(())
}

fn folder_prompt(client: &Client<Window>, font: &mut gultall_text::Font) {
    use dialogs::FolderChoice;
    let Some(folder) = client.state.borrow_mut().action_prompt.take() else {
        return;
    };
    let result = (|| {
        let action = folder.actions().find(|action| action.default).ok_or(-116)?;
        let command = folder.command_path(action)?;
        match dialogs::confirm_folder_action(client, font, &folder.path, action.name, &command)? {
            FolderChoice::Run => {
                let mut window = client.state.borrow_mut();
                folder.launch(action, &window.env)?;
                window.closed |= window.desktop_activation;
                Ok(())
            }
            FolderChoice::OpenContents => {
                let mut window = client.state.borrow_mut();
                window.desktop_activation = false;
                window.navigate(folder.path, History::New)
            }
            FolderChoice::Cancel => {
                let mut window = client.state.borrow_mut();
                window.closed |= window.desktop_activation;
                Ok(())
            }
        }
    })();
    if let Err(error) = result {
        let mut window = client.state.borrow_mut();
        window.error = Some(error);
        window.dirty = true;
    }
}

fn trash_prompt(client: &Client<Window>, font: &mut gultall_text::Font) -> Result<bool> {
    use ui_dialogs::{Buttons, Choice, Icon, Message, Mode};
    let request = client.state.borrow_mut().trash_dialog.take();
    let Some(request) = request else {
        return Ok(false);
    };
    let result = (|| match request {
        TrashDialog::Restore(entry, error) => {
            let home = bytes(&[&client.state.borrow().home])?;
            let picker = ui_dialogs::Picker::new(
                "Restore to Folder",
                Mode::Directory,
                Some(&home),
                Some(&home),
                b"",
                ui_dialogs::lease(client),
            )?
            .with_hint("The original location could not be used. Choose a folder to restore into.");
            if let Some((selected, ())) =
                ui_dialogs::pick_prepared(client, font, picker, |_| Ok(()))?
            {
                let path = bytes(&[selected.path()])?;
                let target = model::child(&path, entry.name())?;
                client.state.borrow_mut().start_mutation(
                    Task::TrashRestore(entry.copy()?, Some(path)),
                    Foreground::TrashRestoreAlternate(entry, target),
                )
            } else {
                let mut state = client.state.borrow_mut();
                state.error = Some(error);
                state.dirty = true;
                Ok(())
            }
        }
        TrashDialog::Delete(entries, all) => {
            let (title, detail) = if all {
                ("Empty Trash", "Permanently delete all items in Trash?")
            } else {
                ("Delete from Trash", "Permanently delete the selected item?")
            };
            let lines = [detail];
            let dialog = Message::new(title, &lines, Icon::Warning, Buttons::YesNo, Choice::No)?;
            if ui_dialogs::message(client, font, dialog)? == Some(Choice::Yes) {
                client
                    .state
                    .borrow_mut()
                    .start_mutation(Task::TrashDelete(entries), Foreground::Mutation)?;
            }
            Ok(())
        }
        TrashDialog::Uncertain(entry, destination) => {
            let source = model::child(&entry.directory, b"data")?;
            let target = destination
                .as_deref()
                .or(entry.original.as_deref())
                .ok_or(-2)?;
            dialogs::restore_uncertain(client, font, &source, target)?;
            client.state.borrow_mut().refresh()
        }
        TrashDialog::Unavailable(path, kind, error) => {
            let dialog = Message::new(
                "Trash Unavailable",
                &[
                    "Trash is unavailable on this volume.",
                    "Continue to permanent deletion?",
                ],
                Icon::Warning,
                Buttons::YesNo,
                Choice::No,
            )?;
            if ui_dialogs::message(client, font, dialog)? == Some(Choice::Yes) {
                client.state.borrow_mut().ask(Edit::Delete, path, kind)?;
            } else {
                let mut state = client.state.borrow_mut();
                state.error = Some(error);
                state.dirty = true;
            }
            Ok(())
        }
    })();
    if let Err(error) = result {
        let mut state = client.state.borrow_mut();
        state.error = Some(error);
        state.dirty = true;
    }
    Ok(true)
}

fn clipboard_step(
    client: &Client<Window>,
    font: &mut gultall_text::Font,
    pending: &mut Option<(clipboard_client::Job, ClipboardOperation)>,
) -> Result<()> {
    use clipboard_client::{Action as Call, Response};
    let request = client.state.borrow_mut().clipboard.take();
    let managed = client.updates.as_ref().ok_or(-5)?.0;
    let launch = |action| clipboard_client::Job::start(managed, client.event_sender(), action);
    if let Some(ClipboardRequest::CheckFolder(request)) = request
        && pending.is_some()
    {
        client.state.borrow_mut().clipboard = Some(ClipboardRequest::CheckFolder(request));
    } else if let Some(request) = request {
        let checking = matches!(request, ClipboardRequest::CheckFolder(_));
        let start = client.state.borrow().clipboard_start(request);
        if pending
            .as_ref()
            .is_none_or(|(_, op)| !matches!(op, ClipboardOperation::Claim(..)))
        {
            drop(pending.take());
            match start.and_then(|(action, op)| Ok((launch(action)?, op))) {
                Ok(job) => *pending = Some(job),
                Err(_) if checking => {}
                Err(code) => report_clipboard_error(client, font, "Clipboard", code)?,
            }
        }
    }
    if !pending.as_ref().is_some_and(|(job, _)| job.ready()) {
        return Ok(());
    }
    let (job, operation) = pending.take().unwrap();
    let response = job.finish();
    match (operation, response) {
        (ClipboardOperation::CheckFolder(request), response) => {
            if let Ok(Response::Selected(selection)) = response
                && let Ok((entries, _)) = file_actions::clipboard_sources(&selection)
                && entries.iter().any(|entry| {
                    model::kind(&entry.path).is_ok_and(|actual| {
                        matches!(actual, p::FS_DIRECTORY_KIND | p::FS_FILE_KIND)
                            && entry.kind.is_none_or(|kind| actual == kind)
                    })
                })
            {
                let mut state = client.state.borrow_mut();
                if state
                    .popup
                    .as_mut()
                    .is_some_and(|popup| popup.allow_folder_paste(request))
                {
                    state.dirty = true;
                }
            }
        }
        (ClipboardOperation::Publish, Ok(Response::Committed)) => {
            let mut state = client.state.borrow_mut();
            state.page.note = Some("Copied to Clipboard");
            state.error = None;
            state.dirty = true;
        }
        (ClipboardOperation::FetchFile(destination, epoch), Ok(Response::Selected(selection))) => {
            if client.state.borrow().navigation_epoch != epoch {
                return Ok(());
            }
            let (entries, moving) = match file_actions::clipboard_sources(&selection) {
                Ok(sources) => sources,
                Err(code) => return report_clipboard_error(client, font, "Paste file", code),
            };
            let mut queue: Buffer<QueuedTransfer> = Buffer::new();
            for entry in entries.iter() {
                let Ok(source) = bytes(&[&entry.path]) else {
                    return report_clipboard_error(client, font, "Paste file", -12);
                };
                let Ok(dest) = bytes(&[&destination]) else {
                    return report_clipboard_error(client, font, "Paste file", -12);
                };
                if queue.reserve_additional(1).is_err() {
                    return report_clipboard_error(client, font, "Paste file", -12);
                }
                queue.push(QueuedTransfer {
                    guard: None,
                    source,
                    destination: dest,
                    expected_kind: entry.kind,
                    moving,
                    claimed: false,
                });
            }
            if queue.is_empty() {
                return report_clipboard_error(client, font, "Paste file", -22);
            }
            if moving {
                match dialogs::confirm_clipboard_move(client, font, &queue)? {
                    dialogs::MoveConfirm::Confirmed
                        if client.state.borrow().navigation_epoch == epoch =>
                    {
                        let claim = Call::Claim {
                            entry: selection.entry,
                            revision: selection.revision,
                        };
                        match launch(claim) {
                            Ok(job) => {
                                *pending = Some((job, ClipboardOperation::Claim(queue, epoch)));
                            }
                            Err(code) => {
                                let first = &queue[0];
                                let preview = Transfer {
                                    source: bytes(&[&first.source])?,
                                    destination: bytes(&[&first.destination])?,
                                    kind: first.expected_kind.unwrap_or(p::FS_FILE_KIND),
                                    moving: true,
                                    claimed: false,
                                };
                                let mut state = client.state.borrow_mut();
                                state.transfer_error = Some(TransferError {
                                    transfer: preview,
                                    code,
                                    partial: false,
                                });
                                state.dirty = true;
                            }
                        }
                    }
                    dialogs::MoveConfirm::Confirmed | dialogs::MoveConfirm::Canceled => {}
                    dialogs::MoveConfirm::LocalError(code) => {
                        let first = &queue[0];
                        let preview = Transfer {
                            source: bytes(&[&first.source])?,
                            destination: bytes(&[&first.destination])?,
                            kind: first.expected_kind.unwrap_or(p::FS_FILE_KIND),
                            moving: true,
                            claimed: false,
                        };
                        let mut state = client.state.borrow_mut();
                        state.transfer_error = Some(TransferError {
                            transfer: preview,
                            code,
                            partial: false,
                        });
                        state.dirty = true;
                    }
                }
            } else {
                client.state.borrow_mut().start_transfer_queue(queue);
            }
        }
        (ClipboardOperation::Claim(mut queue, epoch), Ok(Response::Committed)) => {
            for item in queue.iter_mut() {
                item.claimed = true;
            }
            let mut state = client.state.borrow_mut();
            if state.navigation_epoch == epoch {
                state.start_transfer_queue(queue);
            } else if let Some(first) = queue.first() {
                if let (Ok(source), Ok(destination)) =
                    (bytes(&[&first.source]), bytes(&[&first.destination]))
                {
                    state.transfer_error = Some(TransferError {
                        transfer: Transfer {
                            source,
                            destination,
                            kind: first.expected_kind.unwrap_or(p::FS_FILE_KIND),
                            moving: first.moving,
                            claimed: true,
                        },
                        code: -116,
                        partial: false,
                    });
                }
                state.dirty = true;
            }
        }
        (ClipboardOperation::Claim(queue, _), Err(code)) => {
            let claimed = code == clipboard_client::UNCERTAIN;
            let mut state = client.state.borrow_mut();
            if let Some(first) = queue.first()
                && let (Ok(source), Ok(destination)) =
                    (bytes(&[&first.source]), bytes(&[&first.destination]))
            {
                state.transfer_error = Some(TransferError {
                    transfer: Transfer {
                        source,
                        destination,
                        kind: first.expected_kind.unwrap_or(p::FS_FILE_KIND),
                        moving: first.moving,
                        claimed,
                    },
                    code,
                    partial: false,
                });
            }
            state.dirty = true;
        }
        (_, Err(code)) => report_clipboard_error(client, font, "Clipboard", code)?,
        _ => return Err(-74),
    }
    Ok(())
}

fn run(startup: &p::Startup) -> Result<()> {
    let session = application_directory(startup)?;
    let mut env = p::Environment::new();
    // SAFETY: this native entry borrows startup through the window thread join.
    unsafe { env.from_startup(startup) }?;
    let session_id = session.0;
    let start_cwd = model::cwd()?;
    let mut window = Window::new(env, session)?;
    // SAFETY: validated native startup, with counts checked by payload_main.
    let flag = unsafe { argument(startup, 1) };
    let properties = flag == Some(b"--properties");
    let in_trash = flag == Some(b"--trash");
    let activate = flag == Some(b"--activate");
    let desktop_operation = matches!(flag, Some(b"--desktop-trash" | b"--desktop-delete"));
    window.desktop_operation = desktop_operation;
    window.desktop_activation = activate;
    let operand = if properties || activate || desktop_operation || flag == Some(b"--") {
        // SAFETY: same retained native startup. Missing arguments return None.
        unsafe { argument(startup, 2) }
    } else if in_trash {
        None
    } else {
        flag
    };
    let initial = if let Some(path) = operand {
        let path = model::absolute(path, &start_cwd, &window.home)?;
        if properties {
            let directory = bytes(&[parent(&path)])?;
            let kind = model::kind(&path)
                .or_else(|_| {
                    let acl = permissions::Acl::read(&path)?;
                    Ok::<u64, i64>(if acl.directory {
                        p::FS_DIRECTORY_KIND
                    } else {
                        p::FS_FILE_KIND
                    })
                })
                .unwrap_or(p::FS_FILE_KIND);
            window.properties = Some(Properties::new(path, kind, window.session.0));
            directory
        } else {
            path
        }
    } else {
        bytes(&[&window.home])?
    };
    let activation = if activate {
        let (path, kind) = model::follow(bytes(&[&initial])?)?;
        if kind == p::FS_FILE_KIND {
            window.activate_path(path, kind)?;
            if window.open_with.is_none() {
                return Ok(());
            }
            None
        } else {
            Some((path, kind))
        }
    } else {
        None
    };
    if in_trash {
        window.page.layout.enabled = false;
        window.page.trash = Some(Buffer::new());
    }
    let watchdog = Watchdog::start()?;
    let client = Client::connect_desktop_drop(session_id, window)?;
    let (title, icon) = if in_trash {
        (b"Trash".as_slice(), TRASH_ICON)
    } else {
        (TITLE, ICON)
    };
    client.open_configured(title, icon, SIZE)?;
    if !properties && !desktop_operation && (!activate || activation.is_some()) {
        client.set_task_actions(&[(1, "Open Home"), (2, "Open Trash")])?;
    }
    client.state.borrow_mut().wake = client.event_sender();
    if in_trash {
        client.state.borrow_mut().refresh()?;
    } else if desktop_operation {
        let mut state = client.state.borrow_mut();
        let kind = model::kind(&initial)?;
        if flag == Some(b"--desktop-trash") {
            state.start_mutation(
                Task::TrashItem(bytes(&[&initial])?, kind),
                Foreground::TrashMove(initial, kind),
            )?;
        } else {
            state.ask(Edit::Delete, initial, kind)?;
        }
    } else if let Some((path, kind)) = activation {
        client.state.borrow_mut().activate_path(path, kind)?;
        let state = client.state.borrow();
        if state.page.work.is_none() && state.action_prompt.is_none() {
            return Ok(());
        }
    } else if !activate {
        client.state.borrow_mut().navigate(initial, History::New)?;
    }
    // SAFETY: startup remains available during the entire event loop.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 512 * 1024) }?;
    let result = view::run(&client, &watchdog, &mut font);
    if let Some(updates) = &client.updates {
        shutdown(updates.0);
    }
    let mut state = client.state.borrow_mut();
    state.page.directory_watch.stop();
    drop(state.page.work.take());
    state.previews.reset();
    drop(state.page.icon_work.take());
    state.page.tree.stop();
    result
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("file-manager", info)
}

entry!(manager_entry, manager_main);
extern "C" fn manager_main(raw: u64) -> ! {
    // SAFETY: payload_main joins this thread before the startup can retire.
    let result = run(unsafe { &*(raw as *const p::Startup) });
    if let Err(error) = result {
        use core::fmt::Write;
        let mut line = file_ui::Line::new();
        let _ = writeln!(line, "file-manager: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: all resources owned by the worker have been released.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: native entry provides the validated startup argument vector.
    let flag = unsafe { argument(startup, 1) };
    let requires_path = matches!(
        flag,
        Some(b"--properties" | b"--activate" | b"--desktop-trash" | b"--desktop-delete" | b"--")
    );
    if !matches!(startup.argc, 1..=3)
        || (startup.argc == 3) != requires_path
        || startup.grant_count > 1
    {
        return 2;
    }
    match thread_with_stack(manager_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the thread completion handle is retained during join.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::ManuallyDrop;

    pub(super) fn test_window() -> ManuallyDrop<Window> {
        let home = bytes(&[b"/home/alice"]).unwrap();
        let mut history = Buffer::new();
        history.reserve(1).unwrap();
        history.push(bytes(&[b"/home/alice"]).unwrap());
        ManuallyDrop::new(Window {
            previews: previews::Pool::new(Default::default()),
            page: FolderTab {
                size_at_suspend: SIZE,
                address: Field::new(&home).unwrap(),
                tree: tree::Tree::new(&home).unwrap(),
                devices_top: 0,
                editing: false,
                history,
                current: 0,
                listing: Listing::empty(),
                directory_watch: watch::DirectoryWatch::new(),
                trash: None,
                selected: None,
                selection: Buffer::new(),
                selection_anchor: None,
                top: 0,
                layout: layout::Layout::new(),
                hidden: false,
                order: Default::default(),
                work: None,
                next_directory: None,
                icon_work: None,
                epoch: 0,
                registry: None,
                visuals: Buffer::new(),
                global_icons: Buffer::new(),
                local_icons: Buffer::new(),
                note: None,
            },
            pages: Default::default(),
            size: SIZE,
            env: p::Environment::new(),
            session: Handle(0),
            address_list: None,
            menu: app_menu::MenuBar::new(),
            devices: gultall_ui::RemovableDevices::empty(),
            next_devices_poll: 0,
            device_status: None,
            home,
            trash_dialog: None,
            preference_file: gultall_settings::FileChanges::new(),
            overrides: Defaults::default(),
            settings_requested: false,
            popup: None,
            action_menu: None,
            action_folder: None,
            action_prompt: None,
            open_with: None,
            properties: None,
            prompt: None,
            pressed: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            last_click: None,
            modifiers: 0,
            locks: 0,
            wake: 0,
            navigation_epoch: 0,
            stock: None,
            text: None,
            stock_attempted: false,
            text_attempted: false,
            error: None,
            clipboard: None,
            folder_popup_sequence: 0,
            textbox: textbox::Input::default(),
            transfer_queue: Buffer::new(),
            conflict_default: None,
            transfer_error: None,
            closed: false,
            dirty: false,
            band: None,
            drag: drag::Drag::default(),
            desktop_operation: false,
            desktop_activation: false,
        })
    }

    #[test]
    fn finish_eject_suppresses_safe_advice_on_inconclusive_refresh_and_poll_failure() {
        let mut window = test_window();
        let disk1_p1 = gultall_ui::DeviceKey::from_nodes((1, 100), (1, 10));

        // Inconclusive post-eject scan must downgrade SafeToRemove.
        let reconciled =
            window.apply_eject_result(disk1_p1, gultall_ui::EjectOutcome::SafeToRemove, Err(-5));
        assert_eq!(reconciled, gultall_ui::EjectOutcome::UnmountedStatusUnknown);
        assert_eq!(
            window.device_status,
            Some((
                "Volume unmounted. Could not confirm remaining volumes.",
                false,
            ))
        );

        // UnmountedMoreRemaining publishes the remaining-volumes status.
        let reconciled = window.apply_eject_result(
            disk1_p1,
            gultall_ui::EjectOutcome::UnmountedMoreRemaining,
            Ok(gultall_ui::RemovableDevices::empty()),
        );
        assert_eq!(reconciled, gultall_ui::EjectOutcome::UnmountedMoreRemaining);
        assert_eq!(
            window.device_status,
            Some(("Volume unmounted. Other volumes remain mounted.", false))
        );

        // Clean empty scan allows SafeToRemove.
        let reconciled = window.apply_eject_result(
            disk1_p1,
            gultall_ui::EjectOutcome::SafeToRemove,
            Ok(gultall_ui::RemovableDevices::empty()),
        );
        assert_eq!(reconciled, gultall_ui::EjectOutcome::SafeToRemove);
        assert_eq!(window.device_status, Some(("Safe to remove drive.", false)));

        // Subsequent inconclusive poll clears stale SafeToRemove advice.
        window.dirty = false;
        window.handle_device_scan_failure();
        assert!(window.device_status.is_none());
        assert!(window.dirty);
    }

    #[test]
    fn permanent_delete_snapshots_only_selected_rows_and_cancel_preserves_selection() {
        let mut window = test_window();
        for name in [b"one", b"two", b"end"] {
            window.page.listing.append(name, p::FS_FILE_KIND).unwrap();
        }
        window.select(0);
        window.toggle_select(2);
        window.focus_row(0);
        let (path, kind) = window.operand().unwrap();
        window.ask_delete(path, kind).unwrap();
        let prompt = window.prompt.take().unwrap();
        assert_eq!(prompt.delete_targets.len(), 2);
        assert!(prompt.delete_targets[0].0.ends_with(b"/one"));
        assert!(prompt.delete_targets[1].0.ends_with(b"/end"));
        drop(prompt);
        assert_eq!(&*window.page.selection, &[0, 2]);
        assert!(window.page.work.is_none());
        window.select(1);
        let (path, kind) = window.operand().unwrap();
        window.ask_delete(path, kind).unwrap();
        let single = window.prompt.take().unwrap();
        assert!(single.delete_targets.is_empty());
        assert!(single.source.ends_with(b"/two"));
    }

    #[test]
    fn icons_remain_reachable_by_wheel_and_keyboard_in_short_windows() {
        let mut window = test_window();
        for i in 0..24 {
            window
                .page
                .listing
                .append(format!("file-{i}").as_bytes(), p::FS_FILE_KIND)
                .unwrap();
        }
        window.page.layout.enabled = true;
        window.arrange();
        // The default window should fit two complete rows of five icons with three-line labels.
        assert_eq!(window.size, SIZE);
        assert!(window.tile(9).is_some());
        assert!(window.tile(10).is_none());
        window.reposition(2, (0, 0), (430, 210)).unwrap();
        for (width, height) in [
            (548, 188),
            (548, 195),
            (548, 196),
            (548, 197),
            (548, 199),
            (548, 200),
            (548, 210),
            (548, 227),
            (548, 228),
            (548, 250),
            (320, 110),
            (94, 30),
        ] {
            window.size = (width, height);
            window.arrange();
            assert!(window.tile(window.page.selected.unwrap()).is_some());
            window.select(0);
            assert!(window.tile(0).is_some());
            // A placement can displace the first directory entry below the
            // grid in a narrow window. Begin traversal at the visual top.
            let page = window.icon_page();
            loop {
                let previous = window.page.layout.scroll;
                window.page.layout.step(-1, page);
                if previous == window.page.layout.scroll {
                    break;
                }
                assert!(window.page.layout.scroll < previous);
            }
            for delta in [1, -1] {
                let mut seen = [false; 24];
                loop {
                    let mut visible = false;
                    for (i, seen) in seen.iter_mut().enumerate() {
                        if let Some(r) = window.tile(i) {
                            assert!(r.x + r.width <= width && r.y + r.height <= height);
                            assert!(matches!(
                                view::hit(&window, r.x + r.width / 2, r.y + 12.min(r.height / 2)),
                                Some(Button::Row(row)) if row == i
                            ));
                            *seen = true;
                            visible = true;
                        }
                    }
                    assert!(visible, "{width}×{height} at {}", window.page.layout.scroll);
                    let previous = window.page.layout.scroll;
                    window.page.layout.step(delta, page);
                    if window.page.layout.scroll == previous {
                        break;
                    }
                }
                assert!(
                    seen.into_iter().all(|v| v),
                    "{width} {height} {delta} {seen:?}"
                );
            }
            window.select(23);
            assert!(window.tile(23).is_some());
        }
    }

    #[test]
    fn icons_reflow_without_renaming_or_losing_focus() {
        let mut window = test_window();
        for i in 0..80 {
            window
                .page
                .listing
                .append(format!("test-{i}").as_bytes(), p::FS_FILE_KIND)
                .unwrap();
        }
        window.page.layout.enabled = true;
        window.arrange();
        window.select(0);
        let next = window.page.layout.neighbor(0, 106);
        window.select(next);
        assert_eq!(window.page.selected, Some(1));
        window.reposition(1, (50, 24), (354, 244)).unwrap();
        assert!(matches!(view::hit(&window, 354, 244), Some(Button::Row(1))));
        window.page.layout.enabled = false;
        window.arrange();
        window.page.layout.enabled = true;
        window.arrange();
        assert!(matches!(view::hit(&window, 354, 244), Some(Button::Row(1))));
        window.size = (352, 238);
        window.arrange();
        for i in 0..80 {
            window.select(i);
            let r = window.tile(i).unwrap();
            assert!(matches!(
                view::hit(&window, r.x + r.width / 2, r.y + 12.min(r.height / 2)),
                Some(Button::Row(row)) if row == i
            ));
            assert_eq!(window.page.listing.name(i), format!("test-{i}").as_bytes());
        }
    }

    #[test]
    fn multi_selection_supports_ctrl_toggle_shift_range_ctrl_a_and_refresh_remap() {
        let mut window = test_window();
        for (i, name) in [b"a.log", b"b.log", b"c.log", b"d.log"].iter().enumerate() {
            window.page.listing.append(*name, p::FS_FILE_KIND).unwrap();
            window.page.listing.rows[i].inode = Some(100 + i as u64);
        }

        // Plain click selects single item.
        window.select(0);
        assert_eq!(&*window.page.selection, &[0]);
        assert_eq!(window.page.selected, Some(0));

        // Ctrl-click toggles non-contiguous item on and off.
        window.toggle_select(2);
        assert_eq!(&*window.page.selection, &[0, 2]);
        assert_eq!(window.page.selected, Some(2));
        window.toggle_select(0);
        assert_eq!(&*window.page.selection, &[2]);
        assert_eq!(window.page.selected, Some(2));

        // Shift-click extends range from anchor (2) to 0.
        window.range_select(0, false);
        assert_eq!(&*window.page.selection, &[0, 1, 2]);
        assert_eq!(window.page.selected, Some(0));

        // Ctrl+A selects all rows.
        window.select_all();
        assert_eq!(&*window.page.selection, &[0, 1, 2, 3]);

        // Narrow to [1, 3] and verify refresh remapping preserves surviving items
        // when a new file is inserted before them and an unrelated row disappears.
        window.select(1);
        window.toggle_select(3);
        assert_eq!(&*window.page.selection, &[1, 3]);
        let mut next = Listing::empty();
        for (name, inode) in [
            (b"00.log".as_slice(), 99),
            (b"b.log".as_slice(), 101),
            (b"d.log".as_slice(), 103),
        ] {
            next.append(name, p::FS_FILE_KIND).unwrap();
            next.rows.last_mut().unwrap().inode = Some(inode);
        }
        window.remap_selection(&next);
        assert_eq!(&*window.page.selection, &[1, 2]);
        assert_eq!(window.page.selected, Some(2));
    }

    #[test]
    fn clipboard_multi_item_preserves_single_interoperability_and_round_trips_groups() {
        use crate::clipboard_wire as wire;

        // Helper to extract a specific MIME representation from a clipboard offer.
        fn extract(offer: &[u8], want_mime: &[u8]) -> Option<Buffer<u8>> {
            assert!(wire::valid_item(offer));
            wire::representations(offer)
                .find(|part| part.mime == want_mime)
                .and_then(|part| {
                    let mut out = Buffer::new();
                    out.append(part.bytes).ok()?;
                    Some(out)
                })
        }

        // Single item uses v1 format and remains compatible with clipboard_source().
        let single_offer = file_actions::clipboard_items(
            &[(b"/data/one.log", p::FS_FILE_KIND)],
            Action::ClipboardCopy,
        )
        .unwrap();
        let single_ft = extract(&single_offer, wire::FILE_TRANSFER).unwrap();
        assert_eq!(u32::from_le_bytes(single_ft[0..4].try_into().unwrap()), 1);
        let single_sel = clipboard_client::Selection {
            entry: 1,
            revision: 1,
            mime: wire::FILE_TRANSFER,
            data: single_ft,
        };
        let (path, kind, moving) = file_actions::clipboard_source(&single_sel).unwrap();
        assert_eq!(&*path, b"/data/one.log");
        assert_eq!(kind, Some(p::FS_FILE_KIND));
        assert!(!moving);

        // Multi-item Cut uses v2 format and round-trips through clipboard_sources().
        let multi_offer = file_actions::clipboard_items(
            &[
                (b"/data/a.log", p::FS_FILE_KIND),
                (b"/data/dir", p::FS_DIRECTORY_KIND),
                (b"/data/b.log", p::FS_FILE_KIND),
            ],
            Action::ClipboardCut,
        )
        .unwrap();
        let multi_ft = extract(&multi_offer, wire::FILE_TRANSFER).unwrap();
        assert_eq!(u32::from_le_bytes(multi_ft[0..4].try_into().unwrap()), 2);
        let multi_sel = clipboard_client::Selection {
            entry: 2,
            revision: 1,
            mime: wire::FILE_TRANSFER,
            data: multi_ft,
        };
        let (entries, moving) = file_actions::clipboard_sources(&multi_sel).unwrap();
        assert!(moving);
        assert_eq!(entries.len(), 3);
        assert_eq!(&*entries[0].path, b"/data/a.log");
        assert_eq!(entries[0].kind, Some(p::FS_FILE_KIND));
        assert_eq!(&*entries[1].path, b"/data/dir");
        assert_eq!(entries[1].kind, Some(p::FS_DIRECTORY_KIND));
        assert_eq!(&*entries[2].path, b"/data/b.log");

        // Multi-line URI_LIST representation also round-trips for interoperability.
        let uri_data = extract(&multi_offer, wire::URI_LIST).unwrap();
        let uri_sel = clipboard_client::Selection {
            entry: 3,
            revision: 1,
            mime: wire::URI_LIST,
            data: uri_data,
        };
        let (uri_entries, uri_moving) = file_actions::clipboard_sources(&uri_sel).unwrap();
        assert!(!uri_moving);
        assert_eq!(uri_entries.len(), 3);
        assert_eq!(&*uri_entries[0].path, b"/data/a.log");
        assert_eq!(&*uri_entries[2].path, b"/data/b.log");
    }
}
