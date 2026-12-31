//! Per-account desktop appearance shared by the settings app and desktop shell.
use crate::{desktop::Result, storage::Buffer};
use core::fmt::{self, Write};
use gultall_settings::{Personal, Settings};

const FILE: &[u8] = b"desktop.jsonc";
const KEY: &str = "desktopAppearance";
pub const TEAL: u32 = 0x008080;
const MAX_PATH: usize = 4096;
const MAX_LABEL: usize = 48;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Solid,
    Stretch,
    Center,
    Tile,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Solid, Self::Stretch, Self::Center, Self::Tile];

    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Stretch => "Stretch",
            Self::Center => "Center",
            Self::Tile => "Tile",
        }
    }
}

pub struct Text(Buffer<u8>);

impl Default for Text {
    fn default() -> Self {
        Self(Buffer::new())
    }
}

impl Text {
    pub fn set(&mut self, bytes: &[u8]) -> Result<()> {
        self.0.reserve(bytes.len())?;
        self.0.clear();
        for &byte in bytes {
            self.0.push(byte);
        }
        Ok(())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn replace(&mut self, range: core::ops::Range<usize>, bytes: &[u8]) -> Result<()> {
        self.0.replace_bytes(range, bytes)
    }

    fn string(&self) -> &str {
        core::str::from_utf8(self.bytes()).unwrap()
    }
}

#[cfg(not(desktop_shell_payload))]
pub const FIELDS: [&str; 11] = [
    "launcherText",
    "launcherIcon",
    "wallpaper",
    "mode",
    "color",
    "uiFont",
    "monospaceFont",
    "showTrash",
    "showHome",
    "showFilesystem",
    "showRemovableVolumes",
];

const ICON_KEYS: [&str; 3] = ["showTrash", "showHome", "showFilesystem"];

pub struct Options {
    #[cfg(not(desktop_shell_payload))]
    pub personal: bool,
    #[cfg(not(desktop_shell_payload))]
    pub font_overrides: [bool; 2],
    pub label: Text,
    pub icon: Text,
    pub wallpaper: Text,
    pub mode: Mode,
    pub color: Text,
    pub ui_font: Text,
    #[cfg(not(desktop_shell_payload))]
    pub mono_font: Text,
    pub desktop_icons: [bool; 3],
    pub removable_icons: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            #[cfg(not(desktop_shell_payload))]
            personal: false,
            #[cfg(not(desktop_shell_payload))]
            font_overrides: [false; 2],
            label: Text::default(),
            icon: Text::default(),
            wallpaper: Text::default(),
            mode: Mode::default(),
            color: Text::default(),
            ui_font: Text::default(),
            #[cfg(not(desktop_shell_payload))]
            mono_font: Text::default(),
            desktop_icons: [true; 3],
            removable_icons: false,
        }
    }
}

impl Options {
    pub fn label(&self) -> &[u8] {
        if self.label.bytes().is_empty() {
            b"Menu"
        } else {
            self.label.bytes()
        }
    }

