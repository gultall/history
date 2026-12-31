//! Owned handles to the single-threaded UTF-8 Oniguruma adapter.

use crate::desktop::Result;
use core::{ffi::c_void, ptr::NonNull};

pub(super) const CAPTURES: usize = 16;

#[repr(C)]
#[derive(Clone, Copy)]
struct Span {
    start: i32,
    end: i32,
}

#[derive(Clone, Copy)]
pub(super) struct Match([Span; CAPTURES]);

impl Match {
    pub(super) fn group(&self, group: usize) -> Option<core::ops::Range<usize>> {
        let span = self.0[group];
        (span.start >= 0).then_some(span.start as usize..span.end as usize)
    }
}

unsafe extern "C" {
    fn editor_regex_init() -> i32;
    fn editor_regex_compile(pattern: *const u8, len: usize, regex: *mut *mut c_void) -> i32;
    fn editor_regex_search(
        regex: *mut c_void,
        region: *mut c_void,
        line: *const u8,
        len: usize,
        start: usize,
        spans: *mut Span,
    ) -> i32;
    fn onig_name_to_group_numbers(
        regex: *mut c_void,
        name: *const u8,
        end: *const u8,
        groups: *mut *const i32,
    ) -> i32;
    fn onig_free(regex: *mut c_void);
    fn onig_region_new() -> *mut c_void;
    fn onig_region_free(region: *mut c_void, free_self: i32);
}

pub(super) struct Region(NonNull<c_void>);

impl Region {
    pub(super) fn new() -> Result<Self> {
        // SAFETY: the editor event thread is the only caller in the native process.
        // Host tests serialize grammar construction and matching.
        unsafe {
            if editor_regex_init() != 0 {
                return Err(-22);
            }
            NonNull::new(onig_region_new()).map(Self).ok_or(-12)
        }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: this handle uniquely owns a live region.
        unsafe { onig_region_free(self.0.as_ptr(), 1) }
    }
}

pub(super) struct Regex(NonNull<c_void>);

impl Regex {
    pub(super) fn compile(pattern: &[u8]) -> Result<Self> {
        let mut ptr = core::ptr::null_mut();
        // SAFETY: the pattern and output slot stay live for compilation.
        if unsafe { editor_regex_compile(pattern.as_ptr(), pattern.len(), &mut ptr) } != 0 {
            return Err(-22);
        }
        NonNull::new(ptr).map(Self).ok_or(-12)
    }

    pub(super) fn named_groups(&self, name: &[u8]) -> &[i32] {
        let mut groups = core::ptr::null();
        // SAFETY: name is a live counted byte span. Oniguruma owns the
        // returned array and retains it for the lifetime of the regex.
        unsafe {
            let count = onig_name_to_group_numbers(
                self.0.as_ptr(),
                name.as_ptr(),
                name.as_ptr().add(name.len()),
                &mut groups,
            );
            if count <= 0 {
                &[]
            } else {
                core::slice::from_raw_parts(groups, count as usize)
            }
        }
    }

    pub(super) fn search(
        &self,
        region: &mut Region,
        line: &str,
        start: usize,
    ) -> Result<Option<Match>> {
        debug_assert!(line.is_char_boundary(start));
        let mut matched = Match([Span { start: -1, end: -1 }; CAPTURES]);
        // SAFETY: the pattern and region are live and the UTF-8 input and
        // output array are valid until the synchronous search returns.
        match unsafe {
            editor_regex_search(
                self.0.as_ptr(),
                region.0.as_ptr(),
                line.as_ptr(),
                line.len(),
                start,
                matched.0.as_mut_ptr(),
            )
        } {
            1 => Ok(Some(matched)),
            0 => Ok(None),
            _ => Err(-22),
        }
    }
}

impl Drop for Regex {
    fn drop(&mut self) {
        // SAFETY: this handle uniquely owns a compiled expression.
        unsafe { onig_free(self.0.as_ptr()) }
    }
}
