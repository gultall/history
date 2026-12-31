//! Font selection for fixed-cell applications using the layered settings library.
use gultall_settings::{Personal, Settings};
use gultall_text::Font;

use crate::desktop::{Result, log};

pub(super) const REGULAR: &[u8] = ui_font::SHIPPED_MONO;
const WORK: usize = 8 * 1024 * 1024;
const CACHE: usize = 512 * 1024;

pub(super) fn settings(
    name: &[u8],
    home: Option<&[u8]>,
    keys: &'static [&'static str],
) -> Result<Option<Settings>> {
    match Settings::load(name, home.map(|home| Personal { home, keys })) {
        Ok(settings)
            if settings
                .unsigned("version")?
                .is_none_or(|version| version == 1) =>
        {
            Ok(Some(settings))
        }
        Ok(_) => Err(-22),
        Err(-2) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn path<'a>(settings: Option<&'a Settings>, key: &str) -> Result<Option<&'a [u8]>> {
    let Some(settings) = settings else {
        return Ok(None);
    };
    match settings.string(key)? {
        Some(path) if !path.starts_with(b"/") || path.contains(&0) => Err(-22),
        path => Ok(path),
    }
}

pub(super) struct Shared(Option<Settings>);

impl Shared {
    pub fn load(home: Option<&[u8]>) -> Result<Self> {
        match Settings::load(
            ui_font::FILE,
            home.map(|home| Personal {
                home,
                keys: &[ui_font::OBJECT],
            }),
        ) {
            Ok(settings) => Ok(Self(Some(settings))),
            Err(-2) => Ok(Self(None)),
            Err(error) => Err(error),
        }
    }

    fn path(&self) -> Result<Option<&[u8]>> {
        self.0
            .as_ref()
            .map(|settings| {
                let Some(appearance) = settings.object(ui_font::OBJECT)? else {
                    return Ok(None);
                };
                match appearance.string("monospaceFont")? {
                    Some(path) if !path.starts_with(b"/") || path.contains(&0) => Err(-22),
                    path => Ok(path),
                }
            })
            .transpose()
            .map(Option::flatten)
    }
}

pub(super) fn resolve_regular<'a>(
    app: Result<Option<&'a [u8]>>,
    shared: Result<&'a Shared>,
) -> Result<Option<&'a [u8]>> {
    match app? {
        Some(path) => Ok(Some(path)),
        None => shared?.path(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Cells {
    pub width: usize,
    pub height: usize,
    pub baseline: usize,
}

pub(super) fn open(path: &[u8], size: u32) -> Result<(Font, Cells)> {
    let mut font = Font::open(path, WORK, CACHE)?;
    let metrics = font.metrics(size)?;
    let advance = font.advance(size, 'M')?;
    if !metrics.monospace() || advance <= 0 || metrics.ascender <= 0 || metrics.descender > 0 {
        return Err(-74);
    }
    let baseline = (metrics.ascender as usize).div_ceil(64);
    let cells = Cells {
        width: ((advance as usize + 32) / 64).max(1),
        height: baseline + (metrics.descender.unsigned_abs() as usize).div_ceil(64),
        baseline,
    };
    Ok((font, cells))
}

/// If a preference fails, use the shipped fixed-width face. The final flag
/// indicates whether the shipped regular face supplies the cell geometry.
pub(super) fn regular(
    preference: Result<Option<&[u8]>>,
    size: u32,
    diagnostic: &[u8],
) -> Result<(Font, Cells, bool)> {
    match preference {
        Ok(Some(path)) if path != REGULAR => match open(path, size) {
            Ok((font, cells)) => return Ok((font, cells, false)),
            Err(_) => log(diagnostic),
        },
        Err(_) => log(diagnostic),
        _ => {}
    }
    open(REGULAR, size).map(|(font, cells)| (font, cells, true))
}

use crate::{buffer::Buffer, path_field::Field, ui_font};

pub(super) const PATH_MAX: usize = 4096;

/// An editable effective font preference with an independent inherit action.
pub(super) struct Draft {
    pub field: Field,
    pub edited: bool,
    pub inherited: bool,
}

impl Draft {
    pub fn load(name: &[u8], home: Option<&[u8]>, keys: &'static [&'static str]) -> Result<Self> {
        Self::with_layers(name, home, home, keys)
    }

    fn with_layers(
        name: &[u8],
        app_home: Option<&[u8]>,
        shared_home: Option<&[u8]>,
        keys: &'static [&'static str],
    ) -> Result<Self> {
        let settings = settings(name, app_home, keys)?;
        let shared = Shared::load(shared_home);
        let path = resolve_regular(
            path(settings.as_ref(), "font"),
            shared.as_ref().map_err(|&error| error),
        )?
        .unwrap_or(REGULAR);
        Ok(Self {
            field: Field::new(path)?,
            edited: false,
            inherited: !settings.is_some_and(|settings| settings.is_overridden("font")),
        })
    }

    pub fn restore(
        &mut self,
        name: &[u8],
        home: Option<&[u8]>,
        keys: &'static [&'static str],
    ) -> Result<()> {
        *self = Self::with_layers(name, None, home, keys)?;
        self.edited = true;
        Ok(())
    }

    pub fn changed(&mut self) {
        self.edited = true;
        self.inherited = false;
    }

    pub fn source(&self) -> &'static str {
        if self.inherited {
            "Inherited"
        } else {
            "Personal override"
        }
    }

    /// Validate the actual face before allowing the caller to publish it.
    pub fn value(&self, size: u32) -> Result<Option<Buffer<u8>>> {
        if self.inherited {
            return Ok(None);
        }
        let path = &self.field.bytes[..];
        if !path.starts_with(b"/") || path.iter().any(|&b| b < 32) {
            return Err(-22);
        }
        open(path, size)?;
        let mut json = Buffer::new();
        json.reserve(
            path.len()
                .checked_mul(2)
                .and_then(|n| n.checked_add(2))
                .ok_or(-75)?,
        )?;
        json.push(b'"');
        for &byte in path {
            if matches!(byte, b'"' | b'\\') {
                json.push(b'\\');
            }
            json.push(byte);
        }
        json.push(b'"');
        Ok(Some(json))
    }
}
