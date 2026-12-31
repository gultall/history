#![cfg_attr(not(test), no_std)]
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

mod app_menu;
mod desktop;
mod desktop_client;
#[path = "calculator/engine.rs"]
mod engine;
#[path = "calculator/state.rs"]
mod state;

use app_menu::{BAR_HEIGHT, Input, Menu, MenuBar, fill, point};
use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use engine::{Mode, Radix};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use state::{Action, Calculator};

const APP: &[u8] = b"Calculator";
const ICON: &[u8] = include_bytes!("../config/icons/calculator.png");
const FACE: u32 = 0x001e2530;
const INSET: u32 = 0x00131a24;
const LIGHT: u32 = 0x00545e72;
const INK: u32 = 0x00f2f5f9;
const MUTED: u32 = 0x00afc2d8;
const ERROR_INK: u32 = 0x00ffaaaa;
const DEFAULT_SIZE: (usize, usize) = (464, 348);
const MENUS: &[Menu<Action>] = &[crate::app_menu::application!(
    "Calculator",
    crate::app_menu::metadata!("Perform calculations.", "../build/about-calculator.rgba"),
    Action::Exit,
)];

#[derive(Clone, Copy)]
struct Button {
    label: &'static str,
    action: Action,
}

const fn entry(label: &'static str, text: &'static str) -> Button {
    Button {
        label,
        action: Action::Insert(text),
    }
}

const fn command(label: &'static str, action: Action) -> Button {
    Button { label, action }
}

const MODES: &[Button] = &[
    command("Basic", Action::Mode(Mode::Basic)),
    command("Scientific", Action::Mode(Mode::Scientific)),
    command("Programmer · 64-bit", Action::Mode(Mode::Programmer)),
];
const ANGLES: &[Button] = &[
    command("Degrees", Action::Degrees(true)),
    command("Radians", Action::Degrees(false)),
];
const BASES: &[Button] = &[
    command("Bin", Action::Base(Radix::Binary)),
    command("Oct", Action::Base(Radix::Octal)),
    command("Dec", Action::Base(Radix::Decimal)),
    command("Hex", Action::Base(Radix::Hexadecimal)),
];

const BACK: Button = command("Back", Action::Backspace);
const CLEAR: Button = command("Clear", Action::Clear);
const EQUALS: Button = command("=", Action::Equals);
const DIVIDE: Button = entry("÷", "/");
const MULTIPLY: Button = entry("×", "*");
const SUBTRACT: Button = entry("−", "-");
const ADD: Button = entry("+", "+");
const DIGITS: [Button; 10] = [
    entry("0", "0"),
    entry("1", "1"),
    entry("2", "2"),
    entry("3", "3"),
    entry("4", "4"),
    entry("5", "5"),
    entry("6", "6"),
    entry("7", "7"),
    entry("8", "8"),
    entry("9", "9"),
];
const POINT: Button = entry(".", ".");
const OPEN: Button = entry("(", "(");
const CLOSE: Button = entry(")", ")");
const ANSWER: Button = entry("Ans", "Ans");

