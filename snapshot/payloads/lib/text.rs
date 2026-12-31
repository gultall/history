#![no_std]

//! Userspace TrueType text. Coordinates and clip bounds are in pixels. Metrics
//! and advances use signed 26.6 pixels. A font owns its VFS copy and cache.
//! The caller runs font operations on a thread with a 128 KiB stack.

use core::{ffi::c_void, ptr::NonNull, slice};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Metrics {
    pub ascender: i32,
    pub descender: i32,
    pub height: i32,
    pub max_advance: i32,
    pub monospace: u32,
}

impl Metrics {
    pub fn monospace(&self) -> bool {
        self.monospace != 0
    }
}

#[repr(C)]
pub struct Raster {
    pub left: i32,
    pub top: i32,
    pub advance: i32,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub missing: u32,
    pub coverage: *const u8,
}

/// Read-only rendering operations over a context borrowed by a dialog draw.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FontRendering {
    pub context: *mut c_void,
    pub metrics: unsafe extern "C" fn(*mut c_void, u32, *mut Metrics) -> i32,
    pub advance: unsafe extern "C" fn(*mut c_void, u32, u32, *mut i32) -> i32,
    pub glyph: unsafe extern "C" fn(*mut c_void, u32, u32, *mut Raster) -> i32,
    pub covers: unsafe extern "C" fn(*mut c_void, u32) -> u32,
}

unsafe extern "C" fn native_covers(context: *mut c_void, scalar: u32) -> u32 {
    // SAFETY: the render callback forwards the live font and Unicode scalar.
    u32::from(unsafe { gultall_font_covers(context, scalar) })
}

#[repr(C)]
#[derive(Default)]
struct CatalogBuffer {
    data: *mut u8,
    length: usize,
    capacity: usize,
}

unsafe extern "C" {
    fn gultall_font_open_default(work: usize, cache: usize, output: *mut *mut c_void) -> i32;
    fn gultall_font_open_chrome(
        work: usize,
        cache: usize,
        output: *mut *mut c_void,
        natural_scroll: *mut bool,
    ) -> i32;
    fn gultall_font_list(output: *mut CatalogBuffer) -> i32;
    fn gultall_font_list_free(buffer: *mut CatalogBuffer);
    fn gultall_font_open(
        path: *const u8,
        length: usize,
        work_bytes: usize,
        cache_bytes: usize,
        output: *mut *mut c_void,
    ) -> i32;
    fn gultall_font_close(font: *mut c_void);
    fn gultall_font_get_metrics(font: *mut c_void, px: u32, output: *mut Metrics) -> i32;
    fn gultall_font_get_glyph(font: *mut c_void, px: u32, scalar: u32, output: *mut Raster) -> i32;
    fn gultall_font_covers(font: *mut c_void, scalar: u32) -> bool;
    fn gultall_font_get_advance(font: *mut c_void, px: u32, scalar: u32, output: *mut i32) -> i32;
    fn gultall_font_cache_bytes(font: *const c_void) -> usize;
    fn gultall_font_clear_cache(font: *mut c_void);
}

/// Errors use Gultall's negative errno values. In particular allocation may
/// return -12, and an invalid or unsupported font or glyph may return -74.
pub type Result<T> = core::result::Result<T, i32>;

fn check(status: i32) -> Result<()> {
    if status == 0 { Ok(()) } else { Err(status) }
}

struct FontMaintenance {
    close: unsafe extern "C" fn(*mut c_void),
    cache_bytes: unsafe extern "C" fn(*const c_void) -> usize,
    clear_cache: unsafe extern "C" fn(*mut c_void),
}

static NATIVE_MAINTENANCE: FontMaintenance = FontMaintenance {
    close: gultall_font_close,
    cache_bytes: gultall_font_cache_bytes,
    clear_cache: gultall_font_clear_cache,
};

pub struct Font {
    rendering: FontRendering,
    maintenance: Option<&'static FontMaintenance>,
}

impl Font {
    fn native(context: *mut c_void) -> Result<Self> {
        Ok(Self {
            rendering: FontRendering {
                context: NonNull::new(context).ok_or(-5)?.as_ptr(),
                metrics: gultall_font_get_metrics,
                advance: gultall_font_get_advance,
                glyph: gultall_font_get_glyph,
                covers: native_covers,
            },
            maintenance: Some(&NATIVE_MAINTENANCE),
        })
    }

