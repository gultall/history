//! Compositor-owned file dialogs. The caller services both connections on its
//! window thread and retains the dialog body until its completion or failure.
use super::textbox;
use super::{Input, Paint};
use crate::{
    desktop::{
        CONNECTION_CLICK_TIMING, CONNECTION_LOCK_STATE, CONNECTION_SERIAL, IDLE_DEADLINE, Mapping,
        OWNED_CLOSE_CHROME, Result, STALE_CONFIGURE, WINDOW_CLOSE, WINDOW_CONFIGURE, WINDOW_KEY,
        WINDOW_LOCK_STATE, WINDOW_RESET, frame_damage,
    },
    desktop_client::{Client, UploadError, WindowEvents},
};
use gultall_syscall as p;
use gultall_text::Font;

pub(crate) trait Dialog {
    type Action;

    fn size(&self) -> (usize, usize);
    fn title(&self) -> &[u8];
    fn icon(&self) -> &'static [u8] {
        &[]
    }
    fn draw(&self, paint: &mut Paint<'_>) -> Result<()>;
    fn error(&mut self, error: i64);
    fn take_error(&mut self) -> Option<(&'static str, &'static str)> {
        None
    }
    fn input(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Self::Action>;
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        None
    }
    fn text_replace(&mut self, _: &[u8]) -> Result<()> {
        Err(-95)
    }
    fn text_focus_at(&mut self, _: (usize, usize), _: u64) -> bool {
        false
    }
    fn text_select_all(&mut self) {}
    fn tick(&mut self, _now: u64, _progress: &mut dyn FnMut() -> Result<()>) -> bool {
        false
    }
}

struct State<'a, D: Dialog> {
    body: &'a mut D,
    size: (usize, usize),
    dirty: bool,
    input: Input<D::Action>,
    clipboard: textbox::Input,
}

impl<D: Dialog> WindowEvents for State<'_, D> {
    fn closed(&self) -> bool {
        matches!(self.input, Input::Cancel)
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if self.closed() {
            return Ok(());
        }
        if op == textbox::COMPLETED
            || textbox::Host::text_event(self, op, a, b, self.body.text_selection().is_some())
        {
            self.dirty = true;
            return Ok(());
        }
        if textbox::Input::context_press(op, b) && self.body.text_focus_at(self.size, a) {
            textbox::Host::open_text_menu(self, a, self.size);
            self.dirty = true;
            return Ok(());
        }
        let next = match op {
            WINDOW_CLOSE => Input::Cancel,
            WINDOW_CONFIGURE => {
                if a == 0 || b == 0 || a.checked_mul(b).is_none_or(|n| n > 4 * 1024 * 1024) {
                    return Err(-22);
                }
                self.size = (a as usize, b as usize);
                self.body.input(self.size, op, a, b)
            }
            WINDOW_RESET | WINDOW_LOCK_STATE => self.body.input(self.size, op, a, b),
            WINDOW_KEY if matches!(a, 42 | 54 | 29 | 97 | 56 | 100) => {
                self.body.input(self.size, op, a, b)
            }
            _ if matches!(self.input, Input::Choose(_)) => return Ok(()),
            _ => self.body.input(self.size, op, a, b),
        };
        if !matches!(next, Input::None) {
            self.input = next;
        }
        self.dirty = true;
        Ok(())
    }
}

impl<D: Dialog> textbox::Host for State<'_, D> {
    fn clipboard_input(&mut self) -> &mut textbox::Input {
        &mut self.clipboard
    }
    fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.body.text_selection()
    }
    fn text_select_all(&mut self) {
        self.body.text_select_all();
    }
    fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.body.text_replace(text)
    }
    fn text_finished(&mut self, outcome: Result<()>) {
        if let Err(error) = outcome {
            self.body.error(error);
        }
        self.dirty = true;
    }
}

struct Frame {
    serial: Option<u64>,
    size: (usize, usize),
    front: Mapping,
    back: Mapping,
    valid: bool,
}

fn words(mapping: &mut Mapping, count: usize) -> &mut [u32] {
    // SAFETY: Frame owns a private aligned allocation sized for this extent.
    unsafe { core::slice::from_raw_parts_mut(mapping.ptr.as_ptr().cast(), count) }
}

impl Frame {
    fn new(size: (usize, usize), serial: Option<u64>) -> Result<Self> {
        let bytes = size.0 * size.1 * size_of::<u32>();
        Ok(Self {
            serial,
            size,
            front: Mapping::new(bytes)?,
            back: Mapping::new(bytes)?,
            valid: false,
        })
    }

