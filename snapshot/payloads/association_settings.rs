//! Manage the signed-in user's file association defaults and legacy exceptions.
#![no_std]

mod associations;
#[path = "lib/buffer.rs"]
mod buffer;
#[path = "association_editor.rs"]
mod editor;
mod path_field;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[allow(dead_code)] // This client displays catalog entries without launching them.
mod launcher_descriptor;
mod scrollbar;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use associations::{ASK, App, Key, Preference, Registry};
use buffer::Buffer;
use core::fmt::{self, Write};
use desktop::*;
use editor::Editor;
use gultall_syscall as p;
use scrollbar::Scrollbar;
use ui_dialogs::{
    dialog_paint::{BLUE, ERROR, FACE, INK, INSET, Input, MUTED, Paint, contains, point, rect},
    modal::{self, Dialog},
};

const TITLE: &[u8] = b"File Associations";
const ICON: &[u8] = include_bytes!("../config/icons/file-associations.png");
const SIZE: (usize, usize) = (650, 412);
const ROW: usize = 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Control {
    Types,
    Apps,
    Set,
    Reset,
    Close,
    Add,
    Edit,
    SaveType,
    RemoveType,
}

const ORDER: [Control; 7] = [
    Control::Types,
    Control::Apps,
    Control::Add,
    Control::Edit,
    Control::Set,
    Control::Reset,
    Control::Close,
];

struct Layout {
    lists: [PixelRect; 2],
    buttons: [(Control, PixelRect); 5],
    footer: usize,
}

impl Layout {
    fn new((w, h): (usize, usize)) -> Self {
        let middle = w * 2 / 5;
        let top = 32;
        let footer = h.saturating_sub(81);
        let list_height = footer.saturating_sub(top + 8);
        let button_y = h.saturating_sub(38);
        let button_width = (w.saturating_sub(42) / 3).min(124);
        let end = w.saturating_sub(12);
        let types_width = end.saturating_sub(3 * button_width + 42) / 2;
        Self {
            lists: [
                rect(12, top, middle.saturating_sub(18), list_height),
                rect(middle + 6, top, w.saturating_sub(middle + 18), list_height),
            ],
            buttons: [
                (Control::Add, rect(12, button_y, types_width, 27)),
                (
                    Control::Edit,
                    rect(18 + types_width, button_y, types_width, 27),
                ),
                (
                    Control::Set,
                    rect(
                        end.saturating_sub(3 * button_width + 12),
                        button_y,
                        button_width,
                        27,
                    ),
                ),
                (
                    Control::Reset,
                    rect(
                        end.saturating_sub(2 * button_width + 6),
                        button_y,
                        button_width,
                        27,
                    ),
                ),
                (
                    Control::Close,
                    rect(end.saturating_sub(button_width), button_y, button_width, 27),
                ),
            ],
            footer,
        }
    }

    fn page(&self) -> usize {
        self.lists[0].height / ROW
    }
}

struct Settings<'a> {
    home: &'a [u8],
    apps: Buffer<App>,
    registry: Registry,
    editor: Option<Editor>,
    exceptions: Buffer<Buffer<u8>>,
    current: Preference,
    selected: usize,
    app: Option<usize>,
    focus: Control,
    pressed: Option<Control>,
    scroll: [Scrollbar; 2],
    shift: u8,
    dimensions: (usize, usize),
    error: Option<&'static str>,
}

impl<'a> Settings<'a> {
    fn new(home: &'a [u8]) -> Result<Self> {
        let mut state = Self {
            home,
            apps: associations::discover()?,
            registry: Registry::load(Some(home))?,
            editor: None,
            exceptions: associations::exceptions(home)?,
            current: Preference::Missing,
            selected: 0,
            app: None,
            focus: Control::Types,
            pressed: None,
            scroll: [Scrollbar::default(); 2],
            shift: 0,
            dimensions: SIZE,
            error: None,
        };
        state.select(0, &Layout::new(SIZE))?;
        if state.registry.invalid_profile {
            state.error = Some(
                "Could not read your file-associations.jsonc profile. Correct the file, then reopen File Associations.",
            );
        }
        Ok(state)
    }

