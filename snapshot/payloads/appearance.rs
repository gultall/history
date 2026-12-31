#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]
//! Independent managed window for editing the signed-in account's appearance.

#[path = "appearance/settings.rs"]
mod appearance_settings;
mod clipboard_client;
mod clipboard_wire;
#[path = "lib/color_picker.rs"]
mod color_picker;
mod desktop;
mod desktop_client;
mod desktop_geometry;
#[path = "appearance/dialog.rs"]
mod dialog;
#[path = "appearance/paint.rs"]
mod paint;
#[path = "lib/buffer.rs"]
mod storage;
mod text_edit;
mod ui_dialogs;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)] // Each payload uses the relevant shared entry points.
mod ui_font;

use desktop::*;
use desktop_client::{Client, Watchdog, WindowEvents};
use desktop_geometry::Point;
use dialog::{Action, Editor, Layout};
use gultall_syscall as p;
use gultall_text::Font;
use ui_dialogs::textbox;

const TITLE: &[u8] = b"Appearance";
const ICON: &[u8] = include_bytes!("../config/icons/appearance.png");
const FONT_WORK: usize = 2 * 1024 * 1024;
const EXTENT: (usize, usize) = (522, 352);

struct Window {
    layout: Layout,
    editor: Editor,
    modifiers: u8,
    locks: u64,
    pending: Option<Action>,
    clipboard: textbox::Input,
    closed: bool,
    dirty: bool,
}

impl Window {
    fn new(editor: Editor) -> Self {
        Self {
            layout: Layout {
                width: EXTENT.0,
                height: EXTENT.1,
            },
            editor,
            modifiers: 0,
            locks: 0,
            pending: None,
            clipboard: textbox::Input::default(),
            closed: false,
            dirty: true,
        }
    }

    fn activate(&mut self, action: Option<Action>) {
        match action {
            Some(Action::Close) => self.closed = true,
            Some(action) => self.pending = Some(action),
            None => {}
        }
    }

    fn apply(&mut self, home: Option<&[u8]>, action: Action) {
        let result = match action {
            Action::Apply(close) => home.ok_or(-13).and_then(|home| {
                self.editor.draft.save(home, &self.editor.edits)?;
                for (font, edit) in self
                    .editor
                    .draft
                    .font_overrides
                    .iter_mut()
                    .zip(&self.editor.edits[5..7])
                {
                    match edit {
                        appearance_settings::Edit::Keep => {}
                        appearance_settings::Edit::Set => *font = true,
                        appearance_settings::Edit::Inherit => *font = false,
                    }
                }
                self.editor.edits.fill(appearance_settings::Edit::Keep);
                self.closed = close;
                Ok(())
            }),
            Action::Restore(font) => appearance_settings::read(None)
                .and_then(|inherited| self.editor.restore(&inherited, font)),
            Action::Close | Action::Browse(_) => unreachable!(),
        };
        self.editor.status = match result {
            Ok(()) => match action {
                Action::Apply(_) => "Saved. Reopen apps or sign in again to refresh fonts.",
                Action::Restore(_) => "Inherited values selected. Apply to save.",
                Action::Close | Action::Browse(_) => unreachable!(),
            },
            Err(error) => {
                log(b"appearance: could not save preferences\n");
                self.editor.error = Some(match error {
                    -22 => "Image and font paths must be absolute.",
                    -74 | -2 | -95 => "Could not save. Check the font path and file.",
                    -13 | -1 => "Save failed. Permission denied.",
                    -12 => "Save failed. Out of memory.",
                    -28 => "Save failed. No space left.",
                    -30 => "Save failed. Read-only filesystem.",
                    _ => "Save failed. Check the preference file.",
                });
                ""
            }
        };
        self.dirty = true;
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
        } else if value != 0 && self.pending.is_none() {
            if self.layout.fits() || code == 1 && self.editor.picker.is_some() {
                let action = self.editor.key(
                    code as u16,
                    self.modifiers & 3 != 0,
                    self.modifiers & 12 != 0,
                    self.modifiers & 48 != 0,
                    self.locks,
                );
                self.activate(action);
                self.dirty = true;
            } else if code == 1 {
                self.closed = true;
            }
        }
    }
}

impl WindowEvents for Window {
    fn closed(&self) -> bool {
        self.closed && self.pending.is_none()
    }

