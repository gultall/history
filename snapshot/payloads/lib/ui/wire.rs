//! M46b x86-64 System V dialog ABI. Mirror the public declarations in ui.h.

use core::{ffi::c_void, slice};

#[allow(dead_code)]
pub type Handle = *mut c_void;

#[repr(C)]
pub struct Span<T> {
    pub data: *const T,
    pub len: usize,
}

impl<T> Clone for Span<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Span<T> {}

impl<T> Default for Span<T> {
    fn default() -> Self {
        Self {
            data: core::ptr::null(),
            len: 0,
        }
    }
}

impl<T> From<&[T]> for Span<T> {
    fn from(value: &[T]) -> Self {
        Self {
            data: value.as_ptr(),
            len: value.len(),
        }
    }
}

impl<T> Span<T> {
    /// The caller owns this initialized range for the entire borrowed lifetime.
    pub unsafe fn get<'a>(self) -> Result<&'a [T], i64> {
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.data.is_null()
            || !self.data.is_aligned()
            || self.len > isize::MAX as usize / size_of::<T>()
        {
            return Err(-22);
        }
        // SAFETY: the caller supplies a live, initialized buffer of this length.
        Ok(unsafe { slice::from_raw_parts(self.data, self.len) })
    }

    #[cfg(ui_shared)]
    pub unsafe fn option<'a>(self) -> Result<Option<&'a [T]>, i64> {
        if self.data.is_null() && self.len == 0 {
            return Ok(None);
        }
        // SAFETY: same contract as get.
        unsafe { self.get() }.map(Some)
    }
}

#[cfg(ui_shared)]
impl Span<u8> {
    pub unsafe fn utf8<'a>(self) -> Result<&'a str, i64> {
        // SAFETY: the caller supplies a live, initialized buffer of this length.
        core::str::from_utf8(unsafe { self.get()? }).map_err(|_| -22)
    }
}

#[repr(C)]
pub struct Filter {
    pub label: Span<u8>,
    pub extensions: Span<Span<u8>>,
}

#[repr(C)]
pub struct Progress {
    pub context: *mut c_void,
    pub step: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
}

#[repr(C)]
pub struct PickerConfig {
    pub size: usize,
    pub kind: u64,
    pub title: Span<u8>,
    pub home: Span<u8>,
    pub initial: Span<u8>,
    pub name: Span<u8>,
    pub save_label: Span<u8>,
    pub save_extension: Span<u8>,
    pub filters: Span<Filter>,
}

#[repr(C)]
pub struct MessageConfig {
    pub size: usize,
    pub title: Span<u8>,
    pub lines: Span<Span<u8>>,
    pub icon: u32,
    pub buttons: u32,
    pub default_choice: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Info {
    pub title: Span<u8>,
    pub icon: Span<u8>,
    pub width: usize,
    pub height: usize,
}

#[repr(C)]
#[derive(Default)]
pub struct Text {
    pub bytes: Span<u8>,
    pub cursor: usize,
}

#[repr(C)]
pub struct Event {
    pub width: usize,
    pub height: usize,
    pub op: u64,
    pub a: u64,
    pub b: u64,
}

#[repr(C)]
pub struct Frame {
    pub pixels: *mut u32,
    pub len: usize,
    pub width: usize,
    pub height: usize,
}

pub const OPEN: u64 = 0;
pub const SAVE: u64 = 1;
pub const DIRECTORY: u64 = 2;
pub const FOLDER_FILES: u64 = 3;

#[cfg(ui_shared)]
pub const STAY: i64 = 0;
pub const DISMISS: i64 = 1;
pub const SELECT: i64 = 2;

pub const TEXT_SELECTION: u32 = 0;
pub const REPLACEMENT_PATH: u32 = 1;
pub const TEXT_REPLACE: u32 = 0;
pub const SELECT_ALL: u32 = 1;
pub const REJECT_REPLACEMENT: u32 = 2;
pub const SET_HINT: u32 = 3;
