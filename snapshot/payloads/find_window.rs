//! The graphical filename search client. The window continuation owns its
//! controls, retained paths and application actions. VFS walking runs separately.
#![cfg_attr(not(test), no_std)]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
mod associations;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
mod file_actions;
mod file_ui;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "lib/image.rs"]
#[allow(dead_code)]
mod image;
mod launcher_descriptor;
mod path_field;
#[allow(dead_code)] // Only GUI classification is needed here.
mod program_icon;
mod scrollbar;
#[path = "find_window/search.rs"]
mod search;
mod ui_dialogs;
use ui_dialogs::textbox;
#[path = "find_window/view.rs"]
mod view;

use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use file_actions::{basename, parent, without_trailing_slashes};
use gultall_syscall as p;
use gultall_text::Font;
use path_field::Field;
use scrollbar::Scrollbar;
use search::{Job, Results};
use view::{Contains, Frame, Layout};

const TITLE: &[u8] = "Find — Files or Folders".as_bytes();
const WIDTH: usize = 688;
const HEIGHT: usize = 346;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Root,
    Browse,
    Pattern,
    Find,
    Stop,
    List,
    Terminal,
    Open,
    Close,
}

impl Control {
    const ORDER: [Self; 9] = [
        Self::Root,
        Self::Browse,
        Self::Pattern,
        Self::Find,
        Self::Stop,
        Self::List,
        Self::Terminal,
        Self::Open,
        Self::Close,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Control(Control),
    Row(usize),
}

#[derive(Clone, Copy)]
enum SearchStatus {
    Idle,
    Running,
    Stopping,
    Stopped,
    Complete,
    Incomplete,
}

struct Window {
    textbox: textbox::Input,
    layout: Layout,
    fields: [Field; 2],
    environment: p::Environment,
    directory: Handle,
    wake: u64,
    job: Option<Job>,
    results: Results,
    selected: Option<usize>,
    scroll: Scrollbar,
    // Display offset in characters of the rendered path. It never affects the
    // counted byte strings delivered to the filesystem or child processes.
    horizontal: usize,
    focus: Control,
    focused: bool,
    pressed: Option<Target>,
    double_click_ns: u64,
    last_click: Option<(usize, i32, i32, u64)>,
    modifiers: u8,
    locks: u64,
    search: SearchStatus,
    action_error: Option<i64>,
    clipboard: Option<Buffer<u8>>,
    popup: Option<file_ui::Popup>,
    open_with: Option<file_ui::OpenWith>,
    browse: bool,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new(environment: p::Environment, directory: Handle) -> Result<Self> {
        let home = environment
            .get(b"HOME")?
            .filter(|value| !value.is_empty())
            .unwrap_or(b".");
        let fields = [Field::new(home)?, Field::new(b"*")?];
        Ok(Self {
            textbox: textbox::Input::default(),
            layout: Layout::new(WIDTH, HEIGHT),
            fields,
            environment,
            directory,
            wake: 0,
            job: None,
            results: Results::new(),
            selected: None,
            scroll: Scrollbar::default(),
            horizontal: 0,
            focus: Control::Pattern,
            focused: false,
            pressed: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            last_click: None,
            modifiers: 0,
            locks: 0,
            search: SearchStatus::Idle,
            action_error: None,
            clipboard: None,
            popup: None,
            open_with: None,
            browse: false,
            closed: false,
            dirty: true,
        })
    }

    fn selected(&self) -> Option<(&[u8], u64)> {
        self.results.get(self.selected?)
    }

    fn enabled(&self, control: Control) -> bool {
        match control {
            Control::Find => self.job.is_none(),
            Control::Stop => matches!(self.search, SearchStatus::Running),
            Control::Terminal => self
                .selected()
                .is_some_and(|(_, kind)| matches!(kind, p::FS_FILE_KIND | p::FS_DIRECTORY_KIND)),
            Control::Open => self
                .selected()
                .is_some_and(|(_, kind)| matches!(kind, p::FS_FILE_KIND | p::FS_DIRECTORY_KIND)),
            _ => true,
        }
    }