    fn event(&mut self, operation: u64, a: u64, b: u64) -> Result<()> {
        if operation == textbox::COMPLETED
            || textbox::Host::text_event(
                self,
                operation,
                a,
                b,
                self.layout.fits()
                    && self.pending.is_none()
                    && self.editor.text_selection().is_some(),
            )
        {
            self.dirty = true;
            return Ok(());
        }
        if self.pending.is_none()
            && self
                .editor
                .text_pointer(self.layout, self.modifiers & 3 != 0, (operation, a, b))
        {
            self.clipboard.invalidate();
            if textbox::Input::context_press(operation, b) {
                textbox::Host::open_text_menu(self, a, (self.layout.width, self.layout.height));
            }
            self.dirty = true;
            return Ok(());
        }
        match operation {
            WINDOW_CONFIGURE
                if a > 0 && b > 0 && a.checked_mul(b).is_some_and(|n| n <= 4 * 1024 * 1024) =>
            {
                self.layout = Layout {
                    width: a as usize,
                    height: b as usize,
                };
                self.editor.reset_pointer();
                self.dirty = true;
            }
            WINDOW_CLOSE => self.closed = true,
            WINDOW_RESET => {
                self.modifiers = 0;
                if a == 1 {
                    self.locks = b & 3;
                }
                self.editor.reset_pointer();
                self.dirty = true;
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => self.locks = a,
            WINDOW_KEY if b <= 2 => self.key(a, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) && self.pending.is_none() => {
                let point = Point {
                    x: a as i32,
                    y: (a >> 32) as i32,
                };
                let action =
                    self.editor
                        .pointer(self.layout, point, b >> 32 == 1, p::monotonic_time());
                self.activate(action);
                self.dirty = true;
            }
            _ => {}
        }
        Ok(())
    }
}

impl textbox::Host for Window {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.editor.text_selection()
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.editor.text_replace(text)
    }
    fn text_select_all(&mut self) {
        if let dialog::Control::Field(index) = self.editor.focus {
            self.editor
                .cursor
                .select_all(self.editor.field(index).bytes().len());
        }
    }
    fn text_finished(&mut self, outcome: Result<()>) {
        if outcome.is_err() {
            self.editor.error = Some("Clipboard action failed.");
        }
        self.dirty = true;
    }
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
        {
            let state = client.state.borrow();
            paint::draw(self.layout, &state.editor, next, font)?;
            state.clipboard.draw(next, (width, height), font)?;
        }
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
        core::mem::swap(&mut self.work, &mut self.prior);
        Ok(())
    }
}

fn event_loop(
    client: &Client<Window>,
    watchdog: &Watchdog,
    font: &mut Font,
    home: Option<&[u8]>,
) -> Result<()> {
    let mut frame = None;
    let mut clipboard = None;
    let mut next_keepalive = 0;
    loop {
        watchdog.check()?;
        let now = p::monotonic_time();
        if now >= next_keepalive {
            client.keepalive(now)?;
            next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
        }
        textbox::step(client, &mut clipboard);
        let pending = client.state.borrow_mut().pending.take();
        match pending {
            Some(Action::Browse(index)) => {
                if let Err(error) = browse(client, font, home, index) {
                    let _ = ui_dialogs::file_error(client, font, "Appearance", error);
                }
                client.state.borrow_mut().dirty = true;
            }
            Some(action) => client.state.borrow_mut().apply(home, action),
            None => {}
        }
        let (layout, dirty, closed) = {
            let state = client.state.borrow();
            (state.layout, state.dirty, state.closed())
        };
        if closed {
            return Ok(());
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
                Err(STALE_CONFIGURE) => {
                    frame = None;
                    client.state.borrow_mut().dirty = true;
                }
                Err(-22) if layout != client.state.borrow().layout => continue,
                result => result?,
            }
            continue;
        }
        let error = client.state.borrow_mut().editor.error.take();
        if let Some(detail) = error {
            ui_dialogs::error_message(client, font, "Appearance", detail)?;
            continue;
        }
        client.wait_event()?;
    }
}

fn browse(
    client: &Client<Window>,
    font: &mut Font,
    home: Option<&[u8]>,
    index: usize,
) -> Result<()> {
    let mut initial = storage::Buffer::new();
    initial.append(client.state.borrow().editor.field(index).bytes())?;
    let (directory, _) = ui_dialogs::split(&initial);
    let title = match index {
        1 => "Choose Menu Icon",
        2 => "Choose Wallpaper",
        3 => "Choose Interface Font",
        _ => "Choose Monospace Font",
    };
    if let Some(selection) = ui_dialogs::pick(
        client,
        font,
        title,
        ui_dialogs::Mode::Open,
        home,
        directory,
        b"",
    )? {
        client
            .state
            .borrow_mut()
            .editor
            .set_path(index, selection.path())?;
    }
    Ok(())
}

fn run(startup: &p::Startup) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut environment = p::Environment::new();
    // SAFETY: native entry retains the validated startup environment.
    unsafe { environment.from_startup(startup) }?;
    let home = environment.get(b"HOME")?;
    let (options, warning) = match appearance_settings::read(home) {
        Ok(options) => (options, ""),
        Err(_) => (
            appearance_settings::read(None)?,
            "Personal settings could not be read. Showing inherited values.",
        ),
    };
    let mut editor = Editor::new(&options)?;
    editor.status = if warning.is_empty() {
        if options.personal {
            "Personal appearance preferences."
        } else {
            "Using inherited appearance preferences."
        }
    } else {
        editor.error = Some(warning);
        "Using inherited appearance preferences."
    };
    let watchdog = Watchdog::start()?;
    let client = Client::connect_fitted(directory.0, Window::new(editor))?;
    let mut font = ui_font::open(home, FONT_WORK, 256 * 1024)?;
    client.open_configured(TITLE, ICON, EXTENT)?;
    match event_loop(&client, &watchdog, &mut font, home) {
        Err(-125) if client.state.borrow().closed() => Ok(()),
        result => result,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("appearance", info)
}

entry!(appearance_entry, appearance_main);
extern "C" fn appearance_main(startup: u64) -> ! {
    // SAFETY: native entry retains the validated startup record until join.
    let result = run(unsafe { &*(startup as *const p::Startup) });
    if result.is_err() {
        log(b"appearance: window service failed\n");
    }
    // SAFETY: the worker has released its window, mappings and handles.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    if startup.argc != 1 || startup.grant_count > 1 {
        return 2;
    }
    match thread_with_stack(appearance_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the completion handle remains live through join.
        Ok(completion) => unsafe { p::thread_join(completion.0) as i32 },
        Err(_) => 1,
    }
}
