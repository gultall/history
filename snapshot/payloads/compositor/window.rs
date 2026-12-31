//! Window geometry, stacking and input policy, owned by the scene mutex.

use super::storage::Buffer;
use crate::desktop::{
    CONNECTION_BUTTON_CANCEL, CONNECTION_CLICK_TIMING, CONNECTION_DESKTOP_DROP,
    CONNECTION_FILE_DRAG, CONNECTION_FIT_INITIAL_WINDOW, CONNECTION_LOCK_STATE,
    CONNECTION_REPEAT_TAB, CONNECTION_SERIAL, Configure, FILE_DRAG_TIMEOUT, OWNED_CLOSE_CHROME,
    OWNED_PLAIN_CHROME, WINDOW_BUTTON, WINDOW_BUTTON_CANCEL, WINDOW_CLOSE, WINDOW_CONFIGURE,
    WINDOW_CONFIGURE_SERIAL, WINDOW_DESKTOP_DROP, WINDOW_FILE_DESTINATION, WINDOW_FILE_END,
    WINDOW_FILE_HOVER, WINDOW_FILE_HOVER_COPY, WINDOW_FILE_HOVER_MOVE, WINDOW_FILE_LEAVE,
    WINDOW_FILE_PRESS, WINDOW_FILE_RELEASE, WINDOW_KEY, WINDOW_LOCK_STATE, WINDOW_MENU_DISMISS,
    WINDOW_MOTION, WINDOW_RESET, WINDOW_WHEEL, header,
};
use gultall_syscall::BTN_LEFT;

pub(super) use crate::desktop_geometry::{BORDER, Point, Rect, TITLE_BAR, Title};
const CONTROL_WIDTH: i32 = 30;
const CONTROL_GAP: i32 = 2;
const CONTROL_GROUP_WIDTH: i32 = BORDER + 4 * CONTROL_GAP + 3 * CONTROL_WIDTH;
// Keep the control group and a grabbable strip reachable at the left edge.
const REACHABLE: i32 = CONTROL_GROUP_WIDTH + 16;
const MIN_WIDTH: i32 = 104;
const MIN_HEIGHT: i32 = 64;
#[cfg(test)]
const DOUBLE_CLICK_NS: u64 = Preferences::DEFAULT.double_click_ns();
use gultall_settings::input_preferences::{MILLIS, Preferences};
const EVENTS: usize = 24;
const KEYS: usize = 96;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Minimize,
    MaximizeRestore,
    Close,
}

impl Control {
    pub const ALL: [Self; 3] = [Self::Minimize, Self::MaximizeRestore, Self::Close];

