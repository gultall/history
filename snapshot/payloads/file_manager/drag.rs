//! File Manager owns pathname interpretation, user feedback, and dispatch.
//! The compositor supplies a physical gesture and a one-use destination route.

use super::{Button, Point, QueuedTransfer, Transfer, Window, dialogs, model, view};
use crate::{
    buffer::Buffer, desktop::*, desktop_client::Client, file_actions::parent, file_ui, fs,
    launcher_descriptor::bytes,
};
use gultall_syscall as p;
use gultall_text::Font;

#[derive(Default)]
pub(super) struct Drag {
    press: Option<(u64, (usize, usize))>,
    source: Option<Source>,
    request: Option<Request>,
    pub hover: Option<Hover>,
    accepted: Option<Accepted>,
    preview_revision: u64,
    presented_revision: Option<u64>,
}

struct Source {
    tile: Option<(usize, (usize, usize))>,
    serial: u64,
    items: Buffer<DraggedItem>,
    released: Option<u64>,
}

struct DraggedItem {
    path: Buffer<u8>,
    kind: u64,
    witness: Handle,
}

enum Request {
    Begin(u64, u64),
    Destination(u64, Hover),
    Cancel(u64),
}

pub(super) struct Hover {
    pub row: Option<usize>,
    pub path: Buffer<u8>,
    pub moving: bool,
    pub point: (usize, usize),
    identity: (u64, u64),
    _witness: Handle,
}

struct Accepted {
    queue: Buffer<QueuedTransfer>,
    confirm: bool,
}

impl Drag {
    pub fn in_progress(&self) -> bool {
        self.press.is_some() || self.source.is_some() || self.accepted.is_some()
    }

    pub fn preview_revision(&self) -> Option<u64> {
        self.hover.as_ref().map(|_| self.preview_revision)
    }

    pub fn presented(&mut self, revision: Option<u64>) {
        if revision == self.preview_revision() {
            self.presented_revision = revision;
        }
    }

    pub fn clear(&mut self) {
        let serial = self.press.map(|(serial, _)| serial).or_else(|| {
            self.source
                .as_ref()
                .filter(|source| source.released.is_none())
                .map(|source| source.serial)
        });
        let revision = self.preview_revision.wrapping_add(1);
        *self = Self {
            preview_revision: revision,
            ..Self::default()
        };
        if let Some(serial) = serial {
            self.request = Some(Request::Cancel(serial));
        }
    }
}

fn choose_move(op: u64, source: u64, destination: u64) -> bool {
    match op {
        WINDOW_FILE_HOVER_COPY => false,
        WINDOW_FILE_HOVER_MOVE => true,
        _ => source == destination,
    }
}

// Selection changes on click release. Dragging an unselected row
// instead uses just that row, regardless of the previous selection.
fn drag_indices<'a>(selection: &'a [usize], pressed: &'a usize) -> &'a [usize] {
    if selection.contains(pressed) {
        selection
    } else {
        core::slice::from_ref(pressed)
    }
}

impl Source {
    fn rejects(&self, path: &[u8]) -> bool {
        self.items
            .iter()
            .any(|item| parent(&item.path) == path || within(path, &item.path))
    }
}

impl Window {
    fn file_drag_ready(&self) -> bool {
        !self.closed
            && self.page.trash.is_none()
            && self.page.work.is_none()
            && !self.page.history.is_empty()
            && self.page.next_directory.is_none()
            && self.prompt.is_none()
            && self.popup.is_none()
            && self.open_with.is_none()
            && self.properties.is_none()
            && self.address_list.is_none()
            && !self.menu.is_open()
            && self.transfer_error.is_none()
            && self.action_prompt.is_none()
    }

    pub(super) fn remember_file_press(&mut self, at: u64, serial: u64) {
        if self.file_drag_ready()
            && let Some(Button::Row(index)) = self.pressed
            && matches!(
                self.page.listing.rows[index].kind,
                p::FS_FILE_KIND | p::FS_DIRECTORY_KIND
            )
            && let Some(point) = file_ui::point(at)
        {
            self.drag.press = Some((serial, point));
        }
    }

