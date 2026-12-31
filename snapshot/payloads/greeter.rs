#![no_std]

//! Exclusive local sign-in display and input. The process never reads the
//! account store. Init receives credentials through a private byte endpoint.

#[cfg(test)]
extern crate std;

mod desktop;
mod saver;
#[path = "lib/secret.rs"]
mod secret;
#[path = "lib/sign_in.rs"]
#[allow(dead_code)]
mod sign_in;
#[path = "greeter/style.rs"]
mod style;

use core::{
    mem::size_of,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use desktop::{Handle, Mapping, Result, status};
use gultall_syscall as p;
use gultall_text::Font;

const EVENT_BYTES: usize = 16;
// The native seat admits at most 64 records, including SYN_REPORT.
const REPORT_KEYS: usize = 63;
const KEY: u8 = 1;
const MOVE: u8 = 2;
const CLICK: u8 = 3;
const RESET: u8 = 4;
const REJECT: u8 = 5;
const POWER_FAILED: u8 = 6;
const CHANGE_REQUIRED: u8 = 7;
const CHANGE_REJECTED: u8 = 8;
// The input worker consumes the entire wake report, including clicks,
// wheel and secondary buttons which have no action in the form.
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);
static EVENTS: AtomicU64 = AtomicU64::new(0);
static INPUT_READY: AtomicBool = AtomicBool::new(false);

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    p::exit_status(1)
}

fn endpoint(slots: u64, maximum: usize) -> Result<Handle> {
    let d = p::EndpointDesc {
        size: 40,
        version: 1,
        flags: p::ENDPOINT_SENSITIVE,
        slots,
        maximum: maximum as u64,
    };
    // SAFETY: resident descriptor with immediate fields.
    Handle::new(unsafe { p::endpoint_create(&d as *const _ as u64) })
}

fn event(kind: u8, a: i32, b: i32) -> Result<()> {
    let mut bytes = [0; EVENT_BYTES];
    bytes[0] = kind;
    bytes[4..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..12].copy_from_slice(&b.to_le_bytes());
    loop {
        match sign_in::send(EVENTS.load(Ordering::Acquire), &bytes) {
            Err(-11) => desktop::sleep(1_000_000)?,
            result => return result,
        }
    }
}

fn sync(
    inventory: &mut Mapping,
    mut capture: impl FnMut(&mut p::SeatState) -> i64,
) -> Result<(u64, usize)> {
    loop {
        let mut d = p::SeatState {
            size: 80,
            version: 1,
            entries: inventory.ptr.as_ptr() as u64,
            entry_capacity: (inventory.size / size_of::<p::SeatEntry>()) as u64,
            entry_count: 0,
            inventory_generation: 0,
            stream_sequence: 0,
            aggregate_modifiers: 0,
            flags: 0,
            reserved: 0,
        };
        match capture(&mut d) {
            -11 => continue,
            -34 if d.entry_count > d.entry_capacity => {
                let bytes = usize::try_from(d.entry_count)
                    .ok()
                    .and_then(|count| count.checked_mul(size_of::<p::SeatEntry>()))
                    .ok_or(-75)?;
                *inventory = Mapping::new(bytes)?;
            }
            0 if d.flags == 2 && d.entry_count <= d.entry_capacity => {
                return Ok((d.stream_sequence, d.entry_count as usize));
            }
            0 | -34 => return Err(-74),
            error => return Err(error),
        }
    }
}

fn read(seat: u64, input: &mut p::InputEvent) -> Result<()> {
    let d = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: seat,
        buffer: input as *mut _ as u64,
        bytes: size_of::<p::InputEvent>() as u64,
        offset: 0,
    };
    // SAFETY: private descriptor and exclusive resident event record.
    if status(unsafe { p::fs_read(&d as *const _ as u64) })? != d.bytes {
        return Err(-5);
    }
    Ok(())
}

fn input(seat: u64) -> Result<()> {
    input_reports(
        |d| {
            // SAFETY: sync passes a private descriptor and an exclusive writable mapping.
            unsafe { p::seat_sync(seat, d) }
        },
        |input| read(seat, input),
        event,
    )
}