    fn present<D: Dialog>(
        &mut self,
        client: &Client<State<'_, D>>,
        font: &mut Font,
    ) -> core::result::Result<(), UploadError> {
        let (w, h) = self.size;
        let next = words(&mut self.back, w * h);
        let mut paint = Paint {
            pixels: next,
            size: self.size,
            font,
        };
        client
            .state
            .borrow()
            .body
            .draw(&mut paint)
            .map_err(UploadError::Local)?;
        client
            .state
            .borrow()
            .clipboard
            .draw(next, self.size, font)
            .map_err(UploadError::Local)?;
        if self.valid {
            if let Some(area) = frame_damage(words(&mut self.front, w * h), next, w) {
                client.publish_patch(area, |i| {
                    next[(area.y + i / area.width) * w + area.x + i % area.width]
                })?;
            }
        } else {
            client.publish_image(w, h, |i| next[i])?;
        }
        core::mem::swap(&mut self.front, &mut self.back);
        self.valid = true;
        Ok(())
    }
}

pub(crate) fn run<D: Dialog>(
    parent: &Client<impl WindowEvents>,
    body: &mut D,
    font: &mut Font,
    mut activate: impl FnMut(&mut D, D::Action) -> Result<()>,
) -> Result<()> {
    run_with(parent, body, font, |body, action, _| {
        activate(body, action).map(|()| true)
    })
}

pub(crate) fn run_with<D: Dialog>(
    parent: &Client<impl WindowEvents>,
    body: &mut D,
    font: &mut Font,
    activate: impl FnMut(&mut D, D::Action, &mut dyn FnMut() -> Result<()>) -> Result<bool>,
) -> Result<()> {
    let size = body.size();
    let client = Client::connect_owned(
        parent,
        State::new(body, size),
        CONNECTION_SERIAL | CONNECTION_LOCK_STATE | CONNECTION_CLICK_TIMING | OWNED_CLOSE_CHROME,
    )?;
    run_client(
        client,
        font,
        |now| parent.keepalive(now),
        || {
            let result = parent.set_menu_state(false);
            if parent.state.borrow().closed() {
                return Ok(false);
            }
            result.map(|()| true)
        },
        activate,
    )
}

/// Present the same dialog body as a top-level window when no parent exists.
/// The caller retains the session lookup handle and owns the action outcome.
pub(crate) fn run_root<D: Dialog>(
    session: u64,
    body: &mut D,
    font: &mut Font,
    mut activate: impl FnMut(&mut D, D::Action) -> Result<bool>,
) -> Result<()> {
    let size = body.size();
    let client = Client::connect_fitted(session, State::new(body, size))?;
    run_client(
        client,
        font,
        |_| Ok(()),
        || Ok(true),
        |body, action, _| activate(body, action),
    )
}

impl<'a, D: Dialog> State<'a, D> {
    fn new(body: &'a mut D, size: (usize, usize)) -> Self {
        Self {
            body,
            size,
            dirty: true,
            input: Input::None,
            clipboard: textbox::Input::default(),
        }
    }
}

