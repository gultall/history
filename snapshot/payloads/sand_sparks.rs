#![no_std]

#[allow(dead_code)]
mod app_menu;
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "sand_sparks/document.rs"]
mod document;
#[allow(dead_code)]
#[path = "lib/fs.rs"]
mod fs;
#[path = "lib/staged_file.rs"]
mod staged_file;
mod ui_dialogs;
#[allow(dead_code)]
#[path = "lib/ui_font.rs"]
mod ui_font;
#[path = "sand_sparks/view.rs"]
mod view;
#[path = "sand_sparks/world.rs"]
mod world;

use app_menu::{Input, Item, Menu, MenuBar, point};
use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, UploadError, Watchdog, WindowEvents};
use gultall_syscall as p;
use view::{Layout, Painter};
use world::{HEIGHT, Kind, Scene, Scratch, WIDTH, World};

const TITLE: &[u8] = b"Sand & Sparks";
const INITIAL: (usize, usize) = (920, 635);
const FRAME_TIME: u64 = 16_666_667;
const PREVIEW_W: usize = WIDTH / 4;
const PREVIEW_H: usize = HEIGHT / 4;
const SCENE_CARDS: usize = Scene::ALL.len() + 1;

#[derive(Clone, Copy, Default)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn bottom(self) -> usize {
        self.y + self.h
    }

    fn contains(self, (x, y): (usize, usize)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.bottom()
    }

    fn inset(self, n: usize) -> Self {
        Self {
            x: self.x + n,
            y: self.y + n,
            w: self.w.saturating_sub(2 * n),
            h: self.h.saturating_sub(2 * n),
        }
    }

    fn fit(self, horizontal: usize, vertical: usize) -> Self {
        let scale = (self.w / horizontal).min(self.h / vertical);
        let (w, h) = (horizontal * scale, vertical * scale);
        Self {
            x: self.x + (self.w - w) / 2,
            y: self.y + (self.h - h) / 2,
            w,
            h,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Action {
    Exit,
    Material(usize),
    Size,
    Eraser,
    Pause,
    Undo,
    New,
    Scenes,
    Save,
    Open,
    Back,
    Card(usize),
}

impl Action {
    const CONTROLS: [Self; 4] = [Self::Size, Self::Eraser, Self::Pause, Self::Undo];
}

const SCENES_ITEM: Item<'static, Action> = Item {
    icon: crate::app_menu::MenuIcon::Generic,
    label: "Scenes…",
    action: Some(Action::Scenes),
    shortcut: None,
};
const OPEN_ITEM: Item<'static, Action> = Item {
    icon: crate::app_menu::MenuIcon::Folder,
    label: "Open World…",
    action: Some(Action::Open),
    shortcut: Some(app_menu::Shortcut::ctrl(24, false, "Ctrl+O")),
};
const SAVE_ITEM: Item<'static, Action> = Item {
    icon: crate::app_menu::MenuIcon::Save,
    label: "Save World…",
    action: Some(Action::Save),
    shortcut: Some(app_menu::Shortcut::ctrl(31, false, "Ctrl+S")),
};

const APPLICATION: Menu<Action> = crate::app_menu::application!(
    "Sand & Sparks",
    crate::app_menu::metadata!(
        "Experiment with falling particles.",
        "../build/about-sand-sparks.rgba"
    ),
    Action::Exit,
);
const WORLD_MENU: &[Menu<Action>] = &[
    APPLICATION,
    Menu {
        about: None,
        label: "World",
        parent: None,
        mnemonic: b'w',
        items: &[
            SCENES_ITEM,
            OPEN_ITEM,
            SAVE_ITEM,
            Item {
                icon: crate::app_menu::MenuIcon::New,
                label: "New World",
                action: Some(Action::New),
                shortcut: Some(app_menu::Shortcut::ctrl(49, false, "Ctrl+N")),
            },
        ],
    },
];
const SCENE_MENU: &[Menu<Action>] = &[
    APPLICATION,
    Menu {
        about: None,
        label: "World",
        parent: None,
        mnemonic: b'w',
        items: &[
            SCENES_ITEM,
            OPEN_ITEM,
            SAVE_ITEM,
            Item {
                icon: crate::app_menu::MenuIcon::Generic,
                label: "Restart Scene",
                action: Some(Action::New),
                shortcut: Some(app_menu::Shortcut::ctrl(49, false, "Ctrl+N")),
            },
        ],
    },
];

type Preview = [u32; PREVIEW_W * PREVIEW_H];

