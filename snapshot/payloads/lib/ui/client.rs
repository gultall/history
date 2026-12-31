//! The Rust app-facing adapter for the M46b C dialog ABI.

use super::{Buttons, Choice, Icon, Input, Mode, Result, buffer::Buffer, wire::*};
use core::{ffi::c_void, marker::PhantomData, ptr};
use gultall_text::{Font, FontRendering};

unsafe extern "C" {
    fn gultall_ui_v1_picker_create(
        config: &PickerConfig,
        heartbeat: &Progress,
        out: &mut Handle,
    ) -> i64;
    fn gultall_ui_v1_message_create(config: &MessageConfig, out: &mut Handle) -> i64;
    fn gultall_ui_v1_destroy(handle: Handle);
    fn gultall_ui_v1_info(handle: Handle, out: &mut Info) -> i64;
    fn gultall_ui_v1_draw(handle: Handle, frame: &Frame, renderer: &FontRendering) -> i64;
    fn gultall_ui_v1_event(handle: Handle, event: &Event) -> i64;
    fn gultall_ui_v1_activate(handle: Handle, heartbeat: &Progress, out: &mut Handle) -> i64;
    fn gultall_ui_v1_selection(handle: Handle, path: &mut Span<u8>, overwrite: &mut u32) -> i64;
    fn gultall_ui_v1_selection_destroy(handle: Handle);
    fn gultall_ui_v1_tick(handle: Handle, now: u64, heartbeat: &Progress) -> i64;
    fn gultall_ui_v1_error(handle: Handle, error: i64);
    fn gultall_ui_v1_text(handle: Handle, property: u32, out: &mut Text) -> i64;
    fn gultall_ui_v1_edit(handle: Handle, action: u32, bytes: Span<u8>) -> i64;
    fn gultall_ui_v1_focus(handle: Handle, width: usize, height: usize, point: u64) -> i64;
}

fn status(code: i64) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(code) }
}

fn with_progress<F: FnMut() -> Result<()>, T>(
    progress: &mut F,
    use_descriptor: impl FnOnce(&Progress) -> T,
) -> T {
    unsafe extern "C" fn call<F: FnMut() -> Result<()>>(context: *mut c_void) -> i64 {
        // SAFETY: the synchronous library call exclusively borrows a live closure.
        (unsafe { &mut *context.cast::<F>() })().err().unwrap_or(0)
    }
    use_descriptor(&Progress {
        context: ptr::from_mut(progress).cast(),
        step: Some(call::<F>),
    })
}

struct Dialog<'a> {
    handle: Handle,
    title: &'a str,
    info: Info,
}

impl<'a> Dialog<'a> {
    fn new(handle: Handle, title: &'a str) -> Result<Self> {
        let mut dialog = Self {
            handle,
            title,
            info: Info::default(),
        };
        // SAFETY: this dialog exclusively owns the live handle, plus writable info.
        status(unsafe { gultall_ui_v1_info(handle, &mut dialog.info) })?;
        Ok(dialog)
    }

    fn size(&self) -> (usize, usize) {
        (self.info.width, self.info.height)
    }

    fn draw(&self, pixels: &mut [u32], size: (usize, usize), font: &mut Font) -> Result<()> {
        let frame = Frame {
            pixels: pixels.as_mut_ptr(),
            len: pixels.len(),
            width: size.0,
            height: size.1,
        };
        // SAFETY: the frame and font are borrowed exclusively during this call.
        status(unsafe { gultall_ui_v1_draw(self.handle, &frame, &font.rendering()) })
    }

    fn event(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> i64 {
        let event = Event {
            width: size.0,
            height: size.1,
            op,
            a,
            b,
        };
        // SAFETY: this adapter exclusively owns the live dialog.
        unsafe { gultall_ui_v1_event(self.handle, &event) }
    }
}

impl Drop for Dialog<'_> {
    fn drop(&mut self) {
        // SAFETY: this adapter destroys its unique handle before borrowed inputs.
        unsafe { gultall_ui_v1_destroy(self.handle) };
    }
}

/// Proof that this picker has an activation pending in the shared library.
#[derive(Clone, Copy)]
pub struct PickerAction(());

/// File picker adapter. The provider owns all dialog and directory state.
pub struct Picker<'a> {
    dialog: Dialog<'a>,
    // Both arrays have stable page-backed storage until after dialog destruction.
    _filters: Buffer<super::wire::Filter>,
    _extensions: Buffer<Span<u8>>,
    directory: bool,
    _borrowed: PhantomData<&'a [u8]>,
}

