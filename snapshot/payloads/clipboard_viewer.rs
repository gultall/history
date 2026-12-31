//! Inspect immutable entries in the current graphical clipboard session.
#![no_std]

mod app_menu;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/image.rs"]
#[allow(dead_code)]
mod image;
#[path = "lib/buffer.rs"]
mod storage;
mod ui_dialogs;
use storage as buffer;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;
#[path = "clipboard_viewer/view.rs"]
mod view;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut};
use clipboard_client::{Action, Entry, History, Job, Preview, Response};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use gultall_syscall as p;
use storage::Buffer;

const SIZE: (usize, usize) = (660, 424);
const ICON: &[u8] = include_bytes!("../config/icons/text-file.png");
const POLL: u64 = 400_000_000;

#[derive(Clone, Copy)]
enum Command {
    Exit,
    Clear,
}

const MENUS: &[Menu<Command>] = &[crate::app_menu::application!(
    "Clipboard Viewer",
    crate::app_menu::metadata!(
        "Inspect clipboard contents and history.",
        "../build/about-generic.rgba"
    ),
    Command::Exit,
    Item {
        icon: crate::app_menu::MenuIcon::Generic,
        label: "Clear",
        action: Some(Command::Clear),
        shortcut: Some(Shortcut::ctrl(37, true, "Ctrl+Shift+K"))
    }
)];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Png,
}

impl Format {
    fn parse(mime: &[u8]) -> Option<Self> {
        match mime {
            clipboard_wire::TEXT => Some(Self::Text),
            clipboard_wire::PNG => Some(Self::Png),
            _ => None,
        }
    }

    fn mime(self) -> &'static [u8] {
        match self {
            Self::Text => clipboard_wire::TEXT,
            Self::Png => clipboard_wire::PNG,
        }
    }
}

fn text(bytes: Buffer<u8>) -> Result<Preview> {
    core::str::from_utf8(&bytes).map_err(|_| -84)?;
    Ok(Preview::Text(bytes))
}

fn png(bytes: Buffer<u8>) -> Result<Preview> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(-74);
    }
    let image = image::Image::first_frame(&bytes)?;
    drop(bytes);
    let (w, h) = image.size();
    if w == 0 || h == 0 {
        return Err(-74);
    }
    // Keep at most one preview-sized raster after releasing the native decoder.
    let size = view::fit((w, h), (2048, 2048), false);
    let mut pixels = Buffer::new();
    pixels.reserve(size.0 * size.1)?;
    for y in 0..size.1 {
        for x in 0..size.0 {
            pixels.push(image.pixels()[y * h / size.1 * w + x * w / size.0]);
        }
    }
    Ok(Preview::Image { size, pixels })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    id: u64,
    format: Option<Format>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Row {
    id: u64,
    part: Option<usize>,
}

struct Context {
    id: u64,
    at: (usize, usize),
    pressed: bool,
}

enum Work {
    List,
    Preview(Selection),
    Mutation,
}

struct Window {
    size: (usize, usize),
    history: Option<History>,
    selection: Option<Selection>,
    preview: Option<Preview>,
    request_preview: bool,
    list_top: usize,
    text_top: usize,
    menu: MenuBar,
    context: Option<Context>,
    pressed: Option<Row>,
    action: Option<Action>,
    status: &'static str,
    preview_failed: bool,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new() -> Self {
        Self {
            size: SIZE,
            history: None,
            selection: None,
            preview: None,
            request_preview: false,
            list_top: 0,
            text_top: 0,
            menu: MenuBar::new(),
            context: None,
            pressed: None,
            action: None,
            status: "",
            preview_failed: false,
            closed: false,
            dirty: true,
        }
    }

    fn rows(&self) -> impl Iterator<Item = (Row, &Entry)> {
        self.history
            .iter()
            .flat_map(|h| h.entries.iter())
            .flat_map(|entry| {
                core::iter::once(None)
                    .chain((0..entry.parts.len()).map(Some))
                    .map(move |part| (Row { id: entry.id, part }, entry))
            })
    }

    fn clamp_list(&mut self) {
        self.list_top = self.list_top.min(
            self.rows()
                .count()
                .saturating_sub(view::Layout::new(self.size).rows()),
        );
    }

    fn hit(&self, x: usize, y: usize) -> Option<Row> {
        let layout = view::Layout::new(self.size);
        if !view::contains(layout.list, x, y) {
            return None;
        }
        let index = (y - layout.list.y) / view::ROW;
        if index >= layout.rows() {
            return None;
        }
        self.rows().nth(self.list_top + index).map(|(row, _)| row)
    }

