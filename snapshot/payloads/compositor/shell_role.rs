//! Compositor side of the private desktop-shell role. The scene mutex owns
//! routing and published frames. Staging, snapshot transmission, and waits
//! are private to the role worker and never hold the mutex across IPC.
use super::*;
use crate::shell_protocol as wire;

#[derive(Clone)]
pub(super) struct ShellFrame {
    pub image: ImageRef,
    pub background: u32,
    pub wallpaper: Option<ImageRef>,
    pub panel: Rect,
    menu_width: i32,
    context_span: (i32, i32),
    strip: hover::Strip,
    pub popup: Rect,
    pub mode: u64,
    pub sequence: u64,
}

pub(super) struct Role {
    pub hover: hover::Hover,
    attached: bool,
    pub modal: bool,
    pub frame: Option<ShellFrame>,
    capture: bool,
    restart_requested: bool,
    buttons: u8,
    modifiers: u64,
    pub pending_click: u64,
    click_sequence: u64,
    reserve: i32,
    epoch: u64,
    sequence: u64,
    inputs: [[u8; HEADER]; wire::INPUT_EVENTS],
    screenshot: Option<Capture>,
    capture_sequence: u64,
    used: usize,
}

impl Role {
    pub const fn new() -> Self {
        Self {
            hover: hover::Hover::new(),
            attached: false,
            modal: false,
            frame: None,
            capture: false,
            restart_requested: false,
            buttons: 0,
            modifiers: 0,
            pending_click: 0,
            click_sequence: 0,
            reserve: 0,
            epoch: 1,
            sequence: 0,
            inputs: [[0; HEADER]; wire::INPUT_EVENTS],
            screenshot: None,
            capture_sequence: 0,
            used: 0,
        }
    }

    pub fn keyboard_captured(&self) -> bool {
        self.capture
    }

    pub fn panel_height(&self) -> i32 {
        self.reserve
    }

    pub(super) fn attach(&mut self) {
        self.attached = true;
        self.reset();
    }

    fn retire(&mut self, windows: &mut Windows) -> Option<ShellFrame> {
        self.attached = false;
        self.restart_requested = false;
        let retired = self.frame.take();
        // Security belongs to the compositor. Keep it concealed and captured
        // until a replacement presents it or the session dismisses it.
        self.capture = self.modal;
        self.reset();
        windows.capture_keyboard(self.capture);
        retired
    }

    pub fn request_restart(&mut self) {
        // A later Security transition can reset the input mailbox before the
        // retiring shell polls. Keep its exit request through that reset.
        self.restart_requested = self.attached;
    }

    pub fn reset(&mut self) {
        self.hover.cancel();
        self.epoch += 1;
        self.buttons = 0;
        self.pending_click = 0;
        self.used = 0;
        self.push(wire::RESET, 0, 0);
        if self.modal {
            self.push(wire::SECURITY, 0, 0);
        }
    }

    pub fn reconcile_buttons(&mut self, surviving: u8, lost: u8) {
        debug_assert_eq!(surviving & lost, 0);
        let dropped = self.buttons & (lost | !surviving);
        let kept = self.buttons & surviving & !lost;
        if dropped != 0 {
            if kept != 0 {
                self.buttons = kept;
                self.push(wire::BUTTON_CANCEL, u64::from(dropped), 0);
            } else {
                self.reset();
            }
        }
    }

    pub fn dismiss(&mut self, windows: &mut Windows) {
        self.modal = false;
        self.capture = false;
        self.reset();
        windows.capture_keyboard(false);
    }

    pub fn security(&mut self, windows: &mut Windows) {
        windows.cancel_switcher();
        self.modal = true;
        self.capture = true;
        self.reset();
        windows.capture_keyboard(true);
    }

    pub fn toggle(&mut self, windows: &mut Windows) {
        self.hover.cancel();
        if self.attached && !self.modal {
            self.epoch += 1;
            self.capture = true;
            windows.capture_keyboard(true);
            self.push(wire::TOGGLE_MENU, 0, 0);
        }
    }

    pub fn print_screen(&mut self) {
        if self.attached && !self.modal {
            self.push(wire::PRINT_SCREEN, 0, 0);
        }
    }

    pub fn set_modifiers(&mut self, modifiers: u64) {
        self.modifiers = modifiers;
    }

    pub fn key(&mut self, code: u16, modifiers: u64, down: bool) -> bool {
        self.set_modifiers(modifiers);
        if self.capture && down {
            self.push(wire::KEY, u64::from(code), modifiers);
        }
        self.capture
    }