fn input_reports(
    mut capture: impl FnMut(&mut p::SeatState) -> i64,
    mut next: impl FnMut(&mut p::InputEvent) -> Result<()>,
    mut emit: impl FnMut(u8, i32, i32) -> Result<()>,
) -> Result<()> {
    let mut inventory = Mapping::new(4096)?;
    let (mut previous, mut sources) = sync(&mut inventory, &mut capture)?;
    INPUT_READY.store(true, Ordering::Release);
    let mut activity = false;
    let mut pending = 0;
    let mut source = 0;
    let mut motion = (0i32, 0i32);
    let mut click = false;
    let mut keys = [(0, 0); REPORT_KEYS];
    let mut count = 0;
    loop {
        let mut input = p::InputEvent {
            time_ns: 0,
            source: 0,
            sequence: 0,
            kind: 0,
            code: 0,
            value: 0,
            flags: 0,
            modifiers: 0,
        };
        let result = next(&mut input);
        if result == Err(-75)
            || (result.is_ok()
                && (input.sequence <= previous
                    || (pending != 0 && (input.sequence != pending || input.source != source))))
        {
            (previous, sources) = sync(&mut inventory, &mut capture)?;
            pending = 0;
            activity = false;
            motion = (0, 0);
            click = false;
            count = 0;
            emit(RESET, 0, 0)?;
            continue;
        }
        result?;
        pending = input.sequence;
        source = input.source;
        // SAFETY: the initialized entries belong exclusively to this input worker.
        let entries = unsafe {
            core::slice::from_raw_parts_mut(inventory.ptr.as_ptr().cast::<p::SeatEntry>(), sources)
        };
        let Some(index) = entries.iter().position(|entry| entry.source == source) else {
            (previous, sources) = sync(&mut inventory, &mut capture)?;
            pending = 0;
            activity = false;
            motion = (0, 0);
            click = false;
            count = 0;
            emit(RESET, 0, 0)?;
            continue;
        };
        let blocked = |entry: &p::SeatEntry, code: u16| {
            entry.keys[usize::from(code / 8)] & (1 << (code % 8)) != 0
        };
        activity |= matches!(input.kind, 1 | p::EV_REL) && input.value != 0;
        match (input.kind, input.code, input.value) {
            (0, 0, _) => {
                if activity && WAKE_PENDING.swap(false, Ordering::AcqRel) {
                    emit(MOVE, 0, 0)?;
                    motion = (0, 0);
                    click = false;
                    count = 0;
                }
                activity = false;
                if motion != (0, 0) {
                    emit(MOVE, motion.0, motion.1)?;
                }
                if click {
                    emit(CLICK, 0, 0)?;
                }
                for &(code, modifiers) in &keys[..count] {
                    emit(KEY, code, modifiers)?;
                }
                previous = pending;
                pending = 0;
                motion = (0, 0);
                click = false;
                count = 0;
            }
            (p::EV_REL, p::REL_X, dx) => motion.0 = motion.0.saturating_add(dx),
            (p::EV_REL, p::REL_Y, dy) => motion.1 = motion.1.saturating_add(dy),
            (1, code, 0) if usize::from(code / 8) < p::INPUT_KEY_BYTES => {
                entries[index].keys[usize::from(code / 8)] &= !(1 << (code % 8));
            }
            (1, p::BTN_LEFT, 1) if !blocked(&entries[index], p::BTN_LEFT) => click = true,
            (1, code, 1) if code < 256 && !blocked(&entries[index], code) => {
                if matches!(code, 58 | 69) {
                    entries[index].keys[usize::from(code / 8)] |= 1 << (code % 8);
                }
                if count == keys.len() {
                    (previous, sources) = sync(&mut inventory, &mut capture)?;
                    pending = 0;
                    motion = (0, 0);
                    click = false;
                    count = 0;
                    emit(RESET, 0, 0)?;
                } else {
                    let mut modifiers = input.modifiers;
                    for (bit, modifier) in
                        [42, 54, 29, 97, 56, 100, 125, 126].into_iter().enumerate()
                    {
                        if entries.iter().any(|entry| blocked(entry, modifier)) {
                            modifiers &= !(1 << bit);
                        }
                    }
                    keys[count] = (i32::from(code), modifiers as i32);
                    count += 1;
                }
            }
            _ => {}
        }
    }
}

desktop::entry!(input_entry, input_worker);
extern "C" fn input_worker(seat: u64) -> ! {
    let _ = input(seat);
    p::exit_status(1)
}