    fn select(&mut self, row: Row) {
        let Some(entry) = self
            .history
            .as_ref()
            .and_then(|h| h.entries.iter().find(|e| e.id == row.id))
        else {
            return;
        };
        let format = match row.part {
            Some(index) => entry
                .parts
                .get(index)
                .and_then(|part| Format::parse(&part.mime)),
            None => [Format::Png, Format::Text]
                .into_iter()
                .find(|format| entry.parts.iter().any(|part| &*part.mime == format.mime())),
        };
        let selection = Selection { id: row.id, format };
        if self.selection != Some(selection) {
            self.selection = Some(selection);
            self.preview = None;
            self.preview_failed = false;
            self.text_top = 0;
            self.request_preview = format.is_some();
        }
    }

    fn update(&mut self, history: History) {
        if self
            .selection
            .is_some_and(|s| !history.entries.iter().any(|e| e.id == s.id))
        {
            self.selection = None;
            self.preview = None;
            self.request_preview = false;
            self.preview_failed = false;
        }
        if self
            .context
            .as_ref()
            .is_some_and(|c| !history.entries.iter().any(|e| e.id == c.id))
        {
            self.context = None;
        }
        self.history = Some(history);
        self.clamp_list();
        self.dirty = true;
    }

    fn request(&mut self) -> Option<(Work, Action)> {
        if let Some(action) = self.action.take() {
            return Some((Work::Mutation, action));
        }
        if !core::mem::take(&mut self.request_preview) {
            return None;
        }
        let selection = self.selection?;
        let format = selection.format?;
        let history = self.history.as_ref()?;
        let entry = history.entries.iter().find(|e| e.id == selection.id)?;
        let part = entry
            .parts
            .iter()
            .find(|part| &*part.mime == format.mime())?;
        Some((
            Work::Preview(selection),
            Action::Preview {
                entry: selection.id,
                revision: history.revision,
                mime: format.mime(),
                bytes: part.bytes,
                decode: match format {
                    Format::Text => text,
                    Format::Png => png,
                },
            },
        ))
    }

    fn delete_context(&mut self) {
        if let Some(context) = self.context.take() {
            self.action = Some(Action::DropEntry(context.id));
        }
    }

