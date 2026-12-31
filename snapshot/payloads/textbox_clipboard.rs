//! Clipboard commands for a focused single-line field. The caller invalidates
//! the epoch on edits, focus changes, and pointer movement of the selection.
use crate::desktop::{Result, status};
use crate::desktop_client::{Client, WindowEvents};
use crate::{clipboard_client as transport, clipboard_wire, storage};
#[path = "textbox_menu.rs"]
mod menu;

pub(crate) use transport::COMPLETED;

pub(crate) use menu::Command;

#[derive(Clone, Copy, Default)]
pub(crate) struct Input {
    pub(crate) request: Option<Command>,
    modifiers: u8,
    epoch: u64,
    context: Option<menu::Menu>,
    held: bool,
}

enum Event {
    Pass,
    Consumed,
    SelectAll,
}

impl Input {
    pub(crate) fn shift_ctrl(&self) -> (bool, bool) {
        (self.modifiers & 12 != 0, self.modifiers & 3 != 0)
    }

    pub(crate) fn context_press(op: u64, b: u64) -> bool {
        op == crate::desktop::WINDOW_BUTTON
            && b as u32 == u32::from(gultall_syscall::BTN_LEFT + 1)
            && b >> 32 == 1
    }

    pub(crate) fn open_context(&mut self, point: u64, size: (usize, usize), selection: bool) {
        self.invalidate();
        self.context = Some(menu::Menu::new(point, size, selection));
        self.request = Some(Command::Probe);
    }

    pub(crate) fn draw(
        &self,
        pixels: &mut [u32],
        size: (usize, usize),
        font: &mut gultall_text::Font,
    ) -> Result<()> {
        if let Some(menu) = &self.context {
            menu.draw(pixels, size, font)?;
        }
        Ok(())
    }
    fn event(&mut self, op: u64, a: u64, b: u64, active: bool) -> Event {
        use crate::desktop::*;
        if op == WINDOW_KEY {
            let modifier = match a {
                29 => 1,
                97 => 2,
                42 => 4,
                54 => 8,
                56 => 16,
                100 => 32,
                125 => 64,
                126 => 128,
                _ => 0,
            };
            if modifier != 0 {
                if b == 0 {
                    self.modifiers &= !modifier;
                } else {
                    self.modifiers |= modifier;
                }
                return Event::Pass;
            }
            if active
                && self.modifiers & 3 != 0
                && self.modifiers & !3 == 0
                && let Some(command) = Command::key(a)
            {
                if b == 1 {
                    return self.command(Some(command));
                }
                return Event::Consumed;
            }
        }
        if op == WINDOW_RESET {
            self.modifiers = 0;
            self.held = false;
        }
        if let Some(menu) = &mut self.context {
            match menu.event(op, a, b) {
                menu::Event::Close(command) => {
                    return self.command(command);
                }
                menu::Event::Stay => return Event::Consumed,
                menu::Event::Pass => {}
            }
        }
        if op == WINDOW_BUTTON && b as u32 == u32::from(gultall_syscall::BTN_LEFT) {
            self.held = b >> 32 == 1;
        }
        if matches!(
            op,
            WINDOW_RESET | WINDOW_BUTTON | WINDOW_CLOSE | WINDOW_CONFIGURE | WINDOW_MENU_DISMISS
        ) || op == WINDOW_KEY && b != 0
            || op == WINDOW_MOTION && self.held
        {
            self.invalidate();
        }
        Event::Pass
    }

    fn command(&mut self, command: Option<Command>) -> Event {
        self.invalidate();
        if command == Some(Command::SelectAll) {
            return Event::SelectAll;
        }
        self.request = command;
        Event::Consumed
    }