    /// Borrow this face for one synchronous rendering call.
    ///
    /// # Safety
    /// Use the callback context only before the exclusive font borrow ends.
    pub unsafe fn rendering(&mut self) -> FontRendering {
        self.rendering
    }

    /// Adapt the caller's rendering callbacks for a single draw.
    ///
    /// # Safety
    /// All callbacks must follow the native font rendering contract and remain
    /// valid, with exclusive access to their context, until the returned
    /// adapter is dropped. The adapter never releases the context.
    pub unsafe fn borrow_rendering(rendering: FontRendering) -> Self {
        Self {
            rendering,
            maintenance: None,
        }
    }

    /// Resolve the system-wide UI default in /etc/fonts.jsonc through the VFS.
    pub fn open_default(work: usize, cache: usize) -> Result<Self> {
        let mut font = core::ptr::null_mut();
        // SAFETY: exclusive writable result, owned by Font on success.
        check(unsafe { gultall_font_open_default(work, cache, &mut font) })?;
        Self::native(font)
    }

    /// Resolve the compositor override, with the system default as inheritance.
    pub fn open_chrome(work: usize, cache: usize, natural_scroll: &mut bool) -> Result<Self> {
        let mut font = core::ptr::null_mut();
        // SAFETY: disjoint exclusive outputs. Font owns the returned face on success.
        check(unsafe { gultall_font_open_chrome(work, cache, &mut font, natural_scroll) })?;
        Self::native(font)
    }

    /// The work and cache limits charge actual committed VM pages. A zero
    /// cache limit disables retention. Characters absent from the Unicode
    /// cmap are measured and drawn using glyph zero, with a missing indicator.
    pub fn open(path: &[u8], work_bytes: usize, cache_bytes: usize) -> Result<Self> {
        let mut font = core::ptr::null_mut();
        // SAFETY: the call reads the counted path and writes a separate output.
        check(unsafe {
            gultall_font_open(
                path.as_ptr(),
                path.len(),
                work_bytes,
                cache_bytes,
                &mut font,
            )
        })?;
        Self::native(font)
    }

    pub fn metrics(&mut self, px: u32) -> Result<Metrics> {
        let mut metrics = Metrics::default();
        // SAFETY: exclusive live font and disjoint writable C-layout output.
        check(unsafe { (self.rendering.metrics)(self.rendering.context, px, &mut metrics) })?;
        Ok(metrics)
    }

    /// Reports whether the Unicode cmap maps this scalar to a real glyph.
    /// The query does not rasterize the glyph or populate the mask cache.
    pub fn covers(&mut self, scalar: char) -> bool {
        // SAFETY: exclusive live font and a Unicode scalar value.
        unsafe { (self.rendering.covers)(self.rendering.context, scalar as u32) != 0 }
    }

    pub fn advance(&mut self, px: u32, scalar: char) -> Result<i32> {
        let mut advance = 0;
        // SAFETY: exclusive live font and disjoint writable output.
        check(unsafe {
            (self.rendering.advance)(self.rendering.context, px, scalar as u32, &mut advance)
        })?;
        Ok(advance)
    }

    /// Measures a single line in 26.6 pixels, without populating the mask cache.
    pub fn measure(&mut self, px: u32, text: &str) -> Result<i64> {
        text.chars().try_fold(0i64, |pen, scalar| {
            pen.checked_add(i64::from(self.advance(px, scalar)?))
                .ok_or(-75)
        })
    }