    fn under_pointer(&self, point: Point) -> bool {
        self.capture
            || self.buttons != 0
            || self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.panel.contains(point))
    }

    pub fn motion(&mut self, windows: &mut Windows, point: Point, time: u64) {
        if let Some(frame) = &self.frame
            && !self.capture
            && self.buttons == 0
            && frame.mode == wire::NORMAL
            && !windows.pointer_captured()
            && !windows.app_menu_open()
            && !windows.switching()
        {
            self.hover
                .motion(windows, frame.strip, frame.panel, point, time);
        } else {
            self.hover.cancel();
        }
        // Keep compositor pointer coordinates current even while a shell
        // surface owns the hover. An existing client grab retains its stream.
        if !windows.pointer_captured()
            && (self.under_pointer(point)
                || self.frame.is_some()
                    && !windows.app_menu_open()
                    && windows.desktop_visible(point))
        {
            windows.track_pointer(point);
            self.push(wire::MOTION, wire::pair(point.x, point.y), 0);
        } else {
            windows.motion_at(point, time);
        }
    }

    pub fn wheel(&mut self, windows: &mut Windows, point: Point, axis: u16, delta: i32) {
        if !windows.pointer_captured() && self.under_pointer(point) {
            if axis == p::REL_WHEEL {
                self.push(
                    wire::WHEEL,
                    wire::pair(point.x, point.y),
                    delta as u32 as u64,
                );
            }
        } else {
            windows.wheel(axis, delta);
        }
    }

    pub fn button(
        &mut self,
        windows: &mut Windows,
        point: Point,
        code: u16,
        down: bool,
        time: u64,
    ) {
        self.hover.cancel();
        if windows.switching() {
            return;
        }
        windows.track_pointer(point);
        let desktop = self.frame.is_some()
            && !self.capture
            && !windows.app_menu_open()
            && windows.desktop_visible(point);
        if windows.pointer_captured()
            || windows.app_menu_open()
            || !(self.under_pointer(point) || desktop)
        {
            if desktop && !down && code == p::BTN_LEFT {
                windows.desktop_drop(point);
            }
            windows.button(code, down, time);
            return;
        }
        windows.cancel_super_tap();
        let bit = 1 << (code - p::BTN_LEFT);
        if down {
            self.buttons |= bit;
            // Capture keys before the shell sees the first click on its
            // advertised launcher, flyout or context-menu controls. The frame reply releases capture
            // if the press is cancelled or the menu closes.
            if self.frame.as_ref().is_some_and(|frame| {
                frame.panel.contains(point)
                    && (code == p::BTN_LEFT
                        && (point.x < frame.menu_width || point.x >= frame.context_span.1)
                        || code == p::BTN_LEFT + 1
                            && (frame.context_span.0..frame.context_span.1).contains(&point.x))
            }) {
                self.epoch += 1;
                self.capture = true;
                windows.capture_keyboard(true);
            }
        } else if self.buttons & bit != 0 {
            self.buttons &= !bit;
            // A task click may change focus. Hold back the next physical
            // report until the owning shell has acted on this release.
            if self.attached
                && !self.capture
                && self.buttons == 0
                && (code == p::BTN_LEFT || code == p::BTN_LEFT + 2)
            {
                self.click_sequence += 1;
                self.pending_click = self.click_sequence;
            }
        } else {
            return;
        }
        self.push(
            wire::BUTTON,
            wire::pair(point.x, point.y),
            u64::from(code)
                | (u64::from(down) << 32)
                | ((self.modifiers & 2) << 32)
                | (windows.double_click_ms() << 34),
        );
    }

    pub fn push(&mut self, event: u64, a: u64, b: u64) {
        if !self.attached {
            return;
        }
        if event == wire::MOTION
            && self.used > 0
            && decode(&self.inputs[self.used - 1]).is_some_and(|(op, _, _)| op == wire::MOTION)
        {
            self.inputs[self.used - 1] = header(event, a, b);
            return;
        }
        if self.used == self.inputs.len() {
            // A bounded input mailbox loses the entire partially delivered
            // gesture, with a reset before any new transitions.
            self.reset();
            return;
        }
        self.inputs[self.used] = header(event, a, b);
        self.used += 1;
    }
}

struct SnapshotItem {
    task_actions: task_actions::Registration,
    id: u64,
    title: Title,
    state: u64,
    icon: Option<ImageRef>,
}

fn snapshot(
    reply: u64,
    items: &mut Buffer<SnapshotItem>,
    tray: &mut Buffer<tray_wire::Registration>,
    packet: &mut [u8],
) -> Result<()> {
    items.clear();
    tray.clear();
    let tray_count = |scene: &Scene| {
        scene
            .slots
            .iter()
            .filter(|slot| slot.peer.as_ref().is_some_and(|peer| !peer.tray.is_empty()))
            .count()
    };
    let revision = loop {
        let (slots, icons) = SCENE.with(|s| (s.slots.len(), tray_count(s)));
        items.reserve(slots)?;
        tray.reserve(icons)?;
        let captured = SCENE.with(|s| {
            if s.slots.len() > items.capacity() || tray_count(s) > tray.capacity() {
                return None;
            }
            for (index, id, title, state) in s.windows.top_levels() {
                let icon = s.slots[index]
                    .peer
                    .as_ref()
                    .and_then(|peer| peer.icon.clone());
                items.push(SnapshotItem {
                    task_actions: s.slots[index]
                        .peer
                        .as_ref()
                        .map(|p| p.task_actions)
                        .unwrap_or_default(),
                    id,
                    title,
                    state,
                    icon,
                });
            }
            for entry in s
                .slots
                .iter()
                .filter_map(|slot| slot.peer.as_ref()?.tray.first())
            {
                tray.push(*entry);
            }
            Some(s.windows.revision)
        });
        if let Some(revision) = captured {
            break revision;
        }
    };
    for item in items.iter() {
        let title = item.title.text();
        packet[..HEADER].copy_from_slice(&header(wire::WINDOW, item.id, item.state));
        packet[HEADER..HEADER + 8].copy_from_slice(&(title.len() as u64).to_le_bytes());
        let start = HEADER + 8;
        packet[start..start + title.len()].copy_from_slice(title);
        let mut end = start + title.len();
        if let Some(icon) = &item.icon {
            for pixel in icon.pixels() {
                packet[end..end + 4].copy_from_slice(&pixel.to_le_bytes());
                end += 4;
            }
        }
        bounded_send(reply, &packet[..end], None)?;
        if item.task_actions.revision != 0 {
            packet[..HEADER].copy_from_slice(&header(
                wire::TASK_ACTIONS,
                item.id,
                item.task_actions.revision,
            ));
            let len = item.task_actions.actions.encode(&mut packet[HEADER..]);
            bounded_send(reply, &packet[..HEADER + len], None)?;
        }
    }
    tray.sort_unstable_by_key(|entry| entry.id);
    for entry in tray.iter() {
        packet[..HEADER].copy_from_slice(&header(wire::TRAY_ICON, entry.id, entry.revision));
        let length = entry.icon.encode(&mut packet[HEADER..]);
        bounded_send(reply, &packet[..HEADER + length], None)?;
    }
    items.clear();
    tray.clear();
    wire::send_header(reply, wire::END, revision, 0)
}

struct Stage {
    image: ImageRef,
    used: usize,
    epoch: u64,
    panel: Rect,
    menu_width: i32,
    context_span: (i32, i32),
    strip: hover::Strip,
    popup: Rect,
}