    fn start(&mut self) -> Result<()> {
        self.results = Results::new();
        self.selected = None;
        self.scroll = Scrollbar::default();
        self.horizontal = 0;
        self.pressed = None;
        self.last_click = None;
        let root = &self.fields[0].bytes;
        let pattern = &self.fields[1].bytes;
        if root.is_empty() {
            return Err(-22);
        }
        let pattern = if pattern.is_empty() {
            b"*"
        } else {
            &pattern[..]
        };
        let job = Job::start(root, pattern, self.wake)?;
        self.job = Some(job);
        self.search = SearchStatus::Running;
        Ok(())
    }

    fn extent(&mut self) {
        self.scroll
            .set_extent(self.results.len(), self.layout.rows());
    }

    fn select(&mut self, row: usize) {
        self.selected = Some(row);
        let page = self.layout.rows().max(1);
        self.scroll.top = self.scroll.top.clamp((row + 1).saturating_sub(page), row);
        self.action_error = None;
        self.dirty = true;
    }

    fn collect(&mut self) {
        let Some(job) = self.job.as_ref() else { return };
        let before = self.results.len();
        let done = job.collect(&mut self.results);
        if self.results.len() != before {
            self.extent();
            self.dirty = true;
        }
        self.search = match done {
            Ok(None) => return,
            Ok(Some(0)) => SearchStatus::Complete,
            Ok(Some(-125)) => SearchStatus::Stopped,
            Ok(Some(error)) | Err(error) => {
                self.action_error = Some(error);
                SearchStatus::Incomplete
            }
        };
        self.job = None;
        self.dirty = true;
    }

    fn terminal_here(&self) -> Result<()> {
        let (path, kind) = self.selected().ok_or(-22)?;
        let path = match kind {
            p::FS_DIRECTORY_KIND => without_trailing_slashes(path),
            p::FS_FILE_KIND => parent(path),
            _ => return Err(-22),
        };
        let arguments = [b"terminal".as_slice(), b"--", path].map(|bytes| p::Arg {
            address: bytes.as_ptr() as u64,
            bytes: bytes.len() as u64,
        });
        let session = p::Attachment {
            handle: self.directory.0,
            rights: p::LOOKUP,
        };
        spawn_application(b"/bin/terminal", &arguments, &[session], &self.environment)
    }

    fn activate(&mut self, control: Control) {
        if !self.enabled(control) {
            return;
        }
        self.action_error = None;
        match control {
            Control::Browse => self.browse = true,
            Control::Find => {
                if let Err(error) = self.start() {
                    self.action_error = Some(error);
                    self.search = SearchStatus::Incomplete;
                }
            }
            Control::Stop => {
                if let Some(job) = &self.job {
                    job.stop();
                    self.search = SearchStatus::Stopping;
                }
            }
            Control::Terminal => self.action_error = self.terminal_here().err(),
            Control::Open => self.open_selection(),
            Control::Close => self.closed = true,
            _ => {}
        }
        self.dirty = true;
    }

    fn file_action(&mut self, action: file_actions::Action) -> Result<()> {
        use file_actions::Action::*;
        let (path, kind) = self.selected().ok_or(-22)?;
        let session = self.directory.0;
        let env = &self.environment;
        match action {
            Open if kind == p::FS_DIRECTORY_KIND => file_actions::launch(
                b"/bin/file-manager",
                without_trailing_slashes(path),
                session,
                env,
            ),
            Run => file_actions::run(path, session, env),
            Open | OpenWith => {
                let request = file_actions::open(path, action == OpenWith, session, env)?;
                self.open_with = request.map(|chooser| file_ui::OpenWith::new(chooser, env));
                Ok(())
            }
            TerminalHere => self.terminal_here(),
            OpenContaining => {
                file_actions::launch(b"/bin/file-manager", parent(path), session, env)
            }
            Properties => file_actions::launch_properties(path, session, env),
            CopyPath | ClipboardCut | ClipboardCopy => {
                self.clipboard = Some(file_actions::clipboard_item(path, kind, action)?);
                Ok(())
            }
            _ => Err(-22),
        }
    }

    fn activate_file(&mut self, action: file_actions::Action) {
        self.action_error = self.file_action(action).err();
        self.dirty = true;
    }

