//! Shared native image decoder. A frame is a top-down, tightly packed slice
//! of premultiplied ARGB words (BGRA bytes on the native little-endian target).
//! Decoder and frame storage belong to the calling continuation.
use crate::{
    desktop::{Mapping, Result},
    fs,
};
use core::{ffi::c_void, ptr::NonNull};
use gultall_syscall as p;

const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

#[repr(C)]
struct Frame {
    pixels: *const u32,
    width: u32,
    height: u32,
    delay_ms: u32,
}

impl Frame {
    fn empty() -> Self {
        Self {
            pixels: core::ptr::null(),
            width: 0,
            height: 0,
            delay_ms: 0,
        }
    }
}

unsafe extern "C" {
    fn image_open_bounded(
        bytes: *const u8,
        len: usize,
        animate: bool,
        max_side: u32,
        decoder: *mut *mut c_void,
        frame: *mut Frame,
    ) -> i32;
    fn image_advance(decoder: *mut c_void, bytes: *const u8, len: usize, frame: *mut Frame) -> i32;
    fn image_close(decoder: *mut c_void);
}

/// An owned image and, for timed GIF playback, its immutable encoded bytes.
/// An unsuccessful advance invalidates the displayed image. Open a fresh
/// decoder to retry. Each decoder can be used independently.
pub(crate) struct Image {
    decoder: NonNull<c_void>,
    frame: Frame,
    encoded: Option<(Mapping, usize)>,
}

// SAFETY: decoder allocations and the input mapping are uniquely owned.
// Native decoding has no thread-local state and access requires an exclusive
// borrow for mutation, so ownership can transfer to a different thread.
unsafe impl Send for Image {}

impl Image {
    /// Decode only the first usable frame from a caller-owned memory slice.
    /// The decoder never retains a pointer to the supplied bytes.
    #[allow(dead_code)] // Available to wallpaper, icons and Paint.
    pub(crate) fn first_frame(bytes: &[u8]) -> Result<Self> {
        Self::decode(bytes, false, u32::MAX)
    }

    /// Open an ordinary VFS regular file with the current process's authority.
    /// A short read is an error. Non-GIF encodings release their source storage
    /// after decoding the first frame.
    pub(crate) fn open(path: &[u8]) -> Result<Self> {
        Self::open_path(path, true, false)
    }

    /// Open a regular file and decode just the first frame, retaining no
    /// playback state or encoded bytes, even for an animated GIF.
    #[allow(dead_code)] // Used by static image consumers.
    pub(crate) fn open_still(path: &[u8]) -> Result<Self> {
        Self::open_path(path, false, false)
    }

    /// Open a PNG without accepting another format under the requested path.
    #[allow(dead_code)]
    pub(crate) fn open_png(path: &[u8]) -> Result<Self> {
        Self::open_path(path, false, true)
    }

    fn open_path(path: &[u8], animate: bool, png_only: bool) -> Result<Self> {
        let file = fs::open(path, 0, p::FS_READ | p::FS_METADATA, None)?;
        let info = fs::stat(&file)?;
        if info.kind != p::FS_FILE_KIND || info.bytes == 0 {
            return Err(-74);
        }
        let len = usize::try_from(info.bytes)
            .ok()
            .filter(|&len| len <= MAX_FILE_BYTES)
            .ok_or(-27)?;
        let mapping = Mapping::new(len)?;
        // SAFETY: the fresh private mapping covers len bytes and is exclusively
        // borrowed here for the duration of the reads and initial decode.
        let bytes = unsafe { core::slice::from_raw_parts_mut(mapping.ptr.as_ptr(), len) };
        let mut offset = 0;
        while offset < len {
            let limit = (offset + 64 * 1024).min(len);
            let n = fs::read(&file, offset, &mut bytes[offset..limit])?;
            if n == 0 {
                return Err(-5);
            }
            offset += n;
        }
        if png_only && !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(-74);
        }
        let mut image = Self::decode(bytes, animate, u32::MAX)?;
        if image.frame.delay_ms != 0 {
            image.encoded = Some((mapping, len));
        }
        Ok(image)
    }

    /// Decode a bounded first-frame canvas for a small image consumer.
    #[allow(dead_code)]
    pub(crate) fn first_frame_bounded(bytes: &[u8], max_side: u32) -> Result<Self> {
        Self::decode(bytes, false, max_side)
    }

    fn decode(bytes: &[u8], animate: bool, max_side: u32) -> Result<Self> {
        let mut frame = Frame::empty();
        let mut raw = core::ptr::null_mut();
        // SAFETY: bytes remain immutable through the call and both outputs
        // are exclusive. Success transfers ownership of the native decoder.
        let rc = unsafe {
            image_open_bounded(
                bytes.as_ptr(),
                bytes.len(),
                animate,
                max_side,
                &mut raw,
                &mut frame,
            )
        };
        if rc < 0 {
            return Err(i64::from(rc));
        }
        Ok(Self {
            decoder: NonNull::new(raw).ok_or(-5)?,
            frame,
            encoded: None,
        })
    }

    pub(crate) fn size(&self) -> (usize, usize) {
        (self.frame.width as usize, self.frame.height as usize)
    }

    pub(crate) fn pixels(&self) -> &[u32] {
        let (w, h) = self.size();
        if w == 0 {
            return &[];
        }
        // SAFETY: C publishes a completely decoded frame of these dimensions.
        // Its pixels remain valid until the next exclusive advance or Drop.
        unsafe { core::slice::from_raw_parts(self.frame.pixels, w * h) }
    }

    pub(crate) fn delay_ns(&self) -> Option<u64> {
        (self.frame.delay_ms != 0).then_some(u64::from(self.frame.delay_ms) * 1_000_000)
    }

    pub(crate) fn advance(&mut self) -> Result<bool> {
        let Some((mapping, len)) = &self.encoded else {
            return Ok(false);
        };
        // SAFETY: this exclusive borrow owns the live decoder and the same
        // immutable encoded byte snapshot used at open. No frame is borrowed.
        let rc = unsafe {
            image_advance(
                self.decoder.as_ptr(),
                mapping.ptr.as_ptr(),
                *len,
                &mut self.frame,
            )
        };
        if rc < 0 {
            self.frame = Frame::empty();
            self.encoded = None;
            return Err(i64::from(rc));
        }
        if rc == 0 {
            self.frame.delay_ms = 0;
            self.encoded = None;
        }
        Ok(rc != 0)
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: this is the unique native owner and no frame borrow survives.
        unsafe { image_close(self.decoder.as_ptr()) };
    }
}
