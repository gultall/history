//! Connects the UI controls to the caller's existing
//! managed-window transport and watchdog.
#![allow(dead_code)] // Applications pick the entry points they need.

#[path = "dialog_paint.rs"]
pub(crate) mod dialog_paint;
#[path = "file_ui/modal.rs"]
pub(crate) mod modal;
#[path = "textbox_clipboard.rs"]
pub(crate) mod textbox;

use crate::{
    desktop::{IDLE_DEADLINE, Result},
    desktop_client::{Client, WindowEvents},
};
use dialog_paint::{Input, Paint};
use gultall_syscall as p;
use gultall_text::Font;
use gultall_ui::Input as Event;
pub(crate) use gultall_ui::{Buttons, Choice, Icon, Message, Mode, Picker, Selection};

impl modal::Dialog for Picker<'_> {
    type Action = gultall_ui::PickerAction;

    fn title(&self) -> &[u8] {
        self.title()
    }

    fn icon(&self) -> &'static [u8] {
        self.icon()
    }

    fn size(&self) -> (usize, usize) {
        self.size()
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        self.draw(paint.pixels, paint.size, paint.font)
    }

    fn error(&mut self, error: i64) {
        self.error(error);
    }

    fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.text_selection()
    }

    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.text_replace(text)
    }

    fn text_focus_at(&mut self, size: (usize, usize), point: u64) -> bool {
        self.text_focus_at(size, point)
    }

    fn text_select_all(&mut self) {
        self.text_select_all();
    }

    fn tick(&mut self, now: u64, progress: &mut dyn FnMut() -> Result<()>) -> bool {
        self.tick(now, &mut || progress())
    }

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Self::Action> {
        translate(self.event(size, op, a, b))
    }
}

impl modal::Dialog for Message<'_> {
    type Action = Choice;

    fn title(&self) -> &[u8] {
        self.title()
    }

    fn size(&self) -> (usize, usize) {
        self.size()
    }

    fn draw(&self, paint: &mut Paint<'_>) -> Result<()> {
        self.draw(paint.pixels, paint.size, paint.font)
    }

    fn error(&mut self, _: i64) {}

    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Choice> {
        translate(self.event(size, op, a, b))
    }
}

fn translate<T>(event: Event<T>) -> Input<T> {
    match event {
        Event::Stay => Input::None,
        Event::Select(value) => Input::Choose(value),
        Event::Dismiss => Input::Cancel,
    }
}

pub(crate) fn lease<E: WindowEvents>(parent: &Client<E>) -> impl FnMut() -> Result<()> + '_ {
    let mut next = 0;
    move || {
        let now = p::monotonic_time();
        if now >= next {
            parent.keepalive(now)?;
            next = now.saturating_add(IDLE_DEADLINE / 4);
        }
        Ok(())
    }
}

/// Run on the window continuation with no parent state borrow. Cancellation
/// leaves caller state intact; the selection is caller-owned after return.
pub(crate) fn pick(
    parent: &Client<impl WindowEvents>,
    font: &mut Font,
    title: &str,
    mode: Mode,
    home: Option<&[u8]>,
    directory: Option<&[u8]>,
    name: &[u8],
) -> Result<Option<Selection>> {
    let picker = Picker::new(title, mode, home, directory, name, lease(parent))?;
    pick_prepared(parent, font, picker, |_| Ok(())).map(|outcome| outcome.map(|(path, ())| path))
}

/// Prepare an application-specific overwrite witness before the question is
/// shown. Only a confirmed overwrite can return a prepared witness.
pub(crate) fn pick_prepared<T: Default>(
    parent: &Client<impl WindowEvents>,
    font: &mut Font,
    mut picker: Picker<'_>,
    mut prepare: impl FnMut(&[u8]) -> Result<T>,
) -> Result<Option<(Selection, T)>> {
    let mut prepared = T::default();
    let mut result = None;
    modal::run_with(parent, &mut picker, font, |picker, action, progress| {
        if let Some(selection) = picker.activate(action, progress)? {
            let witness = if selection.overwrite() {
                core::mem::take(&mut prepared)
            } else {
                T::default()
            };
            result = Some((selection, witness));
            return Ok(true);
        }
        if let Some(path) = picker.replacement_path() {
            prepared = prepare(path).inspect_err(|_| picker.reject_replacement())?;
        }
        Ok(false)
    })?;
    Ok(result)
}

/// Escape and window close return None without selecting a button.
pub(crate) fn message(
    parent: &Client<impl WindowEvents>,
    font: &mut Font,
    mut message: Message<'_>,
) -> Result<Option<Choice>> {
    let mut result = None;
    modal::run(parent, &mut message, font, |_, choice| {
        result = Some(choice);
        Ok(())
    })?;
    Ok(result)
}

pub(crate) fn file_error(
    parent: &Client<impl WindowEvents>,
    font: &mut Font,
    title: &str,
    errno: i64,
) -> Result<()> {
    let detail = match errno {
        -1 | -13 => "Permission denied.",
        -2 => "The file or folder could not be found.",
        -12 => "There is not enough memory.",
        -17 => "A file now exists at that path. Choose it again to replace it.",
        -28 => "There is no space left on the device.",
        -30 => "The filesystem is read-only.",
        -74 => "The file is invalid or has an unsupported format.",
        _ => "The file operation could not be completed.",
    };
    error_message(parent, font, title, detail)
}

pub(crate) fn error_message(
    parent: &Client<impl WindowEvents>,
    font: &mut Font,
    title: &str,
    detail: &str,
) -> Result<()> {
    let body = error_body(font, title, detail)?;
    message(parent, font, body).map(drop)
}

fn error_body<'a>(font: &mut Font, title: &'a str, detail: &'a str) -> Result<Message<'a>> {
    // The message icon and margins reserve 81 pixels of the 448-pixel body.
    let mut lines = [""; 8];
    let mut count = 0;
    let mut rest = detail;
    while !rest.is_empty() {
        let line = lines.get_mut(count).ok_or(-22)?;
        let mut end = 0;
        let mut word = 0;
        let mut advance = 0i64;
        for (index, ch) in rest.char_indices() {
            if ch.is_whitespace() {
                word = index;
            }
            advance += i64::from(font.advance(15, ch)?.max(0));
            if ch == '\n' || advance > 367 * 64 {
                if word != 0 {
                    end = word;
                }
                break;
            }
            end = index + ch.len_utf8();
        }
        if end == 0 {
            end = rest.chars().next().unwrap().len_utf8();
        }
        *line = &rest[..end];
        rest = rest[end..].trim_start();
        count += 1;
    }
    Message::new(title, &lines[..count], Icon::Error, Buttons::Ok, Choice::Ok)
}

pub(crate) fn split(path: &[u8]) -> (Option<&[u8]>, &[u8]) {
    match path.iter().rposition(|&c| c == b'/') {
        Some(at) => (Some(&path[..at.max(1)]), &path[at + 1..]),
        None => (None, path),
    }
}