desktop::entry!(reply_entry, reply_worker);
extern "C" fn reply_worker(replies: u64) -> ! {
    let mut data = [0];
    while matches!(sign_in::receive(replies, &mut data), Ok(1)) {
        let kind = match data[0] {
            sign_in::REJECTED => REJECT,
            sign_in::CHANGE_REQUIRED => CHANGE_REQUIRED,
            sign_in::CHANGE_REJECTED => CHANGE_REJECTED,
            _ => break,
        };
        if event(kind, 0, 0).is_err() {
            break;
        }
    }
    p::exit_status(1)
}

desktop::entry!(power_entry, power_worker);
extern "C" fn power_worker(action: u64) -> ! {
    p::local_power_request(action);
    let _ = event(POWER_FAILED, 0, 0);
    desktop::thread_exit()
}

#[derive(Clone, Copy, Default)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn contains(self, point: (usize, usize)) -> bool {
        (self.x..self.x + self.w).contains(&point.0) && (self.y..self.y + self.h).contains(&point.1)
    }
}

struct Authorization<'a> {
    caller: &'a str,
    target: &'a str,
    path: &'a [u8],
    action: bool,
}

struct Form<'a> {
    layout: style::Layout,
    pointer: (usize, usize),
    focus: u8,
    locks: u64,
    notice: Notice,
    credentials: sign_in::Packet,
    new_password: sign_in::Packet,
    repeated_password: sign_in::Packet,
    changing_password: bool,
    locked: bool,
    authorization: Option<Authorization<'a>>,
    path_page: usize,
}
const PATH_PAGE: usize = 48;

#[derive(Clone, Copy)]
enum Notice {
    None,
    SigningIn,
    Rejected,
    PowerPending,
    PowerFailed,
    ReplacementMismatch,
    ReplacementReused,
}

impl Notice {
    fn busy(self) -> bool {
        matches!(self, Self::SigningIn | Self::PowerPending)
    }
}