fn run_client<D: Dialog>(
    client: Client<State<'_, D>>,
    font: &mut Font,
    mut parent_progress: impl FnMut(u64) -> Result<()>,
    mut parent_tick: impl FnMut() -> Result<bool>,
    mut activate: impl FnMut(&mut D, D::Action, &mut dyn FnMut() -> Result<()>) -> Result<bool>,
) -> Result<()> {
    let size = client.state.borrow().size;
    // Copy the short title before making a request, which may deliver events.
    let mut title = [0; crate::desktop::WINDOW_TITLE_MAX];
    let len = {
        let state = client.state.borrow();
        let bytes = state.body.title();
        title
            .get_mut(..bytes.len())
            .ok_or(-22)?
            .copy_from_slice(bytes);
        bytes.len()
    };
    let icon = client.state.borrow().body.icon();
    client.open_configured(&title[..len], icon, size)?;

    // VFS-driven modal actions periodically renew both leases while they run.
    // Heartbeat sends do not dispatch events or borrow either window's state.
    let mut progress_at = 0;
    let mut progress = || {
        let now = p::monotonic_time();
        if now >= progress_at {
            parent_progress(now)?;
            client.keepalive(now)?;
            progress_at = now.saturating_add(IDLE_DEADLINE / 4);
        }
        Ok(())
    };

    let mut alert: Option<Alert> = None;
    let mut frame = None::<Frame>;
    let mut clipboard = None::<textbox::Transfer>;
    let mut keepalive = 0;
    loop {
        let now = p::monotonic_time();
        if now >= keepalive {
            if !parent_tick()? {
                return Ok(());
            }
            client.keepalive(now)?;
            keepalive = now.saturating_add(IDLE_DEADLINE / 4);
        }

        if let Some(child) = &mut alert {
            if !child.step(font, now)? {
                alert = None;
                client.state.borrow_mut().dirty = true;
            } else if !client.poll_event()? {
                crate::desktop::sleep(10_000_000)?;
            }
            continue;
        }
        textbox::step(&client, &mut clipboard);
        let serial = client.configure_serial();
        let (size, dirty) = {
            let mut state = client.state.borrow_mut();
            if state.body.tick(now, &mut progress) {
                state.dirty = true;
            }
            match core::mem::replace(&mut state.input, Input::None) {
                Input::Cancel => return Ok(()),
                Input::Choose(action) => match activate(state.body, action, &mut progress) {
                    Ok(true) => return Ok(()),
                    Ok(false) => {}
                    Err(error) => state.body.error(error),
                },
                Input::None => {}
            }
            (state.size, core::mem::take(&mut state.dirty))
        };
        let allocate = frame
            .as_ref()
            .is_none_or(|f| f.serial != serial || f.size != size);
        if dirty || allocate {
            if allocate {
                drop(frame.take());
                frame = Some(Frame::new(size, serial)?);
            }
            match frame.as_mut().unwrap().present(&client, font) {
                Ok(()) => {
                    let error = client.state.borrow_mut().body.take_error();
                    if let Some((title, detail)) = error {
                        alert = Some(Alert::open(&client, font, title, detail)?);
                    }
                }
                Err(_) if client.state.borrow().closed() => return Ok(()),
                Err(UploadError::Rejected(STALE_CONFIGURE)) => {
                    frame = None;
                    if client.configure_serial() == serial {
                        client.wait_event()?;
                    }
                }
                Err(error) => return Err(error.errno()),
            }
        } else {
            client.wait_event()?;
        }
    }
}

/// A nested error box must leave both its owner and the root application
/// responsive. The owning loop pumps this client alongside its normal work.
pub(crate) struct Alert {
    client: Client<AlertState>,
    keepalive: u64,
}

struct AlertState {
    body: super::Message<'static>,
    size: (usize, usize),
    closed: bool,
    dirty: bool,
}

impl WindowEvents for AlertState {
    fn closed(&self) -> bool {
        self.closed
    }
    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == WINDOW_CONFIGURE {
            if a == 0 || b == 0 || a.checked_mul(b).is_none_or(|n| n > 4 * 1024 * 1024) {
                return Err(-22);
            }
            self.size = (a as usize, b as usize);
        }
        self.closed |= !matches!(
            self.body.event(self.size, op, a, b),
            gultall_ui::Input::Stay
        );
        self.dirty = true;
        Ok(())
    }
}

impl Alert {
    pub(crate) fn open(
        parent: &Client<impl WindowEvents>,
        font: &mut Font,
        title: &'static str,
        detail: &'static str,
    ) -> Result<Self> {
        let body = super::error_body(font, title, detail)?;
        let size = body.size();
        let client = Client::connect_owned(
            parent,
            AlertState {
                body,
                size,
                closed: false,
                dirty: true,
            },
            CONNECTION_SERIAL | OWNED_CLOSE_CHROME,
        )?;
        client.open_configured(title.as_bytes(), &[], size)?;
        Ok(Self {
            client,
            keepalive: 0,
        })
    }

    pub(crate) fn step(&mut self, font: &mut Font, now: u64) -> Result<bool> {
        for _ in 0..8 {
            if !self.client.poll_event()? {
                break;
            }
        }
        if now >= self.keepalive {
            self.client.keepalive(now)?;
            self.keepalive = now.saturating_add(IDLE_DEADLINE / 4);
        }
        let mut state = self.client.state.borrow_mut();
        if state.closed {
            return Ok(false);
        }
        if core::mem::take(&mut state.dirty) {
            let (w, h) = state.size;
            let mut map = Mapping::new(w * h * 4)?;
            let pixels = words(&mut map, w * h);
            state.body.draw(pixels, state.size, font)?;
            drop(state);
            match self.client.present(w, h, |i| pixels[i]) {
                // The upload can dispatch the dismissal before its reply.
                Err(_) if self.client.state.borrow().closed() => return Ok(false),
                Err(STALE_CONFIGURE) => self.client.state.borrow_mut().dirty = true,
                result => result?,
            }
        }
        Ok(true)
    }
}