    fn open_selection(&mut self) {
        if self
            .selected()
            .is_some_and(|(_, kind)| matches!(kind, p::FS_FILE_KIND | p::FS_DIRECTORY_KIND))
        {
            self.activate_file(file_actions::Action::Open);
        }
    }

    fn file_input(&mut self, op: u64, a: u64, b: u64) -> bool {
        if !matches!(
            op,
            WINDOW_KEY | WINDOW_BUTTON | WINDOW_WHEEL | WINDOW_MOTION
        ) {
            return false;
        }
        let size = (self.layout.width, self.layout.height);
        if let Some(popup) = &mut self.popup {
            match popup.event(size, op, a, b) {
                file_ui::Input::None => {}
                file_ui::Input::Cancel => self.popup = None,
                file_ui::Input::Choose(action) => {
                    self.popup = None;
                    self.activate_file(action);
                }
            }
        } else {
            return false;
        }
        self.dirty = true;
        true
    }

    fn key(&mut self, code: u64, value: u64) {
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
            return;
        }
        if value == 0 || self.modifiers & 48 != 0 {
            return;
        }
        let shift = self.modifiers & 3 != 0;
        let ctrl = self.modifiers & 12 != 0;
        match code {
            1 if value == 1 => self.activate(Control::Close),
            15 if value == 1 => {
                let order = Control::ORDER;
                let at = order
                    .iter()
                    .position(|&control| control == self.focus)
                    .unwrap();
                self.focus = (1..order.len())
                    .map(|offset| {
                        let offset = if shift { order.len() - offset } else { offset };
                        order[(at + offset) % order.len()]
                    })
                    .find(|&control| self.enabled(control))
                    .unwrap_or(self.focus);
                self.dirty = true;
            }
            28 if value == 1 => match self.focus {
                Control::Root | Control::Pattern => self.activate(Control::Find),
                Control::List => self.open_selection(),
                control => self.activate(control),
            },
            _ if matches!(self.focus, Control::Root | Control::Pattern) => {
                let field = &mut self.fields[usize::from(self.focus == Control::Pattern)];
                self.action_error = field.key(code, shift, ctrl, self.locks).err();
                self.dirty = true;
            }
            57 if value == 1 => self.activate(self.focus),
            103 | 108 | 102 | 107 | 104 | 109 if self.focus == Control::List => {
                let len = self.results.len();
                if len != 0 {
                    let page = self.layout.rows().max(1);
                    let row = match (code, self.selected) {
                        (102, _) | (_, None) => 0,
                        (107, _) => len - 1,
                        (103, Some(row)) => row.saturating_sub(1),
                        (108, Some(row)) => (row + 1).min(len - 1),
                        (104, Some(row)) => row.saturating_sub(page),
                        (109, Some(row)) => (row + page).min(len - 1),
                        _ => unreachable!(),
                    };
                    self.select(row);
                }
            }
            105 | 106 if self.focus == Control::List => {
                self.pan(if code == 105 { -8 } else { 8 });
            }
            _ => {}
        }
    }

    fn pan(&mut self, delta: isize) {
        self.horizontal = self
            .horizontal
            .saturating_add_signed(delta)
            .min(self.results.path_columns().saturating_sub(1));
        self.dirty = true;
    }

