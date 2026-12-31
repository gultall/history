//! The launcher owns a shell surface, so its text field exchanges one bounded
//! item on the private role channel instead of opening a managed window.
use super::*;
use textbox_menu::{Command, Event, Menu};

impl SessionWire {
    fn search_text<'a>(
        &self,
        epoch: u64,
        write: Option<&[u8]>,
        packet: &'a mut [u8; HEADER + wire::SEARCH_LIMIT],
    ) -> Result<&'a [u8]> {
        packet[..HEADER].copy_from_slice(&header(
            wire::SEARCH_TEXT,
            epoch,
            u64::from(write.is_some()),
        ));
        let text = write.unwrap_or_default();
        packet[HEADER..HEADER + text.len()].copy_from_slice(text);
        send(self.commands.0, &packet[..HEADER + text.len()], None)?;
        let n = self.receive(packet)?;
        match decode(&packet[..n]) {
            Some((wire::REPLY, wire::SEARCH_TEXT, code)) => {
                status(code as i64)?;
                Ok(&packet[HEADER..n])
            }
            _ => Err(-74),
        }
    }
}

impl Ui {
    fn search_command(&mut self, command: Command, session: &SessionWire) -> Result<()> {
        let mut packet = [0; HEADER + wire::SEARCH_LIMIT];
        let menu = &mut self.shell.menu;
        let field = &mut menu.field;
        let range = field.selection();
        match command {
            Command::SelectAll => field.select_all(),
            Command::Cut | Command::Copy if !range.is_empty() => {
                session.search_text(self.epoch, Some(&field.bytes[range]), &mut packet)?;
                if command == Command::Cut {
                    field.apply_clipboard(&[], wire::SEARCH_LIMIT)?;
                }
            }
            Command::Paste => {
                let text = session.search_text(self.epoch, None, &mut packet)?;
                field.paste_limited(text, wire::SEARCH_LIMIT)?;
            }
            Command::Probe => {
                let remaining = wire::SEARCH_LIMIT - (field.bytes.len() - range.len());
                if let Some(context) = &mut menu.context {
                    context.paste = session
                        .search_text(self.epoch, None, &mut packet)
                        .is_ok_and(|text| {
                            !text.is_empty()
                                && text.len() <= remaining
                                && path_field::valid_paste(text).is_ok()
                        });
                }
            }
            _ => {}
        }
        menu.scroll = 0;
        menu.selected = None;
        Ok(())
    }

    pub(super) fn search_input(&mut self, op: u64, a: u64, b: u64, session: &SessionWire) -> bool {
        let event = match op {
            wire::KEY => (WINDOW_KEY, a, 1),
            wire::BUTTON => (WINDOW_BUTTON, a, b & 0x1_ffff_ffff),
            wire::MOTION => (WINDOW_MOTION, a, b),
            wire::WHEEL => (WINDOW_WHEEL, a, b),
            _ => return false,
        };
        let top = self.top();
        let menu = &mut self.shell.menu;
        let command = if let Some(context) = &mut menu.context {
            match context.event(event.0, event.1, event.2) {
                Event::Stay => return true,
                Event::Pass => return false,
                Event::Close(command) => {
                    menu.context = None;
                    command
                }
            }
        } else if op == wire::KEY {
            if b & 6 != 2 || menu.programs || menu.settings || menu.find {
                return false;
            }
            let Some(command) = Command::key(a) else {
                return false;
            };
            Some(command)
        } else {
            let search = menu
                .layout(self.width, top, self.catalog.as_deref())
                .search();
            let rect = PixelRect {
                x: search.x.max(0) as usize,
                y: search.y.max(0) as usize,
                width: search.w.max(0) as usize,
                height: search.h.max(0) as usize,
            };
            if !menu.field.pointer_event(rect, 35, false, event) {
                return false;
            }
            menu.selected = Some(Item::Search);
            menu.programs = false;
            menu.settings = false;
            menu.find = false;
            if op == wire::BUTTON && b as u16 == BTN_RIGHT {
                menu.context = Some(Menu::new(
                    a,
                    (self.width as usize, top.max(0) as usize),
                    !menu.field.selection().is_empty(),
                ));
                Some(Command::Probe)
            } else {
                None
            }
        };
        if let Some(command) = command {
            let _ = self.search_command(command, session);
        }
        true
    }
}
