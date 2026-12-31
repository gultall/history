//! Image preparation and wallpaper placement for the signed-in shell.
use super::{Buffer, Image, Result, log_error, wire::ICON_SIDE};
use crate::appearance_settings::{self, Mode, Options, Text};

#[derive(Default)]
pub struct Appearance {
    pub options: Options,
    pub icon: Option<Buffer<u32>>,
    pub wallpaper: Option<Image>,
    pub warning: Option<(&'static [u8], i64)>,
}

impl Appearance {
    fn prepare(options: Options) -> Self {
        let mut warning = None;
        let mut open = |path: &Text, label| {
            if path.bytes().is_empty() {
                return None;
            }
            match Image::open_still(path.bytes()) {
                Ok(image) => Some(image),
                Err(error) => {
                    log_error(label, error);
                    warning = Some((label, error));
                    None
                }
            }
        };
        let wallpaper = if options.mode == Mode::Solid {
            None
        } else {
            open(&options.wallpaper, b"Wallpaper")
        };
        let icon =
            open(&options.icon, b"Launcher icon").and_then(|image| match small_icon(&image) {
                Ok(icon) => Some(icon),
                Err(error) => {
                    warning = Some((b"Launcher icon", error));
                    None
                }
            });
        Self {
            options,
            icon,
            wallpaper,
            warning,
        }
    }

    pub fn load(home: Option<&[u8]>) -> Self {
        match appearance_settings::read(home) {
            Ok(options) => Self::prepare(options),
            Err(error) => {
                log_error(b"Appearance preferences", error);
                match appearance_settings::read(None) {
                    Ok(options) => Self {
                        warning: Some((b"Appearance preferences", error)),
                        ..Self::prepare(options)
                    },
                    Err(_) => Self::default(),
                }
            }
        }
    }

    pub fn paint_wallpaper(&self, pixels: &mut [u32], width: usize, height: usize) {
        let Some(image) = &self.wallpaper else {
            pixels.fill(self.options.color());
            return;
        };
        let (w, h) = image.size();
        let color = self.options.color();
        let source = image.pixels();
        let xs = axis(self.options.mode, w, width);
        let ys = axis(self.options.mode, h, height);
        for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
            if let Some(y) = ys(y) {
                for (x, pixel) in row.iter_mut().enumerate() {
                    *pixel = xs(x).map_or(color, |x| composite(source[y * w + x], color));
                }
            } else {
                row.fill(color);
            }
        }
    }
}

fn small_icon(image: &Image) -> Result<Buffer<u32>> {
    let mut pixels = Buffer::new();
    pixels.reserve(ICON_SIDE * ICON_SIDE)?;
    let (width, height) = image.size();
    let scale = width.max(height);
    let w = (ICON_SIDE * width / scale).max(1);
    let h = (ICON_SIDE * height / scale).max(1);
    let left = (ICON_SIDE - w) / 2;
    let top = (ICON_SIDE - h) / 2;
    let source = image.pixels();
    for y in 0..ICON_SIDE {
        for x in 0..ICON_SIDE {
            let inside = (left..left + w).contains(&x) && (top..top + h).contains(&y);
            pixels.push(if inside {
                source[(y - top) * height / h * width + (x - left) * width / w]
            } else {
                0
            });
        }
    }
    Ok(pixels)
}

fn axis(mode: Mode, source: usize, target: usize) -> impl Fn(usize) -> Option<usize> {
    // div_euclid keeps the signed offset centered for oversized odd images.
    let offset = (target as isize - source as isize).div_euclid(2);
    move |pixel| match mode {
        Mode::Stretch => Some(pixel * source / target),
        Mode::Tile => Some(pixel % source),
        Mode::Center => pixel
            .checked_add_signed(-offset)
            .filter(|&pixel| pixel < source),
        Mode::Solid => None,
    }
}

/// Composite a premultiplied ARGB pixel onto opaque BGRX chrome.
pub fn composite(pixel: u32, background: u32) -> u32 {
    let remain = 255 - (pixel >> 24);
    if remain == 0 {
        return pixel & 0x00ff_ffff;
    }
    if remain == 255 {
        return background;
    }
    let channel = |shift: u32| {
        ((pixel >> shift) & 255) + (((background >> shift) & 255) * remain + 127) / 255
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_clips_oversize_and_fills_margins_for_small_images() {
        assert_eq!(
            (0..6).map(axis(Mode::Center, 3, 6)).collect::<Vec<_>>(),
            [None, Some(0), Some(1), Some(2), None, None]
        );
        assert_eq!(
            (0..3).map(axis(Mode::Center, 6, 3)).collect::<Vec<_>>(),
            [Some(2), Some(3), Some(4)]
        );
        assert_eq!(
            (0..7).map(axis(Mode::Tile, 3, 7)).collect::<Vec<_>>(),
            [
                Some(0),
                Some(1),
                Some(2),
                Some(0),
                Some(1),
                Some(2),
                Some(0)
            ]
        );
        assert_eq!(
            (0..5).map(axis(Mode::Stretch, 3, 5)).collect::<Vec<_>>(),
            [Some(0), Some(0), Some(1), Some(1), Some(2)]
        );
    }

    #[test]
    fn transparent_pixels_use_color_and_opaque_pixels_pass_through() {
        assert_eq!(composite(0, 0x123456), 0x123456);
        assert_eq!(composite(0xffa08060, 0x123456), 0xa08060);
        assert_eq!(composite(0x80800000, 0xffffff), 0xff7f7f);
    }
}