    fn key_for(&self, row: usize) -> Option<Key<'_>> {
        if let Some(kind) = self.registry.types.get(row) {
            Some(Key::Type(&kind.mime))
        } else {
            self.exceptions
                .get(row - self.registry.types.len())
                .map(|ext| Key::Extension(ext))
        }
    }

    fn length(&self, list: usize) -> usize {
        if list == 0 {
            self.registry.types.len() + self.exceptions.len()
        } else {
            self.apps.len() + 1
        }
    }

    fn resize(&mut self, layout: &Layout) {
        for index in 0..2 {
            self.scroll[index].set_extent(self.length(index), layout.page());
        }
    }

    fn reveal(&mut self, list: usize, row: usize, layout: &Layout) {
        let scroll = &mut self.scroll[list];
        let page = layout.page().max(1);
        scroll.top = scroll
            .top
            .clamp((row + 1).saturating_sub(page), row)
            .min(scroll.end());
    }

    fn select(&mut self, row: usize, layout: &Layout) -> Result<()> {
        let key = self.key_for(row);
        let (preference, app) = if let Some(key) = key {
            let preference = associations::preference(&self.registry, Some(self.home), key)?;
            let active = associations::resolve(&self.registry, &self.apps, key, &preference);
            (preference, Some(active.unwrap_or(self.apps.len())))
        } else {
            (Preference::Missing, None)
        };
        match preference {
            Preference::Unreadable
                if row == self.selected && matches!(self.current, Preference::Unreadable) => {}
            Preference::Unreadable => {
                self.error = Some("Could not read the saved default. Select Reset to remove it.");
            }
            _ => self.error = None,
        }
        self.selected = row;
        self.current = preference;
        self.app = app;
        self.resize(layout);
        self.reveal(0, row, layout);
        if let Some(app) = app {
            self.reveal(1, app, layout);
        }
        Ok(())
    }

    fn enabled(&self, control: Control) -> bool {
        let key = self.key_for(self.selected);
        match control {
            Control::Set => {
                key.is_some()
                    && self.app.is_some()
                    && !matches!(self.current, Preference::InvalidProfile)
            }
            Control::Reset => match key {
                Some(Key::Extension(_)) => true,
                Some(Key::Type(_)) => !matches!(
                    self.current,
                    Preference::Missing | Preference::InvalidProfile
                ),
                None => false,
            },
            Control::Add => !self.registry.invalid_profile,
            Control::Edit => !self.registry.invalid_profile && matches!(key, Some(Key::Type(_))),
            _ => true,
        }
    }

    fn reload(&mut self, mime: Option<&[u8]>) -> Result<()> {
        let registry = Registry::load(Some(self.home))?;
        let exceptions = associations::exceptions(self.home)?;
        let row = mime
            .and_then(|mime| {
                registry
                    .types
                    .iter()
                    .position(|kind| kind.mime.as_ref() == mime)
            })
            .unwrap_or(0);
        self.registry = registry;
        self.exceptions = exceptions;
        self.select(row, &Layout::new(self.dimensions))
    }

    fn apply(&mut self, control: Control) -> Result<bool> {
        let key = self.key_for(self.selected);
        let layout = Layout::new(self.dimensions);
        match control {
            Control::Add if self.enabled(control) => {
                self.editor = Some(Editor::new(None, &self.registry)?);
            }
            Control::Edit if self.enabled(control) => {
                let kind = self.registry.types.get(self.selected).ok_or(-22)?;
                self.editor = Some(Editor::new(Some(kind), &self.registry)?);
            }
            Control::SaveType | Control::RemoveType => {
                let editor = self.editor.as_mut().ok_or(-22)?;
                let mime = editor.publish(self.home, control == Control::RemoveType)?;
                self.reload(Some(&mime))?;
                self.editor = None;
            }
            Control::Set if self.enabled(control) => {
                let key = key.ok_or(-22)?;
                let chosen = self.app.ok_or(-22)?;
                let id = self.apps.get(chosen).map_or(ASK, |app| app.id.as_ref());
                associations::set(self.home, key, id)?;
                if let Key::Type(mime) = key {
                    let mime = crate::launcher_descriptor::bytes(&[mime])?;
                    self.reload(Some(&mime))?;
                } else {
                    self.select(self.selected, &layout)?;
                }
            }
            Control::Reset if self.enabled(control) => {
                let key = key.ok_or(-22)?;
                associations::reset(self.home, key)?;
                if let Key::Extension(ext) = key {
                    let mime = self
                        .registry
                        .classify(ext)
                        .map(|kind| crate::launcher_descriptor::bytes(&[&kind.mime]))
                        .transpose()?;
                    self.reload(mime.as_deref())?;
                } else if let Key::Type(mime) = key {
                    let mime = crate::launcher_descriptor::bytes(&[mime])?;
                    self.reload(Some(&mime))?;
                }
            }
            Control::Close => return Ok(true),
            _ => {}
        }
        Ok(false)
    }

    fn row_input(&mut self, list: usize, row: usize, layout: &Layout) {
        if row >= self.length(list) {
            return;
        }
        if list == 0 {
            if let Err(error) = self.select(row, layout) {
                self.error(error);
            }
        } else {
            self.app = Some(row);
            self.reveal(1, row, layout);
        }
    }

    fn draw_list(&self, paint: &mut Paint<'_>, layout: &Layout, list: usize) -> Result<()> {
        let area = layout.lists[list];
        let scroll = self.scroll[list];
        let width = area.width.saturating_sub(if scroll.end() > 0 {
            scrollbar::WIDTH + 1
        } else {
            2
        });
        paint.panel(area, INSET);
        for (line, row) in (scroll.top..self.length(list))
            .take(layout.page())
            .enumerate()
        {
            let selection = if list == 0 {
                Some(self.selected)
            } else {
                self.app
            };
            let y = area.y + line * ROW;
            if selection == Some(row) {
                paint.fill(rect(area.x + 1, y + 1, width, ROW.saturating_sub(1)), BLUE);
            }
            let text = rect(area.x + 7, y, width.saturating_sub(8), ROW);
            if list == 1 {
                if let Some(app) = self.apps.get(row) {
                    paint.path(text, app.descriptor.label(), INK)?;
                } else {
                    paint.text(text, "Ask each time", INK)?;
                }
            } else {
                match self.key_for(row) {
                    Some(Key::Type(_)) => paint.path(text, &self.registry.types[row].name, INK)?,
                    Some(Key::Extension(ext)) => paint.chars(
                        text,
                        ".".chars()
                            .chain(path_chars(ext, false))
                            .chain(" (exception)".chars()),
                        INK,
                    )?,
                    None => {}
                }
            }
        }
        if scroll.end() > 0 && area.width != 0 && area.height != 0 {
            let start = area.y * paint.size.0 + area.x;
            scroll.draw_region(
                &mut paint.pixels[start..],
                paint.size.0,
                area.width.min(paint.size.0 - area.x),
                area.height,
            );
        }
        Ok(())
    }

    fn detail(&self, paint: &mut Paint<'_>, layout: &Layout) -> Result<()> {
        let width = paint.size.0.saturating_sub(24);
        let top = rect(12, layout.footer, width, 20);
        let bottom = rect(12, layout.footer + 20, width, 20);
        let key = self.key_for(self.selected);
        match key {
            Some(Key::Type(mime)) => paint.chars(
                top,
                path_chars(mime, false).chain("   ".chars()).chain(
                    self.registry
                        .aliases(mime)
                        .enumerate()
                        .flat_map(|(index, ext)| {
                            (if index == 0 { "." } else { ", ." })
                                .chars()
                                .chain(ext.iter().copied().map(char::from))
                        }),
                ),
                MUTED,
            )?,
            Some(Key::Extension(ext)) => paint.chars(
                top,
                ".".chars().chain(path_chars(ext, false)).chain(
                    if self.registry.classify(ext).is_some() {
                        " overrides its file type"
                    } else {
                        " uses an extension default"
                    }
                    .chars(),
                ),
                MUTED,
            )?,
            None => paint.text(top, "No file types configured", MUTED)?,
        }
        let Some(key) = key else { return Ok(()) };
        let active = associations::resolve(&self.registry, &self.apps, key, &self.current);
        let prefix = match (&self.current, key) {
            (Preference::InvalidProfile | Preference::Unreadable, _) => return Ok(()),
            (Preference::Saved(id), _) if active.is_none() => {
                return paint.chars(
                    bottom,
                    "Unavailable: ".chars().chain(path_chars(id, false)),
                    ERROR,
                );
            }
            (Preference::Saved(_), Key::Type(_)) => "Your default: ",
            (Preference::Saved(_), Key::Extension(_)) => "Extension default: ",
            (Preference::Missing, _) => "Current default: ",
            (Preference::Ask, _) => "Your default: ",
        };
        let name = active.map_or(b"Ask each time".as_slice(), |index| {
            self.apps[index].descriptor.label()
        });
        paint.chars(bottom, prefix.chars().chain(path_chars(name, false)), INK)
    }

    fn key(&mut self, code: u64, value: u64, layout: &Layout) -> Input<Control> {
        if matches!(code, 42 | 54) {
            let mask = 1 << u8::from(code == 54);
            if value == 0 {
                self.shift &= !mask;
            } else {
                self.shift |= mask;
            }
            return Input::None;
        }
        if value == 0 {
            return Input::None;
        }
        match code {
            1 => Input::Cancel,
            15 if value == 1 => {
                let start = ORDER
                    .iter()
                    .position(|&control| control == self.focus)
                    .unwrap_or(0);
                let step = if self.shift == 0 { 1 } else { ORDER.len() - 1 };
                for offset in 1..ORDER.len() {
                    let next = ORDER[(start + offset * step) % ORDER.len()];
                    if self.enabled(next) {
                        self.focus = next;
                        break;
                    }
                }
                Input::None
            }
            28 | 96 | 57
                if value == 1
                    && !matches!(self.focus, Control::Types | Control::Apps)
                    && self.enabled(self.focus) =>
            {
                Input::Choose(self.focus)
            }
            103 | 108 | 102 | 107 | 104 | 109
                if matches!(self.focus, Control::Types | Control::Apps) =>
            {
                let list = usize::from(self.focus == Control::Apps);
                let length = self.length(list);
                if length != 0 {
                    let row = if list == 0 {
                        self.selected
                    } else {
                        self.app.unwrap_or(0)
                    };
                    let next = match code {
                        102 => 0,
                        107 => length - 1,
                        103 => row.saturating_sub(1),
                        104 => row.saturating_sub(layout.page()),
                        109 => row.saturating_add(layout.page()),
                        _ => row + 1,
                    }
                    .min(length - 1);
                    self.row_input(list, next, layout);
                }
                Input::None
            }
            _ => Input::None,
        }
    }
}

