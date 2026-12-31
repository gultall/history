//! Shared UI face policy for graphical payloads. An authenticated program reads
//! the named personal preference with its own VFS rights at startup. Each
//! caller owns its face and raster cache.
use gultall_text::{Font, Result};
#[path = "ui/button.rs"]
mod button;
#[path = "ui/chrome.rs"]
#[allow(dead_code)]
pub(crate) mod chrome;
#[allow(unused_imports)] // Also used by text-only clients.
pub(crate) use button::{Button, tab};

pub(crate) const FILE: &[u8] = b"desktop.jsonc";
pub(crate) const OBJECT: &str = "desktopAppearance";
pub(crate) const FONT_KEY: &str = "uiFont";
#[allow(dead_code)]
pub(crate) const SHIPPED_MONO: &[u8] = b"/usr/fonts/JetBrainsMonoNL-Regular.ttf";
const SHIPPED: &[u8] = b"/usr/fonts/SourceSans3-Regular.ttf";

#[cfg(not(test))]
use gultall_settings::{Personal, Settings};

pub(crate) fn default(work: usize, cache: usize) -> Result<Font> {
    Font::open_default(work, cache).or_else(|_| Font::open(SHIPPED, work, cache))
}

pub(crate) fn checked(path: &[u8], work: usize, cache: usize) -> Result<Font> {
    let mut font = Font::open(path, work, cache)?;
    let metrics = font.metrics(14)?;
    if metrics.ascender <= 0
        || metrics.descender > 0
        || !(' '..='~').chain(['—']).all(|ch| font.covers(ch))
    {
        return Err(-74);
    }
    Ok(font)
}

pub(crate) fn open(home: Option<&[u8]>, work: usize, cache: usize) -> Result<Font> {
    #[cfg(not(test))]
    if let Ok(settings) = Settings::load(
        FILE,
        home.map(|home| Personal {
            home,
            keys: &[OBJECT],
        }),
    ) && let Ok(Some(appearance)) = settings.object(OBJECT)
        && let Ok(Some(path)) = appearance.string(FONT_KEY)
        && path.starts_with(b"/")
        && !path.contains(&0)
        && let Ok(font) = checked(path, work, cache)
    {
        return Ok(font);
    }
    #[cfg(test)]
    let _ = home;
    default(work, cache)
}

/// Open the shared face using the home directory in the native startup record.
///
/// # Safety
/// The startup environment arrays and all their counted byte slices must be
/// valid and resident through this call, as guaranteed by native entry.
pub(crate) unsafe fn from_startup(
    startup: &gultall_syscall::Startup,
    work: usize,
    cache: usize,
) -> Result<Font> {
    let mut environment = gultall_syscall::Environment::new();
    // SAFETY: the caller supplies the retained native entry environment.
    let home = if unsafe { environment.from_startup(startup) }.is_ok() {
        environment
            .get(b"HOME")
            .ok()
            .flatten()
            .filter(|home| !home.is_empty())
    } else {
        None
    };
    open(home, work, cache)
}

/// Draw a line of decoded UI characters with proportional advances. The
/// caller supplies the right clip edge in pixels so off-screen text stays
/// cheap even for long paths.
pub(crate) fn draw_clipped(
    surface: &mut gultall_text::Surface<'_>,
    font: &mut Font,
    px: u32,
    baseline: i64,
    width: usize,
    chars: impl Iterator<Item = char>,
    color: u32,
) -> Result<()> {
    let limit = i64::try_from(width)
        .unwrap_or(i64::MAX / 64)
        .saturating_mul(64);
    let mut pen = 0_i64;
    for ch in chars {
        if pen >= limit {
            break;
        }
        let glyph = font.glyph(px, ch)?;
        surface.draw_glyph(pen / 64, baseline, &glyph, color);
        pen = pen.saturating_add(i64::from(glyph.advance()).max(0));
    }
    Ok(())
}

/// Return the leading decoded characters to skip and the caret's pixel
/// offset for a one-line path field. Reserve one pixel for the caret.
pub(crate) fn path_caret(
    font: &mut Font,
    px: u32,
    prefix: &[u8],
    width: usize,
) -> Result<(usize, usize)> {
    use crate::desktop::path_chars;

    let advance = |font: &mut Font, ch| font.advance(px, ch).map(|n| i64::from(n).max(0));
    let mut visible = path_chars(prefix, false).try_fold(0_i64, |width, ch| {
        Ok::<_, i32>(width.saturating_add(advance(font, ch)?))
    })?;
    let limit = (width.saturating_sub(1) as i64).saturating_mul(64);
    let mut skip = 0;
    for ch in path_chars(prefix, false) {
        if visible <= limit {
            break;
        }
        visible -= advance(font, ch)?;
        skip += 1;
    }
    Ok((skip, (visible.max(0) / 64) as usize))
}

/// Pixel bounds of the selected substring after the field scrolls to its caret.
pub(crate) fn path_selection(
    font: &mut Font,
    px: u32,
    bytes: &[u8],
    skip: usize,
    range: core::ops::Range<usize>,
    width: usize,
) -> Result<(usize, usize)> {
    let mut edge = |at| {
        crate::desktop::path_chars(&bytes[..at], false)
            .skip(skip)
            .try_fold(0i64, |total, ch| {
                Ok::<_, i32>(total.saturating_add(i64::from(font.advance(px, ch)?.max(0))))
            })
            .map(|advance| (advance / 64) as usize)
            .map(|position| position.min(width))
    };
    if range.is_empty() {
        return Ok((0, 0));
    }
    Ok((edge(range.start)?, edge(range.end)?))
}