impl Stage {
    fn append(&mut self, data: &[u8]) -> Result<()> {
        let (runs, rest) = data.as_chunks::<8>();
        if runs.is_empty() || !rest.is_empty() {
            return Err(-22);
        }
        for run in runs {
            let count = u32::from_le_bytes(run[..4].try_into().unwrap()) as usize;
            let color = u32::from_le_bytes(run[4..].try_into().unwrap());
            let size = self.image.info();
            if count == 0
                || count > size.data_bytes / 4 - self.used
                || color > 0x00ff_ffff && color != wire::TRANSPARENT
            {
                return Err(-22);
            }
            // SAFETY: staging is uniquely owned. The checked interval fits
            // the initialized allocation, and no renderer has a pin yet.
            unsafe {
                core::slice::from_raw_parts_mut(
                    self.image.0.as_ptr().add(1).cast::<u32>().add(self.used),
                    count,
                )
            }
            .fill(color);
            if color != wire::TRANSPARENT {
                let w = size.width;
                let first = self.used / w;
                let last = (self.used + count - 1) / w;
                let bottom = self.panel.y as usize;
                if first < bottom {
                    let to = last.min(bottom - 1);
                    let (x, right) = if first == to {
                        (
                            self.used % w,
                            if to == last {
                                (self.used + count - 1) % w + 1
                            } else {
                                w
                            },
                        )
                    } else {
                        (0, w)
                    };
                    let rect = Rect::new(
                        x as i32,
                        first as i32,
                        (right - x) as i32,
                        (to - first + 1) as i32,
                    );
                    self.popup = if self.popup.empty() {
                        rect
                    } else {
                        self.popup.union(rect)
                    };
                }
            }
            self.used += count;
        }
        Ok(())
    }
}

/// The role worker has one request in flight. The renderer takes unique
/// ownership of the funded destination while copying, then validates the
/// request sequence and input epoch before publishing it back to the worker.
struct Capture {
    epoch: u64,
    sequence: u64,
    waiting: Option<ImageRef>,
    complete: Option<ImageRef>,
}

fn search_allowed(scene: &Scene, epoch: u64) -> Result<()> {
    let role = &scene.shell_role;
    if !role.attached || !scene.can_lock || role.modal || scene.handing_off || scene.authorizing {
        return Err(-13);
    }
    if role.epoch != epoch
        || scene.windows.switching()
        || !role.capture
        || !role
            .frame
            .as_ref()
            .is_some_and(|frame| frame.mode == wire::MENU)
    {
        return Err(-11);
    }
    Ok(())
}

fn capture_allowed(scene: &Scene, epoch: u64) -> Result<u64> {
    let role = &scene.shell_role;
    if !role.attached || !scene.can_lock || role.modal || scene.handing_off {
        return Err(-13);
    }
    let normal = role
        .frame
        .as_ref()
        .filter(|frame| frame.mode == wire::NORMAL && frame.popup.empty());
    if role.epoch != epoch || scene.windows.switching() {
        return Err(-11);
    }
    normal.map(|frame| frame.sequence).ok_or(-11)
}

/// Called solely by the renderer with stable pixels of the successfully
/// presented scene. The large copy runs outside the scene lock.
pub(super) fn capture_displayed(frame: &Frame, displayed: &Visual) {
    if displayed.modal {
        return;
    }
    let Some(shell) = &displayed.shell else {
        return;
    };
    let job = SCENE.with(|scene| {
        let capture = scene.shell_role.screenshot.as_ref()?;
        if capture_allowed(scene, capture.epoch).ok()? != shell.sequence {
            return None;
        }
        let capture = scene.shell_role.screenshot.as_mut()?;
        let info = capture.waiting.as_ref()?.info();
        if (info.width as u64, info.height as u64) != (frame.mode.width, frame.mode.height) {
            return None;
        }
        Some((capture.sequence, capture.epoch, capture.waiting.take()?))
    });
    if let Some((sequence, epoch, mut image)) = job {
        // SAFETY: the renderer owns frame pixels through this copy. Its
        // validated BGRX mode and private destination have identical size.
        let pixels = unsafe {
            core::slice::from_raw_parts(frame.pixels.ptr.as_ptr(), frame.mode.frame_bytes as usize)
        };
        image.copy_pending(0, pixels);
        let mut owned = Some(image);
        SCENE.with(|scene| {
            if capture_allowed(scene, epoch).is_ok()
                && let Some(capture) = scene.shell_role.screenshot.as_mut()
                && capture.sequence == sequence
            {
                capture.complete = owned.take();
            }
        });
        drop(owned);
    }
}

fn capture_pixels(epoch: u64) -> Result<ImageRef> {
    let (width, height) = SCENE.with(|scene| -> Result<_> {
        capture_allowed(scene, epoch)?;
        Ok((scene.width, scene.height))
    })?;
    if width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .is_none_or(|bytes| bytes == 0 || bytes > wire::FRAME_BUDGET)
    {
        return Err(-22);
    }
    let mut funded = Some(ImageRef::new(width, height)?);
    SCENE.with(|scene| {
        capture_allowed(scene, epoch)?;
        if (scene.width, scene.height) != (width, height) || scene.shell_role.screenshot.is_some() {
            return Err(-11i64);
        }
        let role = &mut scene.shell_role;
        role.capture_sequence = role.capture_sequence.checked_add(1).ok_or(-75)?;
        role.screenshot = Some(Capture {
            epoch,
            sequence: role.capture_sequence,
            waiting: funded.take(),
            complete: None,
        });
        Ok(())
    })?;
    REPAINT.signal();
    let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
    let result = (|| loop {
        if let Some(pixels) = SCENE.with(|scene| -> Result<_> {
            capture_allowed(scene, epoch)?;
            Ok(scene
                .shell_role
                .screenshot
                .as_mut()
                .and_then(|request| request.complete.take()))
        })? {
            return Ok(pixels);
        }
        if p::monotonic_time() >= deadline {
            return Err(-110);
        }
        sleep(TICK)?;
    })();
    let retired = SCENE.with(|scene| scene.shell_role.screenshot.take());
    drop(retired);
    result
}

fn send_capture(response: u64, epoch: u64, out: &mut [u8]) -> Result<()> {
    let image = capture_pixels(epoch)?;
    let size = image.info();
    wire::send_header(
        response,
        wire::CAPTURE,
        size.width as u64,
        size.height as u64,
    )?;
    // SAFETY: the image owns the initialized, dense BGRX range while sending.
    let pixels = unsafe {
        core::slice::from_raw_parts(image.pixels().as_ptr().cast::<u8>(), size.data_bytes)
    };
    let limit = out.len() - HEADER;
    let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
    for (index, chunk) in pixels.chunks(limit).enumerate() {
        out[..HEADER].copy_from_slice(&header(wire::CAPTURE_DATA, (index * limit) as u64, 0));
        out[HEADER..HEADER + chunk.len()].copy_from_slice(chunk);
        wire::send_before(response, &out[..HEADER + chunk.len()], None, deadline)?;
    }
    Ok(())
}