    fn execute(&mut self, command: Command) {
        match command {
            Command::Exit => self.closed = true,
            Command::Clear => {
                self.context = None;
                self.action = Some(Action::Clear);
            }
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let x = (a as i32).max(0) as usize;
        let y = ((a >> 32) as i32).max(0) as usize;
        if let Some(context) = &mut self.context {
            match op {
                WINDOW_KEY if b == 1 && a == 1 => {
                    self.context = None;
                    self.dirty = true;
                    return Ok(());
                }
                WINDOW_KEY if b == 1 && matches!(a, 28 | 96) => {
                    self.delete_context();
                    self.dirty = true;
                    return Ok(());
                }
                WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                    self.dirty = true;
                    let hit = view::contains(view::context_rect(self.size, context.at), x, y);
                    if b >> 32 == 1 {
                        if hit {
                            context.pressed = true;
                        } else {
                            self.context = None;
                        }
                    } else if hit && context.pressed {
                        self.delete_context();
                    }
                    return Ok(());
                }
                WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_MENU_DISMISS | WINDOW_CLOSE => {
                    self.context = None
                }
                _ => {}
            }
        }
        let previous = self.menu;
        let menu = self.menu.event(MENUS, self.size, op, a, b);
        self.dirty |= !self.menu.same_view(&previous);
        match menu {
            Input::Action(command) => {
                self.execute(command);
                return Ok(());
            }
            Input::Consumed => {
                self.pressed = None;
                return Ok(());
            }
            Input::Pass => {}
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.pressed = None;
                self.clamp_list();
            }
            WINDOW_RESET => self.pressed = None,
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let row = self.hit(x, y);
                if b >> 32 == 1 {
                    self.pressed = row;
                } else if let Some(hit) = self.pressed.take()
                    && row == Some(hit)
                {
                    self.select(hit);
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT + 1) && b >> 32 == 1 => {
                if let Some(row) = self.hit(x, y) {
                    self.select(row);
                    self.context = Some(Context {
                        id: row.id,
                        at: (x, y),
                        pressed: false,
                    });
                }
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                let layout = view::Layout::new(self.size);
                let delta = -((b >> 32) as i32 as isize);
                if view::contains(layout.list, x, y) {
                    self.list_top = self.list_top.saturating_add_signed(delta);
                    self.clamp_list();
                } else if view::contains(layout.preview, x, y)
                    && let Some(Preview::Text(bytes)) = &self.preview
                {
                    let lines = bytes.iter().filter(|&&b| b == b'\n').count() + 1;
                    self.text_top = self
                        .text_top
                        .saturating_add_signed(delta)
                        .min(lines.saturating_sub((layout.preview.height / view::ROW).max(1)));
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_with_locks(directory.0, Window::new())?;
    // SAFETY: startup remains resident through the window continuation.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 512 * 1024) }?;
    client.open_with_icon(b"Clipboard Viewer", ICON)?;
    let managed = client.updates.as_ref().ok_or(-5)?.0;
    let mut pending: Option<(Work, Job)> = None;
    let mut keepalive = 0;
    let mut poll = 0;
    let mut reported = None;
    let mut menu_open = false;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let mut failure = None;
        let next_open = {
            let state = client.state.borrow();
            state.menu.is_open() || state.context.is_some()
        };
        if next_open != menu_open {
            client.set_menu_state(next_open)?;
            menu_open = next_open;
        }
        let mut state = client.state.borrow_mut();
        if state.closed {
            break;
        }
        if pending.as_ref().is_some_and(|(_, job)| job.ready()) {
            let (work, job) = pending.take().unwrap();
            match (work, job.finish()) {
                (Work::List, Ok(Response::History(history))) => {
                    state.update(history);
                    state.status = "";
                    reported = None;
                }
                (Work::Mutation, Ok(Response::Committed)) => {
                    poll = 0;
                    state.status = "";
                    reported = None;
                }
                (Work::Preview(selection), result) if state.selection == Some(selection) => {
                    match result {
                        Ok(Response::Preview(preview)) => {
                            state.preview = Some(preview);
                            state.preview_failed = false;
                        }
                        Err(-116) => {
                            poll = 0;
                            state.request_preview = true;
                        }
                        preview => {
                            state.preview_failed = true;
                            reported = None;
                            failure = Some(match preview {
                                Err(-84) => "The clipboard entry contains invalid UTF-8 text.",
                                Err(-13) => {
                                    "Clipboard preview is unavailable during the trusted handoff."
                                }
                                _ => "Could not preview the clipboard entry.",
                            });
                        }
                    }
                }
                (Work::Preview(_), _) | (_, Ok(Response::Unchanged)) => {}
                (_, Err(-13)) => {
                    state.history = None;
                    state.selection = None;
                    state.preview = None;
                    state.context = None;
                    state.pressed = None;
                    state.request_preview = false;
                    state.status = "Clipboard is unavailable during the trusted handoff.";
                }
                _ => failure = Some("Clipboard action failed."),
            }
            state.dirty = true;
        }
        if pending.is_none() {
            let mut request = if state.action.is_some() {
                state.request()
            } else {
                None
            };
            if request.is_none() && now >= poll {
                poll = now.saturating_add(POLL);
                request = Some((
                    Work::List,
                    Action::History {
                        previous: state.history.as_ref().map_or(0, |h| h.revision),
                    },
                ));
            }
            if request.is_none() {
                request = state.request();
            }
            if let Some((work, action)) = request {
                match Job::start(managed, client.event_sender(), action) {
                    Ok(job) => pending = Some((work, job)),
                    Err(_) => {
                        failure = Some("Could not start the clipboard request.");
                        state.dirty = true;
                    }
                }
            }
        }
        if let Some(detail) = failure
            && reported != Some(detail)
        {
            reported = Some(detail);
            drop(state);
            ui_dialogs::error_message(&client, &mut font, "Clipboard Viewer", detail)?;
            continue;
        }
        if core::mem::take(&mut state.dirty) {
            let (w, h) = state.size;
            let mapping = Mapping::new(w * h * 4)?;
            // SAFETY: this private aligned mapping covers the validated surface.
            let pixels = unsafe {
                core::slice::from_raw_parts_mut(mapping.ptr.cast::<u32>().as_ptr(), w * h)
            };
            view::draw(&state, pixels, &mut font)?;
            drop(state);
            match client.present(w, h, |i| pixels[i]) {
                Err(-22) if client.state.borrow().size != (w, h) => {}
                result => result?,
            }
        } else {
            drop(state);
            client.wait_event()?;
        }
    }
    Ok(())
}
entry!(window_entry, window_main);
extern "C" fn window_main(startup: u64) -> ! {
    // SAFETY: the caller retains the validated startup record until join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    // SAFETY: the window and its workers have already retired.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("clipboard-viewer", info)
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(window_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion and startup remain valid throughout join.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}
