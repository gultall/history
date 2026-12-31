//! Hosted forms share the desktop event loop and text-edit transport.
//! The caller lends an immutable layout and owns callback data. Only read
//! live captions while painting, never across an application callback.
use crate::{
    app_menu::{self, MenuBar},
    buffer::Buffer,
    checkbox,
    desktop::*,
    desktop_client::{Client, Watchdog, WindowEvents},
    dialog_paint::{BLUE, INK, Paint, contains, point, rect},
    path_field::Field,
    style,
    textbox::{self, Host},
    ui_font,
    wire::{Handle as Context, Span},
};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_syscall as p;

#[path = "form_menu.rs"]
mod form_menu;
use form_menu::{Config, Menus};
#[path = "slider.rs"]
mod slider;
#[path = "tabs.rs"]
#[allow(dead_code)] // Fixed pages do not use the new-tab gesture.
mod tabs;
const LIST: u32 = 6;
const COMBO: u32 = 7;
const TABS: u32 = 8;
const ROW: usize = 22;
const LABEL: u32 = 0;
const BUTTON: u32 = 1;
const TEXT: u32 = 2;
const CHECK: u32 = 3;
const RADIO: u32 = 4;
const SLIDER: u32 = 5;
#[repr(C)]
#[derive(Clone, Copy)]
struct Control {
    kind: u32,
    flags: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    value: u32,
    group: u32,
    caption: Span<u8>,
}
type Callback = extern "C" fn(Context, usize, u32, Span<u8>) -> i64;
struct Widget {
    control: Control,
    field: Option<Field>,
}
struct Form<'a> {
    controls: Buffer<Widget>,
    captions: *const Control,
    callback: Option<Callback>,
    context: Context,
    menus: Menus<'a>,
    menu: MenuBar,
    clipboard: textbox::Input,
    initial: (usize, usize),
    size: (usize, usize),
    focus: Option<usize>,
    pressed: Option<usize>,
    popup: Option<usize>,
    locks: u64,
    dirty: bool,
    closed: bool,
    error: Option<i64>,
}