struct WallpaperStage {
    image: ImageRef,
    used: usize,
    epoch: u64,
}

impl WallpaperStage {
    fn append(&mut self, offset: u64, bytes: &[u8]) -> Result<()> {
        if offset != self.used as u64
            || bytes.is_empty()
            || bytes.len() > self.image.info().data_bytes - self.used
            || !bytes.len().is_multiple_of(4)
            || bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0)
        {
            return Err(-22);
        }
        self.image.copy_pending(self.used, bytes);
        self.used += bytes.len();
        Ok(())
    }
}

fn wallpaper_valid(epoch: u64, size: Option<(usize, usize)>) -> bool {
    SCENE.with(|s| {
        s.shell_role.epoch == epoch
            && !s.handing_off
            && size.is_none_or(|size| size == (s.width, s.height))
    })
}

fn serve(commands: u64, response: u64, packet: &mut [u8], out: &mut [u8]) -> Result<()> {
    let mut pending = None::<Stage>;
    let mut pending_wallpaper = None::<WallpaperStage>;
    let mut wallpaper = None::<ImageRef>;
    let mut items = Buffer::new();
    let mut tray = Buffer::new();
    while let Ok((n, _)) = receive(commands, packet, false) {
        let (operation, a, b) = decode(&packet[..n]).ok_or(-22)?;
        let body = &packet[HEADER..n];
        let result = (|| match operation {
            wire::POLL if body.is_empty() && a == 0 && b == 0 => {
                let now = p::monotonic_time();
                let (size, reveal) = SCENE.with(|s| {
                    let reveal = !s.handing_off && s.shell_role.hover.poll(now);
                    s.dirty |= reveal;
                    let dim = wire::pair(s.width as i32, s.height as i32);
                    out[..HEADER].copy_from_slice(&header(wire::POLL, dim, s.windows.revision));
                    out[HEADER..HEADER + 8].copy_from_slice(&s.shell_role.epoch.to_le_bytes());
                    out[HEADER + 8..HEADER + 16]
                        .copy_from_slice(&u64::from(s.handing_off).to_le_bytes());
                    out[HEADER + 16..wire::POLL_HEADER]
                        .copy_from_slice(&s.shell_role.pending_click.to_le_bytes());
                    let mut end = wire::POLL_HEADER;
                    if core::mem::take(&mut s.shell_role.restart_requested) {
                        out[end..end + HEADER].copy_from_slice(&header(wire::RESTART, 0, 0));
                        end += HEADER;
                    } else {
                        for event in &s.shell_role.inputs[..s.shell_role.used] {
                            out[end..end + HEADER].copy_from_slice(event);
                            end += HEADER;
                        }
                    }
                    s.shell_role.used = 0;
                    (end, reveal)
                });
                if reveal {
                    REPAINT.signal();
                }
                bounded_send(response, &out[..size], None)
            }
            wire::INPUT_DONE if body.is_empty() && a != 0 && b == 0 => {
                SCENE.with(|s| {
                    if s.shell_role.pending_click == a {
                        s.shell_role.pending_click = 0;
                    }
                });
                Ok(())
            }
            wire::SNAPSHOT if body.is_empty() && a == 0 && b == 0 => {
                snapshot(response, &mut items, &mut tray, out)
            }
            wire::INVOKE_TASK_ACTION if a != 0 && body.len() == 16 => {
                SCENE.with(|s| {
                    if s.shell_role.epoch != wire::word(body) {
                        return Err(-11);
                    }
                    if s.shell_role.modal || s.handing_off || s.windows.switching() {
                        return Err(-13);
                    }
                    let revision = wire::word(&body[8..]);
                    let slots = &s.slots;
                    s.windows.invoke_action(a, b, revision, |index| {
                        slots[index].peer.as_ref().is_some_and(|peer| {
                            !peer.retiring && peer.task_actions.permits(revision, b)
                        })
                    })
                })?;
                wake_window_events();
                Ok(())
            }
            wire::TRAY_ACTION if a != 0 && body.len() == 16 => {
                tray_action(a, b, wire::word(body), wire::word(&body[8..]))
            }
            wire::WALLPAPER if body.is_empty() => {
                pending_wallpaper = None;
                let size = wire::point(a);
                if a == 0 {
                    if !wallpaper_valid(b, None) {
                        return Err(-11);
                    }
                    wallpaper = None;
                    return Ok(());
                }
                if size.x <= 0 || size.y <= 0 {
                    return Err(-22);
                }
                let dimensions = (size.x as usize, size.y as usize);
                if !wallpaper_valid(b, Some(dimensions)) {
                    return Err(-11);
                }
                pending_wallpaper = Some(WallpaperStage {
                    image: ImageRef::new(dimensions.0, dimensions.1)?,
                    used: 0,
                    epoch: b,
                });
                Ok(())
            }
            wire::WALLPAPER_DATA if b == 0 => {
                pending_wallpaper.as_mut().ok_or(-22)?.append(a, body)
            }
            wire::WALLPAPER_END if body.is_empty() && a == 0 && b == 0 => {
                let stage = pending_wallpaper.take().ok_or(-22)?;
                let dim = stage.image.info();
                if stage.used != dim.data_bytes {
                    return Err(-22);
                }
                if !wallpaper_valid(stage.epoch, Some((dim.width, dim.height))) {
                    return Err(-11);
                }
                wallpaper = Some(stage.image);
                Ok(())
            }
            wire::FRAME if body.len() == 32 => {
                let size = wire::point(a);
                let geometry = wire::point(b);
                let reserve = geometry.y;
                let epoch = wire::word(body);
                let context = wire::point(wire::word(&body[8..]));
                let tasks = wire::point(wire::word(&body[16..]));
                let valid = SCENE.with(|s| {
                    (s.width, s.height) == (size.x as usize, size.y as usize)
                        && size.x > 0
                        && size.y > 0
                        && (0..size.y).contains(&reserve)
                        && (0..=size.x).contains(&geometry.x)
                        && (geometry.x..=size.x).contains(&context.x)
                        && (context.x..=size.x).contains(&context.y)
                        && (context.x..=context.y).contains(&tasks.x)
                        && (tasks.x..=context.y).contains(&tasks.y)
                        && epoch == s.shell_role.epoch
                });
                pending = None;
                if !valid {
                    return Err(-11);
                }
                pending = Some(Stage {
                    image: ImageRef::new(size.x as usize, size.y as usize)?,
                    used: 0,
                    epoch,
                    panel: Rect::new(0, size.y - reserve, size.x, reserve),
                    menu_width: geometry.x,
                    context_span: (context.x, context.y),
                    strip: hover::Strip {
                        start: tasks.x,
                        end: tasks.y,
                        revision: wire::word(&body[24..]),
                    },
                    popup: Rect::new(0, 0, 0, 0),
                });
                Ok(())
            }
            wire::PIXELS if a == 0 && b == 0 => pending.as_mut().ok_or(-22)?.append(body),
            wire::COMMIT_FRAME if body.is_empty() && a <= wire::MODAL && b <= 0x00ff_ffff => {
                let stage = pending.take().ok_or(-22)?;
                if stage.used != stage.image.info().data_bytes / 4 {
                    return Err(-22);
                }
                let now = p::monotonic_time();
                let old = SCENE.with(|s| {
                    if stage.epoch != s.shell_role.epoch
                        || (a == wire::MODAL) != s.shell_role.modal
                        || s.handing_off
                    {
                        return Err(-11);
                    }
                    s.shell_role.sequence += 1;
                    let frame = ShellFrame {
                        image: stage.image,
                        background: b as u32,
                        wallpaper: wallpaper
                            .as_ref()
                            .filter(|image| {
                                (image.info().width, image.info().height) == (s.width, s.height)
                            })
                            .cloned(),
                        panel: stage.panel,
                        menu_width: stage.menu_width,
                        context_span: stage.context_span,
                        strip: stage.strip,
                        popup: stage.popup,
                        mode: a,
                        sequence: s.shell_role.sequence,
                    };
                    s.shell_role.capture =
                        a != wire::NORMAL || (s.shell_role.capture && s.shell_role.buttons != 0);
                    s.windows.capture_keyboard(s.shell_role.capture);
                    if s.shell_role.capture {
                        s.shell_role.hover.cancel();
                    } else {
                        s.shell_role
                            .hover
                            .refresh(&s.windows, stage.strip, stage.panel, now);
                    }
                    s.shell_role.reserve = stage.panel.h;
                    let old = s.shell_role.frame.replace(frame);
                    s.update_work_area();
                    s.dirty = true;
                    Ok(old)
                })?;
                drop(old);
                wake_window_events();
                REPAINT.signal();
                Ok(())
            }
            wire::WINDOW_ACTION if body.len() == 8 => {
                SCENE.with(|s| {
                    if wire::word(body) != s.shell_role.epoch {
                        return Err(-11);
                    }
                    if s.shell_role.modal || s.handing_off || s.windows.switching() {
                        return Err(-13i64);
                    }
                    s.windows.shell_action(a, b)?;
                    s.dirty = true;
                    Ok(())
                })?;
                wake_window_events();
                REPAINT.signal();
                Ok(())
            }
            wire::SEARCH_TEXT if (b == 0 && body.is_empty()) || (b == 1 && !body.is_empty()) => {
                SCENE.with(|s| search_allowed(s, a))?;
                let n = clipboard::search_text(
                    (b == 1).then_some(body),
                    &mut out[HEADER..HEADER + wire::SEARCH_LIMIT],
                )?;
                SCENE.with(|s| search_allowed(s, a))?;
                out[..HEADER].copy_from_slice(&header(wire::REPLY, operation, 0));
                bounded_send(response, &out[..HEADER + n], None)
            }
            wire::SESSION_ACTION if body.is_empty() => session_action(a, b),
            wire::CAPTURE if body.is_empty() && a != 0 && b == 0 => send_capture(response, a, out),
            _ => Err(-22),
        })();
        if matches!(
            operation,
            wire::POLL | wire::SNAPSHOT | wire::CAPTURE | wire::SEARCH_TEXT
        ) && result.is_ok()
        {
            continue;
        }
        if operation == wire::WALLPAPER_DATA {
            if result.is_err() {
                pending_wallpaper = None;
            }
            continue;
        }
        if operation == wire::PIXELS {
            if result.is_err() {
                pending = None;
            }
            continue;
        }
        wire::send_header(
            response,
            wire::REPLY,
            operation,
            result.err().unwrap_or(0) as u64,
        )?;
    }
    Ok(())
}