    pub fn color(&self) -> u32 {
        parse_color(self.color.bytes()).unwrap_or(TEAL)
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn set_color(&mut self, rgb: u32) -> Result<()> {
        let hex = b"0123456789ABCDEF";
        let mut value = *b"#000000";
        for (i, byte) in value[1..].iter_mut().enumerate() {
            *byte = hex[((rgb >> (20 - i * 4)) & 15) as usize];
        }
        self.color.set(&value)
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn edit(&self) -> Result<Self> {
        let mut edit = Self {
            personal: self.personal,
            font_overrides: self.font_overrides,
            mode: self.mode,
            desktop_icons: self.desktop_icons,
            removable_icons: self.removable_icons,
            ..Self::default()
        };
        edit.label.set(self.label())?;
        edit.icon.set(self.icon.bytes())?;
        edit.wallpaper.set(self.wallpaper.bytes())?;
        edit.ui_font.set(self.ui_font.bytes())?;
        edit.mono_font.set(self.mono_font.bytes())?;
        write!(edit.color, "#{:06X}", self.color()).map_err(|_| -12)?;
        Ok(edit)
    }

    #[cfg(not(desktop_shell_payload))]
    pub fn save(&self, home: &[u8], edits: &[Edit; FIELDS.len()]) -> Result<()> {
        self.validate()?;
        if edits[6] == Edit::Set
            && (self.mono_font.bytes().is_empty() || !valid_path(&self.mono_font))
        {
            return Err(-22);
        }
        #[cfg(not(test))]
        {
            if edits[5] == Edit::Set && !self.ui_font.bytes().is_empty() {
                crate::ui_font::checked(self.ui_font.bytes(), 2 * 1024 * 1024, 0)?;
            }
            if edits[6] == Edit::Set {
                let mut font =
                    gultall_text::Font::open(self.mono_font.bytes(), 8 * 1024 * 1024, 0)?;
                let metrics = font.metrics(14)?;
                if !metrics.monospace()
                    || metrics.ascender <= 0
                    || metrics.descender > 0
                    || font.advance(14, 'M')? <= 0
                {
                    return Err(-74);
                }
            }
        }
        let encoded = encode(self, edits)?;
        let mut fields = [""; FIELDS.len()];
        let mut count = 0;
        for (key, edit) in FIELDS.into_iter().zip(edits) {
            if *edit != Edit::Keep {
                fields[count] = key;
                count += 1;
            }
        }
        if count == 0 {
            return Ok(());
        }
        gultall_settings::patch_object_override(
            FILE,
            personal(home),
            KEY,
            &fields[..count],
            Some(encoded.bytes()),
        )
    }

    fn validate(&self) -> Result<()> {
        if !valid_label(self.label.bytes())
            || !valid_path(&self.icon)
            || !valid_path(&self.wallpaper)
            || !valid_path(&self.ui_font)
            || parse_color(self.color.bytes()).is_none()
        {
            return Err(-22);
        }
        Ok(())
    }
}

impl Write for Text {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.0
            .reserve_additional(value.len())
            .map_err(|_| fmt::Error)?;
        for byte in value.bytes() {
            self.0.push(byte);
        }
        Ok(())
    }
}

fn valid_label(label: &[u8]) -> bool {
    label.len() <= MAX_LABEL && label.iter().all(|byte| matches!(byte, b' '..=b'~'))
}

fn valid_path(text: &Text) -> bool {
    let path = text.string();
    path.len() <= MAX_PATH
        && (path.is_empty() || path.starts_with('/') && !path.chars().any(char::is_control))
}

fn parse_color(bytes: &[u8]) -> Option<u32> {
    let hex = bytes.strip_prefix(b"#")?;
    if hex.len() != 6 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u32::from_str_radix(core::str::from_utf8(hex).ok()?, 16).ok()
}

#[cfg(not(desktop_shell_payload))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Keep,
    Set,
    Inherit,
}

fn personal(home: &[u8]) -> Personal<'_> {
    Personal { home, keys: &[KEY] }
}

#[cfg(desktop_shell_payload)]
pub fn personal_path(home: &[u8]) -> Result<Buffer<u8>> {
    let mut path = Buffer::new();
    for part in [home, b"/etc/", FILE] {
        path.reserve_additional(part.len())?;
        for &byte in part {
            path.push(byte);
        }
    }
    Ok(path)
}

pub fn read(home: Option<&[u8]>) -> Result<Options> {
    let settings = Settings::load(FILE, home.map(personal))?;
    let mut options = Options::default();
    #[cfg(not(desktop_shell_payload))]
    options
        .mono_font
        .set(b"/usr/fonts/JetBrainsMonoNL-Regular.ttf")?;
    if let Some(object) = settings.object(KEY)? {
        #[cfg(not(desktop_shell_payload))]
        {
            options.personal = FIELDS.iter().any(|field| object.is_overridden(field));
            options.font_overrides = [
                object.is_overridden("uiFont"),
                object.is_overridden("monospaceFont"),
            ];
            if let Some(path) = object.string("monospaceFont")? {
                options.mono_font.set(path)?;
            }
            if !valid_path(&options.mono_font) {
                return Err(-22);
            }
        }
        for (key, target) in [
            ("launcherText", &mut options.label),
            ("launcherIcon", &mut options.icon),
            ("wallpaper", &mut options.wallpaper),
            ("color", &mut options.color),
            ("uiFont", &mut options.ui_font),
        ] {
            if let Some(bytes) = object.string(key)? {
                let limit = match key {
                    "launcherText" => MAX_LABEL,
                    "color" => 7,
                    _ => MAX_PATH,
                };
                if bytes.len() > limit {
                    return Err(-22);
                }
                target.set(bytes)?;
            }
        }
        if let Some(mode) = object.string("mode")? {
            options.mode = Mode::ALL
                .into_iter()
                .find(|m| m.label().as_bytes() == mode)
                .ok_or(-22)?;
        }
        options.removable_icons = object.boolean("showRemovableVolumes")?.unwrap_or(false);
        for (index, key) in ICON_KEYS.into_iter().enumerate() {
            if let Some(visible) = object.boolean(key)? {
                options.desktop_icons[index] = visible;
            }
        }
    }
    if options.color.bytes().is_empty() {
        options.color.set(b"#008080")?;
    }
    options.validate()?;
    Ok(options)
}