    pub fn bounds(self, frame: Rect) -> Rect {
        let slots = match self {
            Self::Minimize => 3,
            Self::MaximizeRestore => 2,
            Self::Close => 1,
        };
        const TITLE_SPACE: i32 = 32;
        let available = (frame.w - 2 * BORDER - TITLE_SPACE - 4 * CONTROL_GAP).max(0);
        let width = (available / 3).min(CONTROL_WIDTH);
        Rect::new(
            frame.right() - BORDER - CONTROL_GAP - slots * (width + CONTROL_GAP),
            frame.y + BORDER + 2,
            width,
            TITLE_BAR - 4,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Event(pub u64, pub u64, pub u64);

impl Event {
    pub fn bytes(self) -> [u8; crate::desktop::HEADER] {
        header(self.0, self.1, self.2)
    }

    fn can_replace(self, previous: Self) -> bool {
        (self.0 == WINDOW_MOTION && previous.0 == WINDOW_MOTION)
            || (matches!(
                self.0,
                WINDOW_FILE_HOVER | WINDOW_FILE_HOVER_COPY | WINDOW_FILE_HOVER_MOVE
            ) && matches!(
                previous.0,
                WINDOW_FILE_HOVER | WINDOW_FILE_HOVER_COPY | WINDOW_FILE_HOVER_MOVE
            ))
    }

    fn position(p: Point) -> u64 {
        u64::from(p.x as u32) | (u64::from(p.y as u32) << 32)
    }
}

/// One renderer consumes the ring. Recovery invalidates sampled ring entries
/// while the renderer sends outside the lock.
struct Mailbox {
    ring: [Event; EVENTS],
    head: usize,
    len: usize,
    sequence: u64,
    recovery: Option<Event>,
    configure: Option<Event>,
    // Number of ring entries preceding the pending Close. Its dedicated slot
    // lets Close survive a full ring and subsequent input recovery.
    close_after: Option<usize>,
}

impl Mailbox {
    const fn new() -> Self {
        Self {
            ring: [Event(0, 0, 0); EVENTS],
            head: 0,
            len: 0,
            sequence: 0,
            recovery: None,
            configure: None,
            close_after: None,
        }
    }

    fn recover(&mut self, active: bool, locks: u64) {
        self.len = 0;
        self.head = 0;
        self.sequence = self.sequence.wrapping_add(1);
        self.recovery = Some(Event(WINDOW_RESET, u64::from(active), locks));
        if self.close_after.is_some() {
            self.close_after = Some(0);
        }
    }

    fn focus_boundary(&mut self, active: bool, locks: u64) {
        if !self.push(Event(WINDOW_RESET, u64::from(active), locks)) {
            self.recover(active, locks);
        }
    }

    fn request_close(&mut self) {
        self.close_after.get_or_insert(self.len);
    }

    fn push(&mut self, event: Event) -> bool {
        if self.len > 1 && self.close_after != Some(self.len) {
            // Keep the sampled head immutable and coalesce only after any Close boundary.
            let tail = (self.head + self.len - 1) % EVENTS;
            if event.can_replace(self.ring[tail]) {
                self.ring[tail] = event;
                return true;
            }
        }
        if self.len == EVENTS {
            return false;
        }
        self.ring[(self.head + self.len) % EVENTS] = event;
        self.len += 1;
        true
    }

    fn next(&self) -> Option<(u64, Event)> {
        let event = if let Some(reset) = self.recovery {
            reset
        } else if self.close_after == Some(0) {
            Event(WINDOW_CLOSE, 0, 0)
        } else if let Some(configure) = self.configure {
            configure
        } else if self.len != 0 {
            self.ring[self.head]
        } else {
            return None;
        };
        Some((self.sequence, event))
    }

    fn sent(&mut self, sequence: u64, event: Event) {
        if event.0 == WINDOW_CLOSE {
            // Recovery retains the same request, even if this send crossed it.
            self.close_after = None;
            return;
        }
        if sequence != self.sequence {
            return;
        }
        if matches!(event.0, WINDOW_CONFIGURE | WINDOW_CONFIGURE_SERIAL) {
            if self.configure == Some(event) {
                self.configure = None;
            }
        } else if self.recovery.is_some() {
            self.recovery = None;
        } else {
            self.head = (self.head + 1) % EVENTS;
            self.len -= 1;
            if let Some(before) = &mut self.close_after {
                *before -= 1;
            }
            self.sequence = self.sequence.wrapping_add(1);
        }
    }
}

/// A compositor-local reference. The identity prevents a recycled peer slot
/// from being mistaken for an old parent.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct WindowKey {
    index: usize,
    id: u64,
}

struct Window {
    id: u64,
    owner: Option<WindowKey>,
    root: WindowKey,
    chrome: Chrome,
    // Minimizing only affects visibility. A maximized window retains the
    // normal rectangle, including while minimized.
    normal_bounds: Option<Rect>,
    minimized: bool,
    published: bool,
    lock_events: bool,
    desktop_drop: bool,
    file_drag: bool,
    file_destination: Option<(u64, Buffer<u8>)>,
    repeat_tab: bool,
    click_timing: bool,
    button_cancel: bool,
    configure_serial: Option<u64>,
    mailbox: Mailbox,
}

impl Window {
    fn configure(&self) -> Option<Configure> {
        let content = self.chrome.bounds.content();
        Some(Configure {
            serial: self.configure_serial?,
            width: content.w as u32,
            height: content.h as u32,
        })
    }

    fn queue_configure(&mut self) {
        let content = self.chrome.bounds.content();
        self.mailbox.configure = Some(if let Some(configure) = self.configure() {
            Event(
                WINDOW_CONFIGURE_SERIAL,
                configure.serial,
                Configure::extent(configure.width, configure.height),
            )
        } else {
            Event(WINDOW_CONFIGURE, content.w as u64, content.h as u64)
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Chrome {
    pub bounds: Rect,
    pub title: Title,
    pub controls: &'static [Control],
}

impl Chrome {
    pub fn controls(self) -> &'static [Control] {
        self.controls
    }
}

#[derive(Clone, Copy)]
enum Grab {
    Client(usize),
    DismissMenu,
    Title {
        index: usize,
        start: Point,
        bounds: Rect,
        dragged: bool,
    },
    Resize(usize, Point, Rect, Edges),
    Control(usize, Control),
}

impl Grab {
    fn owner(self) -> Option<usize> {
        match self {
            Self::Client(i)
            | Self::Title { index: i, .. }
            | Self::Resize(i, ..)
            | Self::Control(i, _) => Some(i),
            Self::DismissMenu => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Edges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl Edges {
    fn at(r: Rect, p: Point) -> Self {
        // Give both arms of the corner a usable grip without taking pixels
        // away from the client or changing axes partway through a drag.
        let right = p.x >= r.right() - BORDER;
        let bottom = p.y >= r.bottom() - BORDER;
        let corner =
            (right || bottom) && p.x >= r.right() - 3 * BORDER && p.y >= r.bottom() - 3 * BORDER;
        Self {
            left: p.x < r.x + BORDER,
            right: right || corner,
            top: p.y < r.y + BORDER,
            bottom: bottom || corner,
        }
    }

    fn any(self) -> bool {
        self.left || self.right || self.top || self.bottom
    }
}

pub(super) struct Snapshot {
    order: Buffer<usize>,
    views: Buffer<Option<WindowView>>,
    pub active: Option<usize>,
    pub switch_order: Buffer<usize>,
    pub switch_selected: usize,
}

#[derive(Clone, Copy)]
struct WindowView {
    chrome: Chrome,
    maximized: bool,
    minimized: bool,
}

impl Snapshot {
    pub const fn new() -> Self {
        Self {
            order: Buffer::new(),
            views: Buffer::new(),
            active: None,
            switch_order: Buffer::new(),
            switch_selected: 0,
        }
    }

    pub fn reserve(&mut self, capacity: usize) -> crate::desktop::Result<()> {
        self.order.reserve(capacity)?;
        self.views.reserve(capacity)?;
        self.switch_order.reserve(capacity)
    }

    pub fn visible(&self) -> impl Iterator<Item = (usize, &Chrome, bool)> {
        self.order.iter().filter_map(|&i| {
            let view = self.views[i].as_ref().unwrap();
            (!view.minimized).then_some((i, &view.chrome, view.maximized))
        })
    }

    pub fn switch_layout(&self, width: i32, height: i32) -> Option<super::switcher::Layout> {
        (!self.switch_order.is_empty()).then(|| {
            super::switcher::Layout::new(
                width,
                height,
                self.switch_order.len(),
                self.switch_selected,
            )
        })
    }

    pub fn switch_chrome(&self, index: usize) -> &Chrome {
        &self.views[index].as_ref().unwrap().chrome
    }
}

struct FileDrag {
    serial: u64,
    source: WindowKey,
    instance: u64,
    hover: Option<WindowKey>,
}

struct FileRelease {
    serial: u64,
    source: WindowKey,
    target: WindowKey,
    expires: u64,
}

pub(super) struct Windows {
    windows: Buffer<Option<Window>>,
    order: Buffer<usize>,
    recent: Buffer<usize>,
    switch_order: Buffer<usize>,
    switch_selected: usize,
    // Escape consumes the rest of the chord until the last Alt release.
    switch_cancelled: bool,
    count: usize,
    width: i32,
    work_height: i32,
    keyboard_capture: bool,
    next_id: u64,
    pub revision: u64,
    pointer: Point,
    active: Option<usize>,
    app_menu: bool,
    locks: u64,
    grab: Option<Grab>,
    file_serial: u64,
    file_press: Option<(u64, Point)>,
    file_drag: Option<FileDrag>,
    file_release: Option<FileRelease>,

    preferences: Preferences,
    title_click: Option<(usize, Point, u64)>,
    buttons: u8,
    keys: [u8; KEYS],
    super_tap: Option<u16>,
    repeat: Option<(u16, u64)>,
    cascade: i32,
}

impl Windows {
    pub const fn new() -> Self {
        Self {
            windows: Buffer::new(),
            order: Buffer::new(),
            recent: Buffer::new(),
            switch_order: Buffer::new(),
            switch_selected: 0,
            switch_cancelled: false,
            count: 0,
            width: 0,
            work_height: 0,
            keyboard_capture: false,
            next_id: 0,
            revision: 1,
            pointer: Point { x: 0, y: 0 },
            active: None,
            app_menu: false,
            locks: 0,
            grab: None,
            file_serial: 0,
            file_press: None,
            file_drag: None,
            file_release: None,

            preferences: Preferences::DEFAULT,
            title_click: None,
            buttons: 0,
            keys: [0; KEYS],
            super_tap: None,
            repeat: None,
            cascade: 0,
        }
    }

    pub(super) fn set_input_preferences(&mut self, options: Preferences) {
        if self.preferences.0[..3] != options.0[..3] {
            self.repeat = None;
        }
        if self.preferences.0[3] != options.0[3] || self.preferences.0[6] != options.0[6] {
            self.title_click = None;
        }
        self.preferences = options;
    }

    pub(super) fn is_active(&self, window: usize) -> bool {
        self.active == Some(window)
    }

    pub fn reserve(&mut self, capacity: usize) -> crate::desktop::Result<()> {
        self.windows.reserve(capacity)?;
        self.order.reserve(capacity)?;
        self.recent.reserve(capacity)?;
        self.switch_order.reserve(capacity)
    }

    pub fn add_slot(&mut self) {
        self.windows.push(None);
        self.order.push(0);
    }

    pub fn release_slots(&mut self) {
        assert_eq!(self.count, 0);
        self.windows = Buffer::new();
        self.order = Buffer::new();
        self.recent = Buffer::new();
        self.switch_order = Buffer::new();
    }

    #[cfg(test)]
    pub fn display(&mut self, width: i32, height: i32, pointer: Point) {
        self.set_work_area(width, (height - 30).max(1), pointer);
    }

    pub fn set_work_area(&mut self, width: i32, height: i32, pointer: Point) {
        if (width, height) == (self.width, self.work_height) {
            return;
        }
        self.width = width;
        self.work_height = height;
        self.pointer = pointer;
        self.input_reset();
        for index in 0..self.windows.len() {
            let Some(window) = self.windows[index].as_ref() else {
                continue;
            };
            let bounds = if let Some(normal) = window.normal_bounds {
                let normal = self.fit(normal);
                self.windows[index].as_mut().unwrap().normal_bounds = Some(normal);
                self.maximized_bounds()
            } else {
                self.fit(window.chrome.bounds)
            };
            self.geometry(index, bounds);
        }
    }

    fn size_limits(&self) -> (i32, i32, i32, i32) {
        // A normal mode always has space for both borders and the title.
        // On very small modes retain positive content and clip the chrome.
        let max_w = self.width.max(2 * BORDER + 1);
        let max_h = self.work_height.max(2 * BORDER + TITLE_BAR + 1);
        (MIN_WIDTH.min(max_w), max_w, MIN_HEIGHT.min(max_h), max_h)
    }

    fn fit(&self, mut r: Rect) -> Rect {
        let (min_w, max_w, min_h, max_h) = self.size_limits();
        r.w = r.w.clamp(min_w, max_w);
        r.h = r.h.clamp(min_h, max_h);
        let reach = REACHABLE.min(self.width).min(r.w);
        r.x = r.x.clamp(reach - r.w, self.width - reach);
        r.y = r.y.clamp(0, (self.work_height - BORDER - TITLE_BAR).max(0));
        r
    }

    fn fit_owned(&self, bounds: Rect) -> Rect {
        let mut bounds = self.fit(bounds);
        bounds.x = bounds.x.clamp(0, (self.width - bounds.w).max(0));
        bounds.y = bounds.y.clamp(0, (self.work_height - bounds.h).max(0));
        bounds
    }

    pub fn window_key(&self, index: usize) -> Option<WindowKey> {
        let window = self.windows.get(index)?.as_ref()?;
        Some(WindowKey {
            index,
            id: window.id,
        })
    }

    /// Only mapped, still-owned windows may act as parents. Links point to
    /// earlier windows and are immutable, so walking them cannot cycle.
    pub fn live(&self, mut key: WindowKey) -> bool {
        loop {
            let Some(window) = self.windows.get(key.index).and_then(Option::as_ref) else {
                return false;
            };
            if window.id != key.id || !window.published {
                return false;
            }
            match window.owner {
                Some(owner) => key = owner,
                None => return true,
            }
        }
    }

    fn visible(&self, index: usize) -> bool {
        self.window_key(index).is_some_and(|key| {
            self.live(key)
                && !self.windows[self.windows[index].as_ref().unwrap().root.index]
                    .as_ref()
                    .unwrap()
                    .minimized
        })
    }

    fn group(&self, root: WindowKey) -> core::ops::Range<usize> {
        let order = &self.order[..self.count];
        let belongs = |&i: &usize| self.windows[i].as_ref().unwrap().root == root;
        let first = order.iter().position(belongs).unwrap_or(order.len());
        first..first + order[first..].iter().take_while(|&&i| belongs(&i)).count()
    }

    #[cfg(test)]
    pub fn create(&mut self, index: usize, title: Title, w: i32, h: i32) {
        self.create_with_options(index, title, w, h, 0, None);
    }

    pub fn create_configured(
        &mut self,
        index: usize,
        title: Title,
        extent: u64,
        options: u64,
        owner: Option<WindowKey>,
    ) -> Result<(), i64> {
        let desired = Configure::new(1, extent).ok_or(-22)?;
        let (_, max_w, _, max_h) = self.size_limits();
        // Fit the unsigned preference before adding chrome in signed geometry.
        let width = i64::from(desired.width).min(i64::from(max_w - 2 * BORDER));
        let height = i64::from(desired.height).min(i64::from(max_h - 2 * BORDER - TITLE_BAR));
        self.create_with_options(index, title, width as i32, height as i32, options, owner);
        Ok(())
    }

    pub fn create_with_options(
        &mut self,
        index: usize,
        title: Title,
        w: i32,
        h: i32,
        options: u64,
        owner: Option<WindowKey>,
    ) {
        if self.windows[index].is_some() {
            return;
        }
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("window identity exhausted");
        let (root, bounds) = if let Some(owner) = owner {
            debug_assert!(self.live(owner));
            let parent = self.windows[owner.index].as_ref().unwrap();
            let outer = parent.chrome.bounds;
            let size = self.fit_owned(Rect::new(0, 0, w + 2 * BORDER, h + 2 * BORDER + TITLE_BAR));
            let bounds = self.fit_owned(Rect::new(
                outer.x + (outer.w - size.w) / 2,
                outer.y + (outer.h - size.h) / 2,
                size.w,
                size.h,
            ));
            (parent.root, bounds)
        } else {
            let offset = self.cascade * 56;
            self.cascade = (self.cascade + 1) % 6;
            let requested = Rect::new(
                32 + offset,
                36 + offset,
                w + 2 * BORDER,
                h + 2 * BORDER + TITLE_BAR,
            );
            let bounds = if options & CONNECTION_FIT_INITIAL_WINDOW != 0 {
                self.fit_owned(requested)
            } else {
                self.fit(requested)
            };
            (
                WindowKey {
                    index,
                    id: self.next_id,
                },
                bounds,
            )
        };
        self.windows[index] = Some(Window {
            id: self.next_id,
            owner,
            root,
            chrome: Chrome {
                bounds,
                title,
                controls: if options & OWNED_PLAIN_CHROME != 0 {
                    &[]
                } else if options & OWNED_CLOSE_CHROME != 0 {
                    &[Control::Close]
                } else {
                    &Control::ALL
                },
            },
            normal_bounds: None,
            minimized: false,
            published: false,
            lock_events: options & CONNECTION_LOCK_STATE != 0,
            desktop_drop: options & CONNECTION_DESKTOP_DROP != 0,
            file_drag: options & CONNECTION_FILE_DRAG != 0,
            file_destination: None,
            repeat_tab: options & CONNECTION_REPEAT_TAB != 0,
            click_timing: options & CONNECTION_CLICK_TIMING != 0,
            button_cancel: options & CONNECTION_BUTTON_CANCEL != 0,
            configure_serial: (options & CONNECTION_SERIAL != 0).then_some(1),
            mailbox: Mailbox::new(),
        });
        if options & CONNECTION_SERIAL == 0 {
            let content = bounds.content();
            if (w, h) != (content.w, content.h) {
                self.windows[index].as_mut().unwrap().queue_configure();
            }
            self.publish(index);
        }
    }

    /// Make a prepared window visible and eligible for focus. Called in the
    /// same scene critical section as the first complete image publication.
    pub fn publish(&mut self, index: usize) {
        let window = self.windows[index].as_mut().unwrap();
        if window.published {
            return;
        }
        window.published = true;
        let (owner, root) = (window.owner, window.root);
        let at = if owner.is_some() {
            self.group(root).end
        } else {
            self.count
        };
        self.revision += 1;
        self.order.copy_within(at..self.count, at + 1);
        self.order[at] = index;
        self.count += 1;
        if owner.is_none() {
            self.recent.push(index);
        }
        // Opening a dialog for a background app must not steal focus. If
        // an owner click is still held, invalidate that grab at the boundary.
        let family_active = self
            .active
            .is_some_and(|i| self.windows[i].as_ref().unwrap().root == root);
        if owner.is_some() && family_active {
            self.cancel_held_input();
        }
        if (owner.is_some() && family_active)
            || (owner.is_none()
                && self.grab.is_none()
                && !self.keyboard_captured()
                && self.switch_order.is_empty())
        {
            self.focus(Some(index));
        }
    }

    pub fn remove(&mut self, index: usize) {
        let Some(window) = self.windows[index].take().filter(|w| w.published) else {
            return;
        };
        if self.file_drag.as_ref().is_some_and(|drag| {
            drag.source.index == index || drag.hover.is_some_and(|key| key.index == index)
        }) || self
            .file_release
            .as_ref()
            .is_some_and(|release| release.source.index == index || release.target.index == index)
        {
            self.cancel_file_drag();
        }
        if self
            .grab
            .and_then(Grab::owner)
            .is_some_and(|i| !self.visible(i))
        {
            self.grab = None;
            self.buttons = 0;
        }
        if self
            .title_click
            .is_some_and(|(owner, _, _)| !self.visible(owner))
        {
            self.title_click = None;
        }
        let at = self.order[..self.count]
            .iter()
            .position(|&i| i == index)
            .unwrap();
        self.order.copy_within(at + 1..self.count, at);
        self.count -= 1;
        if let Some(recent) = self.recent.iter().position(|&i| i == index) {
            self.recent.copy_within(recent + 1.., recent);
            self.recent.pop();
        }
        if let Some(at) = self.switch_order.iter().position(|&i| i == index) {
            self.switch_order.copy_within(at + 1.., at);
            self.switch_order.pop();
            self.switch_cancelled = self.switch_order.is_empty();
            if at < self.switch_selected || self.switch_selected == self.switch_order.len() {
                self.switch_selected = self.switch_selected.saturating_sub(1);
            }
        }
        if self.active.is_some_and(|i| !self.visible(i)) {
            let fallback = if self.live(window.root) && self.visible(window.root.index) {
                Some(window.root.index)
            } else {
                self.top_visible()
            };
            self.focus(fallback);
        }
        self.revision += 1;
    }

    fn focus(&mut self, next: Option<usize>) {
        let next = next.filter(|&i| self.visible(i)).and_then(|index| {
            let root = self.windows[index].as_ref().unwrap().root;
            let family = self.group(root);
            let top = self.order[family.clone()]
                .iter()
                .rev()
                .copied()
                .find(|&i| self.visible(i));
            self.order[family.start..self.count].rotate_left(family.len());
            let at = self.recent.iter().position(|&i| i == root.index).unwrap();
            self.recent.copy_within(..at, 1);
            self.recent[0] = root.index;
            top
        });
        if self.active == next {
            return;
        }
        self.cancel_file_drag();
        self.revision += 1;
        self.title_click = None;
        if let Some(window) = self.active.and_then(|index| self.windows[index].as_mut()) {
            window.mailbox.focus_boundary(false, 0);
        }
        self.keys.fill(0);
        self.repeat = None;
        self.app_menu = false;
        self.active = next;
        let deliver = !self.keyboard_captured();
        if let Some(index) = next {
            let window = self.windows[index].as_mut().unwrap();
            let locks = if window.lock_events && deliver {
                self.locks
            } else {
                0
            };
            window.mailbox.focus_boundary(deliver, locks);
        }
    }

    pub fn set_title(&mut self, index: usize, title: Title) {
        if let Some(window) = &mut self.windows[index] {
            window.chrome.title = title;
            self.revision += 1;
        }
    }

    /// Consume switcher transitions before Menu or client routing. Modifier
    /// state comes from the whole physical seat after this transition.
    pub fn switch_key(
        &mut self,
        code: u16,
        down: bool,
        alt: bool,
        shift: bool,
        ctrl: bool,
    ) -> bool {
        if self.switch_cancelled {
            self.switch_cancelled = alt;
            return true;
        }
        if !self.switch_order.is_empty() {
            if !alt {
                let target = self.switch_order[self.switch_selected];
                self.switch_order.clear();
                let unchanged = self.active.is_some_and(|index| {
                    self.windows[index].as_ref().unwrap().root.index == target
                });
                self.activate(target);
                if unchanged {
                    self.menu_boundary();
                }
            } else if down && code == 1 {
                self.switch_order.clear();
                self.switch_cancelled = true;
                self.menu_boundary();
            } else if down && code == 15 {
                self.cycle_switcher(shift);
            }
            return true;
        }
        if !down || code != 15 || !alt || ctrl {
            return false;
        }
        if self.recent.is_empty() {
            return true;
        }
        self.menu_boundary();
        for &index in self.recent.iter() {
            self.switch_order.push(index);
        }
        // Without a focused window, start at the most recent task. Shift
        // selects the oldest instead, as if focus were just outside the list.
        self.switch_selected = if self.active.is_some() || shift {
            0
        } else {
            self.switch_order.len() - 1
        };
        self.cycle_switcher(shift);
        true
    }

    fn cycle_switcher(&mut self, reverse: bool) {
        let count = self.switch_order.len();
        self.switch_selected = if reverse {
            self.switch_selected.checked_sub(1).unwrap_or(count - 1)
        } else {
            (self.switch_selected + 1) % count
        };
    }

    fn top_visible(&self) -> Option<usize> {
        self.order[..self.count]
            .iter()
            .rev()
            .copied()
            .find(|&i| self.visible(i))
    }

    fn activate(&mut self, index: usize) {
        let root = self.windows[index].as_ref().unwrap().root.index;
        let window = self.windows[root].as_mut().unwrap();
        self.revision += u64::from(window.minimized);
        window.minimized = false;
        self.focus(Some(root));
    }

    fn minimize(&mut self, index: usize) {
        let Some(key) = self.window_key(index).filter(|&key| self.live(key)) else {
            return;
        };
        let root = self.windows[key.index].as_ref().unwrap().root.index;
        let window = self.windows[root].as_mut().unwrap();
        self.revision += u64::from(!window.minimized);
        window.minimized = true;
        if self.active.is_some_and(|i| !self.visible(i)) {
            self.cancel_held_input();
            self.focus(self.top_visible());
        }
    }

    fn maximized_bounds(&self) -> Rect {
        let (_, width, _, height) = self.size_limits();
        Rect::new(0, 0, width, height)
    }

    fn control(&mut self, index: usize, control: Control) {
        let window = self.windows[index].as_mut().unwrap();
        match control {
            Control::Minimize => self.minimize(index),
            Control::MaximizeRestore => {
                self.revision += 1;
                let bounds = if let Some(normal) = window.normal_bounds.take() {
                    normal
                } else {
                    window.normal_bounds = Some(window.chrome.bounds);
                    self.maximized_bounds()
                };
                self.geometry(index, bounds);
            }
            Control::Close => window.mailbox.request_close(),
        }
    }

    fn cancel_held_input(&mut self) {
        self.cancel_file_drag();
        self.keys.fill(0);
        self.repeat = None;
        self.buttons = 0;
        self.grab = None;
        self.title_click = None;
        self.app_menu = false;
    }

    pub fn input_reset(&mut self) {
        self.cancel_super_tap();
        self.cancel_held_input();
        self.cancel_switcher();
        let deliver = !self.keyboard_captured();
        if let Some(index) = self.active {
            let window = self.windows[index].as_mut().unwrap();
            let locks = if window.lock_events && deliver {
                self.locks
            } else {
                0
            };
            window.mailbox.recover(deliver, locks);
        }
    }

    /// Cancel any pointer gesture whose controlling button vanished without
    /// completing a click or drop, while preserving surviving grabs, keys,
    /// repeat state, and lock toggles.
    pub fn reconcile_input(&mut self, keys: &[u8; KEYS], surviving_buttons: u8, lost_buttons: u8) {
        debug_assert_eq!(surviving_buttons & lost_buttons, 0);
        self.cancel_super_tap();
        if ![56, 100]
            .into_iter()
            .any(|code| keys[code / 8] & (1 << (code % 8)) != 0)
        {
            self.cancel_switcher();
        }
        let dropped = self.buttons & (lost_buttons | !surviving_buttons);
        let kept = self.buttons & surviving_buttons & !lost_buttons;
        if dropped != 0 {
            match self.grab {
                Some(Grab::Client(index)) => {
                    if dropped & 1 != 0 {
                        self.cancel_file_drag();
                    }
                    let button_cancel = self.windows[index]
                        .as_ref()
                        .is_some_and(|window| window.button_cancel);
                    if kept != 0 && (button_cancel || dropped & 1 == 0) {
                        // Preserve the client grab and surviving button gestures
                        // regardless of press order. Clients opting into per-button
                        // cancellation clear only the dropped buttons without
                        // completing clicks; left-only clients retain their active
                        // left gesture when only secondary buttons vanish.
                        self.buttons = kept;
                        if button_cancel {
                            self.event(index, Event(WINDOW_BUTTON_CANCEL, u64::from(dropped), 0));
                        }
                    } else {
                        let retained: [u8; KEYS] = core::array::from_fn(|i| self.keys[i] & keys[i]);
                        let deliver = !self.keyboard_captured();
                        let repeat = self.repeat.filter(|&(code, _)| {
                            deliver && retained[usize::from(code / 8)] & (1 << (code % 8)) != 0
                        });
                        self.cancel_file_drag();
                        self.buttons = kept;
                        self.grab = None;
                        self.title_click = None;
                        self.app_menu = false;
                        self.keys = retained;
                        self.repeat = repeat;
                        if let Some(index) = self.active {
                            let window = self.windows[index].as_mut().unwrap();
                            let locks = if window.lock_events && deliver {
                                self.locks
                            } else {
                                0
                            };
                            window.mailbox.recover(deliver, locks);
                        }
                        // Recover the client's modifier state after its input reset without
                        // replaying character presses or shortcuts, while preserving held
                        // non-modifier keys and any surviving repeat deadline.
                        for code in [29, 42, 54, 56, 97, 100, 125, 126] {
                            if retained[code / 8] & (1 << (code % 8)) != 0 {
                                self.key(code as u16, 1);
                            }
                        }
                        return;
                    }
                }
                Some(Grab::Title { .. } | Grab::Resize(..) | Grab::Control(..)) => {
                    self.buttons = kept;
                    if dropped & 1 != 0 {
                        self.grab = None;
                        self.title_click = None;
                    }
                }
                Some(Grab::DismissMenu) => {
                    self.buttons = kept;
                    if self.buttons == 0 {
                        self.grab = None;
                    }
                }
                None => {
                    self.buttons = kept;
                }
            }
        }
        for (index, keep) in keys.iter().copied().enumerate() {
            let mut released = self.keys[index] & !keep;
            while released != 0 {
                let bit = released.trailing_zeros() as u16;
                self.key_transition(index as u16 * 8 + bit, 0, 0, false);
                self.keys[index] &= !(1 << bit);
                released &= released - 1;
            }
        }
    }

    /// Keep the current width and fit a disclosure change on the desktop.
    /// Only the requesting top-level client can change its own extent.
    pub fn prefer_height(&mut self, index: usize, height: u64) -> Result<(), i64> {
        let window = self
            .windows
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(-22)?;
        if height == 0 || window.owner.is_some() || window.configure_serial.is_none() {
            return Err(-22);
        }
        if window.normal_bounds.is_none() {
            let mut bounds = window.chrome.bounds;
            let max = self.size_limits().3 - 2 * BORDER - TITLE_BAR;
            bounds.h = height.min(max as u64) as i32 + 2 * BORDER + TITLE_BAR;
            self.geometry(index, self.fit_owned(bounds));
        }
        Ok(())
    }

    fn geometry(&mut self, index: usize, bounds: Rect) {
        let bounds = if self.windows[index].as_ref().unwrap().owner.is_some() {
            self.fit_owned(bounds)
        } else {
            bounds
        };
        let window = self.windows[index].as_mut().unwrap();
        let before = window.chrome.bounds.content();
        let after = bounds.content();
        window.chrome.bounds = bounds;
        if (before.w, before.h) != (after.w, after.h) {
            if let Some(serial) = &mut window.configure_serial {
                *serial = serial.checked_add(1).expect("configure serial exhausted");
            }
            window.queue_configure();
        }
    }

    fn local(&self, index: usize) -> u64 {
        let content = self.windows[index]
            .as_ref()
            .unwrap()
            .chrome
            .bounds
            .content();
        Event::position(Point {
            x: self.pointer.x - content.x,
            y: self.pointer.y - content.y,
        })
    }

    fn event(&mut self, index: usize, event: Event) {
        if !self.windows[index].as_mut().unwrap().mailbox.push(event) {
            self.windows[index]
                .as_mut()
                .unwrap()
                .mailbox
                .recover(false, 0);
            self.input_reset();
        }
    }

    fn hit(&self) -> Option<usize> {
        if self.pointer.y >= self.work_height {
            return None;
        }
        self.order[..self.count].iter().rev().copied().find(|&i| {
            let window = self.windows[i].as_ref().unwrap();
            self.visible(i) && window.chrome.bounds.contains(self.pointer)
        })
    }

    pub fn desktop_visible(&self, point: Point) -> bool {
        point.y >= 0
            && point.y < self.work_height
            && !self.order[..self.count].iter().copied().any(|i| {
                self.visible(i)
                    && self.windows[i]
                        .as_ref()
                        .unwrap()
                        .chrome
                        .bounds
                        .contains(point)
            })
    }

    fn file_event(&mut self, key: WindowKey, event: Event) {
        // Cleanup can run while removing a window or recovering a full ring.
        if let Some(window) = self.windows[key.index].as_mut().filter(|w| w.id == key.id)
            && !window.mailbox.push(event)
        {
            let active = self.active == Some(key.index) && !self.keyboard_capture;
            window.mailbox.recover(
                active,
                if active && window.lock_events {
                    self.locks
                } else {
                    0
                },
            );
        }
    }

    pub fn escape_file_drag(&mut self) -> bool {
        if self.file_drag.is_none() {
            return false;
        }
        self.cancel_file_drag();
        true
    }

    fn cancel_file_drag(&mut self) {
        self.file_press = None;
        if let Some(drag) = self.file_drag.take() {
            if let Some(target) = drag.hover {
                self.file_event(target, Event(WINDOW_FILE_LEAVE, 0, 0));
            }
            self.file_event(drag.source, Event(WINDOW_FILE_END, 0, 0));
        }
        if let Some(release) = self.file_release.take() {
            self.file_event(release.source, Event(WINDOW_FILE_END, 0, 0));
        }
    }

    pub fn file_drag_begin(
        &mut self,
        index: usize,
        serial: u64,
        instance: u64,
    ) -> crate::desktop::Result<()> {
        if !matches!(self.grab, Some(Grab::Client(owner)) if owner == index)
            || self.buttons != 1
            || self.active != Some(index)
            || self.keyboard_captured()
            || self.app_menu
            || self.file_drag.is_some()
            || !self
                .file_press
                .is_some_and(|(id, start)| id == serial && !self.pointer.near(start))
        {
            return Err(-116);
        }
        let source = self.window_key(index).ok_or(-116)?;
        self.file_drag = Some(FileDrag {
            serial,
            source,
            instance,
            hover: None,
        });
        self.route_file_hover();
        Ok(())
    }

    pub fn file_drag_cancel(&mut self, index: usize, serial: u64) {
        if matches!(self.grab, Some(Grab::Client(owner)) if owner == index)
            && self.file_press.is_some_and(|(id, _)| id == serial)
        {
            self.cancel_file_drag();
        }
    }

    fn file_target(&self) -> Option<WindowKey> {
        let index = self.hit()?;
        let window = self.windows[index].as_ref()?;
        if !window.file_drag
            || window.owner.is_some()
            || !window.chrome.bounds.content().contains(self.pointer)
            || self.group(window.root).any(|at| {
                let child = self.order[at];
                child != index && self.visible(child)
            })
        {
            return None;
        }
        self.window_key(index)
    }

    fn route_file_hover(&mut self) {
        let target = self.file_target();
        let Some(drag) = &mut self.file_drag else {
            return;
        };
        let instance = drag.instance;
        if let Some(previous) =
            core::mem::replace(&mut drag.hover, target).filter(|&p| Some(p) != target)
        {
            self.file_event(previous, Event(WINDOW_FILE_LEAVE, 0, 0));
        }
        if let Some(target) = target {
            let held = |key: usize| self.keys[key / 8] & (1 << (key % 8)) != 0;
            let ctrl = held(29) || held(97);
            let shift = held(42) || held(54);
            let op = match (ctrl, shift) {
                (true, false) => WINDOW_FILE_HOVER_COPY,
                (false, true) => WINDOW_FILE_HOVER_MOVE,
                _ => WINDOW_FILE_HOVER,
            };
            self.file_event(target, Event(op, self.local(target.index), instance));
        }
    }

    fn release_file_drag(&mut self, time: u64) {
        let target = self.file_target();
        self.file_press = None;
        let Some(drag) = self.file_drag.take() else {
            return;
        };
        if let Some(target) = drag.hover.filter(|&hover| Some(hover) == target) {
            self.file_release = Some(FileRelease {
                serial: drag.serial,
                source: drag.source,
                target,
                expires: time.saturating_add(FILE_DRAG_TIMEOUT),
            });
            self.file_event(drag.source, Event(WINDOW_FILE_END, drag.serial, 0));
            self.file_event(
                target,
                Event(WINDOW_FILE_RELEASE, self.local(target.index), drag.serial),
            );
        } else {
            if let Some(previous) = drag.hover {
                self.file_event(previous, Event(WINDOW_FILE_LEAVE, 0, 0));
            }
            self.file_event(drag.source, Event(WINDOW_FILE_END, 0, 0));
        }
    }

    pub fn file_destination(
        &mut self,
        index: usize,
        serial: u64,
        moving: u64,
        body: Buffer<u8>,
        now: u64,
    ) -> crate::desktop::Result<()> {
        if !self.file_release.as_ref().is_some_and(|release| {
            release.serial == serial
                && release.target.index == index
                && self.live(release.target)
                && self.live(release.source)
                && now < release.expires
        }) {
            return Err(-116);
        }
        let release = self.file_release.take().unwrap();
        let source = self.windows[release.source.index].as_mut().unwrap();
        source.file_destination = Some((serial, body));
        self.file_event(
            release.source,
            Event(
                WINDOW_FILE_DESTINATION,
                serial,
                moving | (u64::from(release.source != release.target) << 1),
            ),
        );
        Ok(())
    }

    pub fn file_destination_bytes(&self, index: usize, serial: u64) -> Option<&[u8]> {
        let (id, body) = self
            .windows
            .get(index)?
            .as_ref()?
            .file_destination
            .as_ref()?;
        (*id == serial).then_some(body)
    }

    pub fn desktop_drop(&mut self, point: Point) {
        if self.buttons == 1
            && let Some(Grab::Client(index)) = self.grab
            && self.windows[index].as_ref().is_some_and(|window| {
                window.desktop_drop && (!window.file_drag || self.file_press.is_some())
            })
        {
            let extent = Event::position(Point {
                x: self.width,
                y: self.work_height,
            });
            self.event(
                index,
                Event(WINDOW_DESKTOP_DROP, Event::position(point), extent),
            );
        }
    }

    fn client_target(&self) -> Option<usize> {
        if self.keyboard_captured() || !self.switch_order.is_empty() {
            return None;
        }
        match self.grab {
            Some(Grab::Client(i)) => Some(i),
            None => self.hit().filter(|&i| {
                self.active == Some(i)
                    && self.windows[i]
                        .as_ref()
                        .unwrap()
                        .chrome
                        .bounds
                        .content()
                        .contains(self.pointer)
            }),
            _ => None,
        }
    }

    pub fn track_pointer(&mut self, p: Point) {
        self.pointer = p;
    }

    #[cfg(test)]
    fn motion(&mut self, p: Point) {
        self.motion_at(p, 0);
    }

    pub fn motion_at(&mut self, p: Point, time: u64) {
        if self.pointer == p {
            return;
        }
        self.pointer = p;
        match self.grab {
            Some(Grab::Title {
                index,
                start,
                bounds,
                dragged,
            }) if dragged || !p.near(start) => {
                self.grab = Some(Grab::Title {
                    index,
                    start,
                    bounds,
                    dragged: true,
                });
                self.title_click = None;
                if self.windows[index]
                    .as_ref()
                    .unwrap()
                    .normal_bounds
                    .is_none()
                {
                    let mut moved = bounds;
                    moved.x += p.x - start.x;
                    moved.y += p.y - start.y;
                    self.geometry(index, self.fit(moved));
                }
            }
            Some(Grab::Resize(index, start, mut r, edges)) => {
                let (min_w, max_w, min_h, max_h) = self.size_limits();
                let dx = p.x - start.x;
                let dy = p.y - start.y;
                if edges.left {
                    let left = (r.x + dx).clamp(r.right() - max_w, r.right() - min_w);
                    r.w = r.right() - left;
                    r.x = left;
                }
                if edges.right {
                    r.w = (r.w + dx).clamp(min_w, max_w);
                }
                if edges.top {
                    let top = (r.y + dy)
                        .max(0)
                        .clamp(r.bottom() - max_h, r.bottom() - min_h);
                    r.h = r.bottom() - top;
                    r.y = top;
                }
                if edges.bottom {
                    r.h = (r.h + dy).clamp(min_h, max_h);
                }
                self.geometry(index, self.fit(r));
            }
            _ => {
                if self.file_drag.is_some() {
                    self.route_file_hover();
                } else if let Some(index) = self.client_target() {
                    self.event(index, Event(WINDOW_MOTION, self.local(index), time));
                }
            }
        }
    }

    pub fn wheel(&mut self, axis: u16, delta: i32) {
        if let Some(index) = self.client_target() {
            self.event(
                index,
                Event(
                    WINDOW_WHEEL,
                    self.local(index),
                    u64::from(axis) | (u64::from(delta as u32) << 32),
                ),
            );
        }
    }

    fn keyboard_captured(&self) -> bool {
        self.keyboard_capture
    }

    pub fn capture_keyboard(&mut self, capture: bool) {
        if self.keyboard_capture != capture {
            self.keyboard_capture = capture;
            self.menu_boundary();
        }
    }

    pub fn pointer_captured(&self) -> bool {
        self.buttons != 0
    }

    pub fn app_menu_open(&self) -> bool {
        self.app_menu
    }

    /// Only the active client may request outside-click dismissal.
    pub fn set_app_menu(&mut self, owner: usize, open: bool) {
        if self.active == Some(owner) && !self.keyboard_captured() && !self.switching() {
            self.app_menu = open;
        }
    }

    /// Send the normal frame Close request to the focused window.
    /// The client decides whether to close and retains ownership until then.
    pub fn close_focused(&mut self) {
        if let Some(index) = self.active {
            self.app_menu = false;
            self.control(index, Control::Close);
        }
    }

    pub fn switching(&self) -> bool {
        !self.switch_order.is_empty()
    }

    pub fn cancel_switcher(&mut self) {
        self.switch_order.clear();
        self.switch_cancelled = false;
    }

    pub fn top_levels(&self) -> impl Iterator<Item = (usize, u64, Title, u64)> {
        self.windows
            .iter()
            .enumerate()
            .filter_map(|(index, window)| {
                // Prepared serial-aware windows have no task button until
                // first publication advances the top-level revision.
                let window = window
                    .as_ref()
                    .filter(|window| window.published && window.owner.is_none())?;
                let active = self
                    .active
                    .is_some_and(|i| self.windows[i].as_ref().unwrap().root == window.root);
                let state = u64::from(window.minimized)
                    | (u64::from(active) << 1)
                    | if window.normal_bounds.is_some() {
                        crate::shell_protocol::MAXIMIZED
                    } else {
                        0
                    };
                Some((index, window.id, window.chrome.title, state))
            })
    }

    fn task_index(&self, id: u64) -> crate::desktop::Result<usize> {
        self.windows
            .iter()
            .position(|window| {
                window.as_ref().is_some_and(|window| {
                    window.published && window.owner.is_none() && window.id == id
                })
            })
            .ok_or(-2)
    }

    /// Resolve, validate against the registration and enqueue in one scene
    /// transaction. A full queue reports busy without disturbing ordered input.
    pub fn invoke_action(
        &mut self,
        id: u64,
        action: u64,
        revision: u64,
        permits: impl FnOnce(usize) -> bool,
    ) -> crate::desktop::Result<()> {
        let index = self.task_index(id)?;
        if !permits(index) {
            return Err(-2);
        }
        let event = Event(crate::desktop::WINDOW_INVOKE_ACTION, action, revision);
        let mailbox = &mut self.windows[index].as_mut().unwrap().mailbox;
        if !mailbox.push(event) {
            return Err(-16);
        }
        Ok(())
    }

    pub fn shell_action(&mut self, id: u64, action: u64) -> crate::desktop::Result<()> {
        use crate::shell_protocol as wire;
        let index = self.task_index(id)?;
        match action {
            wire::ACTIVATE => self.activate(index),
            wire::MINIMIZE => self.minimize(index),
            wire::RESTORE if self.windows[index].as_ref().unwrap().minimized => {
                self.activate(index)
            }
            wire::RESTORE => {}
            wire::MAXIMIZE => {
                self.activate(index);
                if self.windows[index]
                    .as_ref()
                    .unwrap()
                    .normal_bounds
                    .is_none()
                {
                    self.control(index, Control::MaximizeRestore);
                }
            }
            wire::UNMAXIMIZE => {
                let window = self.windows[index].as_ref().unwrap();
                if !window.minimized && window.normal_bounds.is_some() {
                    self.activate(index);
                    self.control(index, Control::MaximizeRestore);
                }
            }
            wire::ACTIVATE_AND_CLOSE => {
                self.activate(index);
                self.control(index, Control::Close);
            }
            wire::CLOSE => self.control(index, Control::Close),
            _ => return Err(-22),
        }
        Ok(())
    }

    fn menu_boundary(&mut self) {
        self.cancel_held_input();
        let deliver = !self.keyboard_captured();
        if let Some(index) = self.active {
            let window = self.windows[index].as_mut().unwrap();
            let locks = if window.lock_events && deliver {
                self.locks
            } else {
                0
            };
            window.mailbox.focus_boundary(deliver, locks);
        }
    }

    pub(super) const fn double_click_ms(&self) -> u64 {
        self.preferences.double_click_ns() / MILLIS
    }

    fn client_button(&mut self, index: usize, code: u16, down: bool) {
        let timing = if self.windows[index]
            .as_ref()
            .is_some_and(|window| window.click_timing)
        {
            self.double_click_ms() << 33
        } else {
            0
        };
        self.event(
            index,
            Event(
                WINDOW_BUTTON,
                self.local(index),
                u64::from(code) | (u64::from(down) << 32) | timing,
            ),
        );
    }

    pub fn button(&mut self, code: u16, down: bool, time_ns: u64) {
        if !self.switch_order.is_empty() {
            return;
        }
        if down {
            self.cancel_super_tap();
        }
        let bit = 1 << (code - BTN_LEFT);
        let first = self.buttons == 0;
        if down {
            self.buttons |= bit;
        } else {
            if self.buttons & bit == 0 {
                return;
            }
            self.buttons &= !bit;
        }
        let left = code == BTN_LEFT;
        if down && !left {
            self.title_click = None;
        }
        if let Some(Grab::Client(index)) = self.grab {
            if left && !down {
                self.release_file_drag(time_ns);
            } else if down {
                self.cancel_file_drag();
            }
            self.client_button(index, code, down);
            if self.buttons == 0 {
                self.grab = None;
            }
            return;
        }
        if matches!(self.grab, Some(Grab::DismissMenu)) {
            if self.buttons == 0 {
                self.grab = None;
            }
            return;
        }
        if down
            && first
            && self.app_menu
            && let Some(active) = self.active
            && (self.hit() != Some(active)
                || !self.windows[active]
                    .as_ref()
                    .unwrap()
                    .chrome
                    .bounds
                    .content()
                    .contains(self.pointer))
        {
            self.app_menu = false;
            self.title_click = None;
            self.grab = Some(Grab::DismissMenu);
            self.event(active, Event(WINDOW_MENU_DISMISS, 0, 0));
            return;
        }
        if !down && left {
            match self.grab.take() {
                Some(Grab::Title {
                    index,
                    dragged: false,
                    ..
                }) => {
                    self.finish_title_click(index, time_ns);
                }
                Some(Grab::Control(index, control))
                    if control
                        .bounds(self.windows[index].as_ref().unwrap().chrome.bounds)
                        .contains(self.pointer) =>
                {
                    self.control(index, control);
                }
                _ => {}
            }
        }
        if !down || !first {
            return;
        }
        self.cancel_file_drag();
        if let Some(index) = self.hit() {
            self.focus(Some(index));
            if self.active != Some(index) {
                // A click on a blocked family member raises its modal window
                // without forwarding any part of the gesture.
                return;
            }
            let window = self.windows[index].as_ref().unwrap();
            let r = window.chrome.bounds;
            let p = self.pointer;
            let edges = Edges::at(r, p);
            if r.content().contains(p) {
                self.grab = Some(Grab::Client(index));
                if left && window.file_drag && !self.app_menu {
                    self.file_serial = self.file_serial.wrapping_add(1).max(1);
                    self.file_press = Some((self.file_serial, p));
                    self.event(
                        index,
                        Event(WINDOW_FILE_PRESS, self.local(index), self.file_serial),
                    );
                } else {
                    self.client_button(index, code, true);
                }
            } else if left {
                self.grab = if let Some(control) = window
                    .chrome
                    .controls()
                    .iter()
                    .copied()
                    .find(|control| control.bounds(r).contains(p))
                {
                    Some(Grab::Control(index, control))
                } else if edges.any() {
                    (window.chrome.controls.len() == Control::ALL.len()
                        && window.normal_bounds.is_none())
                    .then_some(Grab::Resize(index, p, r, edges))
                } else {
                    Some(Grab::Title {
                        index,
                        start: p,
                        bounds: r,
                        dragged: false,
                    })
                };
            }
        }
        if !matches!(self.grab, Some(Grab::Title { .. })) {
            self.title_click = None;
        }
    }

    fn finish_title_click(&mut self, index: usize, time_ns: u64) {
        let previous = self.title_click.take();
        let chrome = self.windows[index].as_ref().unwrap().chrome;
        if chrome.controls.len() != Control::ALL.len() {
            return;
        }
        let bounds = chrome.bounds;
        let title = Rect::new(
            bounds.x + BORDER,
            bounds.y + BORDER,
            bounds.w - 2 * BORDER,
            TITLE_BAR,
        );
        if !title.contains(self.pointer)
            || Control::ALL
                .into_iter()
                .any(|control| control.bounds(bounds).contains(self.pointer))
        {
            return;
        }
        if previous.is_some_and(|(owner, point, when)| {
            owner == index
                && self.pointer.near(point)
                && time_ns
                    .checked_sub(when)
                    .is_some_and(|elapsed| elapsed <= self.preferences.double_click_ns())
        }) {
            self.control(index, Control::MaximizeRestore);
        } else {
            self.title_click = Some((index, self.pointer, time_ns));
        }
    }

    pub fn cancel_super_tap(&mut self) {
        self.super_tap = None;
    }

    pub fn locks(&self) -> u64 {
        self.locks
    }

    pub fn reset_locks(&mut self) {
        self.locks = 0;
    }

    /// Aggregate transitions have already been de-duplicated by the seat.
    /// Opted-in clients receive a state record in the ordered window stream.
    pub fn lock_key(&mut self, code: u16, down: bool) -> bool {
        let mask = match code {
            58 => gultall_syscall::LED_CAPS,
            69 => gultall_syscall::LED_NUM,
            _ => return false,
        };
        if down {
            self.locks ^= mask;
        }
        if let Some(index) = self.active
            && self.windows[index].as_ref().unwrap().lock_events
        {
            if down && !self.keyboard_captured() && !self.switching() {
                self.event(index, Event(WINDOW_LOCK_STATE, self.locks, 0));
            }
            return true;
        }
        false
    }

    /// A fresh, unchorded Super press can toggle Menu on release. The seat
    /// supplies aggregate held input and filters typematic and duplicates.
    pub fn super_tap(&mut self, code: u16, value: i32, another_held: bool) -> bool {
        match value {
            1 => {
                self.super_tap = (matches!(code, 125 | 126) && !another_held).then_some(code);
                false
            }
            0 if self.super_tap == Some(code) => {
                self.super_tap = None;
                true
            }
            _ => false,
        }
    }

    /// Route a physical transition and arm the most recent repeatable key
    /// that was pressed in the active window. Navigation and editing keys can
    /// repeat, while key chords and submission keys remain single transitions.
    pub fn key_transition(&mut self, code: u16, value: i32, now: u64, shortcut: bool) -> bool {
        let arm = self.preferences.0[0] != 0
            && value == 1
            && !shortcut
            && !self.keyboard_captured()
            && self.active.is_some_and(|index| {
                code != 15 || self.windows[index].as_ref().unwrap().repeat_tab
            })
            && (matches!(code, 2..=27 | 30..=41 | 43..=53 | 55 | 57 | 74 | 78 | 98 | 102..=109 | 111)
                || (self.locks & gultall_syscall::LED_NUM != 0 && (71..=83).contains(&code)));
        if shortcut || (value == 0 && self.repeat.is_some_and(|(key, _)| key == code)) {
            self.repeat = None;
        }
        if arm {
            self.repeat = Some((code, now.saturating_add(self.preferences.0[1] * MILLIS)));
        }
        self.key(code, value);
        arm && self.repeat.is_some()
    }

    /// Deliver at most one repeat per timer wake. Focus, menu and recovery
    /// boundaries clear the candidate under the same scene lock as delivery.
    pub fn repeat_at(&mut self, now: u64) -> (Option<u64>, bool) {
        let Some((key, deadline)) = self.repeat else {
            return (None, false);
        };
        if now < deadline {
            return (Some(deadline), false);
        }
        self.repeat = Some((key, now.saturating_add(self.preferences.0[2] * MILLIS)));
        self.key(key, 2);
        (self.repeat.map(|(_, deadline)| deadline), true)
    }

    fn key(&mut self, code: u16, value: i32) {
        if self.keyboard_captured() {
            return;
        }
        let Some(index) = self.active else { return };
        let Some(byte) = self.keys.get_mut(usize::from(code / 8)) else {
            return;
        };
        let bit = 1 << (code % 8);
        if value != 1 && *byte & bit == 0 {
            return;
        }
        if value == 0 {
            *byte &= !bit;
        } else {
            *byte |= bit;
        }
        if code == 1 && value == 1 && self.file_press.is_some() {
            self.cancel_file_drag();
        }
        if self.file_drag.is_some() && matches!(code, 29 | 97 | 42 | 54) {
            self.route_file_hover();
        }
        self.event(index, Event(WINDOW_KEY, u64::from(code), value as u64));
    }

    pub fn extent(&self, index: usize) -> Option<(i32, i32)> {
        let content = self.windows[index].as_ref()?.chrome.bounds.content();
        Some((content.w, content.h))
    }

    /// Current size authorization. Callers hold the scene lock through publication.
    pub fn configure(&self, index: usize) -> Option<Configure> {
        self.windows[index].as_ref()?.configure()
    }

    pub fn event_for(&self, index: usize) -> Option<(u64, Event)> {
        self.windows[index].as_ref()?.mailbox.next()
    }

    pub fn sent(&mut self, index: usize, sequence: u64, event: Event) {
        if let Some(window) = &mut self.windows[index] {
            window.mailbox.sent(sequence, event);
            if event.0 == WINDOW_FILE_DESTINATION
                && window
                    .file_destination
                    .as_ref()
                    .is_some_and(|(id, _)| *id == event.1)
            {
                window.file_destination = None;
            }
        }
    }

    pub fn snapshot_into(&self, snapshot: &mut Snapshot) {
        snapshot.order.clear();
        snapshot.views.clear();
        for &index in &self.order[..self.count] {
            snapshot.order.push(index);
        }
        for (index, window) in self.windows.iter().enumerate() {
            snapshot
                .views
                .push(window.as_ref().map(|window| WindowView {
                    chrome: window.chrome,
                    maximized: window.normal_bounds.is_some(),
                    minimized: !self.visible(index),
                }));
        }
        snapshot.active = self.active;
        snapshot.switch_order.clear();
        for &index in self.switch_order.iter() {
            snapshot.switch_order.push(index);
        }
        snapshot.switch_selected = self.switch_selected;
    }

    #[cfg(test)]
    fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::new();
        snapshot.reserve(self.windows.len()).unwrap();
        self.snapshot_into(&mut snapshot);
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_slots(count: usize) -> Windows {
        let mut windows = Windows::new();
        windows.reserve(count).unwrap();
        for _ in 0..count {
            windows.add_slot();
        }
        windows
    }

    #[test]
    fn owned_modal_is_clamped_and_blocks_parent_without_blocking_other_windows() {
        let mut w = with_slots(3);
        let title = Title::new(b"Test").unwrap();
        w.display(800, 600, Point { x: 0, y: 0 });
        w.create(1, title, 248, 148);
        w.create(0, title, 608, 420);
        w.geometry(0, Rect::new(640, 420, 618, 454));
        let owner = w.window_key(0).unwrap();
        w.create_with_options(2, title, 470, 216, 0, Some(owner));

        let bounds = w.windows[2].as_ref().unwrap().chrome.bounds;
        assert_eq!(bounds.right(), 800);
        assert_eq!(bounds.bottom(), 570);
        assert_eq!(w.order[..w.count], [1, 0, 2]);
        assert_eq!(w.active, Some(2));
        assert_eq!(
            w.top_levels()
                .map(|(i, _, _, state)| (i, state))
                .collect::<std::vec::Vec<_>>(),
            [(0, 2), (1, 0)]
        );

        w.geometry(0, Rect::new(32, 36, 618, 454));
        w.motion(Point { x: 60, y: 140 });
        w.button(BTN_LEFT, true, 0);
        w.button(BTN_LEFT, false, 1);
        assert_eq!(w.active, Some(2));
        assert_eq!(w.grab.and_then(Grab::owner), None);
        assert!(
            w.windows[0]
                .as_ref()
                .unwrap()
                .mailbox
                .ring
                .iter()
                .all(|event| event.0 != WINDOW_BUTTON)
        );

        w.activate(1);
        assert_eq!(w.active, Some(1));
        w.activate(0);
        assert_eq!(w.active, Some(2));
        w.minimize(2);
        assert_eq!(w.active, Some(1));
        assert!(!w.visible(0) && !w.visible(2));
        w.activate(0);
        assert!(w.visible(0) && w.visible(2));
        assert_eq!(w.active, Some(2));
        w.remove(2);
        assert_eq!(w.active, Some(0));
    }

    #[test]
    fn owner_removal_hides_descendants_and_recycled_slot_cannot_reparent() {
        let mut w = with_slots(4);
        let title = Title::new(b"Test").unwrap();
        w.display(800, 600, Point { x: 0, y: 0 });
        w.create(3, title, 248, 148);
        w.create(0, title, 248, 148);
        let owner = w.window_key(0).unwrap();
        w.create_with_options(1, title, 248, 148, 0, Some(owner));
        let child = w.window_key(1).unwrap();
        w.create_with_options(2, title, 248, 148, 0, Some(child));
        assert_eq!(w.active, Some(2));

        w.remove(0);
        assert_eq!(w.active, Some(3));
        assert!(!w.live(owner) && !w.live(child) && !w.visible(2));
        w.create(0, title, 248, 148);
        assert!(w.live(w.window_key(0).unwrap()));
        assert!(!w.live(child) && !w.visible(2));
        w.remove(1);
        w.remove(2);
        assert_eq!(w.active, Some(0));
        assert_eq!(w.order[..w.count], [3, 0]);
    }

    #[test]
    fn background_family_maps_owned_windows_without_taking_focus() {
        let mut w = with_slots(3);
        let title = Title::new(b"Test").unwrap();
        w.display(800, 600, Point { x: 0, y: 0 });
        w.create(0, title, 248, 148);
        w.create(1, title, 248, 148);
        let owner = w.window_key(0).unwrap();
        w.create_with_options(2, title, 248, 148, 0, Some(owner));
        assert_eq!(w.active, Some(1));
        assert_eq!(w.order[..w.count], [0, 2, 1]);
        w.activate(0);
        assert_eq!(w.active, Some(2));
        assert_eq!(w.order[..w.count], [1, 0, 2]);
        w.activate(1);
        w.remove(2);
        assert_eq!(w.active, Some(1));
    }

    fn desktop() -> Windows {
        let mut w = with_slots(2);
        w.display(800, 600, Point { x: 400, y: 300 });
        let title = Title::new(b"Demo").unwrap();
        w.create(0, title, 248, 148);
        w.create(1, title, 248, 148);
        w
    }

    fn three_windows() -> Windows {
        let mut w = with_slots(4);
        w.display(800, 600, Point { x: 400, y: 300 });
        for index in 0..3 {
            w.create(index, Title::new(b"Demo").unwrap(), 248, 148);
        }
        w
    }

    #[test]
    fn quick_switches_toggle_between_the_two_most_recent_windows() {
        let mut w = three_windows();
        w.focus(Some(0));
        assert_eq!(&*w.recent, &[0, 2, 1]);
        for (previous, next) in [(0, 2), (2, 0), (0, 2)] {
            assert!(w.switch_key(15, true, true, false, false));
            assert_eq!(w.active, Some(previous));
            assert_eq!(w.switch_order[w.switch_selected], next);
            assert!(w.switch_key(56, false, false, false, false));
            assert_eq!(w.active, Some(next));
            assert!(w.switch_order.is_empty());
        }
    }

    #[test]
    fn switcher_wraps_without_restoring_until_alt_release_and_escape_cancels() {
        let mut w = three_windows();
        w.minimize(1);
        assert!(w.switch_key(15, true, true, false, false));
        assert_eq!(&*w.switch_order, &[2, 1, 0]);
        assert_eq!(w.switch_selected, 1);
        w.switch_key(15, true, true, false, false);
        assert_eq!(w.switch_selected, 2);
        w.switch_key(15, true, true, false, false);
        assert_eq!(w.switch_selected, 0);
        w.switch_key(15, true, true, true, false);
        assert_eq!(w.switch_selected, 2);
        w.switch_key(15, true, true, true, false);
        assert_eq!(w.switch_selected, 1);
        assert_eq!(w.active, Some(2));
        assert!(w.windows[1].as_ref().unwrap().minimized);
        w.switch_key(1, true, true, false, false);
        assert!(w.switch_order.is_empty());
        assert!(w.switch_key(15, true, true, false, false));
        w.switch_key(56, false, false, false, false);
        assert_eq!(w.active, Some(2));
        assert!(w.windows[1].as_ref().unwrap().minimized);
        w.switch_key(15, true, true, false, false);
        w.switch_key(56, false, true, false, false); // Right Alt is still held.
        assert_eq!(w.active, Some(2));
        w.switch_key(100, false, false, false, false);
        assert_eq!(w.active, Some(1));
        assert!(!w.windows[1].as_ref().unwrap().minimized);
    }

    #[test]
    fn switcher_excludes_new_and_reused_slots_and_resets_on_seat_loss() {
        let mut w = three_windows();
        w.capture_keyboard(true);
        assert!(w.switch_key(15, true, true, false, false));
        w.create(3, Title::new(b"New").unwrap(), 248, 148);
        assert_eq!(w.active, Some(2));
        w.remove(1);
        w.create(1, Title::new(b"Replacement").unwrap(), 248, 148);
        assert_eq!(&*w.switch_order, &[2, 0]);
        assert_eq!(w.switch_order[w.switch_selected], 0);
        w.motion(Point { x: 45, y: 58 });
        w.button(BTN_LEFT, true, 1);
        assert_eq!(w.active, Some(2));
        w.input_reset();
        assert!(w.switch_order.is_empty());
        assert!(!w.switch_key(56, false, false, false, false));
        assert_eq!(w.active, Some(2));
    }

    #[test]
    fn switcher_restores_the_most_recent_when_every_window_is_minimized() {
        let mut w = three_windows();
        for index in [2, 1, 0] {
            w.minimize(index);
        }
        assert_eq!(w.active, None);
        w.switch_key(15, true, true, false, false);
        assert_eq!(w.switch_order[w.switch_selected], 0);
        w.switch_key(56, false, false, false, false);
        assert_eq!(w.active, Some(0));
        assert!(w.windows[1].as_ref().unwrap().minimized);
        assert!(w.windows[2].as_ref().unwrap().minimized);
    }

    fn take(w: &mut Windows, i: usize) -> Event {
        let (sequence, event) = w.event_for(i).unwrap();
        w.sent(i, sequence, event);
        event
    }

    fn drained(w: &mut Windows, i: usize) -> Vec<Event> {
        let mut events = Vec::new();
        while w.event_for(i).is_some() {
            events.push(take(w, i));
        }
        events
    }

    fn click(w: &mut Windows, x: i32, y: i32) {
        click_at(w, x, y, 0);
    }

    fn click_at(w: &mut Windows, x: i32, y: i32, time_ns: u64) {
        w.motion(Point { x, y });
        w.button(BTN_LEFT, true, time_ns);
        w.button(BTN_LEFT, false, time_ns);
    }

    fn file_windows() -> (Windows, Point, Point) {
        let mut w = with_slots(3);
        w.display(900, 600, Point { x: 0, y: 0 });
        let title = Title::new(b"File Manager").unwrap();
        for index in 0..3 {
            w.create_with_options(index, title, 248, 148, CONNECTION_FILE_DRAG, None);
            w.geometry(index, Rect::new(20 + index as i32 * 290, 30, 254, 180));
            drained(&mut w, index);
        }
        (w, Point { x: 100, y: 100 }, Point { x: 400, y: 100 })
    }

    #[test]
    fn file_drop_requires_a_physical_release_and_exact_target() {
        let (mut w, start, target) = file_windows();
        w.motion(start);
        w.button(BTN_LEFT, true, 1);
        let serial = drained(&mut w, 0)
            .into_iter()
            .find(|event| event.0 == WINDOW_FILE_PRESS)
            .unwrap()
            .2;
        w.motion(target);
        assert_eq!(w.file_drag_begin(0, serial + 1, 7), Err(-116));
        assert_eq!(w.file_drag_begin(0, serial, 7), Ok(()));
        assert!(
            drained(&mut w, 1)
                .iter()
                .any(|event| event.0 == WINDOW_FILE_HOVER && event.2 == 7)
        );
        w.key(29, 1);
        assert!(
            drained(&mut w, 1)
                .iter()
                .any(|event| event.0 == WINDOW_FILE_HOVER_COPY)
        );
        assert_eq!(
            w.file_destination(1, serial, 0, Buffer::new(), 2),
            Err(-116)
        );
        w.button(BTN_LEFT, false, 3);
        assert!(
            drained(&mut w, 1)
                .iter()
                .any(|event| event.0 == WINDOW_FILE_RELEASE && event.2 == serial)
        );
        assert_eq!(
            w.file_destination(2, serial, 0, Buffer::new(), 4),
            Err(-116)
        );
        assert_eq!(w.file_destination(1, serial, 0, Buffer::new(), 4), Ok(()));
        assert!(drained(&mut w, 0).contains(&Event(WINDOW_FILE_DESTINATION, serial, 2)));
        assert_eq!(
            w.file_destination(1, serial, 0, Buffer::new(), 5),
            Err(-116)
        );
    }

    #[test]
    fn escape_and_target_removal_cancel_file_drop() {
        for removed in [false, true] {
            let (mut w, start, target) = file_windows();
            w.motion(start);
            w.button(BTN_LEFT, true, 1);
            let serial = drained(&mut w, 0)
                .into_iter()
                .find(|event| event.0 == WINDOW_FILE_PRESS)
                .unwrap()
                .2;
            w.motion(target);
            assert_eq!(w.file_drag_begin(0, serial, 7), Ok(()));
            if removed {
                w.remove(1);
            } else {
                w.key(1, 1);
                assert!(drained(&mut w, 1).contains(&Event(WINDOW_FILE_LEAVE, 0, 0)));
            }
            w.button(BTN_LEFT, false, 2);
            assert!(drained(&mut w, 0).contains(&Event(WINDOW_FILE_END, 0, 0)));
            assert_eq!(
                w.file_destination(1, serial, 0, Buffer::new(), 3),
                Err(-116)
            );
        }
    }

    #[test]
    fn outside_app_menu_click_dismisses_without_activating_the_hit_window() {
        let mut windows = desktop();
        drained(&mut windows, 0);
        drained(&mut windows, 1);
        windows.set_app_menu(0, true);
        assert!(
            !windows.app_menu_open(),
            "inactive windows cannot claim dismissal"
        );
        windows.set_app_menu(1, true);
        click(&mut windows, 50, 85);
        assert_eq!(windows.active, Some(1));
        assert_eq!(drained(&mut windows, 1), [Event(WINDOW_MENU_DISMISS, 0, 0)]);
        assert!(drained(&mut windows, 0).is_empty());
        click(&mut windows, 50, 85);
        assert_eq!(windows.active, Some(0));
    }

    #[test]
    fn opted_in_windows_receive_locks_in_order_and_legacy_resets_stay_compatible() {
        use gultall_syscall::{LED_CAPS, LED_NUM};

        let mut windows = with_slots(3);
        windows.display(800, 600, Point { x: 300, y: 300 });
        let title = Title::new(b"test").unwrap();
        windows.create_with_options(0, title, 248, 148, CONNECTION_LOCK_STATE, None);
        assert_eq!(drained(&mut windows, 0), [Event(WINDOW_RESET, 1, 0)]);
        assert!(windows.lock_key(58, true));
        assert!(windows.lock_key(58, false));
        windows.key(30, 1);
        assert_eq!(
            drained(&mut windows, 0),
            [
                Event(WINDOW_LOCK_STATE, LED_CAPS, 0),
                Event(WINDOW_KEY, 30, 1)
            ]
        );
        windows.create(1, title, 248, 148);
        assert_eq!(drained(&mut windows, 1), [Event(WINDOW_RESET, 1, 0)]);
        assert!(!windows.lock_key(69, true));
        windows.focus(Some(0));
        assert_eq!(
            drained(&mut windows, 0),
            [
                Event(WINDOW_RESET, 0, 0),
                Event(WINDOW_RESET, 1, LED_CAPS | LED_NUM)
            ]
        );
        windows.input_reset();
        assert_eq!(
            drained(&mut windows, 0),
            [Event(WINDOW_RESET, 1, LED_CAPS | LED_NUM)]
        );
        windows.reset_locks();
        windows.input_reset();
        assert_eq!(drained(&mut windows, 0), [Event(WINDOW_RESET, 1, 0)]);
    }

    #[test]
    fn title_double_click_toggles_without_moving_the_saved_rectangle() {
        let mut w = desktop();
        let normal = w.windows[1].as_ref().unwrap().chrome.bounds;
        click_at(&mut w, 115, 105, 100);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, normal);

        w.motion(Point { x: 116, y: 105 });
        w.button(BTN_LEFT, true, 200);
        w.motion(Point { x: 117, y: 106 });
        w.button(BTN_LEFT, false, 300);
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds,
            w.maximized_bounds()
        );
        assert_eq!(w.windows[1].as_ref().unwrap().normal_bounds, Some(normal));

        click_at(&mut w, 117, 15, 400);
        assert!(w.windows[1].as_ref().unwrap().normal_bounds.is_some());
        click_at(&mut w, 117, 15, 500);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, normal);
        assert!(w.windows[1].as_ref().unwrap().normal_bounds.is_none());
    }

    #[test]
    fn bottom_right_grip_latches_axes_and_keeps_origin() {
        for (from_right, from_bottom, horizontal, vertical) in [
            (2, 10, true, true),
            (10, 2, true, true),
            (2, 2, true, true),
            (2, 50, true, false),
            (50, 2, false, true),
        ] {
            let mut w = desktop();
            let initial = w.windows[1].as_ref().unwrap().chrome.bounds;
            let x = initial.right() - from_right;
            let y = initial.bottom() - from_bottom;
            w.motion(Point { x, y });
            w.button(BTN_LEFT, true, 0);
            for (dx, dy) in [(64, 51), (-12, -9), (-200, -140)] {
                w.motion(Point {
                    x: x + dx,
                    y: y + dy,
                });
                let actual = w.windows[1].as_ref().unwrap().chrome.bounds;
                assert_eq!((actual.x, actual.y), (initial.x, initial.y));
                assert_eq!(
                    actual.w,
                    if horizontal {
                        (initial.w + dx).max(MIN_WIDTH)
                    } else {
                        initial.w
                    }
                );
                assert_eq!(
                    actual.h,
                    if vertical {
                        (initial.h + dy).max(MIN_HEIGHT)
                    } else {
                        initial.h
                    }
                );
            }
            w.button(BTN_LEFT, false, 1);
        }
    }

    #[test]
    fn title_clicks_require_proximity_and_are_canceled_by_drag_or_seat_reset() {
        let mut w = desktop();
        let normal = w.windows[1].as_ref().unwrap().chrome.bounds;
        click_at(&mut w, 115, 105, 0);
        click_at(&mut w, 115, 105, DOUBLE_CLICK_NS + 1);
        click_at(&mut w, 128, 105, DOUBLE_CLICK_NS + 2);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, normal);

        w.button(BTN_LEFT, true, DOUBLE_CLICK_NS + 3);
        w.motion(Point { x: 158, y: 125 });
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds.x,
            normal.x + 30
        );
        w.motion(Point { x: 128, y: 105 });
        w.button(BTN_LEFT, false, DOUBLE_CLICK_NS + 4);
        click_at(&mut w, 128, 105, DOUBLE_CLICK_NS + 5);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, normal);

        w.input_reset();
        click_at(&mut w, 128, 105, DOUBLE_CLICK_NS + 6);
        assert!(w.windows[1].as_ref().unwrap().normal_bounds.is_none());
    }

    #[test]
    fn title_double_click_uses_the_configured_boundary() {
        let mut w = desktop();
        let normal = w.windows[1].as_ref().unwrap().chrome.bounds;
        let mut options = Preferences::DEFAULT;
        options.0[6] = 225;
        w.set_input_preferences(options);
        let interval = options.double_click_ns();
        click_at(&mut w, 115, 105, 0);
        click_at(&mut w, 115, 105, interval + 1);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, normal);
        click_at(&mut w, 115, 105, 2 * interval + 1);
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds,
            w.maximized_bounds()
        );
    }