fn tray_action(id: u64, action: u64, epoch: u64, revision: u64) -> Result<()> {
    SCENE.with(|s| {
        if s.shell_role.epoch != epoch {
            return Err(-11);
        }
        if s.shell_role.modal || s.handing_off || s.windows.switching() {
            return Err(-13);
        }
        let (peer, entry) = s
            .slots
            .iter_mut()
            .find_map(|slot| {
                let peer = slot.peer.as_mut().filter(|peer| !peer.retiring)?;
                let entry = *peer
                    .tray
                    .first()
                    .filter(|entry| entry.id == id && entry.revision == revision)?;
                Some((peer, entry))
            })
            .ok_or(-2)?;
        if action != 0
            && !entry
                .icon
                .items()
                .any(|item| item.action == action && item.enabled)
        {
            return Err(-13);
        }
        if peer.tray_event.is_some() {
            return Err(-16);
        }
        peer.tray_event = Some(window::Event(tray_wire::INVOKE, action, 0));
        Ok(())
    })?;
    wake_window_events();
    Ok(())
}

fn session_action(action: u64, epoch: u64) -> Result<()> {
    let run = SCENE.with(|s| -> Result<u8> {
        if s.shell_role.epoch != epoch {
            return Err(-11);
        }
        if s.handing_off {
            if action == wire::LOCK && s.authorizing && s.shell_role.modal && !s.lock_after_prompt {
                s.lock_after_prompt = true;
                return Ok(if s.prompt_announced { 2 } else { 0 });
            }
            return Err(-11);
        }
        match action {
            wire::MENU_LOCK if s.shell_role.capture => s.begin_session_lock()?,
            wire::LOCK if s.can_lock && s.shell_role.modal => s.handing_off = true,
            wire::CANCEL if s.shell_role.modal => s.shell_role.dismiss(&mut s.windows),
            0..=2 => {
                s.shell_role.dismiss(&mut s.windows);
                s.dirty = true;
                return Ok(1);
            }
            _ => return Err(-13),
        }
        s.dirty = true;
        Ok(0)
    })?;
    wake_window_events();
    REPAINT.signal();
    if run == 2 {
        super::lock_preempts_authorization()?;
    }
    if run == 1 {
        status(if action == 0 {
            p::local_logout()
        } else {
            p::local_power_request(action)
        })?;
    }
    Ok(())
}