    fn button(&mut self, x: i32, y: i32, pressed: bool) {
        let target = self.layout.hit(x, y, self.scroll.top, self.results.len());
        if pressed {
            self.pressed = target.filter(|&target| match target {
                Target::Control(control) => self.enabled(control),
                Target::Row(_) => true,
            });
        } else if let Some(start) = self.pressed.take()
            && target == Some(start)
        {
            match start {
                Target::Control(control) => {
                    self.last_click = None;
                    self.focus = control;
                    self.activate(control);
                }
                Target::Row(row) => {
                    self.focus = Control::List;
                    self.select(row);
                    let now = p::monotonic_time();
                    if self.last_click.take().is_some_and(|(last, lx, ly, when)| {
                        row == last
                            && lx.abs_diff(x) <= 5
                            && ly.abs_diff(y) <= 5
                            && now.saturating_sub(when) <= self.double_click_ns
                    }) {
                        self.open_selection();
                    } else {
                        self.last_click = Some((row, x, y, now));
                    }
                }
            }
        }
        self.dirty = true;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == WINDOW_CLICK_INTERVAL {
            if self.double_click_ns != a {
                self.last_click = None;
                self.double_click_ns = a;
            }
            return Ok(());
        }
        if op == textbox::COMPLETED
            || textbox::Host::text_event(
                self,
                op,
                a,
                b,
                self.popup.is_none() && matches!(self.focus, Control::Root | Control::Pattern),
            )
        {
            self.dirty = true;
            return Ok(());
        }

        if op == clipboard_client::COMPLETED {
            return Ok(());
        }
        if self.file_input(op, a, b) {
            return Ok(());
        }
        for (index, focus) in [Control::Root, Control::Pattern].into_iter().enumerate() {
            if self.fields[index].pointer_event(
                self.layout.control(focus),
                5,
                self.focus == focus && self.modifiers & 3 != 0,
                (op, a, b),
            ) {
                self.focus = focus;
                self.textbox.invalidate();
                if textbox::Input::context_press(op, b) {
                    textbox::Host::open_text_menu(self, a, (self.layout.width, self.layout.height));
                }
                self.pressed = None;
                self.dirty = true;
                return Ok(());
            }
        }
        let x = a as u32 as i32;
        let y = (a >> 32) as i32;
        let rows = self.layout.body();
        let wheel = (b >> 32) as i32 as isize;
        if op == WINDOW_WHEEL
            && rows.contains(x, y)
            && (b as u32 == u32::from(p::REL_WHEEL) && self.modifiers & 3 != 0)
        {
            self.pan(-wheel.saturating_mul(8));
            return Ok(());
        }
        let before = self.scroll;
        let used = (op != WINDOW_WHEEL || rows.contains(x, y))
            && self.scroll.event(
                op,
                u64::from(x as u32) | (u64::from(y.saturating_sub(rows.y as i32) as u32) << 32),
                b,
                self.layout.width,
                rows.height,
            );
        if before != self.scroll {
            self.last_click = None;
            self.dirty = true;
        }
        match op {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.layout = Layout::new(a as usize, b as usize);
                self.popup = None;
                self.extent();
                self.pressed = None;
                self.last_click = None;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.activate(Control::Close),
            WINDOW_RESET => {
                self.focused = a == 1;
                if self.focused {
                    self.locks = b & 3;
                }
                self.pressed = None;
                self.last_click = None;
                self.modifiers = 0;
                self.popup = None;
                self.dirty = true;
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.locks = a,
            WINDOW_KEY if a == 127 && b == 1 && self.focus == Control::List => {
                if let Some((path, kind)) = self.selected() {
                    let origin = (rows.x, rows.y);
                    self.popup = Some(file_ui::Popup::for_entry(origin, path, kind, true));
                    self.dirty = true;
                }
            }
            WINDOW_KEY => self.key(a, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT + 1) && b >> 32 == 1 => {
                if let Some(Target::Row(row)) =
                    self.layout.hit(x, y, self.scroll.top, self.results.len())
                    && let Some(origin) = file_ui::point(a)
                {
                    self.focus = Control::List;
                    self.select(row);
                    self.last_click = None;
                    let (path, kind) = self.results.get(row).unwrap();
                    self.popup = Some(file_ui::Popup::for_entry(origin, path, kind, true));
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                if used {
                    self.pressed = None;
                } else {
                    self.button(x, y, b >> 32 == 1);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.textbox
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = &self.fields[usize::from(self.focus == Control::Pattern)];
        Some((&field.bytes[field.selection()], usize::MAX))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let field = &mut self.fields[usize::from(self.focus == Control::Pattern)];
        field.apply_clipboard(text, usize::MAX)
    }
    fn text_select_all(&mut self) {
        self.fields[usize::from(self.focus == Control::Pattern)].select_all();
    }
    fn text_finished(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.action_error = Some(error);
        }
        self.dirty = true;
    }
}

fn event_loop(client: &Client<Window>, watchdog: &Watchdog, mut font: Font) -> Result<()> {
    let mut frame = None;
    let mut next_keepalive = 0;
    let mut textbox = None;
    let mut publish: Option<clipboard_client::Job> = None;
    loop {
        watchdog.check()?;
        textbox::step(client, &mut textbox);
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        {
            let mut state = client.state.borrow_mut();
            if state.closed {
                return Ok(());
            }
            state.collect();
            if let Some(error) = state.action_error.take() {
                drop(state);
                ui_dialogs::file_error(client, &mut font, "Find", error)?;
                continue;
            }
            if state.dirty {
                state.dirty = false;
                if frame
                    .as_ref()
                    .is_none_or(|frame: &Frame| frame.layout != state.layout)
                {
                    frame = Some(Frame::new(state.layout)?);
                }
                frame.as_mut().unwrap().draw(&state, &mut font)?;
            }
        }
        if let Some(frame) = &mut frame {
            match frame.present(client) {
                Err(-22) if frame.layout != client.state.borrow().layout => {}
                result => result?,
            }
        }
        {
            let mut state = client.state.borrow_mut();
            state.collect();
            if state.closed || state.dirty {
                continue;
            }
        }
        let item = client.state.borrow_mut().clipboard.take();
        if let Some(item) = item {
            drop(publish.take());
            match clipboard_client::Job::start(
                client.updates.as_ref().ok_or(-5)?.0,
                client.event_sender(),
                clipboard_client::Action::Publish(item),
            ) {
                Ok(job) => publish = Some(job),
                Err(error) => ui_dialogs::file_error(client, &mut font, "Copy selection", error)?,
            }
        }
        if publish.as_ref().is_some_and(clipboard_client::Job::ready)
            && let Err(error) = publish.take().unwrap().finish()
        {
            ui_dialogs::file_error(client, &mut font, "Copy selection", error)?;
        }
        let browse = core::mem::take(&mut client.state.borrow_mut().browse);
        if browse {
            let result = browse_root(client, &mut font);
            let mut state = client.state.borrow_mut();
            if let Err(error) = result {
                state.action_error = Some(error);
            }
            state.dirty = true;
            continue;
        }
        let dialog = client.state.borrow_mut().open_with.take();
        if let Some(mut dialog) = dialog {
            let mut publication = Ok(());
            let result = file_ui::modal::run(client, &mut dialog, &mut font, |dialog, save| {
                let window = client.state.borrow();
                publication = dialog
                    .chooser
                    .open(save, window.directory.0, &window.environment)?;
                Ok(())
            })
            .and(publication);
            let mut window = client.state.borrow_mut();
            if let Err(error) = result {
                window.action_error = Some(error);
            }
            window.dirty = true;
            continue;
        }
        client.wait_event()?;
    }
}

fn browse_root(client: &Client<Window>, font: &mut Font) -> Result<()> {
    let (home, path) = {
        let state = client.state.borrow();
        let mut home = Buffer::new();
        let mut path = Buffer::new();
        home.append(state.environment.get(b"HOME")?.unwrap_or_default())?;
        path.append(&state.fields[0].bytes)?;
        (home, path)
    };
    if let Some(selection) = ui_dialogs::pick(
        client,
        font,
        "Browse for Folder",
        ui_dialogs::Mode::Directory,
        Some(&home),
        Some(&path),
        b"",
    )? {
        let mut state = client.state.borrow_mut();
        state.fields[0] = Field::new(selection.path())?;
        state.focus = Control::Root;
    }
    Ok(())
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: the native entry retains the validated startup through join.
    unsafe { environment.from_startup(startup) }?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_with_locks(directory.0, Window::new(environment, directory)?)?;
    client.state.borrow_mut().wake = client.event_sender();
    client.open_with_icon(TITLE, include_bytes!("../config/icons/find.png"))?;
    // SAFETY: native entry retains the validated startup environment.
    let font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 512 * 1024) }?;
    let result = event_loop(&client, &watchdog, font);
    // Release the managed window now. Keep the reply handle alive until the
    // worker returns from any admitted filesystem operation and joins.
    if let Some(updates) = &client.updates {
        shutdown(updates.0);
    }
    drop(client.state.borrow_mut().job.take());
    result
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    panic_log("find-window", info)
}

entry!(window_entry, window_main);
extern "C" fn window_main(startup: u64) -> ! {
    // SAFETY: native entry retains this immutable startup throughout join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        use core::fmt::Write;
        let mut line = view::Line::new();
        let _ = writeln!(line, "find-window: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: the window and all worker resources have been released.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(window_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: completion remains live until join and owns the child's lifetime.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_path_offers_exact_utf8_and_a_single_percent_encoded_file_uri() {
        let path = "/data/one/two space%Ω";
        let item = file_actions::clipboard_item(
            path.as_bytes(),
            p::FS_FILE_KIND,
            file_actions::Action::CopyPath,
        )
        .unwrap();
        assert!(clipboard_wire::valid_item(&item));
        let mut parts = clipboard_wire::representations(&item);
        let text = parts.next().unwrap();
        assert_eq!(text.mime, clipboard_wire::TEXT);
        assert_eq!(text.bytes, path.as_bytes());
        let uri = parts.next().unwrap();
        assert_eq!(uri.mime, clipboard_wire::URI_LIST);
        assert_eq!(uri.bytes, b"file:///data/one/two%20space%25%CE%A9\r\n");
        assert!(parts.next().is_none());
        let mut data = Buffer::new();
        data.append(uri.bytes).unwrap();
        let select = clipboard_client::Selection {
            entry: 1,
            revision: 1,
            mime: clipboard_wire::URI_LIST,
            data,
        };
        let (decoded, kind, moving) = file_actions::clipboard_source(&select).unwrap();
        assert_eq!(&*decoded, path.as_bytes());
        assert_eq!(kind, None);
        assert!(!moving);
        assert_eq!(
            file_actions::clipboard_item(
                b"/invalid\xff",
                p::FS_FILE_KIND,
                file_actions::Action::CopyPath
            )
            .err(),
            Some(-84),
        );
    }

    #[test]
    fn path_actions_preserve_literal_bytes_and_containing_directories() {
        let path = b"/data/shared/space name/release '$notes'\xff.txt";
        assert_eq!(basename(path), b"release '$notes'\xff.txt");
        assert_eq!(parent(path), b"/data/shared/space name");
        assert_eq!(parent(b"/a"), b"/");
        assert_eq!(parent(b"///"), b"/");
        assert_eq!(basename(b"/a///"), b"a");
        assert_eq!(
            path_chars(b"foo\xff\n", true).collect::<String>(),
            r"foo\xFF\x0A"
        );
    }

    #[test]
    fn field_moves_by_scalar_and_replaces_the_selection() {
        let mut field = Field::new("aéx".as_bytes()).unwrap();
        field.key(105, false, false, 0).unwrap();
        field.key(14, false, false, 0).unwrap();
        assert_eq!(&*field.bytes, b"ax");
        field.key(30, false, true, 0).unwrap();
        field.key(43, false, false, 0).unwrap();
        assert_eq!(&*field.bytes, b"\\");
        assert_eq!(path_chars(&field.bytes, false).collect::<String>(), r"\");
    }

    #[test]
    fn fields_grow_past_a_page_without_losing_input() {
        let mut field = Field::new(&[b'a'; 4096]).unwrap();
        field.key(48, false, false, 0).unwrap();
        assert_eq!(&field.bytes[..4096], &[b'a'; 4096]);
        assert_eq!(&field.bytes[4096..], b"b");
        assert_eq!(field.cursor.caret, 4097);
    }

    #[test]
    fn hit_testing_uses_scrolled_indices_and_excludes_empty_rows() {
        let layout = Layout::new(WIDTH, HEIGHT);
        let body = layout.body();
        let x = (body.x + 1) as i32;
        assert!(matches!(
            layout.hit(x, body.y as i32, 12, 13),
            Some(Target::Row(12))
        ));
        assert!(
            layout
                .hit(x, (body.y + body.height - 1) as i32, 12, 13)
                .is_none()
        );
        assert!(
            layout
                .hit(WIDTH as i32 - 1, body.y as i32, 12, 13)
                .is_none()
        );
    }
}