impl<'a> Picker<'a> {
    pub fn new(
        title: &'a str,
        mode: Mode<'a>,
        home: Option<&'a [u8]>,
        initial: Option<&[u8]>,
        name: &[u8],
        progress: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let (kind, filters, label, extension) = match mode {
            Mode::Open => (OPEN, &[][..], "", ""),
            Mode::OpenFiltered(filters) => (OPEN, filters, "", ""),
            Mode::Save(label, extension) => (SAVE, &[][..], label, extension),
            Mode::Directory => (DIRECTORY, &[][..], "", ""),
        };
        let mut encoded = Buffer::new();
        let mut extensions = Buffer::new();
        let total = filters
            .iter()
            .try_fold(0usize, |sum, filter| {
                sum.checked_add(filter.extensions.len())
            })
            .ok_or(-12)?;
        encoded.reserve(filters.len())?;
        extensions.reserve(total)?;
        for filter in filters {
            let at = extensions.len();
            for &extension in filter.extensions {
                extensions.push(extension.into());
            }
            encoded.push(super::wire::Filter {
                label: filter.label.as_bytes().into(),
                extensions: extensions[at..].into(),
            });
        }
        let config = PickerConfig {
            size: size_of::<PickerConfig>(),
            kind,
            title: title.as_bytes().into(),
            home: home.map(Span::from).unwrap_or_default(),
            initial: initial.map(Span::from).unwrap_or_default(),
            name: name.into(),
            save_label: label.as_bytes().into(),
            save_extension: extension.as_bytes().into(),
            filters: (&*encoded).into(),
        };
        let dialog = Self::create(title, &config, progress)?;
        Ok(Self {
            dialog,
            _filters: encoded,
            _extensions: extensions,
            directory: kind == DIRECTORY,
            _borrowed: PhantomData,
        })
    }

    pub fn in_folder(
        title: &'a str,
        folder: &[u8],
        progress: impl FnMut() -> Result<()>,
    ) -> Result<Self> {
        let config = PickerConfig {
            size: size_of::<PickerConfig>(),
            kind: FOLDER_FILES,
            title: title.as_bytes().into(),
            home: Span::default(),
            initial: folder.into(),
            name: Span::default(),
            save_label: Span::default(),
            save_extension: Span::default(),
            filters: Span::default(),
        };
        Ok(Self {
            dialog: Self::create(title, &config, progress)?,
            _filters: Buffer::new(),
            _extensions: Buffer::new(),
            directory: false,
            _borrowed: PhantomData,
        })
    }

    fn create(
        title: &'a str,
        config: &PickerConfig,
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<Dialog<'a>> {
        let mut handle = ptr::null_mut();
        // SAFETY: config is fully initialized; retained data outlives Dialog.
        status(with_progress(&mut progress, |callback| unsafe {
            gultall_ui_v1_picker_create(config, callback, &mut handle)
        }))?;
        Dialog::new(handle, title)
    }

    pub fn with_hint(mut self, hint: &'a str) -> Self {
        let _ = self.edit(SET_HINT, hint.as_bytes());
        self
    }

    pub fn title(&self) -> &[u8] {
        self.dialog.title.as_bytes()
    }

    pub fn icon(&self) -> &'static [u8] {
        // The app's window adapter accepts a static icon. Use source assets
        // owned by the client itself, rather than extending a DSO borrow.
        crate::model::picker_icon(self.directory)
    }

    pub fn size(&self) -> (usize, usize) {
        self.dialog.size()
    }

    pub fn draw(&self, pixels: &mut [u32], size: (usize, usize), font: &mut Font) -> Result<()> {
        self.dialog.draw(pixels, size, font)
    }

    pub fn event(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<PickerAction> {
        match self.dialog.event(size, op, a, b) {
            SELECT => Input::Select(PickerAction(())),
            DISMISS => Input::Dismiss,
            _ => Input::Stay,
        }
    }

    pub fn activate(
        &mut self,
        _action: PickerAction,
        mut progress: impl FnMut() -> Result<()>,
    ) -> Result<Option<Selection>> {
        let mut handle = ptr::null_mut();
        // SAFETY: picker and callback are live and borrowed for this call only.
        status(with_progress(&mut progress, |callback| unsafe {
            gultall_ui_v1_activate(self.dialog.handle, callback, &mut handle)
        }))?;
        if handle.is_null() {
            Ok(None)
        } else {
            Selection::new(handle).map(Some)
        }
    }

    pub fn tick(&mut self, now: u64, progress: &mut impl FnMut() -> Result<()>) -> bool {
        // SAFETY: the callback and picker remain live for this synchronous call.
        with_progress(progress, |callback| unsafe {
            gultall_ui_v1_tick(self.dialog.handle, now, callback) == 1
        })
    }

    pub fn error(&mut self, error: i64) {
        // SAFETY: the dialog is uniquely owned.
        unsafe { gultall_ui_v1_error(self.dialog.handle, error) };
    }

    pub fn replacement_path(&self) -> Option<&[u8]> {
        self.text(REPLACEMENT_PATH).map(|(bytes, _)| bytes)
    }

    pub fn reject_replacement(&mut self) {
        let _ = self.edit(REJECT_REPLACEMENT, &[]);
    }

    pub fn text_selection(&self) -> Option<(&[u8], usize)> {
        self.text(TEXT_SELECTION)
    }

    fn text(&self, property: u32) -> Option<(&[u8], usize)> {
        let mut text = Text::default();
        // SAFETY: we immediately bind the returned view to our shared borrow.
        if unsafe { gultall_ui_v1_text(self.dialog.handle, property, &mut text) } != 1 {
            return None;
        }
        // SAFETY: provider preserves the view until next mutation; it is excluded
        // by the returned shared borrow.
        Some((unsafe { text.bytes.get() }.ok()?, text.cursor))
    }

    pub fn text_replace(&mut self, text: &[u8]) -> Result<()> {
        self.edit(TEXT_REPLACE, text)
    }

    fn edit(&mut self, action: u32, bytes: &[u8]) -> Result<()> {
        // SAFETY: live picker, counted input; only SET_HINT retains its input.
        status(unsafe { gultall_ui_v1_edit(self.dialog.handle, action, bytes.into()) })
    }

    pub fn text_select_all(&mut self) {
        let _ = self.edit(SELECT_ALL, &[]);
    }

    pub fn text_focus_at(&mut self, size: (usize, usize), point: u64) -> bool {
        // SAFETY: the live picker is uniquely owned.
        unsafe { gultall_ui_v1_focus(self.dialog.handle, size.0, size.1, point) == 1 }
    }
}