    fn start_file_drag(&mut self, at: u64) -> Result<()> {
        let Some((serial, (x, y))) = self.drag.press else {
            return Ok(());
        };
        let point = Point {
            x: at as i32,
            y: (at >> 32) as i32,
        };
        if point.near(Point {
            x: x as i32,
            y: y as i32,
        }) {
            return Ok(());
        }
        self.drag.press = None;
        self.last_click = None;
        let Some(Button::Row(index)) = self.pressed else {
            return Ok(());
        };
        let indices = drag_indices(&self.page.selection, &index);
        let mut items = Buffer::new();
        items.reserve(indices.len())?;
        let mut instance = None;
        for &index in indices {
            let path = model::child(self.directory(), self.page.listing.name(index))?;
            let row = &self.page.listing.rows[index];
            let kind = row.kind;
            if !matches!(kind, p::FS_FILE_KIND | p::FS_DIRECTORY_KIND) {
                return Err(-95);
            }
            let witness = model::metadata_handle(&path, kind)?;
            let meta = fs::stat(&witness)?;
            if meta.kind != kind || row.inode.is_some_and(|inode| inode != meta.inode) {
                return Err(-116);
            }
            if instance
                .replace(meta.instance)
                .is_some_and(|id| id != meta.instance)
            {
                return Err(-18);
            }
            items.push(DraggedItem {
                path,
                kind,
                witness,
            });
        }
        self.drag.source = Some(Source {
            tile: if self.page.layout.enabled {
                self.tile(index)
                    .map(|r| (index, (x.saturating_sub(r.x), y.saturating_sub(r.y))))
            } else {
                None
            },
            serial,
            items,
            released: None,
        });
        self.drag.request = Some(Request::Begin(serial, instance.ok_or(-22)?));
        Ok(())
    }

    fn file_target(&self, at: u64) -> Option<Option<usize>> {
        let (x, y) = file_ui::point(at)?;
        if !self.file_drag_ready() || !view::files_pane(self, x, y) {
            return None;
        }
        match view::hit(self, x, y) {
            Some(Button::Row(index))
                if self.page.listing.rows[index].kind == p::FS_DIRECTORY_KIND =>
            {
                Some(Some(index))
            }
            None => Some(None),
            _ => None,
        }
    }

    fn file_hover(&mut self, op: u64, at: u64, instance: u64) {
        let Some(row) = self.file_target(at) else {
            self.erase_file_hover();
            return;
        };
        let point = file_ui::point(at).unwrap();
        if let Some(hover) = &mut self.drag.hover
            && hover.row == row
        {
            let moving = choose_move(op, instance, hover.identity.0);
            if hover.moving != moving {
                self.drag.preview_revision = self.drag.preview_revision.wrapping_add(1);
                hover.moving = moving;
                self.dirty = true;
            }
            return;
        }
        self.drag.preview_revision = self.drag.preview_revision.wrapping_add(1);
        self.drag.hover = (|| {
            let path = match row {
                Some(index) => model::child(self.directory(), self.page.listing.name(index))?,
                None => bytes(&[self.directory()])?,
            };
            if let Some(source) = &self.drag.source
                && source.rejects(&path)
            {
                return Err(-22i64);
            }
            let witness = model::metadata_handle(&path, p::FS_DIRECTORY_KIND)?;
            let meta = fs::stat(&witness)?;
            if row
                .and_then(|index| self.page.listing.rows[index].inode)
                .is_some_and(|inode| inode != meta.inode)
            {
                return Err(-116);
            }
            Ok(Hover {
                row,
                path,
                moving: choose_move(op, instance, meta.instance),
                point,
                identity: model::identity(&meta),
                _witness: witness,
            })
        })()
        .ok();
        self.dirty = true;
    }

    fn erase_file_hover(&mut self) {
        if self.drag.hover.take().is_some() {
            self.dirty = true;
            self.drag.preview_revision = self.drag.preview_revision.wrapping_add(1);
            self.drag.presented_revision = None;
        }
    }