impl Form<'_> {
    fn bounds(&self, index: usize) -> PixelRect {
        let c = self.controls[index].control;
        let dx = self.size.0 as isize - self.initial.0 as isize;
        let dy = self.size.1 as isize - self.initial.1 as isize;
        let adjust = |v: usize, flag, delta| {
            if c.flags & flag != 0 {
                v.saturating_add_signed(delta)
            } else {
                v
            }
        };
        rect(
            adjust(c.x as usize, 4, dx),
            app_menu::BAR_HEIGHT + adjust(c.y as usize, 8, dy),
            adjust(c.width as usize, 1, dx),
            adjust(c.height as usize, 2, dy),
        )
    }

    fn tab(&mut self, reverse: bool) {
        let n = self.controls.len();
        for step in 1..=n {
            let index = if reverse {
                (self.focus.unwrap_or(0) + n - step) % n
            } else {
                (self.focus.unwrap_or(n - 1) + step) % n
            };
            if self.controls[index].control.kind != LABEL {
                self.focus = Some(index);
                break;
            }
        }
    }

    fn notify(&mut self, index: usize) {
        self.dirty = true;
        if let Some(callback) = self.callback {
            let w = &self.controls[index];
            let text = w
                .field
                .as_ref()
                .map_or(Span::default(), |f| Span::from(&f.bytes[..]));
            let result = callback(self.context, index, w.control.value, text);
            if result != 0 {
                self.closed = true;
                self.error = (result < 0).then_some(result);
            }
        }
    }

    fn activate(&mut self, index: usize) {
        let c = self.controls[index].control;
        match c.kind {
            RADIO => {
                for (i, w) in self.controls.iter_mut().enumerate() {
                    if w.control.kind == RADIO && w.control.group == c.group {
                        w.control.value = u32::from(i == index);
                    }
                }
            }
            CHECK => self.controls[index].control.value ^= 1,
            BUTTON | SLIDER => {}
            _ => return,
        }
        self.notify(index);
    }

    fn slide(&mut self, index: usize, x: i32) {
        let r = self.bounds(index);
        self.controls[index].control.value = slider::value(r, x, 100);
        self.notify(index);
    }

    fn choices(&self, i: usize) -> &str {
        // SAFETY: choice captions are immutable and borrowed for the full run.
        unsafe { self.controls[i].control.caption.utf8().unwrap_or("") }
    }
    fn popup_rect(&self, i: usize) -> PixelRect {
        let r = self.bounds(i);
        let below = self.size.1.saturating_sub(r.y + r.height);
        let above = r.y.saturating_sub(app_menu::BAR_HEIGHT);
        let height =
            (self.choices(i).split('\n').count().min(8) * ROW).min(below.max(above) / ROW * ROW);
        rect(
            r.x,
            if height <= below {
                r.y + r.height
            } else {
                r.y - height
            },
            r.width,
            height,
        )
    }
    fn first(&self, i: usize, r: PixelRect) -> usize {
        let selected = self.controls[i].control.value as usize;
        let rows = r.height / ROW;
        selected
            .saturating_sub(rows / 2)
            .min(self.choices(i).split('\n').count().saturating_sub(rows))
    }
    fn list(&self, i: usize, r: PixelRect, paint: &mut Paint<'_>) -> Result<()> {
        paint.panel(r, style::WELL);
        let first = self.first(i, r);
        for (row, label) in self
            .choices(i)
            .split('\n')
            .skip(first)
            .take(r.height / ROW)
            .enumerate()
        {
            let line = rect(r.x + 1, r.y + ROW * row, r.width.saturating_sub(2), ROW);
            if row + first == self.controls[i].control.value as usize {
                paint.fill(
                    line,
                    if self.focus == Some(i) {
                        BLUE
                    } else {
                        style::STEEL
                    },
                );
            }
            paint.text(line, label, INK)?;
        }
        Ok(())
    }
    fn choose(&mut self, i: usize, n: usize) {
        if n < self.choices(i).split('\n').count() && n != self.controls[i].control.value as usize {
            self.controls[i].control.value = n as u32;
            self.notify(i);
        }
    }
    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        paint.pixels.fill(style::BACK);
        for (i, w) in self.controls.iter().enumerate() {
            let r = self.bounds(i);
            if r.width < 8 || r.height < 8 {
                continue;
            }
            let focused = self.focus == Some(i);
            let c = w.control;
            // SAFETY: run borrows the caller's descriptors and current UTF-8
            // captions through return. No callback runs during drawing.
            let label = unsafe { (*self.captions.add(i)).caption.utf8()? };
            match c.kind {
                LABEL => paint.text(r, label, INK)?,
                BUTTON => ui_font::Button {
                    pressed: self.pressed == Some(i),
                    focused,
                    ..Default::default()
                }
                .draw(paint.pixels, self.size, paint.font, r, label)?,
                TEXT => {
                    let field = w.field.as_ref().unwrap();
                    paint.panel(r, style::WELL);
                    style::field(paint, r, field, &field.pointer, focused)?;
                }
                CHECK | RADIO => {
                    if focused {
                        paint.fill(r, BLUE);
                    }
                    let y = r.y + r.height.saturating_sub(14) / 2;
                    if c.kind == CHECK {
                        checkbox::draw(r.x + 2, y, c.value != 0, |part, color| {
                            paint.fill(part, color)
                        });
                    } else {
                        for dy in 0..13 {
                            let half = [2, 4, 5, 5, 6, 6, 6, 6, 6, 5, 5, 4, 2][dy];
                            paint.fill(rect(r.x + 8 - half, y + dy, 2 * half + 1, 1), style::WELL);
                        }
                        if c.value != 0 {
                            paint.fill(rect(r.x + 6, y + 4, 5, 5), INK);
                        }
                    }
                    paint.text(
                        rect(r.x + 21, r.y, r.width.saturating_sub(21), r.height),
                        label,
                        INK,
                    )?;
                }
                LIST => self.list(i, r, paint)?,
                COMBO => {
                    paint.panel(r, style::WELL);
                    let text = label.split('\n').nth(c.value as usize).unwrap_or("");
                    paint.text(
                        rect(r.x, r.y, r.width.saturating_sub(24), r.height),
                        text,
                        INK,
                    )?;
                    if r.width >= 24 {
                        style::button(
                            paint,
                            rect(r.x + r.width - 24, r.y, 24, r.height),
                            "▼",
                            self.popup == Some(i),
                            focused,
                            true,
                        )?;
                    }
                }
                TABS => {
                    tabs::draw(
                        paint.pixels,
                        self.size,
                        (r.x, r.y, r.width),
                        paint.font,
                        label.split('\n').count(),
                        c.value as usize,
                        |n| label.split('\n').nth(n).unwrap_or(""),
                    )?;
                }
                SLIDER => slider::draw(
                    paint.pixels,
                    self.size.0,
                    r,
                    c.value,
                    100,
                    if focused { BLUE } else { style::STEEL },
                ),
                _ => return Err(-22),
            }
        }
        if let Some(i) = self.popup {
            self.list(i, self.popup_rect(i), paint)?;
        }
        self.menu.paint_marked(
            &self.menus.views,
            paint.pixels,
            self.size,
            paint.font,
            |id| self.menus.enabled(*id),
            |id| self.menus.mark(*id),
        )?;
        self.clipboard.draw(paint.pixels, self.size, paint.font)
    }
}

