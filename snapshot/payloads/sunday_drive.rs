#![no_std]

mod app_menu;
#[path = "sunday_drive/art.rs"]
mod art;
#[path = "lib/buffer.rs"]
mod buffer;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
#[path = "sunday_drive/save.rs"]
mod save;
#[path = "sunday_drive/snapshot.rs"]
mod snapshot;
#[path = "lib/staged_file.rs"]
mod staged_file;
use buffer as storage;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;
#[path = "sunday_drive/view.rs"]
mod view;
#[path = "sunday_drive/world.rs"]
mod world;

use app_menu::{Input, MenuBar, point};
use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, UploadError, Watchdog, WindowEvents};
use gultall_syscall as p;
use view::{Action, Layout, MENUS, Mode};
use world::{Job, Keys, Scene, Sign, Terrain, Vehicle, World};

const ICON: &[u8] = include_bytes!("../config/icons/sunday-drive.png");
const SIZE: (usize, usize) = (988, 722);
const _: () = assert!(ICON.len() + HEADER + b"Sunday Drive".len() <= PACKET);
const FRAME: u64 = 33_333_333;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Drive,
    Pause,
    Remove,
    Road,
    Erase,
    Terrain(Terrain),
    Sign(Sign),
    Add(Vehicle),
}

impl Tool {
    fn mode(self) -> Mode {
        match self {
            Self::Drive | Self::Pause | Self::Remove => Mode::Play,
            Self::Add(_) => Mode::Add,
            _ => Mode::Build,
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Self::Drive => {
                "Click a vehicle to drive it, right-click to pause it, or click a light to flip it."
            }
            Self::Pause => "Click a vehicle to pause or resume it.",
            Self::Remove => "Click a vehicle to take it off the table.",
            Self::Road => "Drag to lay road. Road pieces connect as you draw.",
            Self::Erase => "Drag to erase road. Move vehicles off the piece first.",
            Self::Terrain(_) => "Drag to paint scenery. Roads over water become bridges.",
            Self::Sign(Sign::None) => "Click a road to remove its sign, light or roadblock.",
            Self::Sign(Sign::Light) => {
                "Click a road to place a light, or click an existing light to flip it."
            }
            Self::Sign(Sign::Stop) => "Click a road to put a stop sign there.",
            Self::Sign(Sign::Block) => "Click an empty road to close it. Use No sign to reopen it.",
            Self::Add(Vehicle::Boat) => "Click open water to launch a boat.",
            Self::Add(_) => "Click an open road to place this vehicle.",
        }
    }

    fn paints(self) -> bool {
        matches!(self, Self::Road | Self::Erase | Self::Terrain(_))
    }
}

#[derive(Clone, Copy)]
enum FileAction {
    Save,
    Open,
}

struct Window {
    art: art::Art,
    size: (usize, usize),
    world: World,
    keys: Keys,
    tool: Tool,
    menu: MenuBar,
    mode_popup: Option<Mode>,
    hover_vehicle: Option<Vehicle>,
    notice: Option<&'static str>,
    pending: Option<FileAction>,
    pressed: Option<Action>,
    brush: bool,
    last_tile: Option<usize>,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new(art: art::Art) -> Self {
        Self {
            art,
            size: SIZE,
            world: World::new(Scene::Town, 2026),
            keys: Keys::default(),
            tool: Tool::Drive,
            menu: MenuBar::new(),
            mode_popup: None,
            hover_vehicle: None,
            notice: None,
            pending: None,
            pressed: None,
            brush: false,
            last_tile: None,
            closed: false,
            dirty: true,
        }
    }