impl Form<'_> {
    fn new(width: usize, height: usize, locked: bool) -> Result<Self> {
        Ok(Self {
            layout: style::Layout::new(width, height)?,
            pointer: (width / 2, height / 2),
            focus: u8::from(locked),
            locks: 0,
            notice: Notice::None,
            credentials: sign_in::Packet::new(),
            new_password: sign_in::Packet::new(),
            repeated_password: sign_in::Packet::new(),
            changing_password: false,
            locked,
            authorization: None,
            path_page: 0,
        })
    }

    fn submit(&mut self, channel: u64) -> Result<()> {
        let result = if self.changing_password {
            let result = self
                .new_password
                .submit_replacement(channel, &self.repeated_password);
            self.repeated_password.clear_password();
            result
        } else {
            self.credentials.submit(channel)
        };
        match result {
            Ok(()) => self.notice = Notice::SigningIn,
            Err(-22) if self.changing_password => {
                self.focus = 0;
                self.notice = Notice::ReplacementMismatch;
            }
            Err(-11 | -12) => {
                self.focus = u8::from(!self.changing_password);
                self.notice = if self.changing_password {
                    Notice::ReplacementMismatch
                } else {
                    Notice::Rejected
                };
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    fn password_field(&mut self) -> &mut sign_in::Packet {
        if self.focus == 0 {
            &mut self.new_password
        } else {
            &mut self.repeated_password
        }
    }

    fn clear_replacement(&mut self) {
        self.new_password.clear_password();
        self.repeated_password.clear_password();
    }

    fn activate(&mut self, channel: u64) -> Result<()> {
        match self.focus {
            2 => self.submit(channel),
            3 | 4 if !self.locked => {
                self.credentials.clear_password();
                let action = if self.focus == 3 {
                    p::POWER_SHUTDOWN
                } else {
                    p::POWER_REBOOT
                };
                self.notice = match desktop::thread(power_entry, action) {
                    Ok(_) => Notice::PowerPending,
                    Err(_) => Notice::PowerFailed,
                };
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn update(
        &mut self,
        message: &[u8; EVENT_BYTES],
        size: (usize, usize),
        channel: u64,
    ) -> Result<()> {
        let a = i32::from_le_bytes(message[4..8].try_into().unwrap());
        let b = i32::from_le_bytes(message[8..12].try_into().unwrap());
        match message[0] {
            REJECT => {
                self.changing_password = false;
                self.clear_replacement();
                self.notice = Notice::Rejected;
                self.focus = 1;
            }
            CHANGE_REQUIRED | CHANGE_REJECTED if !self.locked => {
                self.changing_password = true;
                self.clear_replacement();
                self.focus = 0;
                self.notice = if message[0] == CHANGE_REQUIRED {
                    Notice::None
                } else {
                    Notice::ReplacementReused
                };
            }
            POWER_FAILED => self.notice = Notice::PowerFailed,
            RESET => {
                self.locks = 0;
                self.credentials.clear_password();
                self.clear_replacement();
            }
            MOVE => {
                self.pointer.0 = self
                    .pointer
                    .0
                    .saturating_add_signed(a as isize)
                    .min(size.0 - 1);
                self.pointer.1 = self
                    .pointer
                    .1
                    .saturating_add_signed(b as isize)
                    .min(size.1 - 1);
            }
            CLICK if !self.notice.busy() => {
                if let Some(i) = self
                    .layout
                    .controls()
                    .iter()
                    .enumerate()
                    .find_map(|(i, rect)| {
                        ((!self.locked || matches!(i, 1 | 2))
                            && (!self.changing_password || i < 3)
                            && rect.contains(self.pointer))
                        .then_some(i)
                    })
                {
                    self.focus = i as u8;
                    self.activate(channel)?;
                }
            }
            #[cfg(m38c_prompt_retry_test)]
            KEY if a == 88 => return Err(-5),
            KEY if a == 58 => self.locks ^= p::LED_CAPS,
            KEY if a == 69 => self.locks ^= p::LED_NUM,
            KEY if self.changing_password && !self.notice.busy() && b & !3 == 0 => match a {
                1 => {
                    sign_in::send(channel, &[sign_in::CANCEL])?;
                    self.changing_password = false;
                    self.clear_replacement();
                    self.focus = 1;
                    self.notice = Notice::None;
                }
                15 => self.focus = (self.focus + if b & 3 == 0 { 1 } else { 2 }) % 3,
                28 | 96 if self.focus == 0 => self.focus = 1,
                28 | 96 => self.submit(channel)?,
                57 if self.focus == 2 => self.submit(channel)?,
                14 if self.focus < 2 => self.password_field().backspace(true),
                _ if self.focus < 2 => {
                    if let Some(byte) =
                        desktop::printable_with_locks(a as u64, b & 3 != 0, self.locks)
                    {
                        self.password_field().push(true, byte);
                    }
                }
                _ => {}
            },
            KEY if a == 1 && self.authorization.is_some() => {
                self.credentials.clear_password();
                sign_in::send(channel, &[sign_in::CANCEL])?;
                return Err(-125);
            }
            KEY if a == 104 && self.authorization.is_some() => {
                self.path_page = self.path_page.saturating_sub(PATH_PAGE);
            }
            KEY if a == 109
                && self.authorization.as_ref().is_some_and(|info| {
                    self.path_page.saturating_add(PATH_PAGE) < info.path.len()
                }) =>
            {
                self.path_page += PATH_PAGE;
            }
            KEY if !self.notice.busy() && b & !3 == 0 => match a {
                15 if self.locked => self.focus = if self.focus == 1 { 2 } else { 1 },
                15 => self.focus = (self.focus + if b & 3 != 0 { 4 } else { 1 }) % 5,
                28 | 96 if self.focus == 0 => self.focus = 1,
                28 | 96 if self.focus == 1 => self.submit(channel)?,
                28 | 96 => self.activate(channel)?,
                14 if self.focus < 2 => self.credentials.backspace(self.focus == 1),
                57 if self.focus >= 2 => self.activate(channel)?,
                _ if self.focus < 2 => {
                    if let Some(byte) =
                        desktop::printable_with_locks(a as u64, b & 3 != 0, self.locks)
                    {
                        self.credentials.push(self.focus == 1, byte);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }
}

struct Frame {
    previous_pointer: Option<(usize, usize)>,
    map: Mapping,
    mode: p::GraphicsInfo,
}

impl Frame {
    fn acquire(handle: u64) -> Result<Self> {
        status(p::graphics_acquire(handle))?;
        let mut mode = p::GraphicsInfo {
            size: 72,
            version: 1,
            connected: 0,
            generation: 0,
            width: 0,
            height: 0,
            stride: 0,
            frame_bytes: 0,
            format: 0,
        };
        // SAFETY: descriptor exclusively owned and writable.
        status(unsafe { p::graphics_get_info(handle, &mut mode) })?;
        if mode.connected == 0
            || mode.format != p::GRAPHICS_BGRX
            || mode.width.checked_mul(4).is_none_or(|w| w > mode.stride)
            || !mode.stride.is_multiple_of(4)
            || mode.height.checked_mul(mode.stride) != Some(mode.frame_bytes)
        {
            return Err(-74);
        }
        let map = Mapping::new(usize::try_from(mode.frame_bytes).map_err(|_| -75)?)?;
        Ok(Self {
            previous_pointer: None,
            map,
            mode,
        })
    }

    fn paint(&mut self, handle: u64, font: &mut Font, form: &Form<'_>) -> Result<()> {
        let stride = self.mode.stride as usize / 4;
        let (width, height) = (self.mode.width as usize, self.mode.height as usize);
        // SAFETY: this continuation owns the validated framebuffer backing.
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(self.map.ptr.as_ptr().cast::<u32>(), stride * height)
        };
        style::paint(
            pixels,
            stride,
            (width, height),
            font,
            form,
            self.previous_pointer,
        )?;
        self.previous_pointer = Some(form.pointer);
        self.present(handle)
    }

    fn saver(
        &mut self,
        handle: u64,
        flurry: bool,
        zone: &mut gultall_settings::timezone::LiveZone,
    ) -> Result<()> {
        // SAFETY: acquire validated the stride and mapping and this worker owns the frame.
        let pixels = unsafe {
            core::slice::from_raw_parts_mut(
                self.map.ptr.as_ptr().cast(),
                self.mode.frame_bytes as usize / 4,
            )
        };
        saver::Screen {
            pixels,
            width: self.mode.width as usize,
            stride: self.mode.stride as usize / 4,
        }
        .draw(
            flurry,
            if flurry {
                None
            } else {
                saver::clock_sample(zone)
            },
            p::monotonic_time(),
        );
        self.present(handle)
    }

    fn present(&self, handle: u64) -> Result<()> {
        let present = p::GraphicsPresent {
            size: 48,
            version: 1,
            generation: self.mode.generation,
            pixels: self.map.ptr.as_ptr() as u64,
            frame_bytes: self.mode.frame_bytes,
            flags: 0,
        };
        // SAFETY: this continuation owns the buffer and keeps it stable through present.
        status(unsafe { p::graphics_present(handle, &present) })?;
        Ok(())
    }
}

#[cfg(m34d_confinement_test)]
fn verify_unlock_confinement() -> Result<()> {
    let identity = |operation| {
        let desc = p::LoginDesc {
            size: size_of::<p::LoginDesc>() as u64,
            version: 1,
            operation,
            ..p::LoginDesc::default()
        };
        // SAFETY: the descriptor is resident and contains no indirect buffers.
        unsafe { p::login_control(&desc) }
    };
    assert_eq!(identity(p::LOGIN_SELF_ACCOUNT), 0);
    assert!(identity(p::LOGIN_SELF_SESSION) > 0);
    assert_eq!(identity(p::LOGIN_LOOKUP_DIRECTORY), -13);

    let open = |path: &[u8], flags, rights| {
        let desc = p::FsOpenDesc {
            size: size_of::<p::FsOpenDesc>() as u64,
            version: 1,
            flags,
            path: path.as_ptr() as u64,
            path_bytes: path.len() as u64,
            rights,
        };
        // SAFETY: the descriptor and counted path are resident through the call.
        unsafe { p::fs_open(&desc as *const _ as u64) }
    };
    let path = b"/data/m34d-confinement/existing";
    drop(Handle::new(open(path, p::FS_REGULAR, p::FS_READ))?);
    assert_eq!(open(path, p::FS_REGULAR, p::FS_WRITE), -13);
    assert_eq!(
        open(b"/data/m34d-confinement/new", p::FS_CREATE, p::FS_WRITE),
        -13
    );

    let path = b"/bin/true";
    let desc = p::SpawnEnvironmentDesc {
        size: size_of::<p::SpawnEnvironmentDesc>() as u64,
        version: 2,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        arguments: 0,
        argument_count: 0,
        grants: 0,
        grant_count: 0,
        environment: 0,
        environment_count: 0,
    };
    // SAFETY: the descriptor and counted path are resident through the call.
    assert_eq!(unsafe { p::process_spawn(&desc as *const _ as u64) }, -13);
    assert_eq!(p::local_power_request(p::POWER_SHUTDOWN), -13);
    Ok(())
}

fn load_font() -> Result<Font> {
    Font::open_default(2 * 1024 * 1024, 512 * 1024)
        .or_else(|_| {
            Font::open(
                b"/usr/fonts/LiberationSans-Regular.ttf",
                2 * 1024 * 1024,
                512 * 1024,
            )
        })
        .map_err(i64::from)
}

fn run(startup: &p::Startup) -> Result<()> {
    desktop::profile("greeter-worker", desktop::profile_time());
    // SAFETY: the native entry retained the kernel-provided argv mapping.
    let mode = unsafe { desktop::argument(startup, 1) };
    if startup.grant_count != 5 {
        return Err(-13);
    }
    let display = desktop::grant(startup, 0, 6, desktop::DISPLAY_RIGHTS)?;
    let seat = desktop::grant(
        startup,
        1,
        p::SEAT_SUBSCRIPTION,
        desktop::GREETER_SEAT_RIGHTS,
    )?;
    let requests = desktop::grant(startup, 2, p::ENDPOINT, p::SEND)?;
    let replies = desktop::grant(startup, 3, p::ENDPOINT, p::RECEIVE)?;
    drop(desktop::grant(startup, 4, p::INPUT_MANAGER, 0)?);
    let authorization = if matches!(mode, Some(b"authorize" | b"authorize-action")) {
        // SAFETY: the native entry retains all counted argument mappings.
        let [caller, target, path] = [2, 3, 4].map(|i| unsafe { desktop::argument(startup, i) });
        Some(Authorization {
            caller: core::str::from_utf8(caller.ok_or(-74)?).map_err(|_| -74)?,
            target: core::str::from_utf8(target.ok_or(-74)?).map_err(|_| -74)?,
            path: path.ok_or(-74)?,
            action: mode == Some(b"authorize-action"),
        })
    } else {
        None
    };
    let mut saving = matches!(mode, Some(b"unlock-clock" | b"unlock-flurry"));
    let flurry = mode == Some(b"unlock-flurry");
    let locked = mode == Some(b"unlock") || saving || authorization.is_some();
    if locked {
        let mut start = [0];
        if sign_in::receive(replies.0, &mut start)? != 1 || start[0] != sign_in::START_UNLOCK {
            return Err(-74);
        }
        #[cfg(m34d_confinement_test)]
        verify_unlock_confinement()?;
    }
    let events = endpoint(64, EVENT_BYTES)?;
    EVENTS.store(events.0, Ordering::Release);
    let _replies = desktop::thread_with_stack(reply_entry, replies.0, 64 * 1024)?;
    let mut frame = Frame::acquire(display.0)?;
    let size = (frame.mode.width as usize, frame.mode.height as usize);
    let mut form = Form::new(size.0, size.1, locked)?;
    form.authorization = authorization;
    let _ = p::input_set_leds(seat.0, form.locks);
    let resources = desktop::profile_time();
    let mut font = load_font()?;
    desktop::profile("greeter-font", resources);
    WAKE_PENDING.store(saving, Ordering::Release);
    let _input = desktop::thread_with_stack(input_entry, seat.0, 64 * 1024)?;
    let present = desktop::profile_time();
    let mut zone = gultall_settings::timezone::LiveZone::default();
    if saving {
        frame.saver(display.0, flurry, &mut zone)?;
    } else {
        frame.paint(display.0, &mut font, &form)?;
    }
    desktop::profile("greeter-first-paint", present);
    while !INPUT_READY.load(Ordering::Acquire) {
        desktop::sleep(1_000_000)?;
    }
    let ready = if cfg!(m34d_confinement_test) && (saving || mode == Some(b"unlock")) {
        sign_in::UNLOCK_CONFINEMENT_PROBED
    } else {
        sign_in::READY
    };
    desktop::profile("greeter-input-ready", present);
    sign_in::send(requests.0, &[ready])?;
    let mut bytes = [0; EVENT_BYTES];
    let mut next = 0;
    while saving {
        match desktop::try_receive(events.0, &mut bytes, false) {
            Ok((EVENT_BYTES, _)) if bytes[0] == RESET => continue,
            Ok((EVENT_BYTES, _)) => {
                // The wake event never edits a field or submits credentials.
                saving = false;
                frame.paint(display.0, &mut font, &form)?;
            }
            Err(-11) => {
                let now = p::monotonic_time();
                if now >= next {
                    frame.saver(display.0, flurry, &mut zone)?;
                    next = now.saturating_add(if flurry { 40_000_000 } else { 250_000_000 });
                }
                desktop::sleep(desktop::TICK)?;
            }
            _ => return Err(-74),
        }
    }
    loop {
        if sign_in::receive(events.0, &mut bytes)? != bytes.len() {
            return Err(-74);
        }
        let old_locks = form.locks;
        form.update(&bytes, size, requests.0)?;
        if form.locks != old_locks {
            let _ = p::input_set_leds(seat.0, form.locks);
        }
        #[cfg(m32a_recovery_test)]
        if mode == Some(b"test") && matches!(form.notice, Notice::SigningIn) {
            desktop::sleep(100_000_000)?;
            return Err(-125);
        }
        frame.paint(display.0, &mut font, &form)?;
    }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    match desktop::thread_with_stack(greeter_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: startup remains live and the worker handle is owned until join.
        Ok(worker) => unsafe { p::thread_join(worker.0) as i32 },
        Err(_) => 1,
    }
}

desktop::entry!(greeter_entry, greeter_worker);
extern "C" fn greeter_worker(startup: u64) -> ! {
    // SAFETY: entry validated startup and the parent pins it through join.
    let status = match run(unsafe { &*(startup as *const p::Startup) }) {
        Ok(()) => 0,
        Err(-125) => sign_in::PROMPT_CANCELLED_STATUS,
        Err(_) => 1,
    };
    // SAFETY: run released its owned resources before returning.
    unsafe { p::thread_exit(status) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_retries_and_grows_beyond_the_old_inventory_limit() {
        let mut inventory = Mapping::new(4096).unwrap();
        let mut calls = 0;
        assert_eq!(
            sync(&mut inventory, |state| {
                calls += 1;
                match calls {
                    1 => -11,
                    2 => {
                        state.entry_count = 257;
                        -34
                    }
                    3 => -11,
                    4 => {
                        assert!(state.entry_capacity >= 257);
                        state.entry_count = 257;
                        state.stream_sequence = 42;
                        state.flags = 2;
                        0
                    }
                    _ => panic!("unexpected SYNC retry"),
                }
            }),
            Ok((42, 257))
        );
        assert_eq!(sync(&mut inventory, |_| -34), Err(-74));
        assert_eq!(sync(&mut inventory, |_| -13), Err(-13));
    }

    #[test]
    fn complete_maximum_report_delivers_every_press_without_reset() {
        let mut record = 0;
        let mut delivered = 0;
        let result = input_reports(
            |state| {
                state.flags = 2;
                state.entry_count = 1;
                // SAFETY: sync provided a resident mapping for this entry.
                unsafe {
                    (state.entries as *mut p::SeatEntry).write(p::SeatEntry {
                        source: 1,
                        sequence: 0,
                        flags: p::SEAT_SOURCE_KEYBOARD,
                        modifiers: 0,
                        reserved: 0,
                        keys: [0; p::INPUT_KEY_BYTES],
                    })
                };
                0
            },
            |input| {
                input.source = 1;
                input.sequence = 1;
                match record {
                    0..63 => {
                        input.kind = 1;
                        input.code = 30 + record;
                        input.value = 1;
                    }
                    63 => {}
                    _ => return Err(-19),
                }
                record += 1;
                Ok(())
            },
            |kind, code, modifiers| {
                assert_eq!((kind, code, modifiers), (KEY, 30 + delivered, 0));
                delivered += 1;
                Ok(())
            },
        );
        assert_eq!(result, Err(-19));
        assert_eq!(delivered, 63);
    }
}