impl Host for Form<'_> {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        let field = self.controls[self.focus?].field.as_ref()?;
        Some((&field.bytes[field.selection()], usize::MAX))
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        let i = self.focus.ok_or(-22)?;
        self.controls[i]
            .field
            .as_mut()
            .ok_or(-22)?
            .apply_clipboard(text, usize::MAX)?;
        self.notify(i);
        Ok(())
    }
    fn text_select_all(&mut self) {
        if let Some(field) = self.focus.and_then(|i| self.controls[i].field.as_mut()) {
            field.select_all();
        }
    }
    fn text_finished(&mut self, _: Result<()>) {
        self.dirty = true;
    }
}

impl WindowEvents for Form<'_> {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if self.closed || op == textbox::COMPLETED {
            return Ok(());
        }
        if let Some(i) = self.popup {
            match op {
                WINDOW_BUTTON if b >> 32 == 1 => {
                    self.popup = None;
                    self.dirty = true;
                    let r = self.popup_rect(i);
                    if let Some((x, y)) = point(a)
                        && contains(r, x, y)
                    {
                        self.choose(i, self.first(i, r) + (y - r.y) / ROW);
                    }
                    return Ok(());
                }
                WINDOW_KEY if matches!(a, 1 | 28 | 57 | 96) && b == 1 => {
                    self.popup = None;
                    self.dirty = true;
                    return Ok(());
                }
                WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_MENU_DISMISS | WINDOW_CLOSE => {
                    self.popup = None
                }
                WINDOW_KEY if matches!(a, 15 | 56 | 100) => self.popup = None,
                _ => {}
            }
        }
        let active = self.text_selection().is_some() && !self.menu.is_open();
        if textbox::Host::text_event(self, op, a, b, active) {
            self.dirty = true;
            return Ok(());
        }
        let old = self.menu;
        let input = self
            .menu
            .event_with_items(&self.menus.views, self.size, op, a, b, |id| {
                self.menus.enabled(*id)
            });
        self.dirty |= !self.menu.same_view(&old);
        match input {
            app_menu::Input::Action(id) => {
                self.pressed = None;
                self.dirty = true;
                let result = self.menus.activate(id, self.context);
                if result != 0 {
                    self.closed = true;
                    self.error = (result < 0).then_some(result);
                }
                return Ok(());
            }
            app_menu::Input::Consumed => {
                self.pressed = None;
                return Ok(());
            }
            _ => {}
        }
        let (shift, ctrl) = self.clipboard.shift_ctrl();
        if matches!(
            op,
            WINDOW_BUTTON | WINDOW_MOTION | WINDOW_RESET | WINDOW_CONFIGURE
        ) {
            for i in 0..self.controls.len() {
                let r = self.bounds(i);
                if let Some(field) = &mut self.controls[i].field
                    && field.pointer_event(r, 5, shift, (op, a, b))
                {
                    self.focus = Some(i);
                    if textbox::Input::context_press(op, b) {
                        self.open_text_menu(a, self.size);
                    }
                    self.dirty = true;
                    return Ok(());
                }
            }
        }
        match op {
            WINDOW_CLOSE => self.closed = true,
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.size = (a as usize, b as usize);
                self.pressed = None;
                self.dirty = true;
            }
            WINDOW_RESET | WINDOW_BUTTON_CANCEL => {
                self.pressed = None;
                self.dirty = true;
                if op == WINDOW_RESET {
                    self.locks = b & 3;
                }
            }
            WINDOW_LOCK_STATE => self.locks = a,
            WINDOW_KEY if b != 0 => {
                self.dirty = true;
                if a == 15 && !ctrl {
                    self.tab(shift);
                } else if let Some(i) = self.focus {
                    if let Some(field) = &mut self.controls[i].field {
                        let before = field.revision;
                        field.key(a, shift, ctrl, self.locks)?;
                        if before != field.revision {
                            self.notify(i);
                        }
                    } else if self.controls[i].control.kind >= LIST {
                        let c = self.controls[i].control;
                        let n = c.value as usize;
                        match a {
                            103 | 105 => self.choose(i, n.saturating_sub(1)),
                            106 | 108 => self.choose(i, n + 1),
                            102 => self.choose(i, 0),
                            107 => self.choose(i, self.choices(i).split('\n').count() - 1),
                            28 | 57 | 62 | 96 if c.kind == COMBO && b == 1 => self.popup = Some(i),
                            _ => {}
                        }
                    } else if matches!(a, 28 | 57 | 96) && b == 1 {
                        self.activate(i);
                    } else if self.controls[i].control.kind == SLIDER && matches!(a, 105 | 106) {
                        let v = &mut self.controls[i].control.value;
                        *v = if a == 105 {
                            v.saturating_sub(1)
                        } else {
                            (*v + 1).min(100)
                        };
                        self.notify(i);
                    }
                }
            }
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                let hit = point(a).and_then(|(x, y)| {
                    (0..self.controls.len()).find(|&i| {
                        self.controls[i].control.kind != LABEL && contains(self.bounds(i), x, y)
                    })
                });
                self.dirty = true;
                if b >> 32 == 1 {
                    self.pressed = hit;
                    if let Some(i) = hit {
                        self.focus = hit;
                        let r = self.bounds(i);
                        let x = (a as u32 as usize).saturating_sub(r.x);
                        let y = ((a >> 32) as usize).saturating_sub(r.y);
                        match self.controls[i].control.kind {
                            SLIDER => self.slide(i, a as i32),
                            LIST if y / ROW < r.height / ROW => {
                                self.choose(i, self.first(i, r) + y / ROW)
                            }
                            COMBO => self.popup = Some(i),
                            TABS => {
                                if let Some(n) =
                                    tabs::hit(r.width, self.choices(i).split('\n').count(), x, y)
                                {
                                    self.choose(i, n);
                                }
                            }
                            _ => {}
                        }
                    }
                } else if let Some(i) = self.pressed.take()
                    && hit == Some(i)
                    && self.controls[i].control.kind != SLIDER
                {
                    self.activate(i);
                }
            }
            WINDOW_MOTION
                if let Some(i) = self.pressed
                    && self.controls[i].control.kind == SLIDER =>
            {
                self.slide(i, a as i32)
            }
            _ => {}
        }
        Ok(())
    }
}