impl Dialog for Settings<'_> {
    type Action = Control;

    fn title(&self) -> &[u8] {
        TITLE
    }
    fn icon(&self) -> &'static [u8] {
        ICON
    }
    fn size(&self) -> (usize, usize) {
        SIZE
    }
    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        let detail = self
            .editor
            .as_mut()
            .and_then(Editor::take_error)
            .or_else(|| self.error.take())?;
        Some(("File Associations", detail))
    }

    fn error(&mut self, error: i64) {
        if let Some(editor) = &mut self.editor {
            editor.error = Some(error);
        } else {
            self.error = Some("Could not update file associations.");
        }
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.editor.as_ref()?.text_selection()
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.editor.as_mut().ok_or(-22)?.text_replace(text)
    }

    fn text_focus_at(&mut self, size: (usize, usize), position: u64) -> bool {
        self.editor
            .as_mut()
            .is_some_and(|editor| editor.focus_at(size, position))
    }

    fn text_select_all(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.select_all();
        }
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        if let Some(editor) = &self.editor {
            return editor.draw(paint);
        }
        let layout = Layout::new(paint.size);
        paint.pixels.fill(FACE);
        for (list, header) in ["File types and exceptions", "Applications"]
            .into_iter()
            .enumerate()
        {
            let area = layout.lists[list];
            paint.text(
                rect(area.x, 6, area.width, ROW),
                header,
                if (list == 0 && self.focus == Control::Types)
                    || (list == 1 && self.focus == Control::Apps)
                {
                    INK
                } else {
                    MUTED
                },
            )?;
            self.draw_list(paint, &layout, list)?;
        }
        self.detail(paint, &layout)?;
        for (control, bounds) in layout.buttons {
            let label = match control {
                Control::Add => "Add Type…",
                Control::Edit => "Edit Type…",
                Control::Set => "Set Default",
                Control::Reset => "Reset",
                _ => "Close",
            };
            let enabled = self.enabled(control);
            paint.action(
                bounds,
                label,
                control == Control::Close,
                self.focus == control,
                enabled,
            )?;
        }
        Ok(())
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Control> {
        self.dimensions = size;
        if let Some(editor) = &mut self.editor {
            return match editor.input(size, op, a, b) {
                Input::Cancel => {
                    self.editor = None;
                    Input::None
                }
                other => other,
            };
        }
        let layout = Layout::new(size);
        if matches!(op, WINDOW_RESET | WINDOW_LOCK_STATE | WINDOW_CONFIGURE) {
            self.pressed = None;
            self.shift = 0;
            for scroll in &mut self.scroll {
                scroll.event(WINDOW_RESET, 0, 0, 0, 0);
            }
            self.resize(&layout);
            return Input::None;
        }
        if op == WINDOW_KEY {
            return self.key(a, b, &layout);
        }
        let pointer = point(a);
        for (list, region) in layout.lists.into_iter().enumerate() {
            let inside = pointer.is_some_and(|(x, y)| contains(region, x, y));
            if self.scroll[list].end() != 0 && (op != WINDOW_WHEEL || inside) {
                let x = (a as u32 as i32).saturating_sub(region.x as i32);
                let y = ((a >> 32) as i32).saturating_sub(region.y as i32);
                let local = u64::from(x as u32) | (u64::from(y as u32) << 32);
                if self.scroll[list].event(op, local, b, region.width, region.height) {
                    self.pressed = None;
                    return Input::None;
                }
            }
            if inside && op == WINDOW_BUTTON && b as u32 == u32::from(p::BTN_LEFT) && b >> 32 == 1 {
                let (_, y) = pointer.unwrap();
                let offset = (y - region.y) / ROW;
                self.pressed = None;
                self.focus = if list == 0 {
                    Control::Types
                } else {
                    Control::Apps
                };
                if offset < layout.page() {
                    self.row_input(list, self.scroll[list].top + offset, &layout);
                }
                return Input::None;
            }
        }
        if op != WINDOW_BUTTON || b as u32 != u32::from(p::BTN_LEFT) {
            return Input::None;
        }
        let hit = pointer.and_then(|(x, y)| {
            layout.buttons.into_iter().find_map(|(control, bounds)| {
                (self.enabled(control) && contains(bounds, x, y)).then_some(control)
            })
        });
        if b >> 32 == 1 {
            self.pressed = hit;
            if let Some(control) = hit {
                self.focus = control;
            }
        } else if let Some(control) = self.pressed.take()
            && hit == Some(control)
        {
            return Input::Choose(control);
        }
        Input::None
    }
}

