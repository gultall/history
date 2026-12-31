#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

#[path = "lib/app_font.rs"]
mod app_font;
mod app_menu;
mod checkbox;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
mod ui_dialogs;
use ui_dialogs::{dialog_paint, textbox};
#[path = "lib/emoji_art.rs"]
mod emoji_art;
#[path = "lib/emoji_catalog.rs"]
mod emoji_catalog;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod emoji_fs;
#[allow(dead_code)]
mod path_field;
mod scrollbar;
#[path = "terminal/settings.rs"]
mod settings;
#[path = "lib/buffer.rs"]
mod storage;
#[allow(dead_code)] // Shell owns the server half.
mod terminal_directory;
mod terminal_grid;
#[path = "../core/src/terminal.rs"]
mod terminal_stream;
#[path = "lib/ui/text_field.rs"]
mod text_field;

#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use scrollbar::Scrollbar;
use terminal_grid::{Cell, Grid};
use terminal_stream::{PALETTE, Parser};

#[path = "lib/ui/window_tabs.rs"]
mod tabs;
const BAR_HEIGHT: usize = app_menu::BAR_HEIGHT + tabs::HEIGHT;
const WIDTH: usize = 496 + scrollbar::WIDTH;
const HEIGHT: usize = 260 + BAR_HEIGHT;
const SIZE: u32 = 16;
const PAD: usize = 6;
const FRAME_PERIOD: u64 = 16_666_667;
fn rgb(index: u8) -> u32 {
    let [r, g, b] = PALETTE[usize::from(index)];
    u32::from_be_bytes([0, r, g, b])
}

// Local events multiplexed onto this Terminal's existing reply queue.
const OUTPUT_READY: u64 = u64::MAX;
const FRAME_DUE: u64 = u64::MAX - 1;

#[derive(Clone, Copy)]
enum Command {
    NewTab,
    NewWindow,
    CloseTab,
    CloseAt(usize),
    NextTab,
    Select(usize),
    Settings,
    Exit,
    Clear,
    Paste,
}

