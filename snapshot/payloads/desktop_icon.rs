//! PNG decoding shared by the shell catalog and compositor window decoration.

use crate::{desktop::Result, shell_protocol::ICON_SIDE};

/// Straight alpha, 0xAARRGGBB.
pub(super) fn decode_into(bytes: &[u8], pixels: &mut [u32; ICON_SIDE * ICON_SIDE]) -> Result<()> {
    unsafe extern "C" {
        fn gultall_launcher_png(bytes: *const u8, length: usize, pixels: *mut u32) -> i32;
    }
    // SAFETY: input and output are live, independent ranges and the
    // decoder writes at most ICON_SIDE squared pixels.
    let result = unsafe { gultall_launcher_png(bytes.as_ptr(), bytes.len(), pixels.as_mut_ptr()) };
    if result != 0 {
        return Err(i64::from(result));
    }
    Ok(())
}
