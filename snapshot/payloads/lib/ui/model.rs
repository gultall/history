/// Standard message-box artwork.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Icon {
    Information = 0,
    Warning = 1,
    Error = 2,
    Question = 3,
}

/// Standard button sets, including operation labels for discarding a document.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Buttons<'a> {
    Ok = 0,
    OkCancel = 1,
    YesNo = 2,
    DiscardCancel = 3,
    SaveDiscardCancel = 4,
    /// An application-defined affirmative action paired with Cancel.
    CustomCancel(&'a str) = 6,
}

/// Explicit outcome. Only the caller decides whether to carry out an action.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Ok = 0,
    Cancel = 1,
    Yes = 2,
    No = 3,
    Discard = 4,
    Save = 5,
    Custom = 6,
}

/// A caller-supplied display label and case-insensitive filename extensions
/// without the dot. Open always includes All Files as its initial choice.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Filter {
    pub label: &'static str,
    pub extensions: &'static [&'static [u8]],
}

/// Whether the picker returns a readable file, a writable destination
/// selection, or an existing directory.
#[derive(Clone, Copy)]
pub enum Mode<'a> {
    Open,
    OpenFiltered(&'static [Filter]),
    /// Carry the application's format label and default extension.
    Save(&'a str, &'a str),
    Directory,
    #[cfg(ui_shared)]
    #[doc(hidden)]
    AbiFilters(&'a [super::wire::Filter]),
}

impl Icon {
    #[cfg(ui_shared)]
    pub(super) fn decode(value: u32) -> Option<Self> {
        [
            Self::Information,
            Self::Warning,
            Self::Error,
            Self::Question,
        ]
        .get(value as usize)
        .copied()
    }
}

impl<'a> Buttons<'a> {
    #[cfg(any(ui_client, all(ui_shared, test)))]
    pub(super) fn encode(self) -> (u32, Option<&'a str>) {
        match self {
            Self::Ok => (0, None),
            Self::OkCancel => (1, None),
            Self::YesNo => (2, None),
            Self::DiscardCancel => (3, None),
            Self::SaveDiscardCancel => (4, None),
            Self::CustomCancel(label) => (6, Some(label)),
        }
    }
}

impl Choice {
    #[cfg(any(ui_shared, ui_client))]
    pub(super) fn decode(value: u32) -> Option<Self> {
        [
            Self::Ok,
            Self::Cancel,
            Self::Yes,
            Self::No,
            Self::Discard,
            Self::Save,
            Self::Custom,
        ]
        .get(value as usize)
        .copied()
    }
}

/// Each client embeds its own static window artwork, including DSO clients.
pub(super) fn picker_icon(directory: bool) -> &'static [u8] {
    if directory {
        include_bytes!("../../../config/icons/folder.png")
    } else {
        include_bytes!("../../../config/icons/text-file.png")
    }
}