    fn action(&mut self, action: Action) {
        self.notice = None;
        match action {
            Action::Tool(tool) => self.tool = tool,
            Action::Scene(scene) => {
                let seed = if scene == Scene::Random {
                    p::monotonic_time()
                } else {
                    2026 + scene as u64
                };
                self.world = World::new(scene, seed);
                self.keys = Keys::default();
                self.tool = if scene == Scene::Blank {
                    Tool::Road
                } else {
                    Tool::Drive
                };
            }
            Action::ToggleModes => {
                self.mode_popup = if self.mode_popup.is_some() {
                    None
                } else {
                    Some(self.tool.mode())
                };
                self.hover_vehicle = None;
                self.keys = Keys::default();
            }
            Action::Mode(mode) => {
                self.mode_popup = None;
                if mode != self.tool.mode() {
                    self.tool = mode.default_tool();
                }
            }
            Action::Save => self.pending = Some(FileAction::Save),
            Action::Open => self.pending = Some(FileAction::Open),
            Action::Exit => self.closed = true,
            Action::Dispatch => {
                if !self.world.dispatch()
                    && !matches!(self.world.rescue_job(), Some(Job::Dispatch | Job::Winch))
                {
                    self.notice = Some("There are no wrecks ready to tow.");
                }
            }
            Action::Hook => {
                self.notice = Some(if self.world.hook() {
                    "Tow hook switched."
                } else {
                    "Drive a tow truck close to a wreck, then use the hook."
                });
            }
        }
        self.dirty = true;
    }

    fn board(&mut self, layout: Layout, at: (usize, usize), tool: Tool) {
        let Some(pos) = layout.world_point(at) else {
            return;
        };
        let Some(tile) = pos.tile() else { return };
        self.notice = None;
        if matches!(tool, Tool::Drive | Tool::Sign(Sign::Light))
            && let Some(light) = layout.light_at(&self.world, at)
        {
            self.flip_light(light);
            return;
        }
        let nearest = || {
            self.world
                .cars
                .iter()
                .enumerate()
                .filter_map(|(id, car)| {
                    let car = car.filter(|car| !car.job.rescue())?;
                    let dx = pos.0 - car.pos.0;
                    let dy = pos.1 - car.pos.1;
                    let distance = dx * dx + dy * dy;
                    (distance < 103 * 103).then_some((distance, id))
                })
                .min()
                .map(|(_, id)| id)
        };
        match tool {
            Tool::Road | Tool::Erase | Tool::Terrain(_) => self.paint_to(tile),
            Tool::Drive => {
                if let Some(id) = nearest() {
                    self.world.drive(id);
                    if self.world.cars[id].is_some_and(|car| car.wreck) {
                        self.notice =
                            Some("This vehicle is wrecked. Send a tow truck or clear the pileups.");
                    }
                }
            }
            Tool::Pause => {
                if let Some(car) = nearest().and_then(|id| self.world.cars[id].as_mut()) {
                    car.paused = !car.paused;
                    car.stalled = 0;
                    car.speed = 0;
                    self.notice = Some(if car.paused {
                        "Vehicle paused."
                    } else {
                        "Vehicle moving again."
                    });
                }
            }
            Tool::Remove => {
                if let Some(id) = nearest() {
                    self.world.remove(id);
                    self.notice = Some("Vehicle removed.");
                }
            }
            Tool::Sign(sign) => {
                if !self.world.tiles[tile].road {
                    self.notice = Some("Choose a road for a sign, light or roadblock.");
                } else if sign == Sign::Light && self.world.tiles[tile].sign == Sign::Light {
                    self.flip_light(tile);
                } else if !self.world.set_sign(tile, sign) {
                    self.notice = Some("Move vehicles off this road before closing it.");
                }
            }
            Tool::Add(kind) => {
                if self.world.spawn(kind, tile).is_none() {
                    self.notice = Some(if kind == Vehicle::Boat {
                        "Choose open water away from bridges and boats, or remove a vehicle."
                    } else {
                        "Choose an open road or take a vehicle off the table."
                    });
                }
            }
        }
        self.dirty = true;
    }

    fn flip_light(&mut self, tile: usize) {
        self.world.flip_light(tile);
        self.notice = Some(if self.world.tiles[tile].light_vertical() {
            "Green for north and south."
        } else {
            "Green for east and west."
        });
        self.dirty = true;
    }

    fn paint_to(&mut self, tile: usize) {
        let start = self.last_tile.replace(tile).unwrap_or(tile);
        let (mut x, mut y) = ((start % world::COLS) as i32, (start / world::COLS) as i32);
        let (end_x, end_y) = ((tile % world::COLS) as i32, (tile / world::COLS) as i32);
        let (dx, dy) = ((end_x - x).abs(), (end_y - y).abs());
        let (sx, sy) = ((end_x - x).signum(), (end_y - y).signum());
        let mut error = dx - dy;
        // Visit both cells at a corner so a fast diagonal drag lays connected road.
        loop {
            self.paint_cell(y as usize * world::COLS + x as usize);
            if (x, y) == (end_x, end_y) {
                break;
            }
            let twice = 2 * error;
            if twice > -dy {
                error -= dy;
                x += sx;
                if twice < dx {
                    self.paint_cell(y as usize * world::COLS + x as usize);
                }
            }
            if twice < dx {
                error += dx;
                y += sy;
            }
        }
    }

