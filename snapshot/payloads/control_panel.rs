#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

//! A directory of ordinary session applications. Each destination owns its
//! window and its lifetime independently of this process.
#[path = "lib/buffer.rs"]
mod buffer;
use buffer as storage;
mod clipboard_client;
mod clipboard_wire;
#[path = "lib/control_panel_entries.rs"]
#[allow(dead_code)]
mod control_panel_entries;
mod ui_dialogs;
use control_panel_entries::ENTRIES;
mod desktop;
mod desktop_client;
mod desktop_geometry;
use ui_dialogs::dialog_paint;
#[path = "lib/icon48.rs"]
mod icon48;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use buffer::Buffer;
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use dialog_paint::{Paint, contains, point, rect};
use gultall_syscall as p;
use gultall_text::Font;
use icon48::{Icon, SIDE};

const EXTENT: (usize, usize) = (682, 438);
const PANEL_ICON: &[u8] = include_bytes!("../config/icons/control-panel.png");

const GROUPS: [(&str, usize); 3] = [
    ("Desktop and files", 3),
    ("Input and hardware", 4),
    ("Clock and accounts", 3),
];

#[derive(Clone, Copy)]
struct Group {
    name: &'static str,
    first: usize,
    count: usize,
    row: usize,
}

// Keep the same row and column geometry for keyboard selection, painting
// and pointer hits. Narrow windows wrap each category independently.
struct Layout {
    width: usize,
    columns: usize,
    groups: [Group; GROUPS.len()],
    rows: usize,
    visible: usize,
    pitch: usize,
}

impl Layout {
    fn new((width, height): (usize, usize)) -> Self {
        let columns = (width.saturating_sub(40) / 192).clamp(1, 4);
        let (mut first, mut rows) = (0, 0);
        let groups = GROUPS.map(|(name, count)| {
            let group = Group {
                name,
                first,
                count,
                row: rows,
            };
            first += count;
            rows += count.div_ceil(columns);
            group
        });
        debug_assert_eq!(first, ENTRIES.len());
        let visible = (height / 116).clamp(1, rows);
        Self {
            width,
            columns,
            groups,
            rows,
            visible,
            pitch: (height / visible).min(156),
        }
    }

    fn row(&self, index: usize) -> usize {
        let group = self.group_for_index(index);
        group.row + (index - group.first) / self.columns
    }

    fn column(&self, index: usize) -> usize {
        (index - self.group_for_index(index).first) % self.columns
    }

    fn group_for_index(&self, index: usize) -> Group {
        *self
            .groups
            .iter()
            .rfind(|group| index >= group.first)
            .unwrap()
    }

    fn group_for_row(&self, row: usize) -> Group {
        *self.groups.iter().rfind(|group| row >= group.row).unwrap()
    }

    fn position(&self, row: usize, column: usize) -> usize {
        let group = self.group_for_row(row);
        group.first + ((row - group.row) * self.columns + column).min(group.count - 1)
    }

    fn header_height(&self) -> usize {
        if self.pitch < SIDE + 28 + 36 { 0 } else { 36 }
    }

    fn margin(&self) -> usize {
        (self.width / 12).min(20)
    }

    fn bounds(&self, first: usize, index: usize) -> Option<PixelRect> {
        let row = self.row(index).checked_sub(first)?;
        if row >= self.visible {
            return None;
        }
        let cell = (self.width - 2 * self.margin()) / self.columns;
        let width = cell.min(224);
        let height = (self.pitch - self.header_height()).min(SIDE + 54);
        let column = self.column(index);
        Some(rect(
            self.margin() + column * cell + (cell - width) / 2,
            row * self.pitch
                + self.header_height()
                + (self.pitch - self.header_height() - height) / 2,
            width,
            height,
        ))
    }
}

struct Directory {
    size: (usize, usize),
    double_click_ns: u64,
    selected: usize,
    first: usize,
    pressed: Option<usize>,
    last_click: Option<(usize, u64, (usize, usize))>,
    launch: Option<usize>,

    dirty: bool,
    closed: bool,
}

impl Directory {
    fn new() -> Self {
        Self {
            size: EXTENT,
            double_click_ns: DEFAULT_DOUBLE_CLICK_NS,
            selected: 0,
            first: 0,
            pressed: None,
            last_click: None,
            launch: None,

            dirty: true,
            closed: false,
        }
    }

    fn reveal(&mut self) {
        let layout = Layout::new(self.size);
        let row = layout.row(self.selected);
        self.first = self
            .first
            .clamp((row + 1).saturating_sub(layout.visible), row)
            .min(layout.rows - layout.visible);
    }

    fn select(&mut self, selected: usize) {
        self.selected = selected;
        self.reveal();

        self.dirty = true;
    }

    fn target(&self, x: usize, y: usize) -> Option<usize> {
        let layout = Layout::new(self.size);
        (0..ENTRIES.len()).find(|&i| {
            layout
                .bounds(self.first, i)
                .is_some_and(|r| contains(r, x, y))
        })
    }
}