    pub(super) fn file_drag_event(&mut self, op: u64, at: u64, value: u64) -> bool {
        match op {
            WINDOW_MOTION => {
                if let Err(error) = self.start_file_drag(at) {
                    self.error = Some(error);
                    self.pressed = None;
                    self.dirty = true;
                }
                return false;
            }
            WINDOW_FILE_HOVER | WINDOW_FILE_HOVER_COPY | WINDOW_FILE_HOVER_MOVE => {
                self.file_hover(op, at, value)
            }
            WINDOW_FILE_LEAVE => self.erase_file_hover(),
            WINDOW_FILE_END => {
                self.pressed = None;
                self.last_click = None;
                self.drag.press = None;
                if let Some(source) = &mut self.drag.source
                    && source.serial == at
                {
                    source.released = Some(p::monotonic_time());
                } else {
                    self.drag.source = None;
                }
            }
            WINDOW_FILE_RELEASE => {
                let row = self.file_target(at);
                // END precedes RELEASE. Only the matching local gesture can
                // place a tile. Never issue a filesystem destination for it.
                if row == Some(None)
                    && self.page.layout.enabled
                    && let Some(source) = &self.drag.source
                    && source.serial == value
                    && source.released.is_some()
                    && let Some((index, offset)) = source.tile
                    && let Some(point) = file_ui::point(at)
                {
                    self.drag.source = None;
                    self.erase_file_hover();
                    if let Err(error) = self.reposition(index, offset, point) {
                        self.error = Some(error);
                    }
                    self.dirty = true;
                    return true;
                }
                let shown = self.drag.presented_revision == self.drag.preview_revision();
                if let Some(hover) = self.drag.hover.take()
                    && shown
                    && row == Some(hover.row)
                {
                    self.drag.request = Some(Request::Destination(value, hover));
                }
                self.drag.presented_revision = None;
                self.dirty = true;
            }
            WINDOW_RESET | WINDOW_CONFIGURE | WINDOW_CLOSE | WINDOW_MENU_DISMISS | WINDOW_KEY
                if op != WINDOW_KEY || (at == 1 && value == 1) =>
            {
                if self.drag.press.is_some() || self.drag.source.is_some() {
                    self.pressed = None;
                }
                self.drag.clear();
                return false;
            }
            WINDOW_BUTTON if value == u64::from(p::BTN_LEFT) => {
                self.drag.press = None;
                if self
                    .drag
                    .source
                    .as_ref()
                    .is_some_and(|s| s.released.is_none())
                {
                    self.drag.clear();
                    self.pressed = None;
                    self.last_click = None;
                }
                return false;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn receive_file_destination(&mut self, serial: u64, flags: u64, body: &[u8]) {
        if !self.file_drag_ready()
            || !self
                .drag
                .source
                .as_ref()
                .is_some_and(|source| source.serial == serial && source.released.is_some())
        {
            return;
        }
        let mut source = self.drag.source.take().unwrap();
        let result: Result<_> = (|| {
            let mut words = body[..16]
                .as_chunks::<8>()
                .0
                .iter()
                .copied()
                .map(u64::from_le_bytes);
            let identity = (words.next().ok_or(-22)?, words.next().ok_or(-22)?);
            let path = &body[16..];
            if path.len() > FILE_DRAG_PATH || !path.starts_with(b"/") || path.contains(&0) {
                return Err(-22);
            }
            let destination = model::metadata_handle(path, p::FS_DIRECTORY_KIND)?;
            if model::identity(&fs::stat(&destination)?) != identity {
                return Err(-116);
            }
            let path = fs::directory_path(&destination)?;
            if source.rejects(&path) {
                return Err(-22);
            }
            let mut queue = Buffer::new();
            queue.reserve(source.items.len())?;
            // Prepare all witnesses before dispatch. Each job owns its handles
            // independently, including while an earlier collision is displayed.
            source.items.reverse();
            while let Some(item) = source.items.pop() {
                let target = model::metadata_handle(&path, p::FS_DIRECTORY_KIND)?;
                if model::identity(&fs::stat(&target)?) != identity {
                    return Err(-116);
                }
                queue.push(QueuedTransfer {
                    source: item.path,
                    destination: bytes(&[&path])?,
                    expected_kind: Some(item.kind),
                    moving: flags & 1 != 0,
                    claimed: false,
                    guard: Some(model::TransferGuard {
                        source: item.witness,
                        destination: target,
                    }),
                });
            }
            Ok(Accepted {
                queue,
                confirm: flags & 2 != 0,
            })
        })();
        match result {
            Ok(accepted) => self.drag.accepted = Some(accepted),
            Err(error) => self.error = Some(error),
        }
        self.dirty = true;
    }
}

fn within(candidate: &[u8], source: &[u8]) -> bool {
    candidate == source
        || candidate
            .strip_prefix(source)
            .is_some_and(|suffix| suffix.starts_with(b"/"))
}

pub(super) fn step(client: &Client<Window>, font: &mut Font, now: u64) -> Result<()> {
    let request = {
        let mut state = client.state.borrow_mut();
        if state
            .drag
            .source
            .as_ref()
            .and_then(|source| source.released)
            .is_some_and(|released| now.saturating_sub(released) >= FILE_DRAG_TIMEOUT)
        {
            state.drag.source = None;
        }
        state.drag.request.take()
    };
    let result = match request {
        Some(Request::Begin(serial, instance)) => client.request(FILE_DRAG_BEGIN, serial, instance),
        Some(Request::Cancel(serial)) => client.request(FILE_DRAG_CANCEL, serial, 0),
        Some(Request::Destination(serial, hover)) => {
            let mut packet = [0; FILE_DRAG_PACKET];
            let path = &*hover.path;
            if path.len() > FILE_DRAG_PATH {
                Err(-36)
            } else {
                packet[..HEADER].copy_from_slice(&header(
                    FILE_DRAG_DESTINATION,
                    serial,
                    u64::from(hover.moving),
                ));
                packet[HEADER..HEADER + 8].copy_from_slice(&hover.identity.0.to_le_bytes());
                packet[HEADER + 8..HEADER + 16].copy_from_slice(&hover.identity.1.to_le_bytes());
                packet[HEADER + 16..HEADER + 16 + path.len()].copy_from_slice(path);
                client.request_bytes(FILE_DRAG_DESTINATION, &packet[..HEADER + 16 + path.len()])
            }
        }
        None => Ok(()),
    };
    if let Err(error) = result
        && error != -116
    {
        let mut state = client.state.borrow_mut();
        state.error = Some(error);
        state.dirty = true;
    }
    let accepted = client.state.borrow_mut().drag.accepted.take();
    if let Some(mut accepted) = accepted {
        let outcome = if accepted.confirm {
            dialogs::confirm_drop(client, font, &accepted.queue)?
        } else {
            dialogs::MoveConfirm::Confirmed
        };
        let mut state = client.state.borrow_mut();
        match outcome {
            dialogs::MoveConfirm::Confirmed if state.file_drag_ready() => {
                state.start_transfer_queue(accepted.queue);
            }
            dialogs::MoveConfirm::LocalError(code) => {
                state.transfer_error = Some(super::TransferError {
                    transfer: {
                        let item = accepted.queue.pop().ok_or(-22)?;
                        Transfer {
                            source: item.source,
                            destination: item.destination,
                            kind: item.expected_kind.ok_or(-22)?,
                            moving: item.moving,
                            claimed: false,
                        }
                    },
                    code,
                    partial: false,
                });
                state.dirty = true;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_uses_group_only_when_pressed_row_is_selected() {
        let selected = [1, 3, 4];
        assert_eq!(super::drag_indices(&selected, &3), &selected);
        assert_eq!(super::drag_indices(&selected, &2), &[2]);
        assert_eq!(super::drag_indices(&[], &0), &[0]);
    }

    #[test]
    fn volume_default_and_explicit_drag_intent() {
        assert!(choose_move(WINDOW_FILE_HOVER, 7, 7));
        assert!(!choose_move(WINDOW_FILE_HOVER, 7, 8));
        assert!(!choose_move(WINDOW_FILE_HOVER_COPY, 7, 7));
        assert!(choose_move(WINDOW_FILE_HOVER_MOVE, 7, 8));
        assert!(within(b"/data/a/child", b"/data/a"));
        assert!(!within(b"/data/abc", b"/data/a"));
    }
}