#[cfg(not(desktop_shell_payload))]
fn quote(output: &mut Text, text: &Text) -> fmt::Result {
    output.write_char('"')?;
    for ch in text.string().chars() {
        if matches!(ch, '"' | '\\') {
            output.write_char('\\')?;
        }
        output.write_char(ch)?;
    }
    output.write_char('"')
}

#[cfg(not(desktop_shell_payload))]
fn encode(options: &Options, edits: &[Edit; FIELDS.len()]) -> Result<Text> {
    let mut output = Text::default();
    (|| -> fmt::Result {
        output.write_char('{')?;
        let mut separator = "";
        for (index, key) in FIELDS
            .into_iter()
            .enumerate()
            .filter(|(i, _)| edits[*i] == Edit::Set)
        {
            write!(output, "{separator}\"{key}\":")?;
            match index {
                0 => quote(&mut output, &options.label)?,
                1 => quote(&mut output, &options.icon)?,
                2 => quote(&mut output, &options.wallpaper)?,
                3 => write!(output, "\"{}\"", options.mode.label())?,
                4 => quote(&mut output, &options.color)?,
                5 => quote(&mut output, &options.ui_font)?,
                6 => quote(&mut output, &options.mono_font)?,
                7..=9 => write!(output, "{}", options.desktop_icons[index - 7])?,
                _ => write!(output, "{}", options.removable_icons)?,
            }
            separator = ",";
        }
        output.write_char('}')
    })()
    .map_err(|_| -12)?;
    Ok(output)
}

#[cfg(not(desktop_shell_payload))]
pub const FIELD_LIMITS: [usize; 5] = [MAX_LABEL, MAX_PATH, MAX_PATH, MAX_PATH, MAX_PATH];

#[cfg(all(test, not(desktop_shell_payload)))]
mod tests {
    use super::*;

    #[test]
    fn preference_values_are_validated_and_json_escaped() {
        let mut options = Options::default().edit().unwrap();
        options.icon.set(b"/data/\"wall\\paper\".png").unwrap();
        assert!(options.validate().is_ok());
        let encoded = encode(&options, &[Edit::Set; FIELDS.len()]).unwrap();
        assert!(
            encoded
                .string()
                .contains(r#""launcherIcon":"/data/\"wall\\paper\".png""#)
        );
        options.wallpaper.set(b"relative.png").unwrap();
        assert_eq!(options.validate(), Err(-22));
        assert_eq!(parse_color(b"#aB1230"), Some(0xab1230));
        assert_eq!(parse_color(b"# 00000"), None);
    }

    #[test]
    fn removable_volumes_preference_encodes_only_when_edited() {
        let mut options = Options::default().edit().unwrap();
        assert!(!options.removable_icons);
        options.removable_icons = true;
        let mut edits = [Edit::Keep; FIELDS.len()];
        edits[10] = Edit::Set;
        let encoded = encode(&options, &edits).unwrap();
        assert_eq!(encoded.string(), r#"{"showRemovableVolumes":true}"#);
    }
}

#[cfg(desktop_shell_payload)]
pub fn set_removable_icons(home: &[u8], visible: bool) -> Result<()> {
    gultall_settings::patch_object_override(
        FILE,
        personal(home),
        KEY,
        &["showRemovableVolumes"],
        Some(if visible {
            br#"{"showRemovableVolumes":true}"#
        } else {
            br#"{"showRemovableVolumes":false}"#
        }),
    )
}