const BASIC: &[Button] = &[
    DIGITS[7], DIGITS[8], DIGITS[9], DIVIDE, DIGITS[4], DIGITS[5], DIGITS[6], MULTIPLY, DIGITS[1],
    DIGITS[2], DIGITS[3], SUBTRACT, DIGITS[0], POINT, ANSWER, ADD, BACK, CLEAR, EQUALS,
];
const SCIENTIFIC: &[Button] = &[
    entry("sin", "sin("),
    entry("cos", "cos("),
    DIGITS[7],
    DIGITS[8],
    DIGITS[9],
    DIVIDE,
    entry("tan", "tan("),
    entry("√", "sqrt("),
    DIGITS[4],
    DIGITS[5],
    DIGITS[6],
    MULTIPLY,
    entry("log", "log("),
    entry("ln", "ln("),
    DIGITS[1],
    DIGITS[2],
    DIGITS[3],
    SUBTRACT,
    OPEN,
    CLOSE,
    DIGITS[0],
    POINT,
    EQUALS,
    ADD,
    entry("xʸ", "^"),
    entry("π", "pi"),
    entry("Exp", "e"),
    ANSWER,
    BACK,
    CLEAR,
];
const PROGRAMMER: &[Button] = &[
    entry("A", "A"),
    entry("B", "B"),
    DIGITS[7],
    DIGITS[8],
    DIGITS[9],
    DIVIDE,
    entry("C", "C"),
    entry("D", "D"),
    DIGITS[4],
    DIGITS[5],
    DIGITS[6],
    MULTIPLY,
    entry("E", "E"),
    entry("F", "F"),
    DIGITS[1],
    DIGITS[2],
    DIGITS[3],
    SUBTRACT,
    entry("AND", "&"),
    entry("OR", "|"),
    DIGITS[0],
    entry("<<", "<<"),
    entry(">>", ">>"),
    ADD,
    entry("XOR", "^"),
    entry("NOT", "~"),
    OPEN,
    CLOSE,
    BACK,
    EQUALS,
    ANSWER,
    CLEAR,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Layout {
    width: usize,
    height: usize,
}

impl Layout {
    fn row(&self, top: usize, height: usize) -> PixelRect {
        PixelRect {
            x: 6,
            y: top.min(self.height),
            width: self.width.saturating_sub(12),
            height: height.min(self.height.saturating_sub(top)),
        }
    }

    fn modes(&self) -> PixelRect {
        self.row(
            BAR_HEIGHT + 6,
            self.height
                .saturating_sub(BAR_HEIGHT)
                .div_ceil(10)
                .clamp(18, 30),
        )
    }

    fn display(&self) -> PixelRect {
        self.row(
            self.modes().y + self.modes().height + 5,
            self.height.div_ceil(6).clamp(32, 62),
        )
    }

    fn options(&self) -> PixelRect {
        self.row(
            self.display().y + self.display().height + 5,
            self.modes().height,
        )
    }

    fn controls(&self, mode: Mode) -> impl Iterator<Item = (PixelRect, Button)> {
        let (options, keys, columns) = match mode {
            Mode::Basic => (&[][..], BASIC, 4),
            Mode::Scientific => (ANGLES, SCIENTIFIC, 6),
            Mode::Programmer => (BASES, PROGRAMMER, 6),
        };
        let area = if options.is_empty() {
            self.display()
        } else {
            self.options()
        };
        let keypad = self.row(
            area.y + area.height + 5,
            self.height.saturating_sub(area.y + area.height + 11),
        );
        cells(self.modes(), MODES, MODES.len())
            .chain(cells(self.options(), options, options.len().max(1)))
            .chain(cells(keypad, keys, columns))
    }

    fn hit(&self, mode: Mode, packed: u64) -> Option<Action> {
        let (x, y) = point(packed)?;
        self.controls(mode).find_map(|(r, button)| {
            (x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
                .then_some(button.action)
        })
    }
}

fn cells(
    area: PixelRect,
    buttons: &'static [Button],
    columns: usize,
) -> impl Iterator<Item = (PixelRect, Button)> {
    let rows = buttons.len().div_ceil(columns).max(1);
    buttons
        .iter()
        .copied()
        .enumerate()
        .map(move |(index, button)| {
            let (col, row) = (index % columns, index / columns);
            // Split the Programmer footer evenly. A single unused cell
            // in Basic extends the equals key instead.
            let count = columns.min(buttons.len() - row * columns);
            let slots = if count + 1 == columns { columns } else { count };
            let x = area.width * col / slots;
            let y = area.height * row / rows;
            let end = if col + 1 == count { slots } else { col + 1 };
            (
                PixelRect {
                    x: area.x + x,
                    y: area.y + y,
                    width: (area.width * end / slots - x).saturating_sub(3),
                    height: (area.height * (row + 1) / rows - y).saturating_sub(3),
                },
                button,
            )
        })
}

struct Window {
    layout: Layout,
    calculator: Calculator,
    menu: MenuBar,
    shift: u8,
    locks: u64,
    pressed: Option<Action>,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new() -> Self {
        let (width, height) = DEFAULT_SIZE;
        Self {
            layout: Layout { width, height },
            calculator: Calculator::new(),
            menu: MenuBar::new(),
            shift: 0,
            locks: 0,
            pressed: None,
            closed: false,
            dirty: true,
        }
    }

    fn activate(&mut self, action: Action) {
        if action == Action::Exit {
            self.closed = true;
        } else if self.calculator.available(action) {
            self.calculator.apply(action);
            self.dirty = true;
        }
    }

    fn key(&mut self, code: u64, value: u64) {
        if desktop::PROFILE && code == 8 && value == 1 {
            desktop::profile("calculator-input", desktop::profile_time());
        }
        if value > 2 {
            return;
        }
        if matches!(code, 42 | 54) {
            let bit = if code == 42 { 1 } else { 2 };
            if value == 0 {
                self.shift &= !bit;
            } else {
                self.shift |= bit;
            }
            return;
        }
        if value == 0 {
            return;
        }
        let settings = self.calculator.settings;
        match code {
            1 | 111 => self.activate(Action::Clear),
            14 => self.activate(Action::Backspace),
            28 | 96 if value == 1 => self.activate(Action::Equals),
            60 if value == 1 => self.activate(Action::Mode(Mode::Basic)),
            61 if value == 1 => self.activate(Action::Mode(Mode::Scientific)),
            62 if value == 1 => self.activate(Action::Mode(Mode::Programmer)),
            63 if value == 1 && settings.mode == Mode::Scientific => {
                self.activate(Action::Degrees(!settings.degrees));
            }
            63..=66 if value == 1 && settings.mode == Mode::Programmer => {
                self.activate(BASES[(code - 63) as usize].action);
            }
            _ => {
                if let Some(byte) = printable_with_locks(code, self.shift != 0, self.locks) {
                    if byte == b'=' {
                        self.activate(Action::Equals);
                    } else if byte.is_ascii_alphanumeric() || b" .+-*/^<>&|~()".contains(&byte) {
                        self.calculator
                            .insert(core::str::from_utf8(&[byte]).unwrap());
                        self.dirty = true;
                    }
                }
            }
        }
    }

    fn selected(&self, action: Action) -> bool {
        let settings = self.calculator.settings;
        match action {
            Action::Mode(mode) => settings.mode == mode,
            Action::Degrees(degrees) => settings.degrees == degrees,
            Action::Base(base) => settings.radix == base,
            _ => false,
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, operation: u64, a: u64, b: u64) -> Result<()> {
        // Update physical Shift transitions even while the menu consumes keys.
        if operation == WINDOW_KEY && matches!(a, 42 | 54) {
            self.key(a, b);
        }
        let menu_before = self.menu;
        let input = self.menu.event(
            MENUS,
            (self.layout.width, self.layout.height),
            operation,
            a,
            b,
        );
        self.dirty |= !self.menu.same_view(&menu_before);
        match input {
            Input::Action(action) => {
                self.pressed = None;
                self.activate(action);
                return Ok(());
            }
            Input::Consumed => {
                self.dirty |= self.pressed.take().is_some();
                return Ok(());
            }
            Input::Pass => {}
        }
        match operation {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.layout = Layout {
                    width: a as usize,
                    height: b as usize,
                };
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_CLOSE => self.activate(Action::Exit),
            WINDOW_RESET => {
                self.shift = 0;
                if a == 1 {
                    self.locks = b & 3;
                }
                self.dirty |= self.pressed.take().is_some();
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.locks = a,
            WINDOW_KEY if !matches!(a, 42 | 54) => self.key(a, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let target = self
                    .layout
                    .hit(self.calculator.settings.mode, a)
                    .filter(|&action| self.calculator.available(action));
                if b >> 32 == 1 {
                    self.pressed = target;
                } else if let Some(action) = self.pressed.take()
                    && target == Some(action)
                {
                    self.activate(action);
                }
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }
}

fn rectangle(pixels: &mut [u32], width: usize, rect: PixelRect, color: u32) {
    fill(
        pixels,
        width,
        (rect.x, rect.y, rect.width, rect.height),
        color,
    );
}

fn label(
    surface: &mut Surface<'_>,
    font: &mut Font,
    rect: PixelRect,
    text: &str,
    color: u32,
    maximum: u32,
) -> Result<()> {
    let inner = rect.width.saturating_sub(8);
    let size = maximum.min(rect.height.saturating_sub(4) as u32);
    if inner == 0 || size < 8 {
        return Ok(());
    }
    for px in (8..=size).rev() {
        let advance = ((font.measure(px, text)? + 63) / 64) as usize;
        if advance <= inner {
            let x = rect.x + rect.width - advance - 4;
            let baseline = rect.y + (rect.height + px as usize) / 2 - 2;
            surface.draw_line(font, px, (x as i64, baseline as i64), text, color)?;
            return Ok(());
        }
    }
    Ok(())
}

fn draw(window: &Window, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let Layout { width, height } = window.layout;
    let display = window.layout.display();
    let mode = window.calculator.settings.mode;
    pixels.fill(FACE);
    let display = PixelRect {
        width: display.width.saturating_sub(3),
        ..display
    };
    rectangle(pixels, width, display, LIGHT);
    let display = PixelRect {
        x: display.x + 1,
        y: display.y + 1,
        width: display.width.saturating_sub(2),
        height: display.height.saturating_sub(2),
    };
    rectangle(pixels, width, display, INSET);
    for (rect, button) in window.layout.controls(mode) {
        let selected = window.selected(button.action);
        if matches!(button.action, Action::Mode(_)) {
            let caption =
                if rect.width < 130 && matches!(button.action, Action::Mode(Mode::Programmer)) {
                    "Programmer"
                } else {
                    button.label
                };
            ui_font::tab(
                pixels,
                (width, height),
                font,
                rect,
                caption,
                selected,
                false,
            )?;
        } else {
            ui_font::Button {
                primary: selected || button.action == Action::Equals,
                pressed: window.pressed == Some(button.action),
                disabled: !window.calculator.available(button.action),
                focused: false,
            }
            .draw(pixels, (width, height), font, rect, button.label)?;
        }
    }
    let mut surface = Surface::new(pixels, width, height, width)?;
    let expression = window.calculator.expression();
    let entry = PixelRect {
        height: display.height / 2,
        ..display
    };
    // Keep the end of the ASCII expression visible while the user types.
    let mut visible = expression;
    let mut clipped = false;
    let room = display.width.saturating_sub(12) as i64 * 64;
    let ellipsis = i64::from(font.advance(13, '…')?);
    let mut advance = font.measure(13, expression)?;
    while !visible.is_empty() && advance + if clipped { ellipsis } else { 0 } > room {
        advance -= i64::from(font.advance(13, char::from(visible.as_bytes()[0]))?);
        visible = &visible[1..];
        clipped = true;
    }
    let mut shown = state::Line::<{ engine::ENTRY_BYTES + 3 }>::new();
    if clipped {
        use core::fmt::Write;
        let _ = shown.write_str("...");
        let _ = shown.write_str(visible);
        visible = shown.text();
    }
    label(&mut surface, font, entry, visible, MUTED, 13)?;
    let output = window.calculator.output();
    let (notice, color) = window
        .calculator
        .error()
        .map_or((output.text(), INK), |error| (error, ERROR_INK));
    label(
        &mut surface,
        font,
        PixelRect {
            y: entry.y + entry.height,
            height: display.height - entry.height,
            ..entry
        },
        notice,
        color,
        24,
    )?;
    window.menu.paint(MENUS, pixels, width, height, font)
}

struct Frame {
    layout: Layout,
    work: Mapping,
    prior: Mapping,
    committed: bool,
}

fn pixels(map: &mut Mapping, count: usize) -> &mut [u32] {
    // SAFETY: Frame owns an aligned writable mapping for this number of pixels.
    unsafe { core::slice::from_raw_parts_mut(map.ptr.as_ptr().cast(), count) }
}

impl Frame {
    fn new(layout: Layout) -> Result<Self> {
        let bytes = layout.width * layout.height * size_of::<u32>();
        Ok(Self {
            layout,
            work: Mapping::new(bytes)?,
            prior: Mapping::new(bytes)?,
            committed: false,
        })
    }

    fn present(&mut self, client: &Client<Window>, font: &mut Font) -> Result<()> {
        let Layout { width, height } = self.layout;
        let next = pixels(&mut self.work, width * height);
        let draw_start = desktop::profile_time();
        draw(&client.state.borrow(), next, font)?;
        desktop::profile("calculator-draw", draw_start);
        let publish = desktop::profile_time();
        if self.committed {
            if let Some(rect) = frame_damage(pixels(&mut self.prior, width * height), next, width) {
                client.patch(rect, |i| {
                    next[(rect.y + i / rect.width) * width + rect.x + i % rect.width]
                })?;
            }
        } else {
            client.present(width, height, |i| next[i])?;
            self.committed = true;
        }
        desktop::profile("calculator-publish", publish);
        core::mem::swap(&mut self.work, &mut self.prior);
        Ok(())
    }
}

fn event_loop(client: &Client<Window>, watchdog: &Watchdog, font: &mut Font) -> Result<()> {
    let mut frame = None;
    let mut menu_published = false;
    let mut next_keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        let (layout, menu_open, dirty, closed) = {
            let state = client.state.borrow();
            (
                state.layout,
                state.menu.is_open(),
                state.dirty,
                state.closed,
            )
        };
        if closed {
            return Ok(());
        }
        if menu_open != menu_published {
            client.set_menu_state(menu_open)?;
            menu_published = menu_open;
            continue;
        }
        if dirty {
            client.state.borrow_mut().dirty = false;
            if frame
                .as_ref()
                .is_none_or(|frame: &Frame| frame.layout != layout)
            {
                frame = Some(Frame::new(layout)?);
            }
            match frame.as_mut().unwrap().present(client, font) {
                Err(-22) if layout != client.state.borrow().layout => continue,
                result => result?,
            }
            continue;
        }
        client.wait_event()?;
    }
}

fn run(startup: &p::Startup) -> Result<()> {
    desktop::profile("calculator-worker", desktop::profile_time());
    let directory = application_directory(startup)?;
    let watchdog = Watchdog::start()?;
    let client = Client::connect_with_locks(directory.0, Window::new())?;
    let resources = desktop::profile_time();
    // SAFETY: native entry retains the validated startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    desktop::profile("calculator-resources", resources);
    client.open_with_icon(APP, ICON)?;
    match event_loop(&client, &watchdog, &mut font) {
        Err(-125) if client.state.borrow().closed => Ok(()),
        result => result,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("calculator", info)
}

entry!(calculator_entry, calculator_main);
extern "C" fn calculator_main(startup: u64) -> ! {
    // SAFETY: native entry retains the validated startup record until join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if let Err(error) = result {
        use core::fmt::Write;
        let mut line = state::Line::<64>::new();
        let _ = writeln!(line, "calculator: {error}");
        log(line.text().as_bytes());
    }
    // SAFETY: the worker has released its window, mappings and handles.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(calculator_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion handle remains live through join.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(window: &mut Window, action: Action) {
        let (rect, _) = window
            .layout
            .controls(window.calculator.settings.mode)
            .find(|(_, button)| button.action == action)
            .unwrap();
        assert!(rect.fits(window.layout.width, window.layout.height));
        let position =
            (rect.x + rect.width / 2) as u64 | (((rect.y + rect.height / 2) as u64) << 32);
        for pressed in [1, 0] {
            window
                .event(
                    WINDOW_BUTTON,
                    position,
                    u64::from(p::BTN_LEFT) | (pressed << 32),
                )
                .unwrap();
        }
    }

    #[test]
    fn pointer_and_keyboard_share_the_same_entry_and_result() {
        let mut window = Window::new();
        click(&mut window, Action::Insert("7"));
        window.event(WINDOW_KEY, 12, 1).unwrap();
        click(&mut window, Action::Insert("2"));
        window.event(WINDOW_KEY, 28, 1).unwrap();
        assert_eq!(window.calculator.output().text(), "5");
        click(&mut window, Action::Clear);
        assert_eq!(window.calculator.output().text(), "0");
    }

    #[test]
    fn menu_modal_capture_and_close_route_to_window() {
        let mut window = Window::new();
        window.event(WINDOW_KEY, 56, 1).unwrap(); // Alt
        window.event(WINDOW_KEY, 30, 1).unwrap(); // A
        window.event(WINDOW_KEY, 56, 0).unwrap();
        assert!(window.menu.is_open());
        window.event(WINDOW_KEY, 103, 1).unwrap(); // Up wraps from About to Exit.
        window.event(WINDOW_KEY, 28, 1).unwrap();
        assert!(window.closed());
    }
}
