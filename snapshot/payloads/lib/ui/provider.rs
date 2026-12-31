//! Native shared provider. Rust objects, allocation and state stay inside the DSO.

use super::{Buttons, Choice, Icon, Input, Message, Mode, Picker, PickerAction, Result, Selection};
use super::{desktop::Mapping, wire::*};
use core::{ptr, slice};
use gultall_text::{Font, FontRendering};

// Every handle owns one VM page regardless of variant size. Keeping the
// control inline avoids another fallible allocation and separate ownership.
#[allow(clippy::large_enum_variant)]
enum Dialog<'a> {
    Picker {
        picker: Picker<'a>,
        pending: Option<PickerAction>,
    },
    Message(Message<'a>),
}

struct Owned<T> {
    mapping: Mapping,
    value: T,
}

impl<T> Owned<T> {
    fn allocate(value: T) -> Result<Handle> {
        let mapping = Mapping::new(size_of::<Self>())?;
        let address = mapping.ptr.cast::<Self>();
        // SAFETY: this private page-aligned mapping fits Self and is uninitialized.
        unsafe { address.as_ptr().write(Self { mapping, value }) };
        Ok(address.as_ptr().cast())
    }

    unsafe fn get<'a>(address: Handle) -> Result<&'a T> {
        // SAFETY: the caller lends a live handle of this object kind for reading.
        let object = unsafe { address.cast::<Self>().as_ref() }.ok_or(-22)?;
        Ok(&object.value)
    }

    unsafe fn get_mut<'a>(address: Handle) -> Result<&'a mut T> {
        // SAFETY: callers supply the unique live handle for this object kind.
        let object = unsafe { address.cast::<Self>().as_mut() }.ok_or(-22)?;
        Ok(&mut object.value)
    }

    unsafe fn release(address: Handle) {
        if !address.is_null() {
            // SAFETY: the handle is consumed exactly once. Move both fields out
            // and drop the value before releasing the page that contained it.
            let Self { mapping, value } = unsafe { address.cast::<Self>().read() };
            drop(value);
            drop(mapping);
        }
    }
}

fn status(operation: impl FnOnce() -> Result<()>) -> i64 {
    operation().map_or_else(|error| error, |_| 0)
}

unsafe fn progress(progress: &Progress) -> impl FnMut() -> Result<()> + '_ {
    || {
        if let Some(step) = progress.step {
            // SAFETY: the callback is live and the caller owns its borrowed context.
            let code = unsafe { step(progress.context) };
            if code != 0 {
                return Err(if code < 0 { code } else { -22 });
            }
        }
        Ok(())
    }
}

impl Dialog<'_> {
    fn describe(&self) -> Info {
        let (title, icon, (width, height)) = match self {
            Self::Picker { picker, .. } => (picker.title(), picker.icon(), picker.size()),
            Self::Message(message) => (message.title(), &[][..], message.size()),
        };
        Info {
            title: title.into(),
            icon: icon.into(),
            width,
            height,
        }
    }
}

