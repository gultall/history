//! Fallible lossless PNG encoding from dense little-endian display pixels.
//! The codec owns its output allocation until Png drops it.

use crate::desktop::{Mapping, Result};
use core::ptr::NonNull;

unsafe extern "C" {
    fn gultall_encode_rgb_png(
        rgb: *const u8,
        width: u32,
        height: u32,
        png: *mut *mut u8,
        length: *mut usize,
    ) -> i32;
    fn gultall_encode_rgba_png(
        rgba: *const u8,
        width: u32,
        height: u32,
        png: *mut *mut u8,
        length: *mut usize,
    ) -> i32;
    fn gultall_release_png(png: *mut u8);
}

pub(super) struct Png {
    ptr: NonNull<u8>,
    length: usize,
}

impl Png {
    #[allow(dead_code)] // Opaque Paint and screenshot source pixels.
    pub fn from_bgrx(width: u32, height: u32, bgrx: &[u8]) -> Result<Self> {
        let count = (width as usize).checked_mul(height as usize).ok_or(-22)?;
        if count == 0 || count.checked_mul(4) != Some(bgrx.len()) {
            return Err(-22);
        }
        let bytes = count * 3;
        let rgb = Mapping::new(bytes)?;
        // SAFETY: exclusive allocation of at least bytes initialized VM bytes.
        let rgb_bytes = unsafe { core::slice::from_raw_parts_mut(rgb.ptr.as_ptr(), bytes) };
        let (rgb_pixels, _) = rgb_bytes.as_chunks_mut::<3>();
        let (bgrx_pixels, _) = bgrx.as_chunks::<4>();
        for (dst, src) in rgb_pixels.iter_mut().zip(bgrx_pixels) {
            *dst = [src[2], src[1], src[0]];
        }
        let mut ptr = core::ptr::null_mut();
        let mut length = 0;
        // SAFETY: immutable dense RGB source and two disjoint writable outputs.
        // On error the bridge releases any partial result and clears the pointer.
        let rc = unsafe {
            gultall_encode_rgb_png(rgb.ptr.as_ptr(), width, height, &mut ptr, &mut length)
        };
        if rc < 0 {
            return Err(i64::from(rc));
        }
        Ok(Self {
            ptr: NonNull::new(ptr).ok_or(-5)?,
            length,
        })
    }

    #[allow(dead_code)] // Image Viewer snapshots decoder-owned premultiplied pixels.
    pub fn from_premultiplied_bgra(width: u32, height: u32, bgra: &[u8]) -> Result<Self> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n != 0 && n == bgra.len())
            .ok_or(-22)?;
        let rgba = Mapping::new(len)?;
        // SAFETY: exclusive destination mapping funded for all RGBA pixels.
        let pixels = unsafe { core::slice::from_raw_parts_mut(rgba.ptr.as_ptr(), len) };
        for (dst, &[b, g, r, a]) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(bgra.as_chunks::<4>().0)
        {
            let unpremultiply = |value: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(value) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            *dst = [unpremultiply(r), unpremultiply(g), unpremultiply(b), a];
        }
        let mut ptr = core::ptr::null_mut();
        let mut length = 0;
        // SAFETY: immutable complete RGBA input and disjoint private outputs.
        let rc = unsafe {
            gultall_encode_rgba_png(rgba.ptr.as_ptr(), width, height, &mut ptr, &mut length)
        };
        if rc < 0 {
            return Err(i64::from(rc));
        }
        Ok(Self {
            ptr: NonNull::new(ptr).ok_or(-5)?,
            length,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the live codec result is immutable and contains length bytes.
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.length) }
    }
}

impl Drop for Png {
    fn drop(&mut self) {
        // SAFETY: this unique owner releases the codec allocation exactly once.
        unsafe { gultall_release_png(self.ptr.as_ptr()) };
    }
}
