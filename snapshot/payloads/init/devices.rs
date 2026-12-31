//! Discover input sources with the bootstrap input-manager capability.
//! The supervisor owns the seat and retains each bound source until exit.
use super::{Budget, Handle, Result, Storage, abi, diag, p, required, status};
use core::cell::RefCell;

pub(super) struct Devices {
    pub seat: Handle,
    pub graphics_path: Storage<u8>,
    _sources: Storage<Handle>,
    usb: RefCell<Option<UsbSources>>,
}

const DEV_PREFIX: &[u8] = b"/dev/";
const USB_PREFIX: &[u8] = b"hid-usb-";
const USB_SCAN_PERIOD_NS: u64 = 200_000_000;

struct UsbSources {
    deadline: u64,
    directory: Handle,
    path: Storage<u8>,
    bound: Storage<(u64, Handle)>,
}

impl Devices {
    pub(super) fn refresh_usb(&self, manager: u64) -> Option<u64> {
        let mut usb = self.usb.borrow_mut();
        let usb = usb.as_mut()?;
        let now = p::monotonic_time();
        if now >= usb.deadline {
            if let Err(error) = usb.refresh(&self.seat, manager) {
                diag(format_args!("init: USB input refresh errno={error}"));
            }
            usb.deadline = now.saturating_add(USB_SCAN_PERIOD_NS);
        }
        Some(usb.deadline)
    }
}

