//! Native-size artwork for settings windows, independent of the launcher's wire format.
use crate::{
    desktop::{Mapping, Result},
    dialog_paint::Paint,
};
use gultall_text::Surface;

pub(crate) const SIDE: usize = 48;
const BYTES: usize = SIDE * SIDE * 4;

/// One owned frame in straight RGBA. Decode once when opening the window.
pub(crate) struct Icon(Mapping);

impl Icon {
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        unsafe extern "C" {
            fn gultall_icon48_png(input: *const u8, len: usize, pixels: *mut u8) -> i32;
        }
        let frame = Mapping::new(BYTES)?;
        // SAFETY: the input stays live and the disjoint mapping has space for
        // exactly the 48×48 RGBA frame required by the decoder on success.
        let rc = unsafe { gultall_icon48_png(bytes.as_ptr(), bytes.len(), frame.ptr.as_ptr()) };
        if rc != 0 {
            return Err(i64::from(rc));
        }
        Ok(Self(frame))
    }

    pub(crate) fn draw(&self, paint: &mut Paint, x: usize, y: usize) -> Result<()> {
        let (w, h) = paint.size;
        // SAFETY: successful decoding initializes BYTES bytes and the owned
        // mapping remains immutable for the lifetime of this borrow.
        let rgba = unsafe { core::slice::from_raw_parts(self.0.ptr.as_ptr(), BYTES) };
        Surface::new(paint.pixels, w, h, w)?.draw_rgba((x as i64, y as i64), SIDE, rgba, SIDE);
        Ok(())
    }
}