    pub(crate) fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.request = None;
        self.context = None;
    }

    pub(crate) fn start(
        &self,
        client: &Client<impl WindowEvents>,
        command: Command,
        selected: &[u8],
        limit: usize,
    ) -> Result<Option<Transfer>> {
        let action = match command {
            Command::Paste => transport::Action::FetchText(limit),
            Command::Probe => transport::Action::HasText(limit),
            Command::SelectAll => return Ok(None),
            _ if selected.is_empty() => return Ok(None),
            _ => {
                core::str::from_utf8(selected).map_err(|_| -84)?;
                let mut item = storage::Buffer::new();
                transport::append_representation(&mut item, clipboard_wire::TEXT, selected)?;
                transport::Action::Publish(item)
            }
        };
        let managed = client.updates.as_ref().ok_or(-5)?.0;
        let job = transport::Job::start(managed, client.event_sender(), action)?;
        Ok(Some(Transfer {
            command,
            job,
            epoch: self.epoch,
        }))
    }
}

pub(crate) struct Transfer {
    command: Command,
    job: transport::Job,
    epoch: u64,
}

impl Transfer {
    pub(crate) fn ready(&self) -> bool {
        self.job.ready()
    }

    /// A cut supplies an empty replacement only after publication succeeds.
    /// An empty paste and an unavailable representation leave the field intact.
    pub(crate) fn finish(
        self,
        input: &Input,
        replace: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<()> {
        let result = self.job.finish();
        if self.epoch != input.epoch {
            return Ok(());
        }
        match (self.command, result) {
            (Command::Cut, Ok(transport::Response::Committed)) => replace(&[]),
            (Command::Copy, Ok(transport::Response::Committed)) => Ok(()),
            (Command::Paste, Ok(transport::Response::Selected(item))) if !item.data.is_empty() => {
                replace(&item.data)
            }
            (Command::Paste, Ok(transport::Response::Selected(_)) | Err(-61 | -95)) => Ok(()),
            (_, Err(error)) => status(error).map(|_| ()),
            _ => Err(-74),
        }
    }
}

pub(crate) trait Host: WindowEvents {
    fn clipboard_input(&mut self) -> &mut Input;
    fn text_selection(&self) -> Option<(&[u8], usize)>;
    fn text_replace(&mut self, text: &[u8]) -> Result<()>;
    fn text_select_all(&mut self);
    fn text_finished(&mut self, outcome: Result<()>);

    /// Apply local selection during dispatch so the next queued event sees it.
    /// Clipboard transfers still start outside dispatch and use the epoch.
    fn text_event(&mut self, op: u64, a: u64, b: u64, active: bool) -> bool {
        match self.clipboard_input().event(op, a, b, active) {
            Event::Pass => false,
            Event::Consumed => true,
            Event::SelectAll => {
                self.text_select_all();
                self.text_finished(Ok(()));
                true
            }
        }
    }