    fn paint_cell(&mut self, tile: usize) {
        match self.tool {
            Tool::Road | Tool::Erase => {
                if !self.world.edit(tile, self.tool == Tool::Road) {
                    self.notice = Some("Move the vehicle before erasing this road.");
                }
            }
            Tool::Terrain(terrain) if !self.world.paint(tile, terrain) => {
                self.notice = Some("Move the boat before filling in this water.");
            }
            _ => {}
        }
    }

    fn reset_input(&mut self) {
        self.keys = Keys::default();
        self.brush = false;
        self.last_tile = None;
        self.pressed = None;
        self.mode_popup = None;
        self.hover_vehicle = None;
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let previous = self.menu;
        let input = self.menu.event(MENUS, self.size, op, a, b);
        self.dirty |= !self.menu.same_view(&previous);
        match input {
            Input::Action(action) => {
                self.reset_input();
                self.action(action);
                return Ok(());
            }
            Input::Consumed => {
                let popup = self.mode_popup;
                if self.menu.is_open() || previous.is_open() || op == WINDOW_MENU_DISMISS {
                    self.reset_input();
                }
                self.dirty |= popup != self.mode_popup;
                return Ok(());
            }
            Input::Pass => {}
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a <= 4096 && b <= 4096 && a * b <= 4 * 1024 * 1024 =>
            {
                self.size = (a as usize, b as usize);
                self.reset_input();
                self.dirty = true;
            }
            WINDOW_RESET => self.reset_input(),
            WINDOW_BUTTON_CANCEL if a & 1 != 0 => {
                self.brush = false;
                self.last_tile = None;
                self.pressed = None;
            }
            WINDOW_KEY if let Some(mode) = self.mode_popup => {
                match (a, b) {
                    (103, 1 | 2) => self.mode_popup = Some(mode.shift(-1)),
                    (108, 1 | 2) => self.mode_popup = Some(mode.shift(1)),
                    (28, 1) => self.action(Action::Mode(mode)),
                    (1, 1) => self.mode_popup = None,
                    _ => {}
                }
                self.dirty = true;
            }
            WINDOW_KEY => {
                let down = b != 0;
                match a {
                    103 => self.keys.up = down,
                    108 => self.keys.down = down,
                    105 => self.keys.left = down,
                    106 => self.keys.right = down,
                    57 if b == 1 => self.action(Action::Hook),
                    1 if b == 1 => self.action(Action::Tool(Tool::Drive)),
                    _ => {}
                }
            }
            WINDOW_MOTION => {
                let layout = Layout::new(self.size);
                let at = point(a);
                let hit = at
                    .and_then(|at| layout.action(at, self.tool.mode(), self.mode_popup.is_some()));
                if self.mode_popup.is_some() {
                    if let Some(Action::Mode(mode)) = hit {
                        self.dirty |= self.mode_popup != Some(mode);
                        self.mode_popup = Some(mode);
                    }
                } else {
                    let hover = if let Some(Action::Tool(Tool::Add(kind))) = hit {
                        Some(kind)
                    } else {
                        None
                    };
                    self.dirty |= self.hover_vehicle != hover;
                    self.hover_vehicle = hover;
                    if self.brush {
                        if let Some(at) = at.filter(|&at| layout.world_point(at).is_some()) {
                            self.board(layout, at, self.tool);
                        } else {
                            self.last_tile = None;
                        }
                    }
                }
            }
            WINDOW_BUTTON => {
                let layout = Layout::new(self.size);
                let at = point(a);
                let button = b as u32;
                let down = (b >> 32) & 1 != 0;
                let hit = at
                    .and_then(|at| layout.action(at, self.tool.mode(), self.mode_popup.is_some()));
                if button == u32::from(p::BTN_LEFT) {
                    if down {
                        self.pressed = hit;
                        if hit.is_none() {
                            if self.mode_popup.take().is_some() {
                                self.dirty = true;
                            } else if let Some(at) = at {
                                self.brush = self.tool.paints() && layout.world_point(at).is_some();
                                self.board(layout, at, self.tool);
                            }
                        } else {
                            self.dirty = true;
                        }
                    } else {
                        self.brush = false;
                        self.last_tile = None;
                        if let Some(action) = self.pressed.take() {
                            self.dirty = true;
                            if hit == Some(action) {
                                self.action(action);
                            }
                        }
                    }
                } else if button == u32::from(p::BTN_LEFT) + 1
                    && down
                    && let Some(at) = at
                {
                    if self.mode_popup.take().is_some() {
                        self.dirty = true;
                    } else {
                        self.board(layout, at, Tool::Pause);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn open_world(window: &mut Window, current: &mut Buffer<u8>, path: &[u8]) -> Result<()> {
    let mut next = Buffer::new();
    if !path.starts_with(b"/") {
        next = fs::current_directory()?;
        if !next.ends_with(b"/") {
            next.append(b"/")?;
        }
    }
    next.append(path)?;
    window.world = save::load(&next)?;
    window.tool = Tool::Drive;
    window.reset_input();
    window.notice = Some("World opened.");
    *current = next;
    Ok(())
}

fn show_file_dialog(
    client: &Client<Window>,
    font: &mut gultall_text::Font,
    home: Option<&[u8]>,
    path: &mut Buffer<u8>,
    action: FileAction,
) -> Result<()> {
    use ui_dialogs::{Mode, Picker};

    let (directory, filename) = ui_dialogs::split(path);
    match action {
        FileAction::Open => {
            let Some(selection) = ui_dialogs::pick(
                client,
                font,
                "Open World",
                Mode::OpenFiltered(&[gultall_ui::Filter {
                    label: "Sunday Drive worlds (*.sunday)",
                    extensions: &[b"sunday"],
                }]),
                home,
                directory,
                b"",
            )?
            else {
                return Ok(());
            };
            open_world(&mut client.state.borrow_mut(), path, selection.path())?;
        }
        FileAction::Save => {
            let picker = Picker::new(
                "Save World",
                Mode::Save("Sunday Drive world (*.sunday)", "sunday"),
                home,
                directory,
                if filename.is_empty() {
                    b"Sunday Drive.sunday"
                } else {
                    filename
                },
                ui_dialogs::lease(client),
            )?;
            let Some((selection, target)) =
                ui_dialogs::pick_prepared(client, font, picker, |path| {
                    save::replacement(path).map(Some)
                })?
            else {
                return Ok(());
            };
            let mut next = Buffer::new();
            next.append(selection.path())?;
            let mut window = client.state.borrow_mut();
            save::save(&next, &window.world, target.as_ref())?;
            window.notice = Some("World saved.");
            *path = next;
        }
    }
    Ok(())
}

fn run(startup: &p::Startup, world: Option<&[u8]>) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: the entry thread retains the validated startup environment through join.
    unsafe { environment.from_startup(startup) }?;
    let home = environment
        .get(b"HOME")?
        .filter(|path| path.starts_with(b"/"));
    let mut font = ui_font::open(home, 2 * 1024 * 1024, 256 * 1024)?;
    let mut file_path = Buffer::new();
    let mut window = Window::new(art::Art::load()?);
    let mut open_error = world.and_then(|path| open_world(&mut window, &mut file_path, path).err());
    let watchdog = Watchdog::start()?;
    let client = Client::connect_bulk_options(
        directory.0,
        window,
        CONNECTION_SERIAL
            | CONNECTION_FIT_INITIAL_WINDOW
            | CONNECTION_BUTTON_CANCEL
            | CONNECTION_SURFACE,
    )?;
    client.open_configured(b"Sunday Drive", ICON, SIZE)?;
    let mut drawing: Option<Mapping> = None;
    let mut next_frame = p::monotonic_time().saturating_add(FRAME);
    let mut next_keepalive = 0;
    let mut use_shared = client.uses_shared();
    let mut menu_open = false;
    loop {
        for _ in 0..48 {
            if !client.poll_event()? {
                break;
            }
        }
        watchdog.check()?;
        let open = {
            let state = client.state.borrow();
            state.menu.is_open() || state.mode_popup.is_some()
        };
        if open != menu_open {
            client.set_menu_state(open)?;
            menu_open = open;
        }
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let pending = {
            let mut window = client.state.borrow_mut();
            if window.closed {
                return Ok(());
            }
            // Publish the closed menu before putting up a modal dialog.
            if window.dirty {
                None
            } else {
                window.pending.take()
            }
        };
        if let Some(action) = pending {
            if let Err(error) = show_file_dialog(&client, &mut font, home, &mut file_path, action) {
                let title = match action {
                    FileAction::Open => "Open World",
                    FileAction::Save => "Save World",
                };
                let _ = ui_dialogs::file_error(&client, &mut font, title, error);
            }
            client.state.borrow_mut().dirty = true;
            next_frame = p::monotonic_time().saturating_add(FRAME);
            continue;
        }
        let (w, h, pixels) = {
            let mut window = client.state.borrow_mut();
            if window.closed {
                return Ok(());
            }
            if now >= next_frame {
                let keys = window.keys;
                let steps = (1 + (now - next_frame) / FRAME).min(3);
                for _ in 0..steps {
                    window.world.step(keys);
                }
                window.dirty = true;
                next_frame = next_frame.saturating_add(FRAME * steps).max(now);
            }
            if !core::mem::take(&mut window.dirty) {
                drop(window);
                sleep(
                    next_frame
                        .saturating_sub(p::monotonic_time())
                        .clamp(1, 8_000_000),
                )?;
                continue;
            }
            let (w, h) = window.size;
            if drawing.as_ref().is_none_or(|frame| frame.size / 4 < w * h) {
                drawing = Some(Mapping::new(w * h * 4)?);
            }
            let frame = drawing.as_mut().unwrap();
            // SAFETY: the worker exclusively owns the drawing mapping. Its size was checked above.
            let pixels =
                unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
            view::draw(&window, pixels, &mut font)?;
            (w, h, &*pixels)
        };
        let serial = client.configure_serial();
        if use_shared {
            match client.publish_shared(true, |surface, _| {
                if client.configure_serial() != serial || surface.len() != pixels.len() {
                    return Err(STALE_CONFIGURE);
                }
                surface.copy_from_slice(pixels);
                Ok(None)
            }) {
                Ok(_) => {
                    if let Some(code) = open_error.take() {
                        ui_dialogs::file_error(&client, &mut font, "Open World", code)?;
                    }
                    continue;
                }
                Err(UploadError::Local(-95) | UploadError::Rejected(-95)) => use_shared = false,
                Err(UploadError::Local(-12 | -16) | UploadError::Rejected(-12 | -16)) => {}
                Err(error) if error.errno() == STALE_CONFIGURE => {
                    client.state.borrow_mut().dirty = true;
                    continue;
                }
                Err(_) if client.state.borrow().closed => return Ok(()),
                Err(error) => return Err(error.errno()),
            }
        }
        match client.present(w, h, |index| pixels[index]) {
            Ok(()) => {
                if let Some(code) = open_error.take() {
                    ui_dialogs::file_error(&client, &mut font, "Open World", code)?;
                }
            }
            Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
            Err(_) if client.state.borrow().closed => return Ok(()),
            result => result?,
        }
    }
}

entry!(sunday_entry, worker);
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: the entry thread owns the validated startup record until this worker joins.
    let startup = unsafe { &*(startup as *const p::Startup) };
    // SAFETY: the startup argument strings share the retained record's lifetime.
    let first = unsafe { argument(startup, 1) };
    let world = match (startup.argc, first) {
        (1, _) | (2, Some(b"--")) => None,
        (2, Some(path)) if !path.starts_with(b"-") => Some(path),
        // SAFETY: argument checks the index against the retained startup record.
        (3, Some(b"--")) => unsafe { argument(startup, 2) },
        _ => {
            log(b"usage: sunday-drive [--] [PATH]\n");
            // SAFETY: parsing borrowed the startup record and owns no resources.
            unsafe { p::thread_exit(2) }
        }
    };
    let result = run(startup, world);
    if result.is_err() {
        log(b"sunday-drive: could not open or update the window\n");
    }
    // SAFETY: run has released its thread-local resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(sunday_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: entry owns the worker join handle and retains the startup record.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("sunday-drive", info)
}