fn render_preview(world: &World) -> Preview {
    core::array::from_fn(|i| {
        let x = (i % PREVIEW_W) * 4;
        let y = (i / PREVIEW_W) * 4;
        // Keep isolated materials and sources visible in thumbnails.
        for dy in 0..4 {
            for dx in 0..4 {
                let color = world.color(x + dx, y + dy);
                if color & 0x00ff_0000 >= 0x0030_0000 {
                    return color;
                }
            }
        }
        world.color(x, y)
    })
}

#[derive(Clone, Copy)]
enum Request {
    Open,
    Save,
}

struct Window {
    world: World,
    before: World,
    undo: bool,
    scene: Option<Scene>,
    before_scene: Option<Scene>,
    material: Kind,
    large: bool,
    eraser: bool,
    source: bool,
    last_material_click: Option<(usize, u64)>,
    double_click_ns: u64,
    menu: MenuBar,
    paused: bool,
    size: (usize, usize),
    pointer: Option<(usize, usize)>,
    press: Option<Action>,
    painting: bool,
    last_cell: Option<(usize, usize)>,
    scenes_open: bool,
    path: Buffer<u8>,
    request: Option<Request>,
    previews: [Preview; SCENE_CARDS],
    note: Option<&'static str>,
    dirty: bool,
    canvas_dirty: bool,
    closed: bool,
}

impl Window {
    fn new() -> Self {
        Self {
            world: World::blank(),
            before: World::blank(),
            undo: false,
            scene: None,
            before_scene: None,
            material: Kind::Sand,
            large: false,
            eraser: false,
            source: false,
            last_material_click: None,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            menu: MenuBar::new(),
            paused: false,
            size: INITIAL,
            pointer: None,
            press: None,
            painting: false,
            last_cell: None,
            scenes_open: false,
            path: Buffer::new(),
            request: None,
            previews: [[0; PREVIEW_W * PREVIEW_H]; SCENE_CARDS],
            note: None,
            dirty: true,
            canvas_dirty: false,
            closed: false,
        }
    }

    fn snapshot(&mut self) {
        self.before.clone_from(&self.world);
        self.before_scene = self.scene;
        self.undo = true;
    }

    fn show_scenes(&mut self) {
        let mut preview = World::blank();
        for (thumb, scene) in self.previews.iter_mut().zip(Scene::ALL) {
            preview.load_scene(scene);
            *thumb = render_preview(&preview);
        }
        preview.clear();
        self.previews[Scene::ALL.len()] = render_preview(&preview);
        self.scenes_open = true;
    }

    fn open(&mut self, path: Buffer<u8>) -> Result<()> {
        let mut world = World::blank();
        document::load(&path, &mut world)?;
        self.snapshot();
        self.world = world;
        self.path = path;
        self.scene = None;
        self.paused = true;
        self.scenes_open = false;
        self.note = Some("World opened. Press Play to continue.");
        self.dirty = true;
        Ok(())
    }

    fn control(&self, action: Action) -> (&'static str, bool, bool) {
        match action {
            Action::Size if self.large => ("Big Brush", false, true),
            Action::Size => ("Small Brush", false, true),
            Action::Eraser => ("Eraser", self.eraser, true),
            Action::Pause if self.paused => ("Play", true, true),
            Action::Pause => ("Pause", false, true),
            Action::Undo => ("Undo", false, self.undo),
            _ => ("", false, false),
        }
    }