entry!(entry, worker);
pub(super) fn start(admission: u64) -> Result<Handle> {
    thread_with_stack(entry, admission, SHELL_ROLE_STACK)
}
extern "C" fn worker(admission: u64) -> ! {
    await_ready();
    let mut packet = [0; wire::PACKET_BYTES];
    let mut out = [0; wire::PACKET_BYTES];
    while let Ok((n, attachment)) = receive(admission, &mut packet, true) {
        let Some(commands) = attachment else {
            continue;
        };
        if n != HEADER || decode(&packet[..n]) != Some((wire::ATTACH, 0, 0)) {
            continue;
        }
        let Ok((n, Some(response))) = receive(commands.0, &mut packet, true) else {
            continue;
        };
        if n != HEADER || decode(&packet[..n]) != Some((wire::ATTACH, 0, 0)) {
            continue;
        }
        SCENE.with(|s| s.shell_role.attach());
        let _ = serve(commands.0, response.0, &mut packet, &mut out);
        shutdown(response.0);
        let retired = SCENE.with(|s| {
            let retired = s.shell_role.retire(&mut s.windows);
            s.update_work_area();
            s.dirty = true;
            retired
        });
        drop(retired);
        wake_window_events();
        REPAINT.signal();
    }
    thread_exit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_stage_accepts_only_complete_ordered_opaque_words() {
        let mut stage = WallpaperStage {
            image: ImageRef::new(2, 1).unwrap(),
            used: 0,
            epoch: 1,
        };
        assert_eq!(stage.append(4, &[1, 2, 3, 0]), Err(-22));
        assert_eq!(stage.append(0, &[1, 2, 3, 255]), Err(-22));
        assert_eq!(stage.append(0, &[1, 2, 3]), Err(-22));
        assert_eq!(stage.append(0, &[1, 2, 3, 0]), Ok(()));
        assert_eq!(stage.append(0, &[1, 2, 3, 0]), Err(-22));
        assert_eq!(stage.append(4, &[4, 5, 6, 0]), Ok(()));
        assert_eq!(stage.append(8, &[1, 2, 3, 0]), Err(-22));
        assert_eq!(stage.image.pixels(), &[0x030201, 0x060504]);
    }

    fn key(scene: &mut Scene, keyboard: &mut [p::SeatEntry], code: u16, down: bool) -> bool {
        let event = p::InputEvent {
            kind: 1,
            code,
            value: i32::from(down),
            time_ns: 0,
            source: 1,
            sequence: 0,
            flags: 0,
            modifiers: 0,
        };
        deliver_report(scene, keyboard, 0, &[event]).0
    }

    fn keyboard() -> [p::SeatEntry; 1] {
        [p::SeatEntry {
            source: 1,
            flags: p::SEAT_SOURCE_KEYBOARD,
            sequence: 0,
            modifiers: 0,
            reserved: 0,
            keys: [0; 96],
        }]
    }

    #[test]
    fn power_press_is_bound_to_the_unlocked_authenticated_session() {
        let mut scene = Scene::new();
        let mut keys = keyboard();
        scene.shell_role.attach();
        let press = |scene: &mut Scene, keys: &mut [p::SeatEntry]| {
            key(scene, keys, p::KEY_POWER, true);
            key(scene, keys, p::KEY_POWER, false);
        };
        press(&mut scene, &mut keys);
        assert!(!scene.shell_role.modal);
        scene.can_lock = true;
        scene.handing_off = true;
        press(&mut scene, &mut keys);
        assert!(!scene.shell_role.modal);
        scene.handing_off = false;
        press(&mut scene, &mut keys);
        assert!(scene.shell_role.modal);
        scene.shell_role.dismiss(&mut scene.windows);
        press(&mut scene, &mut keys);
        assert!(scene.shell_role.modal);
    }

    #[test]
    fn screenshot_requires_current_normal_authenticated_role() {
        let mut scene = Scene::new();
        assert_eq!(capture_allowed(&scene, 1), Err(-13));
        scene.shell_role.attach();
        let epoch = scene.shell_role.epoch;
        scene.can_lock = true;
        assert_eq!(capture_allowed(&scene, epoch), Err(-11));
        scene.shell_role.frame = Some(ShellFrame {
            image: ImageRef::new(2, 2).unwrap(),
            background: 0,
            wallpaper: None,
            panel: Rect::new(0, 1, 2, 1),
            menu_width: 1,
            strip: hover::Strip::default(),
            context_span: (2, 2),
            popup: Rect::new(0, 0, 1, 1),
            mode: wire::MENU,
            sequence: 1,
        });
        assert_eq!(capture_allowed(&scene, epoch), Err(-11));
        assert_eq!(search_allowed(&scene, epoch), Err(-11));
        scene.shell_role.capture = true;
        assert_eq!(search_allowed(&scene, epoch), Ok(()));
        assert_eq!(search_allowed(&scene, epoch - 1), Err(-11));
        scene.authorizing = true;
        assert_eq!(search_allowed(&scene, epoch), Err(-13));
        scene.authorizing = false;
        scene.shell_role.frame.as_mut().unwrap().mode = wire::NORMAL;
        assert_eq!(search_allowed(&scene, epoch), Err(-11));
        scene.shell_role.capture = false;
        assert_eq!(capture_allowed(&scene, epoch), Err(-11));
        scene.shell_role.frame.as_mut().unwrap().popup = Rect::new(0, 0, 0, 0);
        assert_eq!(capture_allowed(&scene, epoch - 1), Err(-11));
        assert_eq!(capture_allowed(&scene, epoch), Ok(1));
        scene.handing_off = true;
        assert_eq!(capture_allowed(&scene, epoch), Err(-13));
        scene.handing_off = false;
        scene.shell_role.security(&mut scene.windows);
        assert_eq!(capture_allowed(&scene, scene.shell_role.epoch), Err(-13));
        scene.shell_role.retire(&mut scene.windows);
        assert_eq!(capture_allowed(&scene, scene.shell_role.epoch), Err(-13));
    }

    #[test]
    fn print_screen_routes_one_press_to_the_attached_shell_and_never_to_security() {
        let mut scene = Scene::new();
        let mut keyboard = keyboard();
        let press = |scene: &mut Scene, keyboard: &mut [p::SeatEntry]| {
            key(scene, keyboard, wire::KEY_SYSRQ, true);
            key(scene, keyboard, wire::KEY_SYSRQ, false);
        };
        scene.can_lock = true;
        press(&mut scene, &mut keyboard);
        assert_eq!(scene.shell_role.used, 0);
        scene.shell_role.attach();
        press(&mut scene, &mut keyboard);
        assert_eq!(scene.shell_role.used, 2);
        assert_eq!(scene.shell_role.inputs[1], header(wire::PRINT_SCREEN, 0, 0));
        scene.shell_role.security(&mut scene.windows);
        press(&mut scene, &mut keyboard);
        assert!(
            !scene.shell_role.inputs[..scene.shell_role.used].contains(&header(
                wire::PRINT_SCREEN,
                0,
                0
            ))
        );
    }

    #[test]
    fn alt_f4_is_a_close_request_once_per_press_for_the_focused_window() {
        let mut s = Scene::new();
        let mut keyboard = keyboard();
        s.resize(800, 600);
        for index in 0..2 {
            s.reserve_slot().unwrap();
            s.windows
                .create(index, Title::new(b"Test").unwrap(), 248, 148);
        }
        let drain = |s: &mut Scene, index| {
            let mut events = std::vec::Vec::new();
            while let Some((seq, event)) = s.windows.event_for(index) {
                events.push(event.0);
                s.windows.sent(index, seq, event);
            }
            events
        };
        drain(&mut s, 0);
        drain(&mut s, 1);
        assert!(!key(&mut s, &mut keyboard, 56, true));
        assert!(!key(&mut s, &mut keyboard, 62, true));
        assert_eq!(drain(&mut s, 1), [WINDOW_KEY, WINDOW_CLOSE]);
        assert!(!key(&mut s, &mut keyboard, 62, true));
        assert!(!key(&mut s, &mut keyboard, 62, false));
        assert!(drain(&mut s, 1).is_empty());
        assert!(!key(&mut s, &mut keyboard, 62, true));
        assert_eq!(drain(&mut s, 1), [WINDOW_CLOSE]);
        assert!(drain(&mut s, 0).is_empty());
    }

    #[test]
    fn shell_recovery_is_consumed_during_replacement() {
        let mut s = Scene::new();
        let mut keyboard = keyboard();
        s.shell_role.attach();
        for code in [29, 56, 42] {
            assert!(!key(&mut s, &mut keyboard, code, true));
        }
        assert!(!key(&mut s, &mut keyboard, 1, true));
        assert!(s.shell_role.restart_requested);
        assert!(!key(&mut s, &mut keyboard, 1, false));

        s.shell_role.retire(&mut s.windows);
        assert!(!key(&mut s, &mut keyboard, 1, true));
        assert_eq!(s.shell_role.used, 0);
        assert!(!s.shell_role.restart_requested);
        assert!(!key(&mut s, &mut keyboard, 1, false));
        assert!(!key(&mut s, &mut keyboard, 42, false));
        assert!(key(&mut s, &mut keyboard, 1, true)); // Ctrl+Alt+Esc
    }

    fn secure_attention_across_replacement(retire_first: bool) {
        let mut s = Scene::new();
        let mut keyboard = keyboard();
        s.can_lock = true;
        s.shell_role.attach();
        if retire_first {
            s.shell_role.retire(&mut s.windows);
        } else {
            s.shell_role.request_restart();
        }
        for code in [29, 56, 111] {
            assert!(!key(&mut s, &mut keyboard, code, true));
        }
        assert!(
            s.shell_role.modal,
            "recognize secure attention while detached"
        );
        if !retire_first {
            assert!(s.shell_role.restart_requested);
            assert_eq!(s.shell_role.inputs[1], header(wire::SECURITY, 0, 0));
            s.shell_role.retire(&mut s.windows);
        }
        assert!(s.shell_role.modal, "retain secure attention on retirement");
        assert!(s.shell_role.keyboard_captured());
        for code in [111, 56, 29] {
            assert!(!key(&mut s, &mut keyboard, code, false));
        }
        // Enter while detached must not reach the next shell as a selection.
        assert!(!key(&mut s, &mut keyboard, 28, true));
        assert!(!key(&mut s, &mut keyboard, 28, false));
        assert_eq!(s.shell_role.used, 0);

        s.shell_role.attach();
        assert!(s.shell_role.modal);
        assert!(!s.shell_role.restart_requested);
        assert_eq!(
            s.shell_role.inputs[..s.shell_role.used],
            [header(wire::RESET, 0, 0), header(wire::SECURITY, 0, 0)]
        );
        s.shell_role.dismiss(&mut s.windows);
        assert!(!s.shell_role.modal);
        assert!(!s.shell_role.keyboard_captured());
    }

    #[test]
    fn secure_attention_opened_before_retirement_survives_replacement() {
        secure_attention_across_replacement(false);
    }

    #[test]
    fn secure_attention_pressed_while_detached_reaches_replacement() {
        secure_attention_across_replacement(true);
    }

    #[test]
    fn security_cancels_pending_window_choice_and_receives_pointer_events() {
        let mut s = Scene::new();
        let mut keyboard = keyboard();
        s.resize(800, 600);
        s.shell_role.attach();
        s.can_lock = true;
        for index in 0..2 {
            s.reserve_slot().unwrap();
            s.windows
                .create(index, Title::new(b"Test").unwrap(), 248, 148);
        }
        let active = |s: &Scene| {
            s.windows
                .top_levels()
                .find(|item| item.3 & 2 != 0)
                .unwrap()
                .0
        };
        assert_eq!(active(&s), 1);
        for code in [56, 15] {
            // Alt+Tab
            assert!(!key(&mut s, &mut keyboard, code, true));
        }
        assert!(s.windows.switching());
        assert!(!key(&mut s, &mut keyboard, 15, false));
        for code in [29, 111] {
            // Ctrl+Alt+Delete
            assert!(!key(&mut s, &mut keyboard, code, true));
        }
        assert!(s.shell_role.modal);
        assert!(!s.windows.switching());
        for code in [111, 29, 56] {
            assert!(!key(&mut s, &mut keyboard, code, false));
        }
        let first = s.shell_role.used;
        let point = Point { x: 400, y: 300 };
        for down in [true, false] {
            s.shell_role
                .button(&mut s.windows, point, p::BTN_LEFT, down, 0);
        }
        assert_eq!(s.shell_role.used, first + 2);
        for (offset, down) in [true, false].into_iter().enumerate() {
            assert_eq!(
                s.shell_role.inputs[first + offset],
                header(
                    wire::BUTTON,
                    wire::pair(point.x, point.y),
                    u64::from(p::BTN_LEFT)
                        | (u64::from(down) << 32)
                        | (s.windows.double_click_ms() << 34),
                )
            );
        }
        s.shell_role.dismiss(&mut s.windows);
        assert_eq!(active(&s), 1);
        // A fresh Alt+Tab still works after returning to the desktop.
        for (code, down) in [(56, true), (15, true), (15, false), (56, false)] {
            assert!(!key(&mut s, &mut keyboard, code, down));
        }
        assert_eq!(active(&s), 0);
    }

    #[test]
    fn surface_runs_cannot_overrun_the_viewport_or_inject_other_alpha() {
        let mut stage = Stage {
            image: ImageRef::new(4, 4).unwrap(),
            used: 0,
            epoch: 7,
            panel: Rect::new(0, 3, 4, 1),
            menu_width: 1,
            strip: hover::Strip::default(),
            context_span: (4, 4),
            popup: Rect::new(0, 0, 0, 0),
        };
        let run =
            |count: u32, color: u32| ((u64::from(color) << 32) | u64::from(count)).to_le_bytes();
        assert_eq!(stage.append(&run(0, 0)), Err(-22));
        assert_eq!(stage.append(&run(17, 0)), Err(-22));
        assert_eq!(stage.append(&run(1, 0x0100_0000)), Err(-22));
        assert_eq!(stage.used, 0);
        stage.append(&run(5, wire::TRANSPARENT)).unwrap();
        stage.append(&run(2, 0x123456)).unwrap();
        assert_eq!(stage.popup, Rect::new(1, 1, 2, 1));
        stage.append(&run(9, wire::TRANSPARENT)).unwrap();
        assert_eq!(stage.used, 16);
        assert_eq!(stage.append(&run(1, 0)), Err(-22));
    }

    #[test]
    fn panel_release_requests_acknowledgment_and_reset_disarms_it() {
        let mut role = Role::new();
        let mut windows = Windows::new();
        role.attached = true;
        role.frame = Some(ShellFrame {
            image: ImageRef::new(100, 100).unwrap(),
            background: 0,
            wallpaper: None,
            panel: Rect::new(0, 70, 100, 30),
            menu_width: 20,
            strip: hover::Strip::default(),
            context_span: (100, 100),
            popup: Rect::new(0, 0, 0, 0),
            mode: wire::NORMAL,
            sequence: 1,
        });
        let point = Point { x: 50, y: 80 };
        role.button(&mut windows, point, p::BTN_LEFT, true, 0);
        assert_eq!(role.pending_click, 0);
        role.button(&mut windows, point, p::BTN_LEFT, false, 0);
        let click = role.pending_click;
        assert_ne!(click, 0);
        role.reset();
        assert_eq!(role.pending_click, 0);
        role.button(&mut windows, point, p::BTN_LEFT, true, 0);
        role.button(&mut windows, point, p::BTN_LEFT, false, 0);
        assert!(role.pending_click > click);
    }

    #[test]
    fn reconcile_buttons_cancels_only_lost_buttons_independently_of_press_order() {
        let mut role = Role::new();
        let mut windows = Windows::new();
        role.attached = true;
        role.frame = Some(ShellFrame {
            image: ImageRef::new(100, 100).unwrap(),
            background: 0,
            wallpaper: None,
            panel: Rect::new(0, 70, 100, 30),
            menu_width: 20,
            strip: hover::Strip::default(),
            context_span: (100, 100),
            popup: Rect::new(0, 0, 0, 0),
            mode: wire::NORMAL,
            sequence: 1,
        });
        let point = Point { x: 50, y: 80 };

        // Right-first then left; dropping right sends BUTTON_CANCEL(2) and keeps left.
        role.button(&mut windows, point, p::BTN_LEFT + 1, true, 0);
        role.button(&mut windows, point, p::BTN_LEFT, true, 0);
        role.used = 0;
        role.reconcile_buttons(1, 2);
        assert_eq!(role.buttons, 1);
        assert_eq!(role.used, 1);
        assert_eq!(role.inputs[0], header(wire::BUTTON_CANCEL, 2, 0));
        role.button(&mut windows, point, p::BTN_LEFT, false, 0);
        assert_eq!(role.buttons, 0);
        assert_ne!(role.pending_click, 0);

        // Middle-first then left; dropping left sends BUTTON_CANCEL(1) and keeps middle.
        role.pending_click = 0;
        role.button(&mut windows, point, p::BTN_LEFT + 2, true, 0);
        role.button(&mut windows, point, p::BTN_LEFT, true, 0);
        role.used = 0;
        role.reconcile_buttons(4, 1);
        assert_eq!(role.buttons, 4);
        assert_eq!(role.used, 1);
        assert_eq!(role.inputs[0], header(wire::BUTTON_CANCEL, 1, 0));
        role.button(&mut windows, point, p::BTN_LEFT + 2, false, 0);
        assert_eq!(role.buttons, 0);
        assert_ne!(role.pending_click, 0);

        // Dropping the only held button still emits RESET.
        role.button(&mut windows, point, p::BTN_LEFT, true, 0);
        role.used = 0;
        role.reconcile_buttons(0, 1);
        assert_eq!(role.buttons, 0);
        assert_eq!(role.used, 1);
        assert_eq!(role.inputs[0], header(wire::RESET, 0, 0));
    }
}