impl WindowEvents for Directory {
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
        match op {
            WINDOW_CONFIGURE
                if a != 0 && b != 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.reveal();
                self.pressed = None;
                self.last_click = None;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => {
                self.pressed = None;
                self.last_click = None;
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                let layout = Layout::new(self.size);
                let delta = ((b >> 32) as i32).saturating_neg() as isize;
                self.first = self
                    .first
                    .saturating_add_signed(delta)
                    .min(layout.rows - layout.visible);
                self.pressed = None;
                self.last_click = None;
                self.dirty = true;
            }
            WINDOW_KEY if b == 1 => {
                self.last_click = None;
                let index = self.selected;
                let count = ENTRIES.len();
                match a {
                    1 => self.closed = true,
                    28 => self.launch = Some(index),
                    15 | 106 => self.select((index + 1) % count),
                    105 => self.select((index + count - 1) % count),
                    103 | 108 | 104 | 109 => {
                        let layout = Layout::new(self.size);
                        let row = layout.row(index);
                        let next = match a {
                            103 => (row + layout.rows - 1) % layout.rows,
                            108 => (row + 1) % layout.rows,
                            104 => row.saturating_sub(layout.visible),
                            _ => (row + layout.visible).min(layout.rows - 1),
                        };
                        self.select(layout.position(next, layout.column(index)));
                    }
                    102 => self.select(0),
                    107 => self.select(count - 1),
                    _ => {}
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let cursor = point(a);
                let target = cursor.and_then(|(x, y)| self.target(x, y));
                if b >> 32 == 1 {
                    self.pressed = target;
                    if let Some(index) = target {
                        self.select(index);
                    } else {
                        self.last_click = None;
                    }
                } else if let (Some(index), Some(position)) = (target, cursor)
                    && self.pressed.take() == Some(index)
                {
                    let now = p::monotonic_time();
                    if self.last_click.take().is_some_and(|(last, at, (x, y))| {
                        last == index
                            && now.saturating_sub(at) <= self.double_click_ns
                            && position.0.abs_diff(x) <= 5
                            && position.1.abs_diff(y) <= 5
                    }) {
                        self.launch = Some(index);
                    } else {
                        self.last_click = Some((index, now, position));
                    }
                } else {
                    self.pressed = None;
                    self.last_click = None;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn centered(
    paint: &mut Paint,
    bounds: PixelRect,
    text: &str,
    size: usize,
    color: u32,
    selected: bool,
) -> Result<()> {
    let width = (paint.font.measure(size as u32, text)?.max(0) as usize).div_ceil(64);
    let pad = bounds.width.saturating_sub(width) / 2;
    if selected {
        let edge = pad.saturating_sub(8);
        paint.fill(
            rect(
                bounds.x + edge,
                bounds.y,
                bounds.width - 2 * edge,
                bounds.height,
            ),
            dialog_paint::BLUE,
        );
    }
    paint.chars_at(
        rect(bounds.x + pad, bounds.y, bounds.width - pad, bounds.height),
        text.chars(),
        color,
        size,
    )
}

fn draw(client: &Client<Directory>, font: &mut Font, icons: &[Icon]) -> Result<()> {
    let view = client.state.borrow();
    let (w, h) = view.size;
    let frame = Mapping::new(w * h * 4)?;
    // SAFETY: frame owns w*h aligned pixels.
    let pixels = unsafe { core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), w * h) };
    pixels.fill(dialog_paint::FACE);
    let mut paint = Paint {
        pixels,
        size: view.size,
        font,
    };
    let layout = Layout::new(view.size);
    let margin = layout.margin();
    for i in 0..layout.visible {
        let row = view.first + i;
        let group = layout.group_for_row(row);
        if layout.header_height() != 0 && (i == 0 || row == group.row) {
            let y = i * layout.pitch;
            paint.chars_at(
                rect(margin, y + 7, w - 2 * margin, 24),
                group.name.chars(),
                0xa5d1ff,
                17,
            )?;
            paint.fill(rect(margin, y + 33, w - 2 * margin, 1), 0x526173);
        }
    }
    for (index, entry) in ENTRIES.iter().enumerate() {
        let Some(item) = layout.bounds(view.first, index) else {
            continue;
        };
        let mut y = item.y;
        // Keep the full artwork at native size. In a very short viewport,
        // preserve space for the applet name before the icon or description.
        if item.height >= SIDE + 28 && item.width >= SIDE {
            icons[index].draw(&mut paint, item.x + (item.width - SIDE) / 2, y)?;
            y += SIDE + 4;
        }
        centered(
            &mut paint,
            rect(item.x, y, item.width, 24),
            entry.name,
            16,
            dialog_paint::INK,
            view.selected == index,
        )?;
        if y + 44 <= item.y + item.height {
            centered(
                &mut paint,
                rect(item.x, y + 25, item.width, 19),
                entry.description,
                14,
                dialog_paint::MUTED,
                false,
            )?;
        }
    }
    if layout.visible < layout.rows {
        paint.fill(
            rect(
                w.saturating_sub(6),
                view.first * h / layout.rows,
                4,
                (layout.visible * h / layout.rows).max(1),
            ),
            dialog_paint::EDGE,
        );
    }
    drop(view);
    client.present(w, h, |i| pixels[i])
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry keeps the startup record resident.
    unsafe { environment.from_startup(startup) }?;
    // SAFETY: the startup record stays live until this worker exits.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    let mut icons = Buffer::new();
    icons.reserve(ENTRIES.len())?;
    for entry in ENTRIES {
        icons.push(Icon::decode(entry.icon)?);
    }
    let watchdog = Watchdog::start()?;
    let client = Client::connect_fitted(directory.0, Directory::new())?;
    client.open_configured(b"Control Panel", PANEL_ICON, EXTENT)?;
    let grants = [p::Attachment {
        handle: directory.0,
        rights: p::LOOKUP,
    }];
    let mut keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let (launch, dirty) = {
            let mut view = client.state.borrow_mut();
            if view.closed {
                return Ok(());
            }
            (view.launch.take(), core::mem::take(&mut view.dirty))
        };
        if let Some(index) = launch {
            let path = ENTRIES[index].path;
            let name = &path[b"/bin/".len()..];
            let args = [p::Arg {
                address: name.as_ptr() as u64,
                bytes: name.len() as u64,
            }];
            if spawn_application(path, &args, &grants, &environment).is_err() {
                ui_dialogs::error_message(
                    &client,
                    &mut font,
                    ENTRIES[index].name,
                    "Control Panel could not open this application.",
                )?;
            }
            client.state.borrow_mut().dirty = true;
        } else if dirty {
            match draw(&client, &mut font, &icons) {
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
        } else {
            client.wait_event()?;
        }
    }
}

#[cfg(not(test))]
entry!(worker_entry, worker);
#[cfg(not(test))]
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: payload_main retains the validated record through the join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result
        && error != -125
    {
        log(b"Control Panel: window service failed\n");
    }
    // SAFETY: run released its owned resources.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match thread_with_stack(worker_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion and startup record remain live through join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("Control Panel", info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_uses_native_artwork_independent_of_the_launcher() {
        for entry in ENTRIES {
            Icon::decode(entry.icon).unwrap();
        }
        assert!(matches!(Icon::decode(PANEL_ICON), Err(-74)));
    }

    #[test]
    fn initial_group_headings_and_gutters_do_not_launch_apps() {
        let panel = Directory::new();
        for (row, names) in [
            &["Appearance", "File Associations", "Font Viewer"][..],
            &["Keyboard", "Mouse", "System"][..],
            &["Power"][..],
        ]
        .iter()
        .enumerate()
        {
            for (column, name) in names.iter().enumerate() {
                let x = 127 + column * 214;
                let y = row * 146;
                assert_eq!(panel.target(x, y + 33), None);
                assert_eq!(panel.target(x, y + 144), None);
                // Native artwork, caption and description occupy one target.
                for offset in [40, 64, 87, 98, 120, 135] {
                    let index = panel.target(x, y + offset).unwrap();
                    assert_eq!(ENTRIES[index].name, *name);
                }
            }
        }
    }

    #[test]
    fn navigation_follows_rows_and_reveals_wrapped_entries() {
        let mut panel = Directory::new();
        panel.event(WINDOW_KEY, 103, 1).unwrap();
        assert_eq!(panel.selected, 7);
        panel.event(WINDOW_KEY, 108, 1).unwrap();
        assert_eq!(panel.selected, 0);
        for (w, h, columns) in [(682, 438, 3), (540, 240, 2), (250, 125, 1), (96, 32, 1)] {
            panel.event(WINDOW_CONFIGURE, w, h).unwrap();
            let layout = Layout::new(panel.size);
            assert_eq!(layout.columns, columns);
            for i in 0..ENTRIES.len() {
                assert_eq!(panel.selected, i);
                let r = layout.bounds(panel.first, i).unwrap();
                assert!(r.x + r.width <= panel.size.0 && r.y + r.height <= panel.size.1);
                assert_eq!(panel.target(r.x + r.width / 2, r.y + r.height / 2), Some(i));
                panel.event(WINDOW_KEY, 106, 1).unwrap();
            }
        }
    }

    #[test]
    fn wheel_and_resize_invalidate_pending_clicks() {
        let mut panel = Directory::new();
        panel.event(WINDOW_CONFIGURE, 250, 260).unwrap();
        panel.pressed = Some(0);
        panel.last_click = Some((0, 0, (80, 50)));
        let down = (u64::from(u32::MAX) << 32) | u64::from(p::REL_WHEEL);
        panel.event(WINDOW_WHEEL, 0, down).unwrap();
        assert_eq!(panel.first, 1);
        assert_eq!(panel.target(80, 50), Some(1));
        assert!(panel.pressed.is_none() && panel.last_click.is_none());
        panel.event(WINDOW_KEY, 107, 1).unwrap();
        assert_eq!(panel.first, 8);
        panel.event(WINDOW_KEY, 28, 1).unwrap();
        assert_eq!(panel.launch, Some(9));
        panel.pressed = Some(9);
        panel.event(WINDOW_CONFIGURE, 682, 438).unwrap();
        assert_eq!(panel.first, 1);
        assert_eq!(panel.selected, 9);
        assert!(panel.pressed.is_none());
    }
}