fn run(form: Form<'_>) -> Result<()> {
    let directory = login_directory()?;
    let mut font = ui_font::open(None, 2 * 1024 * 1024, 256 * 1024)?;
    let watchdog = Watchdog::start()?;
    let title = form.menus.views[0].label;
    let size = form.size;
    let client = Client::connect_fitted(directory.0, form)?;
    client.open_configured(title.as_bytes(), &[], size)?;
    let mut transfer = None;
    let mut menu_open = false;
    let mut keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= keepalive {
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        textbox::step(&client, &mut transfer);
        let mut state = client.state.borrow_mut();
        if state.closed {
            return state.error.map_or(Ok(()), Err);
        }
        if menu_open != state.menu.is_open() {
            menu_open = state.menu.is_open();
            drop(state);
            if let Err(error) = client.set_menu_state(menu_open)
                && !client.state.borrow().closed
            {
                return Err(error);
            }
            continue;
        }
        if core::mem::take(&mut state.dirty) {
            let (width, height) = state.size;
            let frame = Mapping::new(width * height * 4)?;
            // SAFETY: exclusively owned aligned mapping sized for the checked extent.
            let pixels = unsafe {
                core::slice::from_raw_parts_mut(frame.ptr.as_ptr().cast(), width * height)
            };
            state.draw(&mut Paint {
                pixels,
                size: state.size,
                font: &mut font,
            })?;
            drop(state);
            match client.present(width, height, |i| pixels[i]) {
                // The reply wait can dispatch Close or a closing callback.
                // Return the form's outcome via the closed-state check above.
                Err(_) if client.state.borrow().closed => {}
                Err(STALE_CONFIGURE) => client.state.borrow_mut().dirty = true,
                result => result?,
            }
            continue;
        }
        drop(state);
        client.wait_event()?;
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_run(
    title: Span<u8>,
    width: u32,
    height: u32,
    controls: *const Control,
    count: usize,
    callback: Option<Callback>,
    context: Context,
) -> i64 {
    // SAFETY: same borrowing contract, with the default application menu.
    unsafe {
        gultall_ui_v1_run_menus(
            title,
            width,
            height,
            controls,
            count,
            callback,
            context,
            core::ptr::null(),
        )
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_run_menus(
    title: Span<u8>,
    width: u32,
    height: u32,
    controls: *const Control,
    count: usize,
    callback: Option<Callback>,
    context: Context,
    config: *const Config,
) -> i64 {
    if ACTIVE.swap(true, Ordering::Acquire) {
        return -16;
    }
    let outcome = (|| {
        // SAFETY: the caller retains title and control array until the
        // synchronous event loop has retired the window and all workers.
        let title = unsafe { title.utf8()? };
        let size = (width as usize, height as usize);
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 4 * 1024 * 1024 {
            return Err(-22);
        }
        let mut widgets = Buffer::new();
        // SAFETY: the API borrows this initialized array until run returns.
        let input = unsafe {
            Span {
                data: controls,
                len: count,
            }
            .get()?
        };
        widgets.reserve(count)?;
        for &c in input {
            if c.kind > TABS
                || c.flags & !15 != 0
                || c.width == 0
                || c.height == 0
                || c.x.checked_add(c.width).is_none_or(|x| x > width)
                || c.y
                    .checked_add(c.height)
                    .is_none_or(|y| y > height.saturating_sub(app_menu::BAR_HEIGHT as u32))
                || (matches!(c.kind, CHECK | RADIO) && c.value > 1)
                || (c.kind == SLIDER && c.value > 100)
            {
                return Err(-22);
            }
            // SAFETY: caller supplies a live caption for each control.
            let label = unsafe { c.caption.utf8()? };
            if c.kind >= LIST
                && (label.is_empty()
                    || label.len() > 8192
                    || c.value as usize >= label.split('\n').count()
                    || (c.kind == TABS && c.height != 24)
                    || (c.kind == LIST && c.height < ROW as u32))
            {
                return Err(-22);
            }
            let field = if c.kind == TEXT {
                Some(Field::new(label.as_bytes())?)
            } else {
                None
            };
            widgets.push(Widget { control: c, field });
        }
        // Item storage outlives every borrowed menu view, including during callbacks.
        let mut items = Buffer::new();
        // SAFETY: the synchronous caller retains all menu descriptors and strings.
        let menus = unsafe { Menus::build(title, config, &mut items)? };
        let mut form = Form {
            initial: size,
            size,
            controls: widgets,
            captions: controls,
            callback,
            context,
            menus,
            menu: MenuBar::new(),
            clipboard: Default::default(),
            focus: None,
            pressed: None,
            popup: None,
            dirty: true,
            locks: 0,
            closed: false,
            error: None,
        };
        form.tab(false);
        run(form)
    })();
    ACTIVE.store(false, Ordering::Release);
    outcome.map_or_else(|e| e, |_| 0)
}

#[path = "crash_dialog.rs"]
mod crash_dialog;