    fn open_text_menu(&mut self, point: u64, size: (usize, usize)) {
        if let Some((selected, _)) = self.text_selection() {
            let selection = !selected.is_empty() && core::str::from_utf8(selected).is_ok();
            self.clipboard_input().open_context(point, size, selection);
        }
    }
}

pub(crate) fn step<T: Host>(client: &Client<T>, pending: &mut Option<Transfer>) {
    let mut host = client.state.borrow_mut();
    if let Some(command) = host.clipboard_input().request.take() {
        drop(pending.take());
        let input = *host.clipboard_input();
        if let Some((selected, limit)) = host.text_selection() {
            match input.start(client, command, selected, limit) {
                Ok(job) => *pending = job,
                Err(error) => host.text_finished(Err(error)),
            }
        }
    }
    if pending.as_ref().is_some_and(Transfer::ready) {
        let transfer = pending.take().unwrap();
        let input = *host.clipboard_input();
        if transfer.command == Command::Probe {
            let result = transfer.job.finish();
            if transfer.epoch == input.epoch
                && let Some(menu) = &mut host.clipboard_input().context
            {
                menu.paste = matches!(result, Ok(transport::Response::HasText(true)));
            }
            host.text_finished(Ok(()));
            return;
        }
        let outcome = transfer.finish(&input, |text| host.text_replace(text));
        host.text_finished(outcome);
    }
}

/// Document editors own multiline selection, undo, and delayed Cut semantics.
/// Lend them the standard menu without replacing their editing commands.
#[derive(Default)]
#[allow(dead_code)] // Optional in clients with single-line fields only.
pub(crate) struct DocumentMenu {
    popup: Option<menu::Menu>,
    probe: Option<transport::Job>,
    requested: bool,
}

#[allow(dead_code)]
impl DocumentMenu {
    pub fn open(&mut self, point: u64, size: (usize, usize), selected: bool) {
        self.popup = Some(menu::Menu::new(point, size, selected));
        self.requested = true;
    }

    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    // Poll outside event dispatch. Call only while the document transport is idle.
    pub fn poll(&mut self, managed: u64, sender: u64) -> bool {
        if self.popup.is_none() {
            self.probe = None;
            self.requested = false;
            return false;
        }
        if core::mem::take(&mut self.requested) {
            self.probe = None;
            self.probe =
                transport::Job::start(managed, sender, transport::Action::HasText(usize::MAX)).ok();
        }
        if self.probe.as_ref().is_some_and(transport::Job::ready) {
            let result = self.probe.take().unwrap().finish();
            if let Some(menu) = &mut self.popup {
                menu.paste = matches!(result, Ok(transport::Response::HasText(true)));
            }
            return true;
        }
        false
    }

    pub fn event(&mut self, op: u64, a: u64, b: u64) -> Option<Option<Command>> {
        use crate::desktop::*;
        let popup = self.popup.as_mut()?;
        if op == WINDOW_KEY && matches!(a, 29 | 42 | 54 | 56 | 97 | 100 | 125 | 126) {
            return None;
        }
        match popup.event(op, a, b) {
            menu::Event::Close(command) => {
                self.popup = None;
                Some(command)
            }
            menu::Event::Stay => Some(None),
            menu::Event::Pass => {
                if matches!(
                    op,
                    WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_CLOSE | WINDOW_MENU_DISMISS
                ) {
                    self.popup = None;
                }
                None
            }
        }
    }

    pub fn draw(
        &self,
        pixels: &mut [u32],
        size: (usize, usize),
        font: &mut gultall_text::Font,
    ) -> Result<()> {
        if let Some(menu) = &self.popup {
            menu.draw(pixels, size, font)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::WINDOW_KEY;

    #[derive(Default)]
    struct Field {
        input: Input,
        selected: bool,
    }

    impl WindowEvents for Field {
        fn event(&mut self, _: u64, _: u64, _: u64) -> Result<()> {
            Ok(())
        }

        fn closed(&self) -> bool {
            false
        }
    }

    impl Host for Field {
        fn clipboard_input(&mut self) -> &mut Input {
            &mut self.input
        }

        fn text_selection(&self) -> Option<(&[u8], usize)> {
            Some((if self.selected { b"path" } else { b"" }, 32))
        }

        fn text_replace(&mut self, _: &[u8]) -> Result<()> {
            Ok(())
        }

        fn text_select_all(&mut self) {
            self.selected = true;
        }

        fn text_finished(&mut self, _: Result<()>) {}
    }

    #[test]
    fn next_context_observes_select_all_without_a_transfer_step() {
        let mut field = Field::default();
        field.open_text_menu(0, (320, 192));
        assert!(field.text_event(WINDOW_KEY, 108, 1, true));
        assert!(field.text_event(WINDOW_KEY, 28, 1, true));
        assert!(field.selected);

        field.open_text_menu(0, (320, 192));
        assert!(field.text_event(WINDOW_KEY, 108, 1, true));
        assert!(field.text_event(WINDOW_KEY, 108, 1, true));
        assert!(field.text_event(WINDOW_KEY, 28, 1, true));
        assert!(field.input.request == Some(Command::Cut));
    }
}