    #[test]
    fn client_button_interval_is_opt_in_and_uses_the_session_value() {
        let mut w = desktop();
        drained(&mut w, 0);
        drained(&mut w, 1);
        w.windows[1].as_mut().unwrap().click_timing = true;
        let mut options = Preferences::DEFAULT;
        options.0[6] = 250;
        w.set_input_preferences(options);
        w.client_button(0, BTN_LEFT, true);
        w.client_button(1, BTN_LEFT, true);
        assert_eq!(take(&mut w, 0).2, u64::from(BTN_LEFT) | (1 << 32));
        assert_eq!(
            take(&mut w, 1).2,
            u64::from(BTN_LEFT) | (1 << 32) | (250 << 33)
        );
    }

    fn control_click(w: &mut Windows, index: usize, control: Control) {
        let r = control.bounds(w.windows[index].as_ref().unwrap().chrome.bounds);
        click(w, r.x + r.w / 2, r.y + r.h / 2);
    }

    #[test]
    fn title_controls_fit_the_smallest_window_and_remain_reachable_offscreen() {
        let windows = desktop();
        for width in [MIN_WIDTH, 520] {
            let frame = windows.fit(Rect::new(-600, 24, width, 160));
            let [minimize, maximize, close] = Control::ALL.map(|control| control.bounds(frame));
            assert!(minimize.x >= 16);
            assert!(minimize.x >= frame.x + BORDER + 32);
            assert!(minimize.right() < maximize.x && maximize.right() < close.x);
            assert!(close.right() <= frame.right() - BORDER);
            assert!(minimize.w >= 18);
        }
    }