    fn menus(&self) -> &'static [Menu<Action>] {
        if self.scene.is_some() {
            SCENE_MENU
        } else {
            WORLD_MENU
        }
    }

    fn tip(&self) -> &'static str {
        if self.source {
            return "Click the canvas to place a source.";
        }
        if self.material.source().is_some() && !self.eraser {
            return "Double-click Water or Lava for a source.";
        }
        if self.material.seed() && !self.eraser {
            return "Plant a row of seeds by dragging.";
        }
        if self.material == Kind::Slime && !self.eraser {
            return "Slime clumps sand and dissolves in water.";
        }
        match self.scene {
            Some(Scene::Forest) => "Light the trees. Try stopping the fire with water.",
            Some(Scene::Flood) => "Erase a gap in the wooden dam.",
            Some(Scene::Volcano) => "Dig a path for lava or cool it with water.",
            None => "Pick a material, then drag on the canvas.",
        }
    }

    fn radius(&self) -> isize {
        if self.source {
            0
        } else if self.large {
            6
        } else {
            2
        }
    }

    fn interactive(&self) -> bool {
        self.size.0 >= 340 && self.size.1 >= 290
    }

    fn hit(&self, at: (usize, usize), layout: &Layout) -> Option<Action> {
        if !self.interactive() {
            return None;
        }
        if self.scenes_open {
            if layout.back.contains(at) {
                return Some(Action::Back);
            }
            return layout
                .cards
                .iter()
                .position(|r| r.bottom() <= self.size.1 && r.contains(at))
                .map(Action::Card);
        }
        if let Some(i) = layout.tools.iter().position(|r| r.contains(at)) {
            return Some(Action::Material(i));
        }
        Action::CONTROLS
            .into_iter()
            .zip(layout.actions)
            .find_map(|(action, r)| (r.contains(at) && self.control(action).2).then_some(action))
    }

    fn hover(&self, action: Action, layout: &Layout) -> bool {
        self.pointer.and_then(|at| self.hit(at, layout)) == Some(action)
    }

    fn activate(&mut self, action: Action) {
        self.note = None;
        if !matches!(action, Action::Material(_)) {
            self.last_material_click = None;
        }
        match action {
            Action::Material(i) => {
                let now = p::monotonic_time();
                let selected_source = self.source && self.material == Kind::MATERIALS[i];
                self.material = Kind::MATERIALS[i];
                self.eraser = false;
                let double_click = self
                    .last_material_click
                    .take()
                    .is_some_and(|(previous, at)| {
                        previous == i && now.saturating_sub(at) <= self.double_click_ns
                    });
                self.source = false;
                if !selected_source && self.material.source().is_some() {
                    self.source = double_click;
                    if !double_click {
                        self.last_material_click = Some((i, now));
                    }
                }
            }
            Action::Size => self.large = !self.large,
            Action::Eraser => {
                self.eraser = !self.eraser;
                self.source = false;
            }
            Action::Pause => self.paused = !self.paused,
            Action::Undo => {
                if self.undo {
                    core::mem::swap(&mut self.world, &mut self.before);
                    self.scene = self.before_scene;
                    self.undo = false;
                    self.paused = true;
                    self.note = Some("Rewound. Press Play to try again.");
                }
            }
            Action::Exit => self.closed = true,
            Action::New => {
                self.snapshot();
                self.reset_world(self.scene);
            }
            Action::Scenes => self.show_scenes(),
            Action::Save => self.request = Some(Request::Save),
            Action::Open => self.request = Some(Request::Open),
            Action::Back => self.scenes_open = false,
            Action::Card(i) => {
                self.snapshot();
                self.reset_world(Scene::ALL.get(i).copied());
            }
        }
        self.dirty = true;
    }

    fn reset_world(&mut self, scene: Option<Scene>) {
        self.scene = scene;
        self.scenes_open = false;
        self.path.clear();
        self.eraser = false;
        self.source = false;
        self.paused = false;
        if let Some(scene) = scene {
            self.world.load_scene(scene);
        } else {
            self.world.clear();
            self.material = Kind::Sand;
        }
    }

    fn stop_pointer(&mut self) {
        self.pointer = None;
        self.press = None;
        self.painting = false;
        self.last_cell = None;
        self.last_material_click = None;
    }

    fn stroke(&mut self, at: (usize, usize)) {
        let kind = if self.eraser {
            Kind::Empty
        } else {
            self.material
        };
        let radius = self.radius();
        // Pointer reports can be coalesced by the compositor. Fill the gap in
        // grid coordinates so a fast drag can still draw a continuous dam.
        let (sx, sy) = self.last_cell.unwrap_or(at);
        let (mut x, mut y) = (sx as isize, sy as isize);
        let (end_x, end_y) = (at.0 as isize, at.1 as isize);
        let dx = (end_x - x).abs();
        let dy = -(end_y - y).abs();
        let mut error = dx + dy;
        loop {
            self.canvas_dirty |= self.world.stamp((x as usize, y as usize), radius, kind);
            if (x, y) == (end_x, end_y) {
                break;
            }
            let twice = 2 * error;
            if twice >= dy {
                error += dy;
                x += (end_x - x).signum();
            }
            if twice <= dx {
                error += dx;
                y += (end_y - y).signum();
            }
        }
        self.last_cell = Some(at);
    }

    fn pointer_event(&mut self, op: u64, a: u64, b: u64) {
        let layout = Layout::new(self.size);
        let pointer = point(a).filter(|&(x, y)| x < self.size.0 && y < self.size.1);
        let action = pointer.and_then(|at| self.hit(at, &layout));
        let cell_at = |point: Option<(usize, usize)>| {
            if self.interactive() && !self.scenes_open {
                point.and_then(|at| layout.cell(at))
            } else {
                None
            }
        };
        let cell = cell_at(pointer);
        self.canvas_dirty |= cell != cell_at(self.pointer);
        self.dirty |= action != self.pointer.and_then(|at| self.hit(at, &layout));
        self.pointer = pointer;
        if op == WINDOW_MOTION {
            if self.painting {
                if let Some(at) = cell {
                    self.stroke(at);
                } else {
                    self.last_cell = None;
                }
            }
            return;
        }
        if (b >> 32) & 1 != 0 {
            self.press = action;
            if !matches!(action, Some(Action::Material(_))) {
                self.last_material_click = None;
            }
            if let Some(at) = cell {
                self.snapshot();
                self.note = None;
                if self.source {
                    if let Some(source) = self.material.source() {
                        self.world.place_source(at, source);
                    }
                } else {
                    self.painting = true;
                    self.stroke(at);
                }
                self.dirty = true;
            }
        } else {
            if self.painting
                && let Some(at) = cell
            {
                self.stroke(at);
            }
            self.painting = false;
            self.last_cell = None;
            if let Some(pressed) = self.press.take()
                && action == Some(pressed)
            {
                self.activate(pressed);
            }
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        let previous = self.menu;
        let menus = self.menus();
        let input = self.menu.event(menus, self.size, op, a, b);
        self.dirty |= !self.menu.same_view(&previous);
        match input {
            Input::Action(action) => {
                self.stop_pointer();
                self.activate(action);
                return Ok(());
            }
            Input::Consumed => {
                self.dirty |= self.pointer.is_some();
                self.stop_pointer();
                return Ok(());
            }
            Input::Pass => {}
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => {
                self.stop_pointer();
                self.dirty = true;
            }
            WINDOW_BUTTON_CANCEL if a & 1 != 0 => {
                self.stop_pointer();
                self.dirty = true;
            }
            WINDOW_CONFIGURE
                if a != 0
                    && b != 0
                    && a.checked_mul(b).is_some_and(|n| n <= isize::MAX as u64 / 4) =>
            {
                self.size = (a as usize, b as usize);
                self.stop_pointer();
                self.dirty = true;
            }
            WINDOW_BUTTON if b as u32 == p::BTN_LEFT as u32 => self.pointer_event(op, a, b),
            WINDOW_CLICK_INTERVAL if a != self.double_click_ns => {
                self.double_click_ns = a;
                self.last_material_click = None;
            }
            WINDOW_MOTION => self.pointer_event(op, a, b),
            WINDOW_KEY if a == 1 && b == 1 && self.scenes_open => {
                self.scenes_open = false;
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: the worker only borrows the native startup data retained by entry.
    unsafe { environment.from_startup(startup) }?;
    let home = environment
        .get(b"HOME")?
        .filter(|path| path.starts_with(b"/"));
    let mut font = ui_font::open(home, 2 * 1024 * 1024, 256 * 1024)?;
    let mut window = Window::new();
    // SAFETY: the native startup record and its counted arguments remain live through join.
    let first = unsafe { argument(startup, 1) };
    let path = if first == Some(b"--") {
        // SAFETY: same startup record. The accessor checks the argument index.
        unsafe { argument(startup, 2) }
    } else {
        first
    };
    let mut open_error = path.and_then(|path| {
        document::path(path, home)
            .and_then(|path| window.open(path))
            .err()
    });
    let watchdog = Watchdog::start()?;
    let client = Client::connect_bulk_options(
        directory.0,
        window,
        CONNECTION_LOCK_STATE
            | CONNECTION_SERIAL
            | CONNECTION_FIT_INITIAL_WINDOW
            | CONNECTION_SURFACE
            | CONNECTION_CLICK_TIMING
            | CONNECTION_BUTTON_CANCEL,
    )?;
    client.open_configured(
        TITLE,
        include_bytes!("../config/icons/sand-sparks.png"),
        INITIAL,
    )?;
    let mut scratch: Scratch = [false; WIDTH * HEIGHT];
    let mut drawing: Option<Mapping> = None;
    let mut chrome_revision = None;
    let mut next_frame = p::monotonic_time();
    let mut next_keepalive = 0;
    let mut menu_open = false;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        // Bound input work per iteration so quick drags cannot starve physics.
        for _ in 0..32 {
            if !client.poll_event()? {
                break;
            }
        }
        let open = client.state.borrow().menu.is_open();
        if open != menu_open {
            client.set_menu_state(open)?;
            menu_open = open;
        }
        let request = client.state.borrow_mut().request.take();
        if let Some(request) = request {
            if let Err(error) = document::dialog(&client, &mut font, home, request)
                && !client.state.borrow().closed
            {
                ui_dialogs::file_error(&client, &mut font, request.title(), error)?;
            }
            continue;
        }
        let now = p::monotonic_time();
        let publish = {
            let mut window = client.state.borrow_mut();
            if window.closed {
                return Ok(());
            }
            let frame_due = now >= next_frame;
            if frame_due {
                next_frame = next_frame
                    .saturating_add(FRAME_TIME)
                    .max(now.saturating_add(FRAME_TIME / 2));
                if !window.paused && !window.scenes_open {
                    if let Some(at) = window.last_cell
                        && (window.eraser || !window.material.seed())
                    {
                        // A held brush pours even if the mouse stays still.
                        window.stroke(at);
                    }
                    window.canvas_dirty |= window.world.step(&mut scratch);
                }
            }
            if frame_due && (window.dirty || window.canvas_dirty) {
                let full = core::mem::take(&mut window.dirty) || open || !window.interactive();
                window.canvas_dirty = false;
                let (w, h) = window.size;
                if drawing.as_ref().is_none_or(|frame| frame.size / 4 < w * h) {
                    drawing = Some(Mapping::new(w * h * 4)?);
                }
                let frame = drawing.as_mut().unwrap();
                // SAFETY: we own the live mapping with room for w * h pixels.
                let pixels =
                    unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
                let mut painter = Painter {
                    pixels,
                    size: (w, h),
                    font: &mut font,
                };
                let damage = if full {
                    painter.draw(&window)?;
                    None
                } else {
                    let canvas = Layout::new((w, h)).canvas;
                    painter.draw_canvas(&window, canvas);
                    Some(PixelRect {
                        x: canvas.x,
                        y: canvas.y,
                        width: canvas.w,
                        height: canvas.h,
                    })
                };
                Some((w, h, &*pixels, damage))
            } else {
                None
            }
        };
        if let Some((w, h, pixels, damage)) = publish {
            let put = || client.present(w, h, |i| pixels[i]);
            let result = if client.uses_shared() {
                match client.publish_shared(true, |surface, starting| {
                    if surface.len() != pixels.len() {
                        return Err(STALE_CONFIGURE);
                    }
                    // A spare drawn since the last full frame already has the same UI.
                    if let Some(rect) = damage
                        && starting
                            .zip(chrome_revision)
                            .is_some_and(|(spare, chrome)| spare >= chrome)
                    {
                        for y in rect.y..rect.y + rect.height {
                            let start = y * w + rect.x;
                            let end = start + rect.width;
                            surface[start..end].copy_from_slice(&pixels[start..end]);
                        }
                    } else {
                        surface.copy_from_slice(pixels);
                    }
                    Ok(damage.filter(|_| chrome_revision.is_some()))
                }) {
                    Ok((revision, published_damage)) => {
                        if published_damage.is_none() {
                            chrome_revision = Some(revision);
                        }
                        Ok(())
                    }
                    Err(
                        UploadError::Local(-12 | -16 | -95)
                        | UploadError::Rejected(-12 | -16 | -95),
                    ) => {
                        chrome_revision = None;
                        put()
                    }
                    Err(error) => Err(error.errno()),
                }
            } else {
                put()
            };
            match result {
                Ok(()) => {
                    if let Some(code) = open_error.take() {
                        ui_dialogs::file_error(&client, &mut font, "Open World", code)?;
                    }
                }
                Err(STALE_CONFIGURE) => {
                    chrome_revision = None;
                    client.state.borrow_mut().dirty = true;
                }
                Err(_) if client.state.borrow().closed => return Ok(()),
                result => result?,
            }
        } else {
            let remaining = next_frame.saturating_sub(p::monotonic_time());
            sleep(remaining.clamp(100_000, 4_000_000))?;
        }
    }
}

entry!(sand_sparks_entry, worker);

extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: payload_main owns this valid startup record until the worker exits.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if result.is_err() {
        log(b"sand-sparks: could not open, update or present the window\n");
    }
    // SAFETY: run has dropped its mappings, window, and other owned resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: the native entry validated the startup record.
    let first = unsafe { argument(startup, 1) };
    let max = if first == Some(b"--") { 3 } else { 2 };
    if !(1..=max).contains(&startup.argc) || startup.grant_count > 1 {
        return 2;
    }
    // The worker owns a grid, an undo snapshot, thumbnail storage and a
    // temporary decode grid. Native entry retains startup through the join.
    match thread_with_stack(sand_sparks_entry, startup as *const _ as u64, 1024 * 1024) {
        // SAFETY: the completion handle remains live through join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("sand-sparks", info)
}