const MENUS: &[Menu<Command>] = &[
    crate::app_menu::application!(
        "Terminal",
        crate::app_menu::metadata!(
            "Run commands and manage shell sessions.",
            "../build/about-terminal.rgba"
        ),
        Command::Exit,
        Item {
            icon: crate::app_menu::MenuIcon::New,
            label: "New Tab",
            action: Some(Command::NewTab),
            shortcut: Some(Shortcut::ctrl(20, true, "Ctrl+Shift+T"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::New,
            label: "New Window",
            action: Some(Command::NewWindow),
            shortcut: Some(Shortcut::ctrl(49, true, "Ctrl+Shift+N"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Generic,
            label: "Next Tab",
            action: Some(Command::NextTab),
            shortcut: Some(Shortcut::ctrl(15, false, "Ctrl+Tab"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Exit,
            label: "Close Tab",
            action: Some(Command::CloseTab),
            shortcut: Some(Shortcut::ctrl(17, true, "Ctrl+Shift+W"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Settings,
            label: "Settings…",
            action: Some(Command::Settings),
            shortcut: None,
        },
    ),
    Menu {
        about: None,
        label: "Edit",
        parent: None,
        mnemonic: b'e',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Paste,
            label: "Paste",
            action: Some(Command::Paste),
            shortcut: Some(Shortcut::ctrl(47, false, "Ctrl+V")),
        }],
    },
    Menu {
        about: None,
        label: "Tools",
        parent: None,
        mnemonic: b't',
        items: &[Item {
            icon: crate::app_menu::MenuIcon::Generic,
            label: "Clear Screen",
            action: Some(Command::Clear),
            shortcut: Some(Shortcut::ctrl(37, true, "Ctrl+Shift+K")),
        }],
    },
];

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("terminal", info)
}

fn control(operation: u64, handle: u64, argument: u64, rights: u64) -> Result<u64> {
    let descriptor = p::ConsoleDesc {
        size: 64,
        version: 1,
        operation,
        handle,
        argument,
        rights,
        reserved: [0; 2],
    };
    // SAFETY: initialized private descriptor. Callers keep any referenced
    // output buffer exclusively writable until the synchronous call returns.
    status(unsafe { p::console_session(&descriptor) })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Paste {
    Idle,
    Queued { route: u64, allow_once: bool },
    Fetching,
}

#[derive(Clone, Copy)]
struct Window {
    width: usize,
    height: usize,
    host: u64,
    focused: bool,
    closed: bool,
    output_ready: bool,
    frame_due: bool,
    clipboard_ready: bool,
    scroll: Scrollbar,
    menu: MenuBar,
    clear: bool,
    locks: u64,
    modifiers: u8,
    paste_chord: bool,
    paste: Paste,
    paste_interrupted: bool,
    action_error: Option<&'static str>,
    settings_requested: bool,
    request: Option<Command>,
    bar: tabs::Bar,
    active: usize,
    count: usize,
}

impl Window {
    fn command(&mut self, command: Command) {
        match command {
            Command::Settings => self.settings_requested = true,
            Command::Exit => self.closed = true,
            Command::Clear => self.clear = true,
            Command::Paste => self.request_paste(false),
            other => self.request = Some(other),
        }
    }

    fn request_paste(&mut self, allow_once: bool) {
        if self.menu.is_modal() || !self.focused || self.host == 0 || self.closed {
            return;
        }
        self.paste = Paste::Idle;
        self.paste_interrupted = false;
        match status(p::console_host_paste_route(self.host)) {
            Ok(route) => {
                self.paste = Paste::Queued { route, allow_once };
            }
            Err(_) => self.action_error = Some("Terminal input is unavailable."),
        }
    }

    fn interrupt_paste(&mut self, code: u64, value: u64) {
        if value != 0
            && !matches!(code, 29 | 42 | 54 | 56 | 97 | 100 | 125 | 126)
            && self.paste != Paste::Idle
        {
            self.paste = Paste::Idle;
            self.paste_interrupted = true;
        }
    }

    fn paste_result(&mut self, error: i64) {
        if matches!(error, -116 | -125) {
            return; // The target changed before paste completed.
        }
        self.action_error = Some(match error {
            -1 => "To allow command-like text once, press Ctrl+Alt+Shift+V.",
            -61 => "The clipboard is empty.",
            -95 => "The clipboard has no text.",
            -84 => "The clipboard contains invalid text.",
            -16 => "Terminal input is busy. Try pasting again.",
            _ => "Could not paste into Terminal.",
        });
    }

    fn track_paste_keys(&mut self, code: u64, value: u64) -> bool {
        let bit = match code {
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
        if bit != 0 {
            if value == 0 {
                self.modifiers &= !bit;
            } else {
                self.modifiers |= bit;
            }
        }
        if code != 47 {
            return false;
        }
        if self.paste_chord {
            if value == 0 {
                self.paste_chord = false;
            }
            return true;
        }
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        let alt = self.modifiers & 48 != 0;
        if value == 1 && shift && ctrl && self.modifiers & 192 == 0 {
            self.paste_chord = true;
            self.request_paste(alt);
            return true;
        }
        false
    }

    fn set_locks(&mut self, mask: u64) -> Result<()> {
        if self.host != 0 {
            status(p::console_host_set_locks(self.host, mask))?;
        }
        self.locks = mask;
        Ok(())
    }
}
impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, operation: u64, a: u64, b: u64) -> Result<()> {
        if operation == WINDOW_INVOKE_ACTION {
            self.bar.cancel();
            self.command(match a {
                1 => Command::NewWindow,
                2 => Command::NewTab,
                _ => return Err(-22),
            });
            return Ok(());
        }
        let primary =
            operation == WINDOW_BUTTON && b as u32 == u32::from(p::BTN_LEFT) && b >> 32 == 1;
        self.bar.observe(operation, a, b);
        if operation == WINDOW_KEY && self.track_paste_keys(a, b) {
            return Ok(());
        }
        let was_modal = self.menu.is_modal();
        let input = self
            .menu
            .event(MENUS, (self.width, self.height), operation, a, b);
        if !was_modal && self.menu.is_modal() {
            self.paste = Paste::Idle;
        }
        match input {
            Input::Action(command) => {
                self.bar.cancel();
                self.command(command);
                return Ok(());
            }
            Input::Consumed => {
                if primary {
                    self.bar.cancel();
                }
                return Ok(());
            }
            Input::Pass => {}
        }
        if let Some(action) = self.bar.event(
            (self.width, app_menu::BAR_HEIGHT),
            (self.active, self.count),
            self.menu.ctrl_only(),
            (operation, a, b),
        ) {
            self.command(match action {
                tabs::Action::New => Command::NewTab,
                tabs::Action::Select(i) => Command::Select(i),
                tabs::Action::Close(i) => Command::CloseAt(i),
                tabs::Action::Consumed => return Ok(()),
            });
            return Ok(());
        }
        let a = app_menu::document_position(operation, a);
        let a = app_menu::document_position(operation, a);
        self.scroll.event(
            operation,
            a,
            b,
            self.width,
            self.height.saturating_sub(BAR_HEIGHT),
        );
        match operation {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.width = a as usize;
                self.height = b as usize;
            }
            WINDOW_RESET if a <= 1 && b <= 3 => {
                if self.host != 0 {
                    control(p::CONSOLE_HOST_RESET_KEYS, self.host, 0, 0)?;
                }
                self.focused = a == 1;
                self.modifiers = 0;
                self.paste_chord = false;
                self.paste = Paste::Idle;
                if self.focused {
                    self.set_locks(b)?;
                }
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.set_locks(a)?,
            WINDOW_KEY if a < 768 && b <= 2 => {
                if self.focused && !self.closed && self.host != 0 {
                    if b == 1 {
                        self.scroll.top = self.scroll.end();
                    }
                    self.interrupt_paste(a, b);
                    control(
                        p::CONSOLE_HOST_KEY,
                        self.host,
                        p::console_key(a as u32, b as u32),
                        0,
                    )?;
                }
            }
            WINDOW_CLOSE if a == 0 && b == 0 => self.command(Command::Exit),
            OUTPUT_READY if a == 0 && b == 0 => self.output_ready = true,
            FRAME_DUE if a == 0 && b == 0 => self.frame_due = true,
            clipboard_client::COMPLETED if a == 0 && b == 0 => self.clipboard_ready = true,
            WINDOW_MOTION | WINDOW_BUTTON | WINDOW_WHEEL | WINDOW_CLICK_INTERVAL => {}
            _ => return Err(-5),
        }
        Ok(())
    }
}

use app_font::Cells as CellSize;
use storage as buffer;

struct Fonts {
    regular: Font,
    bold: Option<Font>,
    ui: Font,
    emoji: emoji_art::Art,
}

impl Fonts {
    fn load(startup: &p::Startup) -> Result<(Self, CellSize)> {
        let mut env = p::Environment::new();
        // SAFETY: native entry retains the validated startup record through join.
        unsafe { env.from_startup(startup) }?;
        let home = env.get(b"HOME")?.filter(|home| !home.is_empty());
        let settings = app_font::settings(b"terminal.jsonc", home, settings::FONT_KEYS);
        let path = |key| {
            settings
                .as_ref()
                .map_err(|&error| error)
                .and_then(|settings| app_font::path(settings.as_ref(), key))
        };
        let shared = app_font::Shared::load(home);
        let (regular, cell, shipped) = app_font::regular(
            app_font::resolve_regular(path("font"), shared.as_ref().map_err(|&error| error)),
            SIZE,
            b"terminal: invalid font setting, using JetBrains Mono NL\n",
        )?;
        let bold_path = match path("bold_font") {
            Ok(Some(bold)) => Some(bold),
            Ok(None) if shipped => Some(b"/usr/fonts/JetBrainsMonoNL-Bold.ttf".as_slice()),
            Ok(None) => None,
            Err(_) => {
                log(b"terminal: invalid bold font setting, using the regular face\n");
                None
            }
        };
        let bold = bold_path.and_then(|path| match app_font::open(path, SIZE) {
            Ok((face, geometry)) if geometry == cell => Some(face),
            _ => {
                log(b"terminal: bold font incompatible, using the regular face\n");
                None
            }
        });
        let ui = ui_font::open(home, 2 * 1024 * 1024, 256 * 1024)?;
        let emoji = emoji_art::Art::open();
        Ok((
            Self {
                regular,
                bold,
                ui,
                emoji,
            },
            cell,
        ))
    }

    fn face(&mut self, bold: bool) -> &mut Font {
        if bold {
            self.bold.as_mut().unwrap_or(&mut self.regular)
        } else {
            &mut self.regular
        }
    }
}

impl CellSize {
    fn grid(self, width: usize, height: usize) -> (usize, usize) {
        (
            (width.saturating_sub(2 * PAD + scrollbar::WIDTH) / self.width).max(1),
            (height.saturating_sub(BAR_HEIGHT + 2 * PAD) / self.height).max(1),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RenderedCell {
    cell: Cell,
    cursor: bool,
    valid: bool,
}

struct Frame {
    storage: Mapping,
    cells: Option<Mapping>,
    pending: Option<PixelRect>,
    committed: bool,
    scrollbar: Option<Scrollbar>,
    menu: MenuBar,
    width: usize,
    height: usize,
}

impl Frame {
    fn new(width: usize, height: usize, cell: CellSize) -> Result<Self> {
        let bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or(-75)?;
        let (columns, rows) = cell.grid(width, height);
        let cell_bytes = columns * rows * size_of::<RenderedCell>();
        Ok(Self {
            storage: Mapping::new(bytes)?,
            cells: Mapping::new(cell_bytes).ok(),
            pending: None,
            committed: false,
            scrollbar: None,
            menu: MenuBar::new(),
            width,
            height,
        })
    }

    fn draw(
        &mut self,
        client: &Client<Window>,
        fonts: &mut Fonts,
        grid: &Grid,
        cell: CellSize,
        view: &Window,
    ) -> Result<()> {
        let (focused, scroll) = (view.focused, view.scroll);
        let (width, height) = (self.width, self.height);
        // SAFETY: unique page-aligned zeroed mapping sized for all u32 pixels.
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(self.storage.ptr.as_ptr().cast::<u32>(), width * height)
        };
        let mut cache = self.cells.as_mut().map(|storage| {
            // SAFETY: unique mapping of the matching grid dimensions. Zero is
            // valid for all fields and starts each entry with valid=false.
            unsafe {
                core::slice::from_raw_parts_mut(
                    storage.ptr.as_ptr().cast::<RenderedCell>(),
                    grid.columns * grid.rows,
                )
            }
        });
        let menu_changed = !self.menu.same_view(&view.menu);
        if menu_changed {
            if let Some(cells) = cache.as_deref_mut() {
                cells.iter_mut().for_each(|entry| entry.valid = false);
            }
            pixels.fill(0);
            self.scrollbar = None;
        }
        let left = PAD.min(width.saturating_sub(cell.width));
        let bar = BAR_HEIGHT.min(height - 1);
        let top = bar + PAD.min(height.saturating_sub(bar + cell.height));
        for row in 0..grid.rows {
            for (column, &entry) in grid.display_line(row + scroll.top).iter().enumerate() {
                let cursor = focused
                    && scroll.top == grid.history_len()
                    && grid.cursor_visible
                    && row == grid.y
                    && column == grid.x.min(grid.columns - 1);
                let next = RenderedCell {
                    cell: entry,
                    cursor,
                    valid: true,
                };
                let mut previous = cache
                    .as_deref_mut()
                    .map(|cells| &mut cells[row * grid.columns + column]);
                if previous.as_deref() == Some(&next) {
                    continue;
                }
                if let Some(entry) = previous.as_deref_mut() {
                    entry.valid = false;
                }
                let x = left + column * cell.width;
                let y = top + row * cell.height;
                let clip_w = cell.width.min(width - x);
                let clip_h = cell.height.min(height - y);
                let rect = PixelRect {
                    x,
                    y,
                    width: clip_w,
                    height: clip_h,
                };
                self.pending = Some(self.pending.map_or(rect, |area| area.union(rect)));
                let scalar = entry.scalar;
                let braille = (0x2800..=0x28ff).contains(&(scalar as u32));
                let style = entry.style();
                let background = rgb(style.background);
                let foreground = rgb(style.foreground);
                for line in y..y + clip_h {
                    pixels[line * width + x..line * width + x + clip_w].fill(background);
                }
                if braille {
                    let dots_mask = scalar as u32 - 0x2800;
                    for (column, dots) in [[0, 1, 2, 6], [3, 4, 5, 7]].into_iter().enumerate() {
                        for (row, bit) in dots.into_iter().enumerate() {
                            if dots_mask & (1 << bit) == 0 {
                                continue;
                            }
                            let left = (column * cell.width / 2 + 1).min(clip_w);
                            let right = ((column + 1) * cell.width / 2).min(clip_w);
                            let top = (row * cell.height / 4 + 1).min(clip_h);
                            let bottom = ((row + 1) * cell.height / 4).min(clip_h);
                            for line in y + top..y + bottom {
                                pixels[line * width + x + left..line * width + x + right]
                                    .fill(foreground);
                            }
                        }
                    }
                }
                if scalar != '\0' && scalar != ' ' && !braille {
                    let mut surface =
                        Surface::new(&mut pixels[y * width + x..], clip_w, clip_h, width)
                            .expect("cell inside frame");
                    if !fonts
                        .emoji
                        .draw(entry.emoji, &mut surface, 0, 0, clip_w, clip_h)
                    {
                        let glyph = fonts.face(style.bold).glyph(SIZE, scalar)?;
                        surface.draw_glyph(0, cell.baseline as i64, &glyph, foreground);
                    }
                }
                if cursor {
                    let underline = y + clip_h.saturating_sub(2);
                    let color = if foreground == background {
                        background ^ 0x00ff_ffff
                    } else {
                        foreground
                    };
                    for line in underline..y + clip_h {
                        pixels[line * width + x..line * width + x + clip_w].fill(color);
                    }
                }
                if let Some(previous) = previous {
                    *previous = next;
                }
            }
        }

        if self.scrollbar != Some(scroll) {
            scroll.draw(&mut pixels[bar * width..], width, height - bar);
            self.scrollbar = Some(scroll);
            let rect = PixelRect {
                x: width.saturating_sub(scrollbar::WIDTH),
                y: bar,
                width: scrollbar::WIDTH.min(width),
                height: height - bar,
            };
            self.pending = Some(self.pending.map_or(rect, |area| area.union(rect)));
        }
        tabs::draw(
            pixels,
            (width, height),
            app_menu::BAR_HEIGHT,
            &mut fonts.ui,
            (view.active, view.count),
            |_| (b"Shell", false),
        )?;
        let overlay = view.menu.overlay(MENUS, width, height);
        view.menu
            .paint(MENUS, pixels, width, height, &mut fonts.ui)?;
        if menu_changed || self.pending.is_some_and(|rect| rect.y < overlay.height) {
            let old_overlay = self.menu.overlay(MENUS, width, height);
            let rect = overlay.union(old_overlay);
            self.pending = Some(self.pending.map_or(rect, |area| area.union(rect)));
        }
        if !self.committed || self.cells.is_none() {
            client.present(width, height, |i| pixels[i])?;
        } else if let Some(rect) = self.pending {
            if rect.width * rect.height * 3 >= width * height * 2 {
                client.present(width, height, |i| pixels[i])?;
            } else {
                match client.patch(rect, |i| {
                    pixels[(rect.y + i / rect.width) * width + rect.x + i % rect.width]
                }) {
                    Err(-22) => client.present(width, height, |i| pixels[i])?,
                    result => result?,
                }
            }
        }
        // On failure the pending region remains, including changes whose
        // local rasterization completed before the failed transaction.
        self.pending = None;
        self.committed = true;
        self.menu = view.menu;
        Ok(())
    }
}

struct Session {
    host: Handle,
    shell: Handle,
    directory: Handle,
    _controller: Handle,
}
impl Session {
    fn start(
        grid: &Grid,
        power: Option<&Handle>,
        startup: &p::Startup,
        origin: Option<u64>,
        initial: bool,
    ) -> Result<Self> {
        let geometry = p::console_geometry(grid.columns as u32, grid.rows as u32);
        let host = Handle(control(
            p::CONSOLE_HOST_CREATE,
            0,
            geometry,
            p::CONSOLE_FEATURE_ANSI,
        )?);
        let root = Handle(control(2, host.0, 0, 63)?);
        let path = b"/bin/shell";
        let mut args = buffer::Buffer::new();
        // SAFETY: the terminal owns its immutable startup array throughout.
        let run = initial && unsafe { argument(startup, 1) } == Some(b"--run");
        let count = if run { startup.argc } else { 1 };
        args.reserve(count as usize)?;
        for i in 0..count {
            let word = if i == 0 {
                b"shell".as_slice()
            } else {
                // SAFETY: i is within the kernel-provided argument array.
                unsafe { argument(startup, i) }.ok_or(-22)?
            };
            args.push(p::Arg {
                address: word.as_ptr() as u64,
                bytes: word.len() as u64,
            });
        }
        let mut environment = p::Environment::new();
        // SAFETY: run receives the kernel-owned immutable startup mapping.
        unsafe { environment.from_startup(startup) }?;
        // Older test and direct launchers may supply no environment.
        if environment.is_empty() {
            environment.set(b"PATH", b"/bin")?;
        }
        environment.set(b"GULTALL_TERMINAL_BRAILLE", b"1")?;
        let power_grant = p::Attachment {
            handle: power.map_or(0, |handle| handle.0),
            rights: p::SEND,
        };
        let directory = terminal_directory::channel(origin)?;
        let grants = [
            power_grant,
            p::Attachment {
                handle: directory.0,
                rights: terminal_directory::RIGHTS,
            },
        ];
        let grants = &grants[usize::from(power.is_none())..];
        let shell = environment.with_spawn_args(|environment| {
            let descriptor = p::SpawnConsoleDesc {
                base: p::SpawnEnvironmentDesc {
                    size: 128,
                    version: 3,
                    flags: 0,
                    path: path.as_ptr() as u64,
                    path_bytes: path.len() as u64,
                    arguments: args.as_ptr() as u64,
                    argument_count: count,
                    grants: grants.as_ptr() as u64,
                    grant_count: grants.len() as u64,
                    environment: environment.as_ptr() as u64,
                    environment_count: environment.len() as u64,
                },
                foreground: root.0,
                console_rights: 63,
                output_grant: u64::MAX,
                input_authority: 0,
                input_profile: 0,
            };
            // SAFETY: lease and all counted inputs remain live through publication.
            Handle::new(unsafe { p::process_spawn(&descriptor as *const _ as u64) })
        })?;
        let controller = Handle(control(6, shell.0, 0, 0)?);
        Ok(Self {
            host,
            shell,
            directory,
            _controller: controller,
        })
    }

    fn resize(&self, grid: &Grid) -> Result<()> {
        let geometry = p::console_geometry(grid.columns as u32, grid.rows as u32);
        control(p::CONSOLE_HOST_RESIZE, self.host.0, geometry, 0)?;
        Ok(())
    }

    fn finished(&self) -> Result<bool> {
        let mut output = p::WaitResult::default();
        let d = p::WaitDesc {
            size: 64,
            version: 1,
            flags: 1,
            handles: &self.shell.0 as *const _ as u64,
            count: 1,
            deadline_ns: p::monotonic_time(),
            result: &mut output as *mut _ as u64,
            reserved: 0,
        };
        // SAFETY: owned completion and resident, disjoint descriptor and output.
        match unsafe { p::process_wait(&d as *const _ as u64) } {
            0 => Ok(true),
            -110 => Ok(false),
            error => Err(error),
        }
    }

    fn drain(&self, grid: &mut Grid, parser: &mut Parser) -> Result<bool> {
        let mut changed = false;
        let mut bytes = [0; p::CONSOLE_HOST_OUTPUT_BYTES];
        // Limit each batch so a busy writer cannot starve close or configure.
        for _ in 0..16 {
            match control(
                p::CONSOLE_HOST_DRAIN,
                self.host.0,
                bytes.as_mut_ptr() as u64,
                0,
            ) {
                Err(-11) => break,
                Ok(0) => {
                    grid.clear();
                    changed = true;
                }
                Ok(p::CONSOLE_HOST_DRAIN_RESET) => {
                    changed |= grid.recover_foreground(parser);
                }
                Ok(len) if len <= bytes.len() as u64 => {
                    changed |= grid.feed(parser, &bytes[..len as usize]);
                }
                Ok(_) => return Err(-5),
                Err(error) => return Err(error),
            }
        }
        Ok(changed)
    }
}

struct OutputSignal {
    host: u64,
    reply: u64,
    pending: AtomicBool,
    acknowledged: Handle,
    stopping: AtomicBool,
}

fn wake_semaphore() -> Result<Handle> {
    let d = p::SemaphoreDesc {
        size: 40,
        version: 1,
        flags: 0,
        initial: 0,
        maximum: 1,
    };
    // SAFETY: the initialized descriptor is resident through the call.
    Handle::new(unsafe { p::semaphore_create(&d as *const _ as u64) })
}

fn post_event(reply: u64, operation: u64, stopping: &AtomicBool) -> Result<bool> {
    let event = header(operation, 0, 0);
    while !stopping.load(Ordering::Acquire) {
        match send(reply, &event, None) {
            Err(-11) => sleep(1_000_000)?,
            result => return result.map(|()| true),
        }
    }
    Ok(false)
}

impl OutputSignal {
    fn new(host: &Handle, reply: u64) -> Result<Self> {
        Ok(Self {
            host: host.0,
            reply,
            pending: AtomicBool::new(false),
            acknowledged: wake_semaphore()?,
            stopping: AtomicBool::new(false),
        })
    }

    fn drained(&self) -> Result<()> {
        // SAFETY: the signal owns this semaphore. Only the render thread releases it.
        status(unsafe { p::semaphore_release(self.acknowledged.0) }).map(|_| ())
    }

    fn notify(&self) -> Result<()> {
        while !self.stopping.load(Ordering::Acquire) {
            control(p::CONSOLE_HOST_WAIT_OUTPUT, self.host, 0, 0)?;
            self.pending.store(true, Ordering::Release);
            if !post_event(self.reply, OUTPUT_READY, &self.stopping)? {
                return Ok(());
            }
            // SAFETY: render and shutdown retain this semaphore until we join.
            status(unsafe { p::semaphore_acquire(self.acknowledged.0) })?;
        }
        Ok(())
    }
}

entry!(output_entry, output_worker);
extern "C" fn output_worker(argument: u64) -> ! {
    // SAFETY: the signal is read-only apart from its atomic and remains borrowed
    // at this address until the rendering thread joins this worker.
    let signal = unsafe { &*(argument as *const OutputSignal) };
    if signal.notify().is_err() && !signal.stopping.load(Ordering::Acquire) {
        shutdown(signal.reply);
    }
    thread_exit()
}

struct OutputWorker {
    // The worker reads a stable, separately mapped signal. Never resize
    // this single-element allocation while the thread is running.
    signal: buffer::Buffer<OutputSignal>,
    thread: Handle,
}
impl OutputWorker {
    fn start(host: &Handle, reply: u64) -> Result<Self> {
        let mut signal = buffer::Buffer::new();
        signal.reserve(1)?;
        signal.push(OutputSignal::new(host, reply)?);
        let thread = thread(output_entry, signal.as_ptr() as u64)?;
        Ok(Self { signal, thread })
    }
    fn acknowledge(&self) -> Result<()> {
        if self.signal[0].pending.swap(false, Ordering::AcqRel) {
            self.signal[0].drained()?;
        }
        Ok(())
    }
}
impl Drop for OutputWorker {
    fn drop(&mut self) {
        self.signal[0].stopping.store(true, Ordering::Release);
        // The worker may be parked in either the kernel's output wait or
        // the acknowledgment wait. Keep both handles valid until it exits.
        let _ = control(9, self.signal[0].host, 0, 0);
        let _ = self.signal[0].drained();
        let _ = join(&self.thread);
    }
}

/// A one-shot presentation deadline on the event queue. The main loop owns
/// admission and arms again only after consuming the previous frame event.
struct FrameSignal {
    reply: u64,
    requested: Handle,
    deadline: AtomicU64,
    stopping: AtomicBool,
}

impl FrameSignal {
    fn new(reply: u64) -> Result<Self> {
        Ok(Self {
            reply,
            requested: wake_semaphore()?,
            deadline: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
        })
    }

    fn request(&self, deadline: u64) -> Result<()> {
        self.deadline.store(deadline, Ordering::Release);
        self.wake()
    }

    fn wake(&self) -> Result<()> {
        // SAFETY: this signal retains the wake semaphore through the call.
        status(unsafe { p::semaphore_release(self.requested.0) }).map(|_| ())
    }

    fn notify(&self) -> Result<()> {
        loop {
            // SAFETY: the worker borrows the signal until it exits and joins.
            status(unsafe { p::semaphore_acquire(self.requested.0) })?;
            if self.stopping.load(Ordering::Acquire) {
                return Ok(());
            }
            sleep_until(self.deadline.load(Ordering::Acquire))?;
            if !post_event(self.reply, FRAME_DUE, &self.stopping)? {
                return Ok(());
            }
        }
    }
}

entry!(frame_entry, frame_worker);
extern "C" fn frame_worker(argument: u64) -> ! {
    // SAFETY: the rendering thread keeps the borrowed signal stable through join.
    let signal = unsafe { &*(argument as *const FrameSignal) };
    if signal.notify().is_err() && !signal.stopping.load(Ordering::Acquire) {
        shutdown(signal.reply);
    }
    thread_exit()
}

struct FrameWorker<'a> {
    signal: &'a FrameSignal,
    thread: Handle,
}

impl<'a> FrameWorker<'a> {
    fn start(signal: &'a FrameSignal) -> Result<Self> {
        let thread = thread(frame_entry, signal as *const _ as u64)?;
        Ok(Self { signal, thread })
    }
}

impl Drop for FrameWorker<'_> {
    fn drop(&mut self) {
        self.signal.stopping.store(true, Ordering::Release);
        // A pending timer sleeps at most one frame period. The semaphore
        // wakes an idle worker and remains valid until it exits.
        let _ = self.signal.wake();
        let _ = join(&self.thread);
    }
}

fn directory_argument(startup: &p::Startup) -> Result<Option<&[u8]>> {
    // SAFETY: run and native entry keep the validated strings resident.
    let first = unsafe { argument(startup, 1) };
    match (startup.argc, first) {
        (4.., Some(b"--run")) => Ok(None),
        (1, None) | (2, Some(b"--")) => Ok(None),
        (2, Some(path)) if !path.starts_with(b"-") => Ok(Some(path)),
        // SAFETY: the validated startup record owns the arguments.
        (3, Some(b"--")) => Ok(unsafe { argument(startup, 2) }),
        _ => Err(-22),
    }
}

struct Tab {
    // Join the notification worker before closing its console.
    output: OutputWorker,
    session: Session,
    grid: Grid,
    parser: Parser,
    scroll: Scrollbar,
}
impl Tab {
    fn open(
        grid: Grid,
        power: Option<&Handle>,
        startup: &p::Startup,
        reply: u64,
        origin: Option<u64>,
        initial: bool,
    ) -> Result<Self> {
        let session = Session::start(&grid, power, startup, origin, initial)?;
        let output = OutputWorker::start(&session.host, reply)?;
        Ok(Self {
            output,
            session,
            grid,
            parser: Parser::default(),
            scroll: Scrollbar::default(),
        })
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    if let Some(path) = directory_argument(startup)? {
        let desc = p::FsPathDesc {
            size: size_of::<p::FsPathDesc>() as u64,
            version: 1,
            flags: 0,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
        };
        // SAFETY: the startup path and private descriptor persist through the call.
        let result = unsafe { p::fs_chdir(&desc as *const _ as u64) };
        if result < 0 {
            log(b"terminal: cannot enter the requested directory\n");
            return Err(result);
        }
    }
    let directory = application_directory(startup)?;
    let power = (startup.grant_count == 2)
        .then(|| grant(startup, 1, p::ENDPOINT, p::SEND))
        .transpose()?;
    let watchdog = Watchdog::start()?;
    let mut environment = p::Environment::new();
    // SAFETY: the native startup record remains live through the worker join.
    unsafe { environment.from_startup(startup) }?;
    let home = environment.get(b"HOME")?.filter(|home| !home.is_empty());
    let (mut fonts, cell) = Fonts::load(startup)?;
    let client = Client::connect_with_locks(
        directory.0,
        Window {
            width: WIDTH,
            height: HEIGHT,
            host: 0,
            focused: false,
            closed: false,
            output_ready: false,
            frame_due: false,
            clipboard_ready: false,
            scroll: Scrollbar::default(),
            menu: MenuBar::new(),
            clear: false,
            locks: 0,
            modifiers: 0,
            paste_chord: false,
            paste: Paste::Idle,
            paste_interrupted: false,
            action_error: None,
            settings_requested: false,
            request: None,
            bar: tabs::Bar::default(),
            active: 0,
            count: 1,
        },
    )?;
    client.open_with_icon(b"Terminal", include_bytes!("../config/icons/terminal.png"))?;
    client.set_task_actions(&[(1, "New Terminal"), (2, "New Tab")])?;
    let (mut width, mut height) = (WIDTH, HEIGHT);
    let (mut frame, grid) = loop {
        let mut frame = Frame::new(width, height, cell)?;
        let (columns, rows) = cell.grid(width, height);
        let grid = Grid::new(columns, rows)?;
        let view = *client.state.borrow();
        match frame.draw(&client, &mut fonts, &grid, cell, &view) {
            Ok(()) => break (frame, grid),
            Err(-22 | -12) if width > 1 || height > 1 => {
                width = width.div_ceil(2);
                height = height.div_ceil(2);
                let mut window = *client.state.borrow();
                window.width = width;
                window.height = height;
                *client.state.borrow_mut() = window;
            }
            Err(error) => return Err(error),
        }
    };
    let mut sessions = buffer::Buffer::new();
    sessions.reserve(1)?;
    sessions.push(Tab::open(
        grid,
        power.as_ref(),
        startup,
        client.event_sender(),
        None,
        true,
    )?);
    let frame_signal = FrameSignal::new(client.event_sender())?;
    let _frame_timer = FrameWorker::start(&frame_signal)?;
    let mut window = *client.state.borrow();
    window.host = sessions[0].session.host.0;
    window.set_locks(window.locks)?;
    *client.state.borrow_mut() = window;

    let mut next_keepalive = 0;
    let mut next_frame = 0;
    let mut frame_requested = false;
    let mut dirty = true;
    let mut focused = false;
    let mut menu_published = false;
    let mut fetch: Option<(clipboard_client::Job, u64)> = None;
    let mut published_interruption = false;
    let mut delivery: Option<clipboard_client::Job> = None;
    let mut alert = None::<ui_dialogs::modal::Alert>;
    let mut settings = None::<settings::Dialog>;
    loop {
        watchdog.check()?;
        if let Some(dialog) = &mut settings {
            match dialog.step(&client, &mut fonts.ui, p::monotonic_time(), home) {
                Ok(true) => {}
                Ok(false) => settings = None,
                Err(_) => {
                    settings = None;
                    client.state.borrow_mut().action_error =
                        Some("Terminal Settings became unavailable.");
                }
            }
        }
        let mut window = *client.state.borrow();
        if window.closed {
            return Ok(());
        }
        let menu_open = window.menu.is_open();
        if menu_open != menu_published {
            client.set_menu_state(menu_open)?;
            menu_published = menu_open;
            continue;
        }
        if let Some(child) = &mut alert
            && !matches!(child.step(&mut fonts.ui, p::monotonic_time()), Ok(true))
        {
            alert = None;
        }
        if alert.is_none()
            && let Some(detail) = window.action_error.take()
        {
            client.state.borrow_mut().action_error = None;
            match ui_dialogs::modal::Alert::open(&client, &mut fonts.ui, "Terminal", detail) {
                Ok(child) => alert = Some(child),
                Err(_) => log(b"terminal: could not open action error dialog\n"),
            }
            continue;
        }
        if window.settings_requested {
            client.state.borrow_mut().settings_requested = false;
            if settings.is_none() {
                match settings::Dialog::open(&client, home) {
                    Ok(dialog) => settings = Some(dialog),
                    Err(_) => {
                        client.state.borrow_mut().action_error =
                            Some("Could not open Terminal Settings.");
                    }
                }
            }
            continue;
        }
        if let Some(command) = window.request.take() {
            let old = window.active;
            sessions[old].scroll = window.scroll;
            let result = (|| -> Result<()> {
                match command {
                    Command::NewWindow => {
                        let arg = p::Arg {
                            address: b"terminal".as_ptr() as u64,
                            bytes: 8,
                        };
                        return spawn_application(
                            b"/bin/terminal",
                            &[arg],
                            &[p::Attachment {
                                handle: directory.0,
                                rights: p::LOOKUP,
                            }],
                            &environment,
                        );
                    }
                    Command::NewTab => {
                        sessions.reserve_additional(1)?;
                        let origin = settings::inherit(home)
                            .unwrap_or(false)
                            .then_some(sessions[old].session.directory.0);
                        let (cols, rows) = cell.grid(window.width, window.height);
                        let tab = Tab::open(
                            Grid::new(cols, rows)?,
                            power.as_ref(),
                            startup,
                            client.event_sender(),
                            origin,
                            false,
                        )?;
                        window.active = sessions.len();
                        sessions.push(tab);
                    }
                    Command::NextTab => window.active = (old + 1) % sessions.len(),
                    Command::Select(index) if index < sessions.len() => window.active = index,
                    Command::CloseAt(i) if i >= sessions.len() => return Ok(()),
                    Command::CloseAt(i) if i != old => {
                        sessions[i..].rotate_left(1);
                        drop(sessions.pop());
                        window.active -= usize::from(i < old);
                        window.count = sessions.len();
                        frame.committed = false;
                        dirty = true;
                        return Ok(());
                    }
                    Command::CloseTab | Command::CloseAt(_) => {
                        if sessions.len() == 1 {
                            window.closed = true;
                            return Ok(());
                        }
                        sessions[old..].rotate_left(1);
                        drop(sessions.pop());
                        window.active = old.min(sessions.len() - 1);
                    }
                    _ => return Ok(()),
                }
                window.count = sessions.len();
                window.host = sessions[window.active].session.host.0;
                window.scroll = sessions[window.active].scroll;
                window.paste = Paste::Idle;
                window.paste_interrupted = false;
                window.clear = false;
                control(p::CONSOLE_HOST_RESET_KEYS, window.host, 0, 0)?;
                window.set_locks(window.locks)?;
                frame.committed = false;
                dirty = true;
                Ok(())
            })();
            if result.is_err() {
                window.action_error = Some(match command {
                    Command::NewTab => "Could not start a new Terminal tab.",
                    Command::NewWindow => "Could not open a new Terminal window.",
                    _ => "Could not switch Terminal sessions.",
                });
            }
            *client.state.borrow_mut() = window;
            continue;
        }
        if window.output_ready {
            for (index, tab) in sessions.iter_mut().enumerate() {
                if index == window.active || !tab.output.signal[0].pending.load(Ordering::Acquire) {
                    continue;
                }
                let following = tab.scroll.top == tab.scroll.end();
                let evicted = tab.grid.evicted;
                tab.session.drain(&mut tab.grid, &mut tab.parser)?;
                tab.scroll
                    .set_extent(tab.grid.history_len() + tab.grid.rows, tab.grid.rows);
                tab.scroll.top = if following {
                    tab.scroll.end()
                } else {
                    tab.scroll
                        .top
                        .saturating_sub(tab.grid.evicted.saturating_sub(evicted))
                };
                tab.output.acknowledge()?;
            }
        }
        let Tab {
            session,
            grid,
            parser,
            output,
            ..
        } = &mut sessions[window.active];
        if window.frame_due {
            frame_requested = false;
            window.frame_due = false;
        }
        window.clipboard_ready = false;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        if delivery.as_ref().is_some_and(|job| job.ready())
            && let Err(error) = delivery.take().unwrap().finish()
        {
            window.paste_result(error);
        }
        // Keep ownership of a canceled worker until it completes. Joining it
        // here while it is still running would stall subsequent window input.
        if window.paste != Paste::Fetching
            && let Some((job, _)) = &fetch
        {
            job.cancel();
            if job.ready() {
                drop(fetch.take());
            }
        }
        if fetch.is_none()
            && let Paste::Queued { route, allow_once } = window.paste
        {
            let action = clipboard_client::Action::TerminalFetch { allow_once };
            let managed = client.updates.as_ref().ok_or(-5)?.0;
            window.paste = Paste::Idle;
            match clipboard_client::Job::start(managed, client.event_sender(), action) {
                Ok(job) => {
                    fetch = Some((job, route));
                    window.paste = Paste::Fetching;
                }
                Err(error) => window.paste_result(error),
            }
        }
        if window.paste == Paste::Fetching && fetch.as_ref().is_some_and(|(job, _)| job.ready()) {
            let (job, route) = fetch.take().unwrap();
            window.paste = Paste::Idle;
            let start = (|| -> Result<()> {
                let clipboard_client::Response::TerminalText(text, allow) = job.finish()? else {
                    return Err(-74);
                };
                if text.is_empty() {
                    return Ok(());
                }
                if delivery.is_some() {
                    return Err(-16);
                }
                let host = session.host.0;
                let transfer = status(p::console_host_paste_begin(
                    host,
                    route,
                    text.len() as u64,
                    allow,
                ))?;
                let action = clipboard_client::Action::Deliver {
                    host,
                    transfer,
                    text,
                };
                delivery = Some(
                    clipboard_client::Job::start(0, client.event_sender(), action).inspect_err(
                        |_| {
                            let _ = p::console_host_paste_abort(host, transfer);
                        },
                    )?,
                );
                window.scroll.top = window.scroll.end();
                Ok(())
            })();
            if let Err(error) = start {
                window.paste_result(error);
            }
        }
        if published_interruption != window.paste_interrupted {
            *client.state.borrow_mut() = window;
            let title: &[u8] = if window.paste_interrupted {
                b"Terminal: paste canceled"
            } else {
                b"Terminal"
            };
            client.set_title(title)?;
            published_interruption = window.paste_interrupted;
            continue;
        }
        if window.action_error.is_some() && alert.is_none() {
            *client.state.borrow_mut() = window;
            continue;
        }
        let following = window.clear || window.scroll.top == window.scroll.end();
        let mut evicted = grid.evicted;
        if (frame.width, frame.height) != (window.width, window.height)
            || (grid.columns, grid.rows) != cell.grid(frame.width, frame.height)
        {
            let (columns, rows) = cell.grid(window.width, window.height);
            let resized = (|| -> Result<_> {
                let frame = Frame::new(window.width, window.height, cell)?;
                let grid = grid.reflow(columns, rows)?;
                Ok((frame, grid))
            })();
            match resized {
                Ok((new_frame, new_grid)) => {
                    session.resize(&new_grid)?;
                    (frame, *grid) = (new_frame, new_grid);
                    evicted = grid.evicted;
                    dirty = true;
                }
                Err(-12) => {} // Keep the funded grid and retry on the next wake.
                Err(error) => return Err(error),
            }
        }
        dirty |= session.drain(grid, parser)?;
        if core::mem::take(&mut window.clear) {
            grid.clear_display();
            dirty = true;
        }
        window
            .scroll
            .set_extent(grid.history_len() + grid.rows, grid.rows);
        window.scroll.top = if following {
            window.scroll.end()
        } else {
            window
                .scroll
                .top
                .saturating_sub(grid.evicted.saturating_sub(evicted))
        };
        *client.state.borrow_mut() = window;
        if window.output_ready {
            let mut current = *client.state.borrow();
            current.output_ready = false;
            *client.state.borrow_mut() = current;
            output.acknowledge()?;
        }
        if session.finished()? {
            client.state.borrow_mut().request = Some(Command::CloseTab);
            continue;
        }
        if dirty
            || focused != window.focused
            || frame.scrollbar != Some(window.scroll)
            || !frame.menu.same_view(&window.menu)
        {
            if p::monotonic_time() >= next_frame {
                match frame.draw(&client, &mut fonts, grid, cell, &window) {
                    Ok(()) => {
                        dirty = false;
                        focused = window.focused;
                    }
                    Err(-12) => dirty = true,
                    Err(-22)
                        if (window.width, window.height)
                            != (client.state.borrow().width, client.state.borrow().height) => {}
                    Err(error) => return Err(error),
                }
                // A slow upload must still leave a full interval to drain
                // and merge subsequent output before presenting again.
                next_frame = p::monotonic_time().saturating_add(FRAME_PERIOD);
            } else if !frame_requested {
                frame_signal.request(next_frame)?;
                frame_requested = true;
            }
        }
        // Reply handling can already have consumed a render wake or a
        // geometry/focus event from the shared queue.
        if (settings.is_some() || alert.is_some()) && !frame_requested {
            frame_signal.request(p::monotonic_time().saturating_add(2 * FRAME_PERIOD))?;
            frame_requested = true;
        }
        let current = *client.state.borrow();
        if !current.closed
            && !current.clear
            && !current.output_ready
            && !current.frame_due
            && !current.clipboard_ready
            && current.request.is_none()
            && !current.settings_requested
            && current.paste == window.paste
            && current.paste_interrupted == window.paste_interrupted
            && current.scroll == window.scroll
            && current.menu.same_view(&window.menu)
            && (current.width, current.height, current.focused)
                == (window.width, window.height, window.focused)
        {
            client.wait_event()?;
        }
    }
}

entry!(terminal_entry, terminal_main);
extern "C" fn terminal_main(startup: u64) -> ! {
    // SAFETY: native entry validates startup; the original continuation retains
    // the read-only mapping throughout the join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    thread_exit_status(result);
}

fn thread_exit_status(result: Result<()>) -> ! {
    // SAFETY: all local resources have been dropped by the worker.
    unsafe { p::thread_exit(u64::from(!matches!(result, Ok(()) | Err(-125)))) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if directory_argument(startup).is_err() || startup.grant_count > 2 {
        return 2;
    }
    match thread_with_stack(terminal_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the local completion handle is pinned until the join returns.
        Ok(handle) => unsafe { p::thread_join(handle.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_window() -> Window {
        Window {
            width: WIDTH,
            height: HEIGHT,
            host: 0,
            focused: true,
            closed: false,
            output_ready: false,
            frame_due: false,
            clipboard_ready: false,
            scroll: Scrollbar::default(),
            menu: MenuBar::new(),
            clear: false,
            locks: 0,
            modifiers: 0,
            paste_chord: false,
            paste: Paste::Idle,
            paste_interrupted: false,
            action_error: None,
            settings_requested: false,
            request: None,
            bar: tabs::Bar::default(),
            active: 0,
            count: 1,
        }
    }

    #[test]
    fn clipboard_completion_does_not_release_frame_admission() {
        let mut window = test_window();
        assert_eq!(window.event(clipboard_client::COMPLETED, 0, 0), Ok(()));
        assert!(window.clipboard_ready);
        assert!(!window.frame_due);

        assert_eq!(window.event(FRAME_DUE, 0, 0), Ok(()));
        assert!(window.frame_due);
    }

    #[test]
    fn shell_keys_interrupt_queued_and_fetching_pastes() {
        for paste in [
            Paste::Queued {
                route: 9,
                allow_once: true,
            },
            Paste::Fetching,
        ] {
            let mut window = test_window();
            window.paste = paste;
            window.interrupt_paste(47, 0); // Release V.
            window.interrupt_paste(42, 0); // Release Shift.
            window.interrupt_paste(29, 1); // Press Ctrl.
            assert!(window.paste == paste);
            assert!(!window.paste_interrupted);

            window.interrupt_paste(46, 1); // Ctrl+C.
            assert!(window.paste == Paste::Idle);
            assert!(window.paste_interrupted);
        }
    }

    #[test]
    fn reset_retires_a_fetch_without_reporting_a_key_interruption() {
        let mut window = test_window();
        window.paste = Paste::Fetching;
        window.event(WINDOW_RESET, 0, 0).unwrap();
        assert!(window.paste == Paste::Idle);
        window.interrupt_paste(28, 1);
        assert!(!window.paste_interrupted);
    }

    #[test]
    fn about_cancels_pending_paste_and_consumes_both_paste_chords() {
        let mut window = test_window();
        window.paste = Paste::Queued {
            route: 9,
            allow_once: true,
        };
        for (code, value) in [(56, 1), (30, 1), (30, 0), (56, 0), (28, 1), (28, 0)] {
            window.event(WINDOW_KEY, code, value).unwrap();
        }
        assert!(window.menu.is_modal());
        assert!(window.paste == Paste::Idle);
        assert!(!window.paste_interrupted);
        // A nonzero host exposes any accidental attempt to request a route.
        window.host = u64::MAX;
        for alt in [false, true] {
            window.track_paste_keys(29, 1);
            window.track_paste_keys(42, 1);
            if alt {
                window.track_paste_keys(56, 1);
            }
            assert!(window.track_paste_keys(47, 1));
            assert!(window.track_paste_keys(47, 2));
            assert!(window.track_paste_keys(47, 0));
            window.track_paste_keys(29, 0);
            window.track_paste_keys(42, 0);
            window.track_paste_keys(56, 0);
            assert_eq!(window.modifiers, 0);
            assert!(!window.paste_chord);
            assert!(window.paste == Paste::Idle);
            assert!(!window.paste_interrupted);
        }
        window.event(WINDOW_KEY, 1, 1).unwrap();
        assert!(!window.menu.is_modal());
    }

    #[test]
    fn only_paired_nearby_empty_strip_presses_open_tabs() {
        let mut gesture = tabs::NewTabGesture::default();
        let mut press = |x, y, t| gesture.press(400, 2, (x, y), t, 100);
        assert!(!press(300, 10, 0));
        assert!(!press(300, 10, 101));
        assert!(!press(320, 10, 102));
        assert!(press(321, 11, 202));
        assert!(!press(321, 11, 203));
        assert!(!press(271, 10, 204));
        assert!(!press(321, 11, 205));
        assert!(!press(321, tabs::HEIGHT, 206));
        assert!(!press(400, 11, 207));
        assert!(!press(321, 11, 208));
    }
}