struct Status {
    bytes: [u8; 64],
    length: usize,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            bytes: [0; 64],
            length: 0,
        }
    }
}

impl Status {
    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).unwrap()
    }
}

impl fmt::Write for Status {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let end = self.length + value.len();
        self.bytes
            .get_mut(self.length..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(value.as_bytes());
        self.length = end;
        Ok(())
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let session = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the validated environment through join.
    unsafe { environment.from_startup(startup) }?;
    let home = environment.get(b"HOME")?.ok_or(-13)?;
    let mut settings = Settings::new(home)?;
    // SAFETY: the worker holds startup until the window closes.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 512 * 1024) }?;
    let watchdog = desktop_client::Watchdog::start()?;
    modal::run_root(session.0, &mut settings, &mut font, Settings::apply)?;
    watchdog.check()
}

entry!(associations_entry, associations_main);

extern "C" fn associations_main(raw: u64) -> ! {
    // SAFETY: payload_main retains startup until this worker joins.
    let result = run(unsafe { &*(raw as *const p::Startup) });
    if let Err(error) = result {
        let mut line = Status::default();
        let _ = write!(line, "file-associations: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: all worker-owned resources were released by run.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(associations_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion and startup remain live through join.
        Ok(worker) => unsafe { p::thread_join(worker.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("file-associations", info)
}
