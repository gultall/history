//! Account selection and the private admission receipt from /bin/runas.
//! The selector handles public account names. Init alone handles credentials.
use super::{Buffer, CatalogRef, Descriptor, Handle, Rect, Result, p, wire};
use crate::desktop;
use core::mem::size_of;

pub(super) const LABEL: &[u8] = b"Run As";

pub(super) struct Selection {
    catalog: CatalogRef,
    index: usize,
    // Local account names are limited to the account record's 32-byte field.
    name: [u8; 32],
    length: usize,
    focus: usize,
    pressed: Option<usize>,
}

pub(super) enum Action {
    Submit,
    Cancel,
}

impl Selection {
    pub fn new(catalog: CatalogRef, index: usize) -> Self {
        Self {
            catalog,
            index,
            name: [0; 32],
            length: 0,
            focus: 0,
            pressed: None,
        }
    }

    pub fn label(&self) -> &[u8] {
        self.catalog.apps[self.index].descriptor.label()
    }

    pub fn name(&self) -> &[u8] {
        &self.name[..self.length]
    }

    pub fn focused(&self, control: usize) -> bool {
        self.focus == control
    }

    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
    }

    pub fn input(&mut self, layout: Layout, op: u64, a: u64, b: u64) -> Option<Action> {
        match op {
            wire::TOGGLE_MENU => return Some(Action::Cancel),
            wire::KEY => match a {
                1 => return Some(Action::Cancel),
                15 => self.focus = (self.focus + if b & 1 != 0 { 2 } else { 1 }) % 3,
                28 | 96 => return self.activate(self.focus),
                57 if self.focus != 0 => return self.activate(self.focus),
                14 if self.focus == 0 && b & 6 == 0 => self.length = self.length.saturating_sub(1),
                _ if self.focus == 0 && b & 6 == 0 => {
                    if let Some(byte) = desktop::printable_with_locks(a, b & 1 != 0, b >> 3)
                        && (byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                        && self.length < self.name.len()
                    {
                        self.name[self.length] = byte;
                        self.length += 1;
                    }
                }
                _ => {}
            },
            wire::BUTTON if b as u16 == p::BTN_LEFT => {
                let point = wire::point(a);
                let hit = (0..3).find(|&index| layout.control(index).contains(point));
                if b >> 32 & 1 != 0 {
                    self.pressed = hit;
                    if let Some(index) = hit {
                        self.focus = index;
                    }
                } else if let Some(index) = self.pressed.take().filter(|&index| hit == Some(index))
                    && index != 0
                {
                    return self.activate(index);
                }
            }
            _ => {}
        }
        None
    }

    fn activate(&self, control: usize) -> Option<Action> {
        if control == 2 {
            Some(Action::Cancel)
        } else {
            (self.length != 0).then_some(Action::Submit)
        }
    }

    /// Start the ordinary CLI client with a private receipt endpoint. It
    /// remains alive through the target's completion even after UI receipt.
    pub fn start(&self, env: &p::Environment) -> Result<Pending> {
        let selected = &self.catalog.apps[self.index];
        let app = Descriptor::read(&selected.id)?;
        if app.executable() != selected.descriptor.executable()
            || !app.arguments().eq(selected.descriptor.arguments())
            || app.label() != selected.descriptor.label()
        {
            return Err(-116);
        }
        let path = app.executable().ok_or(-22)?;
        let mut args = Buffer::new();
        for text in [b"runas-graphical".as_slice(), b"--", self.name(), path]
            .into_iter()
            .chain(app.arguments())
        {
            args.reserve_additional(1)?;
            args.push(p::Arg {
                address: text.as_ptr() as u64,
                bytes: text.len() as u64,
            });
        }
        let receipt = desktop::endpoint(1, size_of::<i64>(), 0)?;
        let grant = p::Attachment {
            handle: receipt.0,
            rights: p::SEND | p::SHUTDOWN,
        };
        let client = desktop::spawn_application_waitable(b"/bin/runas", &args, &[grant], env)?;
        Ok(Pending { receipt, client })
    }
}

pub(super) struct Layout {
    pub panel: Rect,
}

impl Layout {
    pub fn new(width: i32, height: i32) -> Self {
        let (w, h) = (380.min(width), 152.min(height));
        Self {
            panel: Rect::new((width - w) / 2, (height - h) / 2, w, h),
        }
    }

    pub fn control(&self, index: usize) -> Rect {
        let Rect { x, y, w, h } = self.panel;
        match index {
            0 => Rect::new(x + 12, y + 77, w - 24, 25),
            1 => Rect::new(x + w - 181, y + h - 37, 78, 25),
            _ => Rect::new(x + w - 90, y + h - 37, 78, 25),
        }
    }
}

pub(super) struct Pending {
    receipt: Handle,
    client: Handle,
}

impl Pending {
    fn receipt(&self) -> Result<i64> {
        let mut message = [0; size_of::<i64>()];
        let received = desktop::try_receive(self.receipt.0, &mut message, false)
            .map_err(|error| if error == -32 { -117 } else { error })?;
        match received {
            (length, _) if length == message.len() => Ok(i64::from_le_bytes(message)),
            _ => Err(-74),
        }
    }

    /// Poll admission independently of the application's lifetime. A client
    /// that exits before sending a receipt cannot leave the UI pending.
    pub fn poll(&self) -> Option<Result<()>> {
        match self.receipt() {
            Ok(code) => return Some(desktop::status(code).map(drop)),
            Err(-11) => {}
            Err(error) => return Some(Err(error)),
        }
        let mut done = p::WaitResult::default();
        let wait = p::WaitDesc {
            size: size_of::<p::WaitDesc>() as u64,
            version: 1,
            flags: p::WAIT_FINITE_DEADLINE,
            handles: &self.client.0 as *const u64 as u64,
            count: 1,
            deadline_ns: p::monotonic_time(),
            result: &mut done as *mut _ as u64,
            reserved: 0,
        };
        // SAFETY: the completion handle and descriptor remain live, and done
        // is exclusive until the nonblocking wait returns.
        match unsafe { p::process_wait(&wait as *const _ as u64) } {
            -110 => None,
            status if status < 0 => Some(Err(status)),
            _ => Some(
                self.receipt()
                    .map_err(|error| if error == -11 { -5 } else { error })
                    .and_then(|code| desktop::status(code).map(drop)),
            ),
        }
    }
}