    pub fn glyph(&mut self, px: u32, scalar: char) -> Result<Glyph<'_>> {
        let mut raster = core::mem::MaybeUninit::<Raster>::uninit();
        // SAFETY: exclusive live font and disjoint writable C-layout output.
        check(unsafe {
            (self.rendering.glyph)(
                self.rendering.context,
                px,
                scalar as u32,
                raster.as_mut_ptr(),
            )
        })?;
        // SAFETY: success initializes all fields.
        let raster = unsafe { raster.assume_init() };
        let length = if raster.width == 0 || raster.height == 0 {
            0
        } else {
            (raster.pitch as usize)
                .checked_mul(raster.height as usize)
                .filter(|&n| n <= isize::MAX as usize)
                .ok_or(-75)?
        };
        if length != 0 && (raster.coverage.is_null() || raster.pitch < raster.width) {
            return Err(-22);
        }
        let coverage = if length == 0 {
            &[]
        } else {
            // SAFETY: the native library provides length valid mask bytes until
            // the next operation. This borrow prevents mutation and destruction.
            unsafe { slice::from_raw_parts(raster.coverage, length) }
        };
        Ok(Glyph { raster, coverage })
    }

    pub fn cache_bytes(&self) -> usize {
        if let Some(native) = self.maintenance {
            // SAFETY: shared observation of a live font; the mask stays valid.
            unsafe { (native.cache_bytes)(self.rendering.context) }
        } else {
            0
        }
    }

    pub fn clear_cache(&mut self) {
        if let Some(native) = self.maintenance {
            // SAFETY: exclusive live font, with no borrows of retained masks.
            unsafe { (native.clear_cache)(self.rendering.context) };
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        if let Some(native) = self.maintenance {
            // SAFETY: unique owner releases once after all borrows end.
            unsafe { (native.close)(self.rendering.context) };
        }
    }
}

/// Owned snapshot of regular .ttf paths enumerated in /usr/fonts. VFS names
/// are counted bytes. A file may change or disappear before it is opened.
pub struct FontFiles(CatalogBuffer);

impl FontFiles {
    pub fn read() -> Result<Self> {
        let mut buffer = CatalogBuffer::default();
        // SAFETY: exclusive writable structure; C retains no pointer to it.
        check(unsafe { gultall_font_list(&mut buffer) })?;
        Ok(Self(buffer))
    }

    pub fn paths(&self) -> impl Iterator<Item = &[u8]> {
        let bytes = if self.0.length == 0 {
            &[]
        } else {
            // SAFETY: the owned mapping contains length initialized bytes.
            unsafe { slice::from_raw_parts(self.0.data, self.0.length) }
        };
        bytes
            .split(|&byte| byte == 0)
            .filter(|path| !path.is_empty())
    }
}

impl Drop for FontFiles {
    fn drop(&mut self) {
        // SAFETY: unique owner of this exact C-created mapping.
        unsafe { gultall_font_list_free(&mut self.0) };
    }
}

pub struct Glyph<'a> {
    raster: Raster,
    coverage: &'a [u8],
}

impl Glyph<'_> {
    pub fn advance(&self) -> i32 {
        self.raster.advance
    }

    /// Includes raster row padding. Empty glyphs have zero mask bytes.
    pub fn mask_bytes(&self) -> usize {
        self.coverage.len()
    }

    pub fn missing(&self) -> bool {
        self.raster.missing != 0
    }
}

/// Mutable XRGB8888 client surface. Width and height define the clip box.
/// The backing slice may contain padding at the end of each row.
pub struct Surface<'a> {
    pixels: &'a mut [u32],
    width: i64,
    height: i64,
    stride: usize,
}