    #[test]
    fn maximize_minimize_and_restore_keep_both_geometries() {
        let mut w = desktop();
        let normal = Rect::new(-62, 121, 314, 204);
        w.geometry(1, normal);
        drained(&mut w, 1);
        control_click(&mut w, 1, Control::MaximizeRestore);
        let max = Rect::new(0, 0, 800, 570);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, max);
        assert_eq!(take(&mut w, 1), Event(WINDOW_CONFIGURE, 790, 536));

        // Neither a title drag nor a border drag changes maximized geometry.
        for (x, y) in [(120, 12), (1, 80)] {
            w.motion(Point { x, y });
            w.button(BTN_LEFT, true, 0);
            w.motion(Point {
                x: x + 30,
                y: y + 20,
            });
            w.button(BTN_LEFT, false, 0);
            assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, max);
        }
        control_click(&mut w, 1, Control::Minimize);
        let snapshot = w.snapshot();
        assert_eq!(snapshot.active, Some(0));
        assert!(snapshot.visible().all(|entry| entry.0 == 0));
        let (_, id, _, state) = w.top_levels().nth(1).unwrap();
        assert_eq!(state, 1 | crate::shell_protocol::MAXIMIZED);
        w.shell_action(id, crate::shell_protocol::RESTORE).unwrap();
        assert_eq!(w.active, Some(1));
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, max);
        control_click(&mut w, 1, Control::MaximizeRestore);
        assert_eq!(w.windows[1].as_ref().unwrap().chrome.bounds, normal);
        assert_eq!(take(&mut w, 1), Event(WINDOW_CONFIGURE, 304, 170));
    }

    #[test]
    fn prepared_window_cannot_shift_task_ordinals_before_publication() {
        use crate::shell_protocol as wire;
        let mut windows = desktop();
        windows.remove(0);
        let prior = windows.top_levels().next().unwrap().1;
        let revision = windows.revision;
        windows
            .create_configured(
                0,
                Title::new(b"Loading").unwrap(),
                Configure::extent(430, 120),
                CONNECTION_SERIAL,
                None,
            )
            .unwrap();
        let next = windows.windows[0].as_ref().unwrap().id;
        assert_eq!(windows.revision, revision);
        assert_eq!(windows.top_levels().next().unwrap().1, prior);
        assert_eq!(windows.shell_action(next, wire::MAXIMIZE), Err(-2));
        windows.publish(0);
        assert_ne!(windows.revision, revision);
        assert_eq!(windows.top_levels().next().unwrap().1, next);
    }

    #[test]
    fn shell_maximize_and_restore_are_idempotent_and_publish_state() {
        use crate::shell_protocol as wire;
        let mut windows = desktop();
        let id = windows.top_levels().next().unwrap().1;
        let normal = windows.windows[0].as_ref().unwrap().chrome.bounds;
        let initial = windows.revision;
        for _ in 0..2 {
            windows.shell_action(id, wire::MAXIMIZE).unwrap();
            assert_eq!(windows.top_levels().next().unwrap().3, wire::MAXIMIZED | 2);
            assert_eq!(
                windows.windows[0].as_ref().unwrap().chrome.bounds,
                windows.maximized_bounds()
            );
        }
        assert!(windows.revision > initial);
        windows.shell_action(id, wire::MINIMIZE).unwrap();
        windows.shell_action(id, wire::UNMAXIMIZE).unwrap();
        assert_eq!(windows.top_levels().next().unwrap().3, wire::MAXIMIZED | 1);
        windows.shell_action(id, wire::MAXIMIZE).unwrap();
        let before = windows.revision;
        for _ in 0..2 {
            windows.shell_action(id, wire::UNMAXIMIZE).unwrap();
            assert_eq!(windows.windows[0].as_ref().unwrap().chrome.bounds, normal);
        }
        assert!(windows.revision > before);
    }

    #[test]
    fn menu_close_activates_before_request_while_middle_click_preserves_focus() {
        use crate::shell_protocol as wire;
        for minimized in [false, true] {
            let mut windows = desktop();
            let id = windows.top_levels().next().unwrap().1;
            if minimized {
                windows.shell_action(id, wire::MINIMIZE).unwrap();
            }
            drained(&mut windows, 0);
            windows.shell_action(id, wire::CLOSE).unwrap();
            assert_eq!(windows.active, Some(1));
            assert_eq!(windows.visible(0), !minimized);
            assert_eq!(drained(&mut windows, 0), [Event(WINDOW_CLOSE, 0, 0)]);

            windows.shell_action(id, wire::ACTIVATE_AND_CLOSE).unwrap();
            assert_eq!(windows.active, Some(0));
            assert_eq!(windows.top_visible(), Some(0));
            assert_eq!(
                drained(&mut windows, 0),
                [Event(WINDOW_RESET, 1, 0), Event(WINDOW_CLOSE, 0, 0)]
            );
        }
    }

    #[test]
    fn actions_target_minimized_window_without_activation_or_slot_reuse() {
        use crate::shell_protocol as wire;
        let mut w = desktop();
        let id = w.top_levels().nth(1).unwrap().1;
        w.shell_action(id, wire::MINIMIZE).unwrap();
        drained(&mut w, 1);
        assert_eq!(w.invoke_action(id, 7, 1, |_| false), Err(-2));
        assert!(w.event_for(1).is_none());
        for _ in 0..EVENTS {
            w.invoke_action(id, 7, 2, |index| index == 1).unwrap();
        }
        assert_eq!(w.invoke_action(id, 7, 2, |_| true), Err(-16));
        assert_eq!(w.active, Some(0));
        assert!(w.windows[1].as_ref().unwrap().minimized);
        w.shell_action(id, wire::CLOSE).unwrap();
        for _ in 0..EVENTS {
            assert_eq!(
                take(&mut w, 1),
                Event(crate::desktop::WINDOW_INVOKE_ACTION, 7, 2)
            );
        }
        assert_eq!(take(&mut w, 1), Event(WINDOW_CLOSE, 0, 0));
        w.remove(1);
        w.create(1, Title::new(b"Replacement").unwrap(), 248, 148);
        assert_eq!(w.invoke_action(id, 7, 2, |_| true), Err(-2));
    }

    #[test]
    fn stale_shell_window_id_cannot_target_reused_slot() {
        use crate::shell_protocol as wire;
        let mut windows = desktop();
        let (_, old, _, _) = windows.top_levels().nth(1).unwrap();
        windows.remove(1);
        windows.create(1, Title::new(b"Replacement").unwrap(), 248, 148);
        let (_, replacement, _, _) = windows.top_levels().nth(1).unwrap();
        assert_ne!(old, replacement);
        for action in [
            wire::ACTIVATE,
            wire::MINIMIZE,
            wire::RESTORE,
            wire::CLOSE,
            wire::ACTIVATE_AND_CLOSE,
            wire::MAXIMIZE,
            wire::UNMAXIMIZE,
        ] {
            assert_eq!(windows.shell_action(old, action), Err(-2));
        }
        assert_eq!(windows.active, Some(1));
        assert_eq!(windows.shell_action(replacement, wire::MINIMIZE), Ok(()));
        assert_eq!(windows.active, Some(0));
        assert_eq!(windows.shell_action(replacement, wire::RESTORE), Ok(()));
        assert_eq!(windows.active, Some(1));
    }

    #[test]
    fn only_a_fresh_unchorded_super_release_requests_the_launcher() {
        let mut windows = desktop();
        assert!(!windows.super_tap(125, 1, true));
        assert!(!windows.super_tap(125, 0, false));
        assert!(!windows.super_tap(126, 1, false));
        assert!(!windows.super_tap(126, 2, false));
        assert!(windows.super_tap(126, 0, false));
        assert!(!windows.super_tap(125, 1, false));
        windows.input_reset();
        assert!(!windows.super_tap(125, 0, false));
    }

    #[test]
    fn repeat_stays_with_the_original_press_and_focus() {
        let mut w = desktop();
        drained(&mut w, 0);
        drained(&mut w, 1);
        assert!(w.key_transition(30, 1, 0, false));
        assert_eq!(take(&mut w, 1), Event(WINDOW_KEY, 30, 1));
        assert_eq!(w.repeat_at(399_999_999), (Some(400_000_000), false));
        assert_eq!(w.repeat_at(400_000_000), (Some(435_000_000), true));
        assert_eq!(take(&mut w, 1), Event(WINDOW_KEY, 30, 2));
        assert!(!w.key_transition(30, 0, 410_000_000, false));
        assert_eq!(take(&mut w, 1), Event(WINDOW_KEY, 30, 0));
        assert_eq!(w.repeat_at(435_000_000), (None, false));

        assert!(w.key_transition(30, 1, 500_000_000, false));
        w.focus(Some(0));
        assert_eq!(w.repeat_at(900_000_000), (None, false));
        assert_eq!(drained(&mut w, 0), [Event(WINDOW_RESET, 1, 0)]);
        assert!(!w.key_transition(30, 1, 1_000_000_000, true));
        assert!(!w.key_transition(28, 1, 1_000_000_001, false));
        assert_eq!(w.repeat_at(1_500_000_000), (None, false));
    }

    #[test]
    fn live_repeat_settings_cancel_the_old_candidate_and_set_new_deadlines() {
        let mut w = desktop();
        drained(&mut w, 0);
        drained(&mut w, 1);
        assert!(w.key_transition(30, 1, 0, false));
        let mut options = Preferences::DEFAULT;
        options.0[0] = 0;
        w.set_input_preferences(options);
        assert_eq!(w.repeat_at(400_000_000), (None, false));
        assert!(!w.key_transition(48, 1, 0, false));
        options.0[..3].copy_from_slice(&[1, 225, 70]);
        w.set_input_preferences(options);
        assert!(w.key_transition(46, 1, 0, false));
        assert_eq!(w.repeat_at(224_999_999), (Some(225_000_000), false));
        assert_eq!(w.repeat_at(225_000_000), (Some(295_000_000), true));
        w.input_reset();
        assert_eq!(w.repeat_at(295_000_000), (None, false));
    }

    #[test]
    fn shorter_delay_rearms_only_the_new_key_and_release_cancels_both_deadlines() {
        let mut w = desktop();
        drained(&mut w, 1);
        let mut options = Preferences::DEFAULT;
        options.0[1] = 1500;
        w.set_input_preferences(options);
        assert!(w.key_transition(40, 1, 0, false));
        assert_eq!(w.repeat_at(0), (Some(1500 * MILLIS), false));
        assert!(!w.key_transition(40, 0, 30 * MILLIS, false));
        options.0[1] = 100;
        w.set_input_preferences(options);
        assert!(w.key_transition(30, 1, 800 * MILLIS, false));
        assert_eq!(w.repeat_at(899 * MILLIS), (Some(900 * MILLIS), false));
        assert_eq!(w.repeat_at(900 * MILLIS), (Some(935 * MILLIS), true));
        assert!(!w.key_transition(30, 0, 920 * MILLIS, false));
        assert_eq!(w.repeat_at(935 * MILLIS), (None, false));
        assert_eq!(w.repeat_at(1500 * MILLIS), (None, false));
        assert_eq!(
            drained(&mut w, 1),
            [
                Event(WINDOW_KEY, 40, 1),
                Event(WINDOW_KEY, 40, 0),
                Event(WINDOW_KEY, 30, 1),
                Event(WINDOW_KEY, 30, 2),
                Event(WINDOW_KEY, 30, 0),
            ]
        );
    }

    #[test]
    fn tab_repeats_only_in_the_opted_in_document_window() {
        let mut w = with_slots(2);
        let title = Title::new(b"Editor").unwrap();
        w.create_with_options(0, title, 248, 148, CONNECTION_REPEAT_TAB, None);
        drained(&mut w, 0);
        assert!(w.key_transition(15, 1, 0, false));
        assert_eq!(take(&mut w, 0), Event(WINDOW_KEY, 15, 1));
        assert_eq!(w.repeat_at(400_000_000), (Some(435_000_000), true));
        assert_eq!(take(&mut w, 0), Event(WINDOW_KEY, 15, 2));

        w.create_with_options(1, title, 160, 104, 0, w.window_key(0));
        w.activate(1);
        drained(&mut w, 1);
        assert_eq!(w.repeat_at(435_000_000), (None, false));
        assert!(!w.key_transition(15, 1, 500_000_000, false));
        assert_eq!(take(&mut w, 1), Event(WINDOW_KEY, 15, 1));
        assert_eq!(w.repeat_at(950_000_000), (None, false));
    }

    #[test]
    fn completed_click_survives_focus_transfer() {
        let mut w = desktop();
        drained(&mut w, 0);
        drained(&mut w, 1);
        click(&mut w, 65, 95);
        assert_eq!(take(&mut w, 0), Event(WINDOW_RESET, 1, 0));
        let (sequence, press) = w.event_for(0).unwrap();
        let local = Event::position(Point { x: 28, y: 30 });
        assert_eq!(
            press,
            Event(WINDOW_BUTTON, local, u64::from(BTN_LEFT) | (1 << 32))
        );
        w.key(30, 1);
        let amber = w.windows[1].as_ref().unwrap().chrome.bounds;
        click(&mut w, amber.right() - 1, amber.y + BORDER + 8);
        w.key(30, 2);
        w.key(30, 0);
        w.key(48, 1);

        assert_eq!(w.event_for(0), Some((sequence, press)));
        w.sent(0, sequence, press);
        assert_eq!(
            drained(&mut w, 0),
            [
                Event(WINDOW_BUTTON, local, u64::from(BTN_LEFT)),
                Event(WINDOW_KEY, 30, 1),
                Event(WINDOW_RESET, 0, 0),
            ]
        );
        assert_eq!(
            drained(&mut w, 1),
            [
                Event(WINDOW_RESET, 0, 0),
                Event(WINDOW_RESET, 1, 0),
                Event(WINDOW_KEY, 48, 1),
            ]
        );
    }

    #[test]
    fn menu_preserves_earlier_input_and_cancels_held_state() {
        let mut w = desktop();
        drained(&mut w, 1);
        w.key(16, 1);
        w.key(16, 0);
        w.key(30, 1);
        w.motion(Point { x: 115, y: 150 });
        w.button(BTN_LEFT, true, 0);
        w.capture_keyboard(true);
        w.key(48, 1);
        w.capture_keyboard(false); // Before the renderer drains the first boundary.
        w.key(48, 0);
        w.key(30, 2);
        w.key(30, 0);
        w.button(BTN_LEFT, false, 0);
        w.key(46, 1);

        let local = Event::position(Point { x: 22, y: 29 });
        assert_eq!(
            drained(&mut w, 1),
            [
                Event(WINDOW_KEY, 16, 1),
                Event(WINDOW_KEY, 16, 0),
                Event(WINDOW_KEY, 30, 1),
                Event(WINDOW_MOTION, local, 0),
                Event(WINDOW_BUTTON, local, u64::from(BTN_LEFT) | (1 << 32)),
                Event(WINDOW_RESET, 0, 0),
                Event(WINDOW_RESET, 1, 0),
                Event(WINDOW_KEY, 46, 1),
            ]
        );
    }

    #[test]
    fn close_orders_earlier_input_and_later_input() {
        let mut w = desktop();
        drained(&mut w, 1);
        w.key(30, 1);
        w.key(30, 0);
        click(&mut w, 327, 107);
        w.key(48, 1);
        click(&mut w, 327, 107); // A pending request stays at its original position.
        assert_eq!(
            drained(&mut w, 1),
            [
                Event(WINDOW_KEY, 30, 1),
                Event(WINDOW_KEY, 30, 0),
                Event(WINDOW_CLOSE, 0, 0),
                Event(WINDOW_KEY, 48, 1),
            ]
        );
    }

    #[test]
    fn focus_capture_and_exit_reset() {
        let mut w = desktop();
        assert_eq!(take(&mut w, 0), Event(WINDOW_RESET, 1, 0));
        assert_eq!(take(&mut w, 0), Event(WINDOW_RESET, 0, 0));
        assert_eq!(take(&mut w, 1), Event(WINDOW_RESET, 1, 0));
        w.motion(Point { x: 50, y: 85 });
        assert!(w.event_for(0).is_none());
        w.button(BTN_LEFT, true, 0);
        assert_eq!(w.snapshot().visible().last().unwrap().0, 0);
        assert_eq!(take(&mut w, 0), Event(WINDOW_RESET, 1, 0));
        assert_eq!(take(&mut w, 1), Event(WINDOW_RESET, 0, 0));
        assert_eq!(take(&mut w, 0).0, WINDOW_BUTTON);

        w.motion(Point { x: 10, y: 10 });
        let position = Event::position(Point { x: -27, y: -55 });
        assert_eq!(take(&mut w, 0), Event(WINDOW_MOTION, position, 0));
        w.button(BTN_LEFT, false, 0);
        assert_eq!(
            take(&mut w, 0),
            Event(WINDOW_BUTTON, position, u64::from(BTN_LEFT))
        );

        w.key(30, 1);
        assert_eq!(take(&mut w, 0), Event(WINDOW_KEY, 30, 1));
        w.remove(0);
        w.key(30, 0);
        assert_eq!(take(&mut w, 1), Event(WINDOW_RESET, 1, 0));
        assert!(w.event_for(1).is_none());
    }

    #[test]
    fn disclosure_height_is_fitted_and_serialized() {
        let mut windows = desktop();
        assert_eq!(windows.prefer_height(1, 300), Err(-22));
        windows.remove(1);
        windows.set_work_area(640, 480, Point { x: 0, y: 0 });
        windows
            .create_configured(
                1,
                Title::new(b"Dialog").unwrap(),
                Configure::extent(430, 120),
                CONNECTION_SERIAL,
                None,
            )
            .unwrap();
        assert_eq!(windows.prefer_height(1, 0), Err(-22));
        windows.prefer_height(1, u64::MAX).unwrap();
        let expanded = windows.configure(1).unwrap();
        assert_eq!(
            (expanded.width, expanded.height, expanded.serial),
            (430, (480 - 2 * BORDER - TITLE_BAR) as u32, 2)
        );
        windows.prefer_height(1, 120).unwrap();
        assert_eq!(windows.configure(1).unwrap().serial, 3);
    }

    #[test]
    fn configured_open_clamps_unsigned_preferences_and_rejects_zero_extent() {
        let mut windows = desktop();
        windows.remove(1);
        windows.set_work_area(480, 320, Point { x: 0, y: 0 });
        let title = Title::new(b"Paint").unwrap();
        for extent in [0, Configure::extent(0, 420), Configure::extent(640, 0)] {
            assert_eq!(
                windows.create_configured(1, title, extent, CONNECTION_SERIAL, None),
                Err(-22)
            );
            assert!(windows.configure(1).is_none());
        }
        for (width, height) in [(640, 420), (u32::MAX, u32::MAX)] {
            windows
                .create_configured(
                    1,
                    title,
                    Configure::extent(width, height),
                    CONNECTION_SERIAL,
                    None,
                )
                .unwrap();
            let actual = windows.configure(1).unwrap();
            assert_eq!(actual.width, (480 - 2 * BORDER) as u32);
            assert_eq!(actual.height, (320 - 2 * BORDER - TITLE_BAR) as u32);
            assert_eq!(
                crate::desktop::decode(&actual.event()),
                Some((
                    WINDOW_CONFIGURE_SERIAL,
                    actual.serial,
                    Configure::extent(actual.width, actual.height)
                ))
            );
            windows.remove(1);
        }
    }

    #[test]
    fn configure_round_trip_keeps_the_latest_serial_when_an_older_send_completes() {
        let mut w = desktop();
        w.remove(1);
        w.create_with_options(
            1,
            Title::new(b"Serial").unwrap(),
            200,
            100,
            CONNECTION_SERIAL,
            None,
        );
        drained(&mut w, 1);
        let initial = w.configure(1).unwrap();
        assert!(!w.visible(1));
        w.publish(1);
        assert!(w.visible(1));
        drained(&mut w, 1);
        let bounds = w.windows[1].as_ref().unwrap().chrome.bounds;
        w.geometry(
            1,
            Rect {
                w: bounds.w + 20,
                ..bounds
            },
        );
        w.geometry(1, bounds);
        let (sequence, old) = w.event_for(1).unwrap();
        w.geometry(
            1,
            Rect {
                h: bounds.h + 30,
                ..bounds
            },
        );
        w.geometry(1, bounds);
        w.sent(1, sequence, old);
        let latest = w.configure(1).unwrap();
        assert_eq!(
            (latest.width, latest.height),
            (initial.width, initial.height)
        );
        assert_eq!(latest.serial, initial.serial + 4);
        assert_eq!(
            take(&mut w, 1),
            Event(
                WINDOW_CONFIGURE_SERIAL,
                latest.serial,
                Configure::extent(latest.width, latest.height)
            )
        );
        assert!(w.event_for(1).is_none());
    }

    #[test]
    fn overflow_resets_input_without_losing_close_or_configure() {
        let mut w = desktop();
        drained(&mut w, 1);
        w.key(30, 1);
        let (old_seq, old_key) = w.event_for(1).unwrap();
        for _ in 1..EVENTS {
            w.key(30, 2);
        }
        click(&mut w, 327, 107);
        w.geometry(1, Rect::new(88, 92, 260, 185));
        w.key(30, 2); // A discrete event overruns the full ring.
        w.sent(1, old_seq, old_key);
        assert_eq!(take(&mut w, 1), Event(WINDOW_RESET, 1, 0));
        assert_eq!(take(&mut w, 1), Event(WINDOW_CLOSE, 0, 0));
        assert_eq!(take(&mut w, 1), Event(WINDOW_CONFIGURE, 250, 151));
        w.key(30, 0);
        assert!(w.event_for(1).is_none());
    }

    #[test]
    fn full_mailbox_recovers_to_new_focus_state() {
        let mut w = desktop();
        drained(&mut w, 0);
        drained(&mut w, 1);
        w.key(30, 1);
        for _ in 1..EVENTS {
            w.key(30, 2);
        }
        click(&mut w, 65, 51);
        w.key(30, 0);
        w.key(48, 1);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_RESET, 0, 0)]);
        assert_eq!(
            drained(&mut w, 0),
            [Event(WINDOW_RESET, 1, 0), Event(WINDOW_KEY, 48, 1)]
        );
    }

    #[test]
    fn in_flight_close_is_acknowledged_across_seat_recovery() {
        let mut w = desktop();
        drained(&mut w, 1);
        click(&mut w, 327, 107);
        let (sequence, close) = w.event_for(1).unwrap();
        assert_eq!(close, Event(WINDOW_CLOSE, 0, 0));
        w.input_reset();
        w.sent(1, sequence, close);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_RESET, 1, 0)]);
    }

    #[test]
    fn all_borders_size_the_chosen_edges() {
        for (dx, dy) in [
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (-1, 1),
            (1, -1),
            (1, 1),
        ] {
            let mut w = desktop();
            let r = w.windows[1].as_ref().unwrap().chrome.bounds;
            let x = match dx {
                -1 => r.x,
                1 => r.right() - 1,
                _ => r.x + r.w / 2,
            };
            let y = match dy {
                -1 => r.y,
                1 => r.bottom() - 1,
                _ => r.y + r.h / 2,
            };
            w.motion(Point { x, y });
            w.button(BTN_LEFT, true, 0);
            w.motion(Point {
                x: x + dx * 10,
                y: y + dy * 10,
            });
            w.button(BTN_LEFT, false, 0);
            let got = w.windows[1].as_ref().unwrap().chrome.bounds;
            assert_eq!(
                got,
                Rect::new(
                    r.x + dx.min(0) * 10,
                    r.y + dy.min(0) * 10,
                    r.w + dx.abs() * 10,
                    r.h + dy.abs() * 10
                )
            );
        }
    }

    #[test]
    fn reconcile_preserves_surviving_title_drag_keys_and_repeat_when_secondary_button_drops() {
        let mut w = desktop();
        drained(&mut w, 1);
        let start_bounds = w.windows[1].as_ref().unwrap().chrome.bounds;

        // Hold a repeatable key on a surviving keyboard.
        let mut keys = [0u8; KEYS];
        keys[30 / 8] = 1 << (30 % 8);
        assert!(w.key_transition(30, 1, 0, false));
        let repeat_deadline = w.repeat.unwrap().1;
        drained(&mut w, 1);

        // Start a title-bar drag with left button, then press right on a second mouse.
        let title_x = start_bounds.x + 80;
        let title_y = start_bounds.y + BORDER + 6;
        w.motion(Point {
            x: title_x,
            y: title_y,
        });
        w.button(BTN_LEFT, true, 0);
        w.motion(Point {
            x: title_x + 20,
            y: title_y,
        });
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds.x,
            start_bounds.x + 20
        );
        w.button(BTN_LEFT + 1, true, 0);

        // Second mouse disconnects with right held while left survives.
        w.reconcile_input(&keys, 1, 2);

        // Title drag, held key, and repeat timer survive without WINDOW_RESET.
        w.motion(Point {
            x: title_x + 70,
            y: title_y,
        });
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds.x,
            start_bounds.x + 70
        );
        let (_, fired) = w.repeat_at(repeat_deadline);
        assert!(fired);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_KEY, 30, 2)]);

        // Releasing left finishes the drag cleanly.
        w.button(BTN_LEFT, false, 0);
        w.motion(Point {
            x: title_x + 90,
            y: title_y,
        });
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds.x,
            start_bounds.x + 70
        );
    }

    #[test]
    fn reconcile_cancels_title_and_control_grabs_when_owner_button_drops_without_click() {
        let mut w = desktop();
        drained(&mut w, 1);
        let start_bounds = w.windows[1].as_ref().unwrap().chrome.bounds;

        let mut keys = [0u8; KEYS];
        keys[30 / 8] = 1 << (30 % 8);
        assert!(w.key_transition(30, 1, 0, false));
        let repeat_deadline = w.repeat.unwrap().1;
        drained(&mut w, 1);

        // Drag title bar with left, hold right on a second mouse, then lose left.
        let title_x = start_bounds.x + 80;
        let title_y = start_bounds.y + BORDER + 6;
        w.motion(Point {
            x: title_x,
            y: title_y,
        });
        w.button(BTN_LEFT, true, 0);
        w.motion(Point {
            x: title_x + 20,
            y: title_y,
        });
        w.button(BTN_LEFT + 1, true, 0);
        w.reconcile_input(&keys, 2, 1);

        // Drag is canceled, no WINDOW_RESET is sent, and key repeat survives.
        w.motion(Point {
            x: title_x + 70,
            y: title_y,
        });
        assert_eq!(
            w.windows[1].as_ref().unwrap().chrome.bounds.x,
            start_bounds.x + 20
        );
        let (_, fired) = w.repeat_at(repeat_deadline);
        assert!(fired);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_KEY, 30, 2)]);

        // Releasing the surviving right button clears pointer state for a fresh gesture.
        w.button(BTN_LEFT + 1, false, 0);
        assert!(!w.pointer_captured());

        // Pressing Close control and losing left must cancel without emitting WINDOW_CLOSE.
        let close = Control::Close.bounds(w.windows[1].as_ref().unwrap().chrome.bounds);
        w.motion(Point {
            x: close.x + 2,
            y: close.y + 2,
        });
        w.button(BTN_LEFT, true, 0);
        w.reconcile_input(&keys, 0, 1);
        assert!(!w.pointer_captured());
        assert!(drained(&mut w, 1).is_empty());
    }

    #[test]
    fn reconcile_cancels_client_grab_without_click_and_preserves_repeat_and_release() {
        let mut w = desktop();
        drained(&mut w, 1);
        let content = w.windows[1].as_ref().unwrap().chrome.bounds.content();

        let mut keys = [0u8; KEYS];
        keys[42 / 8] |= 1 << (42 % 8);
        keys[30 / 8] |= 1 << (30 % 8);
        w.key_transition(42, 1, 0, false);
        assert!(w.key_transition(30, 1, 0, false));
        let repeat_deadline = w.repeat.unwrap().1;
        w.motion(Point {
            x: content.x + 10,
            y: content.y + 10,
        });
        w.button(BTN_LEFT, true, 0);
        drained(&mut w, 1);

        // Losing the client-grabbed button resets the client without emitting a button
        // release or reissuing the initial A press, while restoring Shift and keeping repeat.
        w.reconcile_input(&keys, 0, 1);
        assert!(!w.pointer_captured());
        assert_eq!(
            drained(&mut w, 1),
            [Event(WINDOW_RESET, 1, 0), Event(WINDOW_KEY, 42, 1)]
        );

        // Surviving repeat deadline fires normally for held A.
        let (next_deadline, fired) = w.repeat_at(repeat_deadline);
        assert!(fired);
        let next_deadline = next_deadline.unwrap();
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_KEY, 30, 2)]);

        // Releasing A stops repeat and delivers the key release; releasing Shift follows.
        w.key_transition(30, 0, repeat_deadline + 1, false);
        assert_eq!(w.repeat_at(next_deadline), (None, false));
        w.key_transition(42, 0, repeat_deadline + 2, false);
        assert_eq!(
            drained(&mut w, 1),
            [Event(WINDOW_KEY, 30, 0), Event(WINDOW_KEY, 42, 0)]
        );
    }

    #[test]
    fn reconcile_client_grab_drops_vanished_repeat_key_but_keeps_other_held_key_release() {
        let mut w = desktop();
        drained(&mut w, 1);
        let content = w.windows[1].as_ref().unwrap().chrome.bounds.content();

        w.key_transition(48, 1, 0, false);
        assert!(w.key_transition(30, 1, 0, false));
        let repeat_deadline = w.repeat.unwrap().1;
        w.motion(Point {
            x: content.x + 10,
            y: content.y + 10,
        });
        w.button(BTN_LEFT, true, 0);
        drained(&mut w, 1);

        // Both the grabbed mouse button and the repeating A key vanish; B survives.
        let mut keys = [0u8; KEYS];
        keys[48 / 8] = 1 << (48 % 8);
        w.reconcile_input(&keys, 0, 1);
        assert!(!w.pointer_captured());
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_RESET, 1, 0)]);
        assert_eq!(w.repeat_at(repeat_deadline), (None, false));

        // Vanished A release is ignored; surviving B still delivers its release.
        w.key_transition(30, 0, repeat_deadline + 1, false);
        w.key_transition(48, 0, repeat_deadline + 2, false);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_KEY, 48, 0)]);
    }

    #[test]
    fn reconcile_preserves_client_grab_motion_and_release_when_secondary_button_drops() {
        let mut w = desktop();
        drained(&mut w, 1);
        let content = w.windows[1].as_ref().unwrap().chrome.bounds.content();

        let mut keys = [0u8; KEYS];
        keys[30 / 8] = 1 << (30 % 8);
        assert!(w.key_transition(30, 1, 0, false));
        let repeat_deadline = w.repeat.unwrap().1;

        // Hold left in client content (e.g. a Paint stroke), then press right on a second mouse.
        w.motion(Point {
            x: content.x + 10,
            y: content.y + 10,
        });
        w.button(BTN_LEFT, true, 0);
        w.motion(Point {
            x: content.x + 30,
            y: content.y + 10,
        });
        w.button(BTN_LEFT + 1, true, 0);
        drained(&mut w, 1);

        // Second mouse disconnects with right held while left survives.
        w.reconcile_input(&keys, 1, 2);
        assert!(w.pointer_captured());
        assert!(drained(&mut w, 1).is_empty());

        // Client grab, motion routing (including outside content), and key repeat survive.
        let outside = Point {
            x: content.x + content.w + 20,
            y: content.y + 10,
        };
        w.motion(outside);
        let (_, fired) = w.repeat_at(repeat_deadline);
        assert!(fired);
        let expected_local = Event::position(Point {
            x: outside.x - content.x,
            y: outside.y - content.y,
        });
        assert_eq!(
            drained(&mut w, 1),
            [
                Event(WINDOW_MOTION, expected_local, 0),
                Event(WINDOW_KEY, 30, 2),
            ]
        );

        // Releasing left finishes the gesture cleanly and clears the grab.
        w.button(BTN_LEFT, false, 0);
        assert!(!w.pointer_captured());
        assert_eq!(
            drained(&mut w, 1),
            [Event(WINDOW_BUTTON, expected_local, u64::from(BTN_LEFT))]
        );
    }

    #[test]
    fn reconcile_cancels_client_grab_when_owner_button_drops_while_secondary_survives() {
        let mut w = desktop();
        drained(&mut w, 1);
        let content = w.windows[1].as_ref().unwrap().chrome.bounds.content();

        let mut keys = [0u8; KEYS];
        keys[30 / 8] = 1 << (30 % 8);
        assert!(w.key_transition(30, 1, 0, false));
        let repeat_deadline = w.repeat.unwrap().1;

        // Start a left-button client gesture, press right on a second mouse, then lose left.
        w.motion(Point {
            x: content.x + 10,
            y: content.y + 10,
        });
        w.button(BTN_LEFT, true, 0);
        w.button(BTN_LEFT + 1, true, 0);
        drained(&mut w, 1);

        w.reconcile_input(&keys, 2, 1);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_RESET, 1, 0)]);

        // Grab is cleared so motion outside content is not routed to the client,
        // while surviving key repeat continues.
        w.motion(Point {
            x: content.x + content.w + 20,
            y: content.y + 10,
        });
        let (_, fired) = w.repeat_at(repeat_deadline);
        assert!(fired);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_KEY, 30, 2)]);

        // Releasing the surviving right button clears pointer state without sending a click.
        w.button(BTN_LEFT + 1, false, 0);
        assert!(!w.pointer_captured());
        assert!(drained(&mut w, 1).is_empty());

        // Right-first then left, then losing left still cancels a non-opted-in client's
        // left gesture via WINDOW_RESET without sending a click.
        w.motion(Point {
            x: content.x + 12,
            y: content.y + 12,
        });
        w.button(BTN_LEFT + 1, true, 0);
        w.button(BTN_LEFT, true, 0);
        drained(&mut w, 1);
        w.reconcile_input(&keys, 2, 1);
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_RESET, 1, 0)]);
        w.button(BTN_LEFT + 1, false, 0);
        assert!(!w.pointer_captured());
        assert!(drained(&mut w, 1).is_empty());

        // Right-first then left, then losing right preserves the surviving left gesture
        // (e.g. a Paint stroke started while another mouse held right).
        w.motion(Point {
            x: content.x + 15,
            y: content.y + 15,
        });
        w.button(BTN_LEFT + 1, true, 0);
        w.button(BTN_LEFT, true, 0);
        drained(&mut w, 1);
        w.reconcile_input(&keys, 1, 2);
        assert!(w.pointer_captured());
        assert!(drained(&mut w, 1).is_empty());
        let outside = Point {
            x: content.x + content.w + 25,
            y: content.y + 15,
        };
        w.motion(outside);
        let expected_local = Event::position(Point {
            x: outside.x - content.x,
            y: outside.y - content.y,
        });
        w.button(BTN_LEFT, false, 0);
        assert!(!w.pointer_captured());
        assert_eq!(
            drained(&mut w, 1),
            [
                Event(WINDOW_MOTION, expected_local, 0),
                Event(WINDOW_BUTTON, expected_local, u64::from(BTN_LEFT)),
            ]
        );
    }

    #[test]
    fn reconcile_delivers_per_button_cancel_for_opted_in_clients_in_both_orders() {
        let mut w = desktop();
        w.windows[1].as_mut().unwrap().button_cancel = true;
        drained(&mut w, 1);
        let content = w.windows[1].as_ref().unwrap().chrome.bounds.content();
        let keys = [0u8; KEYS];

        // Right-first then left; dropping right notifies only right and preserves left.
        w.motion(Point {
            x: content.x + 10,
            y: content.y + 10,
        });
        w.button(BTN_LEFT + 1, true, 0);
        w.button(BTN_LEFT, true, 0);
        drained(&mut w, 1);
        w.reconcile_input(&keys, 1, 2);
        assert!(w.pointer_captured());
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_BUTTON_CANCEL, 2, 0)]);
        w.button(BTN_LEFT, false, 0);
        assert!(!w.pointer_captured());
        let local = Event::position(Point { x: 10, y: 10 });
        assert_eq!(
            drained(&mut w, 1),
            [Event(WINDOW_BUTTON, local, u64::from(BTN_LEFT))]
        );

        // Left-first then right; dropping left notifies only left and preserves right.
        w.button(BTN_LEFT, true, 0);
        w.button(BTN_LEFT + 1, true, 0);
        drained(&mut w, 1);
        w.reconcile_input(&keys, 2, 1);
        assert!(w.pointer_captured());
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_BUTTON_CANCEL, 1, 0)]);
        w.button(BTN_LEFT + 1, false, 0);
        assert!(!w.pointer_captured());
        assert_eq!(
            drained(&mut w, 1),
            [Event(WINDOW_BUTTON, local, u64::from(BTN_LEFT + 1))]
        );

        // Dropping the last held button still resets the client cleanly.
        w.button(BTN_LEFT + 1, true, 0);
        drained(&mut w, 1);
        w.reconcile_input(&keys, 0, 2);
        assert!(!w.pointer_captured());
        assert_eq!(drained(&mut w, 1), [Event(WINDOW_RESET, 1, 0)]);
    }
}