/// An independent selected pathname and explicit overwrite permission.
pub struct Selection {
    handle: Handle,
    path: Span<u8>,
    overwrite: u32,
}

impl Selection {
    fn new(handle: Handle) -> Result<Self> {
        let mut selection = Self {
            handle,
            path: Span::default(),
            overwrite: 0,
        };
        // SAFETY: the returned handle owns the path behind this output.
        status(unsafe {
            gultall_ui_v1_selection(handle, &mut selection.path, &mut selection.overwrite)
        })?;
        Ok(selection)
    }

    pub fn path(&self) -> &[u8] {
        // SAFETY: the owned handle preserves the returned view until drop.
        unsafe { self.path.get() }.unwrap_or_default()
    }

    pub fn overwrite(&self) -> bool {
        self.overwrite == 1
    }
}

impl Drop for Selection {
    fn drop(&mut self) {
        // SAFETY: the adapter uniquely owns this selection.
        unsafe { gultall_ui_v1_selection_destroy(self.handle) };
    }
}

/// Owner-modal message with borrowed title and lines.
pub struct Message<'a> {
    dialog: Dialog<'a>,
    _lines: PhantomData<&'a str>,
}

impl<'a> Message<'a> {
    pub fn new(
        title: &'a str,
        lines: &[&'a str],
        icon: Icon,
        buttons: Buttons<'a>,
        default: Choice,
    ) -> Result<Self> {
        let (buttons, custom) = buttons.encode();
        let mut encoded = [Span::default(); 9];
        let count = lines
            .len()
            .checked_add(usize::from(custom.is_some()))
            .ok_or(-22)?;
        let encoded = encoded.get_mut(..count).ok_or(-22)?;
        for (encoded, line) in encoded
            .iter_mut()
            .zip(custom.into_iter().chain(lines.iter().copied()))
        {
            *encoded = line.as_bytes().into();
        }
        let config = MessageConfig {
            size: size_of::<MessageConfig>(),
            title: title.as_bytes().into(),
            lines: (&*encoded).into(),
            icon: icon as u32,
            buttons,
            default_choice: default as u32,
            reserved: 0,
        };
        let mut handle = ptr::null_mut();
        // SAFETY: descriptors are live for the call; retained text outlives Message.
        status(unsafe { gultall_ui_v1_message_create(&config, &mut handle) })?;
        Ok(Self {
            dialog: Dialog::new(handle, title)?,
            _lines: PhantomData,
        })
    }

    pub fn title(&self) -> &[u8] {
        self.dialog.title.as_bytes()
    }

    pub fn size(&self) -> (usize, usize) {
        self.dialog.size()
    }

    pub fn draw(&self, pixels: &mut [u32], size: (usize, usize), font: &mut Font) -> Result<()> {
        self.dialog.draw(pixels, size, font)
    }

    pub fn event(&mut self, size: (usize, usize), op: u64, a: u64, b: u64) -> Input<Choice> {
        match self.dialog.event(size, op, a, b) {
            DISMISS => Input::Dismiss,
            event if event >= SELECT => {
                Choice::decode((event - SELECT) as u32).map_or(Input::Stay, Input::Select)
            }
            _ => Input::Stay,
        }
    }
}