impl<'a> Surface<'a> {
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize, stride: usize) -> Result<Self> {
        let required = height
            .saturating_sub(1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(width));
        if width > stride || (height != 0 && required.is_none_or(|n| n > pixels.len())) {
            return Err(-22);
        }
        Ok(Self {
            pixels,
            width: i64::try_from(width).map_err(|_| -22)?,
            height: i64::try_from(height).map_err(|_| -22)?,
            stride,
        })
    }

    /// Fill a rectangle clipped to this surface, including negative origins.
    pub fn fill_rect(&mut self, x: i64, y: i64, width: i64, height: i64, color: u32) {
        let left = x.max(0);
        let right = x.saturating_add(width).min(self.width);
        if left >= right {
            return;
        }
        for row in y.max(0)..y.saturating_add(height).min(self.height) {
            let start = row as usize * self.stride;
            self.pixels[start + left as usize..start + right as usize].fill(color);
        }
    }

    pub fn draw_glyph(&mut self, x: i64, baseline: i64, glyph: &Glyph<'_>, color: u32) {
        self.draw_mask(x, baseline, glyph, color, false);
    }

    /// Slant the glyph mask around the baseline, preserving the caller's
    /// advance and using the same clipping and alpha blending as regular text.
    pub fn draw_oblique_glyph(&mut self, x: i64, baseline: i64, glyph: &Glyph<'_>, color: u32) {
        self.draw_mask(x, baseline, glyph, color, true);
    }

    fn draw_mask(&mut self, x: i64, baseline: i64, glyph: &Glyph<'_>, color: u32, oblique: bool) {
        let info = &glyph.raster;
        if glyph.coverage.is_empty() {
            return;
        }
        let origin = x.saturating_add(i64::from(info.left));
        let top = baseline.saturating_sub(i64::from(info.top));
        let bottom = top.saturating_add(i64::from(info.height)).min(self.height);
        for y in top.max(0)..bottom {
            let row = (y - top) as usize;
            let slant = if oblique {
                (i64::from(info.top) - row as i64) / 4
            } else {
                0
            };
            let left = origin.saturating_add(slant);
            let right = left.saturating_add(i64::from(info.width)).min(self.width);
            let start = left.max(0);
            if start >= right {
                continue;
            }
            let mask = row * info.pitch as usize + (start - left) as usize;
            let destination = y as usize * self.stride + start as usize;
            let count = (right - start) as usize;
            for (pixel, &opacity) in self.pixels[destination..destination + count]
                .iter_mut()
                .zip(&glyph.coverage[mask..mask + count])
            {
                *pixel = blend(*pixel, color, opacity);
            }
        }
    }

    /// Composite a square straight-alpha RGBA image, scaled to the requested
    /// square and clipped to this XRGB surface. Invalid extents draw nothing.
    pub fn draw_rgba(&mut self, (x, y): (i64, i64), side: usize, source: &[u8], size: usize) {
        if side == 0
            || size == 0
            || side.checked_mul(size).is_none()
            || size.checked_mul(size).and_then(|n| n.checked_mul(4)) != Some(source.len())
        {
            return;
        }
        let Ok(side) = i64::try_from(side) else {
            return;
        };
        for row in y.max(0)..y.saturating_add(side).min(self.height) {
            let sy = (row - y) as usize * size / side as usize;
            for column in x.max(0)..x.saturating_add(side).min(self.width) {
                let sx = (column - x) as usize * size / side as usize;
                let index = (sy * size + sx) * 4;
                let [r, g, b, opacity] = source[index..index + 4].try_into().unwrap();
                let pixel = &mut self.pixels[row as usize * self.stride + column as usize];
                *pixel = blend(*pixel, u32::from_be_bytes([0, r, g, b]), opacity);
            }
        }
    }

    /// Positions a single line by its left origin and baseline, rounding the
    /// 26.6 pen only when painting each glyph. Returns advance and missing
    /// glyph count. An error may leave a visible prefix in this local buffer.
    pub fn draw_line(
        &mut self,
        font: &mut Font,
        px: u32,
        origin: (i64, i64),
        text: &str,
        color: u32,
    ) -> Result<(i64, usize)> {
        let (x, baseline) = origin;
        let mut advance = 0i64;
        let mut missing = 0;
        for scalar in text.chars() {
            let glyph = font.glyph(px, scalar)?;
            self.draw_glyph(x.saturating_add(advance / 64), baseline, &glyph, color);
            advance = advance.checked_add(i64::from(glyph.advance())).ok_or(-75)?;
            missing += usize::from(glyph.missing());
        }
        Ok((advance, missing))
    }
}

fn blend(background: u32, foreground: u32, opacity: u8) -> u32 {
    if opacity == 0 {
        return background;
    }
    let a = u32::from(opacity);
    let channel = |shift: u32| {
        let fg = (foreground >> shift) & 255;
        let bg = (background >> shift) & 255;
        ((fg * a + bg * (255 - a) + 127) / 255) << shift
    };
    channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oblique_glyph_shifts_rows_and_clips_to_the_surface() {
        let coverage = [255; 20];
        let glyph = Glyph {
            raster: Raster {
                left: 0,
                top: 8,
                advance: 128,
                width: 2,
                height: 10,
                pitch: 2,
                missing: 0,
                coverage: coverage.as_ptr(),
            },
            coverage: &coverage,
        };
        let mut pixels = [0; 40];
        let mut surface = Surface::new(&mut pixels, 3, 10, 4).unwrap();
        surface.draw_oblique_glyph(-1, 8, &glyph, 0xffffff);
        assert_eq!(&pixels[0..4], &[0, 0xffffff, 0xffffff, 0]);
        assert_eq!(&pixels[4..8], &[0xffffff, 0xffffff, 0, 0]);
        assert_eq!(&pixels[20..24], &[0xffffff, 0, 0, 0]);
        assert!(pixels.chunks_exact(4).all(|row| row[3] == 0));
    }
}