unsafe fn picker<'a>(
    handle: Handle,
) -> Result<(&'a mut Picker<'static>, &'a mut Option<PickerAction>)> {
    // SAFETY: this exported call borrows a live dialog handle. Borrows
    // retained in the picker are bounded by its lifetime in the wire contract.
    match unsafe { Owned::<Dialog<'static>>::get_mut(handle)? } {
        Dialog::Picker { picker, pending } => Ok((picker, pending)),
        Dialog::Message(_) => Err(-22),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_picker_create(
    config: &PickerConfig,
    heartbeat: &Progress,
    out: &mut Handle,
) -> i64 {
    status(|| {
        *out = ptr::null_mut();
        if config.size != size_of::<PickerConfig>() {
            return Err(-22);
        }
        // SAFETY: the caller borrows all input spans, including nested filters.
        let (title, home, initial, name, filters, mut heartbeat) = unsafe {
            (
                config.title.utf8()?,
                config.home.option()?,
                config.initial.option()?,
                config.name.get()?,
                config.filters.get()?,
                progress(heartbeat),
            )
        };
        let mode = match config.kind {
            OPEN => {
                for filter in filters {
                    // SAFETY: filter labels and extension arrays are borrowed.
                    unsafe {
                        filter.label.utf8()?;
                        for ext in filter.extensions.get()? {
                            ext.get()?;
                        }
                    }
                }
                Mode::AbiFilters(filters)
            }
            SAVE if filters.is_empty() => {
                // SAFETY: save format strings are borrowed until destruction.
                unsafe { Mode::Save(config.save_label.utf8()?, config.save_extension.utf8()?) }
            }
            DIRECTORY if filters.is_empty() => Mode::Directory,
            FOLDER_FILES if filters.is_empty() => Mode::Open,
            _ => return Err(-22),
        };
        let picker = if config.kind == FOLDER_FILES {
            Picker::in_folder(title, initial.ok_or(-22)?, &mut heartbeat)?
        } else {
            Picker::new(title, mode, home, initial, name, &mut heartbeat)?
        };
        *out = Owned::allocate(Dialog::Picker {
            picker,
            pending: None,
        })?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_message_create(config: &MessageConfig, out: &mut Handle) -> i64 {
    status(|| {
        *out = ptr::null_mut();
        if config.size != size_of::<MessageConfig>() || config.reserved != 0 {
            return Err(-22);
        }
        // SAFETY: the caller borrows the title, line records and their contents.
        let (title, supplied) = unsafe { (config.title.utf8()?, config.lines.get()?) };
        // The extra descriptor belongs to the button, outside the eight body lines.
        let (buttons, supplied) = match config.buttons {
            0 => (Buttons::Ok, supplied),
            1 => (Buttons::OkCancel, supplied),
            2 => (Buttons::YesNo, supplied),
            3 => (Buttons::DiscardCancel, supplied),
            4 => (Buttons::SaveDiscardCancel, supplied),
            // Preserve the original v1 numeric request for already-linked clients.
            5 => (Buttons::CustomCancel("End Process"), supplied),
            6 => {
                let (label, lines) = supplied.split_first().ok_or(-22)?;
                // SAFETY: the caption has the same lifetime as a message line.
                (Buttons::CustomCancel(unsafe { label.utf8()? }), lines)
            }
            _ => return Err(-22),
        };
        let mut lines = [""; 8];
        let lines = lines.get_mut(..supplied.len()).ok_or(-22)?;
        for (line, bytes) in lines.iter_mut().zip(supplied) {
            // SAFETY: the caller borrows this line's UTF-8 bytes.
            *line = unsafe { bytes.utf8()? };
        }
        let icon = Icon::decode(config.icon).ok_or(-22)?;
        let choice = Choice::decode(config.default_choice).ok_or(-22)?;
        let message = Message::new(title, lines, icon, buttons, choice)?;
        *out = Owned::allocate(Dialog::Message(message))?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_destroy(handle: Handle) {
    // SAFETY: the caller consumes its unique live dialog handle.
    unsafe { Owned::<Dialog<'_>>::release(handle) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_info(handle: Handle, out: &mut Info) -> i64 {
    status(|| {
        // SAFETY: the caller borrows a live dialog.
        *out = unsafe { Owned::<Dialog<'_>>::get(handle)? }.describe();
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_draw(
    handle: Handle,
    frame: &Frame,
    renderer: &FontRendering,
) -> i64 {
    status(|| {
        if frame.width.checked_mul(frame.height) != Some(frame.len)
            || frame.len == 0
            || frame.len > isize::MAX as usize / size_of::<u32>()
            || frame.pixels.is_null()
            || !frame.pixels.is_aligned()
        {
            return Err(-22);
        }
        // SAFETY: these three disjoint exclusive borrows are live for this call.
        let (dialog, pixels, mut font) = unsafe {
            (
                Owned::<Dialog<'_>>::get(handle)?,
                slice::from_raw_parts_mut(frame.pixels, frame.len),
                Font::borrow_rendering(*renderer),
            )
        };
        match dialog {
            Dialog::Picker { picker, .. } => {
                picker.draw(pixels, (frame.width, frame.height), &mut font)
            }
            Dialog::Message(message) => {
                message.draw(pixels, (frame.width, frame.height), &mut font)
            }
        }
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_event(handle: Handle, event: &Event) -> i64 {
    let size = (event.width, event.height);
    // SAFETY: the caller borrows a live dialog for event processing.
    let Ok(dialog) = (unsafe { Owned::<Dialog<'_>>::get_mut(handle) }) else {
        return -22;
    };
    match dialog {
        Dialog::Picker { picker, pending } => {
            picker_event(pending, picker.event(size, event.op, event.a, event.b))
        }
        Dialog::Message(message) => match message.event(size, event.op, event.a, event.b) {
            Input::Stay => STAY,
            Input::Dismiss => DISMISS,
            Input::Select(choice) => SELECT + i64::from(choice as u32),
        },
    }
}

fn picker_event(pending: &mut Option<PickerAction>, event: Input<PickerAction>) -> i64 {
    // The window adapter may batch Configure, modifier and lock events after
    // selecting an action but before activation. Stay preserves that action.
    match event {
        Input::Stay => STAY,
        Input::Dismiss => {
            *pending = None;
            DISMISS
        }
        Input::Select(action) => {
            *pending = Some(action);
            SELECT
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_activate(
    handle: Handle,
    heartbeat: &Progress,
    out: &mut Handle,
) -> i64 {
    status(|| {
        *out = ptr::null_mut();
        // SAFETY: the caller borrows a live picker and heartbeat context.
        let (picker, pending) = unsafe { picker(handle)? };
        let action = pending.take().ok_or(-22)?;
        // SAFETY: the caller owns the live callback context for this activation.
        let heartbeat = unsafe { progress(heartbeat) };
        if let Some(selection) = picker.activate(action, heartbeat)? {
            *out = Owned::allocate(selection)?;
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_selection(
    handle: Handle,
    path: &mut Span<u8>,
    overwrite: &mut u32,
) -> i64 {
    status(|| {
        // SAFETY: the caller borrows a live selection and disjoint output records.
        let value = unsafe { Owned::<Selection>::get(handle)? };
        *path = value.path().into();
        *overwrite = u32::from(value.overwrite());
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_selection_destroy(handle: Handle) {
    // SAFETY: the caller consumes its unique live selection handle.
    unsafe { Owned::<Selection>::release(handle) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_tick(handle: Handle, now: u64, heartbeat: &Progress) -> i64 {
    // SAFETY: the caller borrows a live picker and heartbeat context.
    unsafe { picker(handle) }.map_or_else(
        |error| error,
        |(picker, _)| i64::from(picker.tick(now, &mut unsafe { progress(heartbeat) })),
    )
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_error(handle: Handle, error: i64) {
    // SAFETY: the caller borrows a live picker.
    if let Ok((picker, _)) = unsafe { picker(handle) } {
        picker.error(error);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_text(handle: Handle, property: u32, out: &mut Text) -> i64 {
    // SAFETY: the caller borrows a live picker and disjoint writable output.
    let Ok(Dialog::Picker { picker, .. }) = (unsafe { Owned::<Dialog<'_>>::get(handle) }) else {
        return -22;
    };
    let result = match property {
        TEXT_SELECTION => picker.text_selection(),
        REPLACEMENT_PATH => picker.replacement_path().map(|path| (path, 0)),
        _ => return -22,
    };
    *out = Text::default();
    if let Some((bytes, cursor)) = result {
        *out = Text {
            bytes: bytes.into(),
            cursor,
        };
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_edit(handle: Handle, action: u32, bytes: Span<u8>) -> i64 {
    status(|| {
        // SAFETY: the caller borrows a live picker and the input bytes.
        let (picker, _) = unsafe { picker(handle)? };
        match action {
            // SAFETY: the caller lends the editing input for this call.
            TEXT_REPLACE => picker.text_replace(unsafe { bytes.get()? })?,
            SELECT_ALL => picker.text_select_all(),
            REJECT_REPLACEMENT => picker.reject_replacement(),
            // SAFETY: the hint stays borrowed until replacement or destruction.
            SET_HINT => picker.set_hint(unsafe { bytes.utf8()? }),
            _ => return Err(-22),
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn gultall_ui_v1_focus(
    handle: Handle,
    width: usize,
    height: usize,
    point: u64,
) -> i64 {
    // SAFETY: the caller borrows a live picker.
    unsafe { picker(handle) }.map_or_else(
        |error| error,
        |(picker, _)| i64::from(picker.text_focus_at((width, height), point)),
    )
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    gultall_syscall::exit_status(127)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{WINDOW_CLOSE, WINDOW_KEY};
    use gultall_text::{Metrics, Raster};

    #[test]
    fn picker_retains_pending_action_across_batched_updates() {
        let mut pending = None;
        assert_eq!(
            picker_event(&mut pending, Input::Select(PickerAction::Accept)),
            SELECT
        );
        assert_eq!(picker_event(&mut pending, Input::Stay), STAY);
        assert_eq!(pending.take(), Some(PickerAction::Accept));
        assert_eq!(
            picker_event(&mut pending, Input::Select(PickerAction::Replace)),
            SELECT
        );
        assert_eq!(picker_event(&mut pending, Input::Dismiss), DISMISS);
        assert_eq!(pending, None);
    }

    #[test]
    fn custom_message_abi_keeps_all_eight_body_lines() {
        let (buttons, caption) = Buttons::CustomCancel("Publish").encode();
        let mut lines = [Span::from(&b"Text"[..]); 9];
        lines[0] = caption.unwrap().as_bytes().into();
        let mut config = MessageConfig {
            size: size_of::<MessageConfig>(),
            title: b"Review"[..].into(),
            lines: Span::default(),
            icon: Icon::Question as u32,
            buttons,
            default_choice: Choice::Custom as u32,
            reserved: 0,
        };
        let mut handle = ptr::null_mut();
        // SAFETY: all descriptors outlive the dialog.
        unsafe {
            assert_eq!(gultall_ui_v1_message_create(&config, &mut handle), -22);
            config.lines = lines.as_slice().into();
            assert_eq!(gultall_ui_v1_message_create(&config, &mut handle), 0);
            let mut info = Info::default();
            assert_eq!(gultall_ui_v1_info(handle, &mut info), 0);
            assert_eq!(info.height, 90 + 8 * 22);
            let event = Event {
                width: info.width,
                height: info.height,
                op: WINDOW_KEY,
                a: 28,
                b: 1,
            };
            assert_eq!(
                gultall_ui_v1_event(handle, &event),
                SELECT + i64::from(Choice::Custom as u32)
            );
            gultall_ui_v1_destroy(handle);
        }
    }

    #[test]
    fn message_abi_renders_and_reports_explicit_choices() {
        let message = MessageConfig {
            size: size_of::<MessageConfig>(),
            title: b"Paint"[..].into(),
            lines: Span::default(),
            icon: Icon::Question as u32,
            buttons: Buttons::DiscardCancel.encode().0,
            default_choice: Choice::Discard as u32,
            reserved: 0,
        };
        let mut handle = ptr::null_mut();
        // SAFETY: both records remain live through their uses.
        assert_eq!(
            unsafe { gultall_ui_v1_message_create(&message, &mut handle) },
            0
        );
        let mut info = Info::default();
        // SAFETY: the test owns the live dialog and separate info output.
        assert_eq!(unsafe { gultall_ui_v1_info(handle, &mut info) }, 0);
        assert_eq!((info.width, info.height), (448, 90));

        unsafe extern "C" fn metrics(_: Handle, _: u32, out: *mut Metrics) -> i32 {
            // SAFETY: the library provides a valid output record.
            unsafe {
                out.write(Metrics {
                    ascender: 12 * 64,
                    ..Metrics::default()
                })
            };
            0
        }
        unsafe extern "C" fn advance(_: Handle, _: u32, _: u32, out: *mut i32) -> i32 {
            // SAFETY: the library provides a valid output record.
            unsafe { out.write(8 * 64) };
            0
        }
        unsafe extern "C" fn glyph(_: Handle, _: u32, _: u32, out: *mut Raster) -> i32 {
            // SAFETY: the library provides a valid output record.
            unsafe {
                out.write(Raster {
                    left: 0,
                    top: 0,
                    advance: 8 * 64,
                    width: 0,
                    height: 0,
                    pitch: 0,
                    missing: 0,
                    coverage: ptr::null(),
                })
            };
            0
        }
        unsafe extern "C" fn covers(_: Handle, _: u32) -> u32 {
            1
        }

        let fake = FontRendering {
            context: ptr::null_mut(),
            metrics,
            advance,
            glyph,
            covers,
        };
        let mut pixels = std::vec![0; info.width * info.height];
        let mut frame = Frame {
            pixels: pixels.as_mut_ptr(),
            len: pixels.len(),
            width: info.width,
            height: info.height,
        };
        // SAFETY: the pixels, font callbacks and dialog are live for the draw.
        assert_eq!(unsafe { gultall_ui_v1_draw(handle, &frame, &fake) }, 0);
        assert!(pixels.iter().any(|&pixel| pixel != 0));
        frame.len -= 1;
        // SAFETY: the test lends the same memory with an invalid pixel count.
        assert_eq!(unsafe { gultall_ui_v1_draw(handle, &frame, &fake) }, -22);

        let mut event = Event {
            width: info.width,
            height: info.height,
            op: WINDOW_KEY,
            a: 28,
            b: 1,
        };
        // SAFETY: the test mutates one live dialog on its creating thread.
        assert_eq!(
            unsafe { gultall_ui_v1_event(handle, &event) },
            SELECT + i64::from(Choice::Discard as u32)
        );
        event.op = WINDOW_CLOSE;
        // SAFETY: both the dialog and borrowed event are live.
        assert_eq!(unsafe { gultall_ui_v1_event(handle, &event) }, DISMISS);
        // SAFETY: no outstanding views, and the test consumes its unique handle.
        unsafe { gultall_ui_v1_destroy(handle) };
    }
}