impl UsbSources {
    fn refresh(&mut self, seat: &Handle, manager: u64) -> Result<()> {
        let mut index = 0;
        while index < self.bound.len() {
            let (id, handle) = &self.bound[index];
            match input_info(handle) {
                Err(-19) => {
                    match abi::seat(5, seat.0, *id, 0) {
                        0 | -2 => {}
                        error => return Err(error),
                    }
                    self.bound.swap_remove(index);
                }
                Ok(_) => index += 1,
                Err(error) => return Err(error),
            }
        }
        let mut budget = Budget::default();
        let mut cookie = 0;
        loop {
            let entry =
                match abi::enumerate(&self.directory, cookie, &mut self.path[DEV_PREFIX.len()..]) {
                    Ok(Some(entry)) => entry,
                    Ok(None) => return Ok(()),
                    Err(-34) => {
                        self.path
                            .resize(self.path.len().checked_mul(2).ok_or(-12)?, &mut budget)?;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
            cookie = entry.next_cookie;
            let path = &self.path[..DEV_PREFIX.len() + entry.name_bytes as usize];
            if entry.kind != p::FS_DEVICE_KIND || !path[DEV_PREFIX.len()..].starts_with(USB_PREFIX)
            {
                continue;
            }
            let Some(handle) = open_source(path, manager)? else {
                continue;
            };
            let info = match input_info(&handle) {
                Ok(info) => info,
                Err(-19 | -25) => continue,
                Err(error) => return Err(error),
            };
            if self.bound.iter().any(|(id, _)| *id == info.source) {
                continue;
            }
            self.bound
                .reserve(self.bound.len().checked_add(1).ok_or(-12)?, &mut budget)?;
            match abi::seat(4, seat.0, handle.0, 0) {
                0 => {
                    self.bound.push((info.source, handle), &mut budget)?;
                    let name = core::str::from_utf8(path).unwrap_or("/dev/hid-usb-?");
                    diag(format_args!(
                        "init: USB input attached to default seat source={} path={name}",
                        info.source
                    ));
                }
                -19 => {
                    diag(format_args!(
                        "init: USB input gone before seat attach source={}",
                        info.source
                    ));
                }
                error => return Err(error),
            }
        }
    }
}

pub(super) fn subscribe(seat: &Handle, rights: u64) -> Result<Handle> {
    Handle::new(abi::seat(7, seat.0, 0, rights | p::SEAT_DELEGATE))
}

fn input_info(handle: &Handle) -> Result<p::InputInfo> {
    let mut info = p::InputInfo {
        size: 64,
        version: 1,
        source: 0,
        record_bytes: 0,
        capacity: 0,
        key_bytes: 0,
        flags: 0,
        sequence: 0,
    };
    // SAFETY: initialized, exclusive resident ioctl output.
    status(unsafe { p::input_get_info(handle.0, &mut info) })?;
    Ok(info)
}

fn input_caps(handle: &Handle) -> Result<p::InputCaps> {
    let mut caps = p::InputCaps {
        size: 144,
        version: 1,
        source: 0,
        types: 0,
        flags: 0,
        reserved: 0,
        keys: [0; p::INPUT_KEY_BYTES],
    };
    // SAFETY: initialized, exclusive resident ioctl output.
    status(unsafe { p::input_get_caps(handle.0, &mut caps) })?;
    Ok(caps)
}

fn relative_pointer(handle: &Handle, source: u64) -> Result<bool> {
    let mut caps = p::PointerCaps {
        size: 32,
        version: 1,
        source: 0,
        axes: 0,
    };
    // SAFETY: initialized, exclusive resident ioctl output.
    match unsafe { p::pointer_get_caps(handle.0, &mut caps) } {
        0 => Ok(caps.source == source && caps.axes & 3 == 3),
        -19 => Ok(false),
        error => Err(error),
    }
}

#[cfg(not(m16_test))]
fn graphics_connected(handle: &Handle) -> bool {
    let mut info = p::GraphicsInfo {
        size: 72,
        version: 1,
        generation: 0,
        connected: 0,
        width: 0,
        height: 0,
        stride: 0,
        frame_bytes: 0,
        format: 0,
    };
    // SAFETY: initialized, exclusive resident ioctl output.
    (unsafe { p::graphics_get_info(handle.0, &mut info) }) == 0 && info.connected != 0
}

fn open_source(path: &[u8], manager: u64) -> Result<Option<Handle>> {
    let rights = p::FS_READ | p::FS_METADATA | p::FS_CONTROL;
    let result = match abi::open(path, 0, rights, Some(manager)) {
        Err(-13) => {
            // Read-only devices can deny CONTROL. Probe with metadata alone.
            let probe = abi::open(path, 0, p::FS_METADATA, Some(manager));
            if let Ok(handle) = probe {
                return match input_info(&handle) {
                    Err(-25 | -19) => Ok(None),
                    _ => Err(-13),
                };
            }
            probe
        }
        result => result,
    };
    match result {
        Ok(handle) => Ok(Some(handle)),
        Err(-2 | -19) => {
            diag(format_args!("init: input disappeared before open"));
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn setup(manager: u64, usb_input: bool) -> Devices {
    let seat = required(Handle::new(abi::seat(1, manager, 0, 27)), "seat creation");
    required(discover(seat, manager, usb_input), "default seat setup")
}

fn discover(seat: Handle, manager: u64, usb_input: bool) -> Result<Devices> {
    let dir = abi::open(b"/dev", p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
    let mut budget = Budget::default();
    let mut path = Storage::new();
    path.extend(DEV_PREFIX, &mut budget)?;
    path.resize(4096, &mut budget)?;
    #[allow(unused_mut)] // M16 fixture deliberately leaves graphics discovery disabled.
    let mut graphics_path = Storage::new();
    let mut sources = Storage::new();
    let (mut cookie, mut keyboards, mut pointers) = (0, 0, 0);
    loop {
        let entry = match abi::enumerate(&dir, cookie, &mut path[DEV_PREFIX.len()..]) {
            Ok(Some(entry)) => entry,
            Ok(None) => break,
            Err(-34) => {
                path.resize(path.len().checked_mul(2).ok_or(-12)?, &mut budget)?;
                continue;
            }
            Err(error) => return Err(error),
        };
        cookie = entry.next_cookie;
        if entry.kind != p::FS_DEVICE_KIND {
            continue;
        }
        let name = &path[..DEV_PREFIX.len() + entry.name_bytes as usize];
        if name[DEV_PREFIX.len()..].starts_with(USB_PREFIX) {
            continue;
        }
        let Some(handle) = open_source(name, manager)? else {
            continue;
        };
        let (info, caps) =
            match input_info(&handle).and_then(|info| Ok((info, input_caps(&handle)?))) {
                Ok(pair) => pair,
                Err(-25 | -19) => {
                    #[cfg(not(m16_test))]
                    if graphics_path.is_empty()
                        && graphics_connected(&handle)
                        && graphics_path.extend(name, &mut budget).is_err()
                    {
                        diag(format_args!("init: graphics discovery exhausted"));
                    }
                    continue;
                }
                Err(error) => return Err(error),
            };
        let pointer = caps.types & (1 << p::EV_REL) != 0 && relative_pointer(&handle, info.source)?;
        let keyboard = info.flags & 3 == 3
            && caps.types & 3 == 3
            && caps.keys[28 / 8] & (1 << (28 % 8)) != 0
            && caps.keys[30 / 8] & (1 << (30 % 8)) != 0;
        let power_button = name == b"/dev/power-button"
            && caps.types & 3 == 3
            && caps.keys[usize::from(p::KEY_POWER / 8)] & (1 << (p::KEY_POWER % 8)) != 0;
        if !keyboard && !pointer && !power_button {
            continue;
        }
        sources.reserve(sources.len().checked_add(1).ok_or(-12)?, &mut budget)?;
        match abi::seat(4, seat.0, handle.0, 0) {
            -19 => diag(format_args!("init: input disappeared before binding")),
            0 => {
                sources.push(handle, &mut budget)?;
                diag(format_args!(
                    "init: default seat attached source={}",
                    info.source
                ));
                if pointer {
                    pointers += 1
                } else {
                    keyboards += 1
                }
            }
            error => return Err(error),
        }
    }
    diag(format_args!("init: default seat keyboards={keyboards}"));
    diag(format_args!("init: default seat pointers={pointers}"));
    Ok(Devices {
        seat,
        graphics_path,
        _sources: sources,
        usb: RefCell::new(usb_input.then_some(UsbSources {
            deadline: 0,
            directory: dir,
            path,
            bound: Storage::new(),
        })),
    })
}
