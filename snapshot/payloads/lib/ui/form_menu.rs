//! Translate the C menu descriptors once. Only check and radio state changes
//! during dispatch. Items use indices into the window's own state array.
use crate::app_menu::{AboutInfo, Item, Mark, MenuIcon, MenuView, Shortcut};
use crate::{
    Result,
    buffer::Buffer,
    wire::{Handle as Context, Span},
};
const ROOT: u32 = u32::MAX;
const CHECK: u32 = 1;
const SELECTED: u32 = 2;
const DISABLED: u32 = 4;
const ALT: u32 = 8;
const SHIFT: u32 = 16;
const EXIT: usize = usize::MAX;

#[repr(C)]
struct Entry {
    label: Span<u8>,
    shortcut: Span<u8>,
    command: u32,
    flags: u32,
    group: u32,
    key: u32,
}
#[repr(C)]
struct Menu {
    label: Span<u8>,
    items: Span<Entry>,
    mnemonic: u32,
    parent: u32,
    row: u32,
    reserved: u32,
}
type Callback = extern "C" fn(Context, u32, u32) -> i64;

#[repr(C)]
pub(super) struct Config {
    size: usize,
    menus: Span<Menu>,
    callback: Option<Callback>,
    flags: u32,
    reserved: u32,
}
#[repr(C)]
struct Artwork {
    kind: u32,
    reserved: u32,
    pixels: Span<u8>,
}

// Optional suffix of the v1 config. Old callers still pass the prefix alone.
#[repr(C)]
struct Extended {
    base: Config,
    description: Span<u8>,
    about_icon: Span<u8>,
    icons: Span<Artwork>,
}

struct State {
    command: u32,
    group: u32,
    flags: u32,
}
pub(super) struct Menus<'a> {
    pub views: Buffer<MenuView<'a, usize>>,
    states: Buffer<State>,
    callback: Option<Callback>,
}

impl<'a> Menus<'a> {
    pub fn enabled(&self, id: usize) -> bool {
        id == EXIT || self.states[id].flags & DISABLED == 0
    }
    pub fn mark(&self, id: usize) -> Mark {
        let Some(s) = self.states.get(id) else {
            return Mark::None;
        };
        let on = s.flags & SELECTED != 0;
        if s.group != 0 {
            Mark::Radio(on)
        } else if s.flags & CHECK != 0 {
            Mark::Check(on)
        } else {
            Mark::None
        }
    }
    pub fn activate(&mut self, id: usize, context: Context) -> i64 {
        if id == EXIT {
            return 1;
        }
        let group = self.states[id].group;
        if group != 0 {
            for entry in self.states.iter_mut().filter(|s| s.group == group) {
                entry.flags &= !SELECTED;
            }
            self.states[id].flags |= SELECTED;
        } else if self.states[id].flags & CHECK != 0 {
            self.states[id].flags ^= SELECTED;
        }
        let s = &self.states[id];
        self.callback.map_or(0, |f| {
            f(context, s.command, u32::from(s.flags & SELECTED != 0))
        })
    }

    /// The caller retains the descriptors and all byte spans unchanged until
    /// the form has returned. No string or menu is kept beyond that call.
    pub unsafe fn build<'data: 'a>(
        title: &'a str,
        config: *const Config,
        items: &'a mut Buffer<Item<'data, usize>>,
    ) -> Result<Self> {
        let default = Menu {
            label: Span::default(),
            items: Span::default(),
            mnemonic: 0,
            parent: ROOT,
            row: 0,
            reserved: 0,
        };
        let mut info = AboutInfo::DEFAULT;
        let mut icons = &[][..];
        let (menus, callback, about) = if config.is_null() {
            (core::slice::from_ref(&default), None, true)
        } else {
            // SAFETY: the ABI requires a live aligned configuration.
            let c = unsafe { &*config };
            if ![size_of::<Config>(), size_of::<Extended>()].contains(&c.size)
                || c.reserved != 0
                || c.flags > 1
                || !(1..=64).contains(&c.menus.len)
            {
                return Err(-22);
            }
            if c.size == size_of::<Extended>() {
                // SAFETY: size identifies the extended record. Its spans are
                // immutable and borrowed until the hosted form returns.
                let (description, pixels, artwork) = unsafe {
                    let ext = &*config.cast::<Extended>();
                    (
                        ext.description.utf8()?,
                        ext.about_icon.get()?,
                        ext.icons.get()?,
                    )
                };
                info.description = description;
                if !pixels.is_empty() {
                    info.icon = pixels.try_into().map_err(|_| -22)?;
                }
                icons = artwork;
            }
            // SAFETY: configuration arrays are immutable during run.
            (unsafe { c.menus.get()? }, c.callback, c.flags == 0)
        };
        let mut states = Buffer::<State>::new();
        let mut views = Buffer::<MenuView<usize>>::new();
        views.reserve(menus.len())?;
        let count = menus.iter().try_fold(0usize, |n, m| {
            n.checked_add(m.items.len)
                .filter(|&sum| sum <= 1024)
                .ok_or(-22i64)
        })?;
        if !icons.is_empty() && icons.len() != count {
            return Err(-22);
        }
        states.reserve(count)?;
        items.reserve(count + 2)?;
        // Finish growing the backing store before lending contiguous slices.
        if about {
            items.push(Item::ABOUT);
        }
        let mut children = false;
        for (i, m) in menus.iter().enumerate() {
            if m.reserved != 0 || (i != 0 && m.items.len == 0) {
                return Err(-22);
            }
            if m.parent == ROOT {
                if children || m.row != 0 || (i != 0 && !(97..=122).contains(&m.mnemonic)) {
                    return Err(-22);
                }
            } else {
                children = true;
                let parent = m.parent as usize;
                if parent >= i
                    || m.row as usize >= menus[parent].items.len
                    || menus[..i]
                        .iter()
                        .any(|other| other.parent == m.parent && other.row == m.row)
                {
                    return Err(-22);
                }
            }
            // SAFETY: each nested array and UTF-8 span is lent for the entire call.
            for (row, e) in unsafe { m.items.get()? }.iter().enumerate() {
                // SAFETY: borrowed only for this invocation of run.
                let (label, key_label) = unsafe { (e.label.utf8()?, e.shortcut.utf8()?) };
                let child = menus
                    .iter()
                    .any(|sub| sub.parent as usize == i && sub.row as usize == row);
                if label.is_empty()
                    || label.len() > 256
                    || key_label.len() > 64
                    || e.flags & !31 != 0
                    || (e.group != 0 && e.flags & CHECK != 0)
                    || (e.flags & SELECTED != 0
                        && (e.group == 0 && e.flags & CHECK == 0
                            || e.group != 0
                                && states
                                    .iter()
                                    .any(|s| s.group == e.group && s.flags & SELECTED != 0)))
                    || (child && (e.key != 0 || e.group != 0 || e.flags & !DISABLED != 0))
                    || (e.key == 0 && (!key_label.is_empty() || e.flags & (ALT | SHIFT) != 0))
                    || (e.key != 0 && (key_label.is_empty() || e.key >= 768))
                {
                    return Err(-22);
                }
                let shift = e.flags & SHIFT != 0;
                let shortcut = match e.key {
                    0 => None,
                    k if e.flags & ALT != 0 => Some(Shortcut::alt(k.into(), shift, key_label)),
                    k => Some(Shortcut::ctrl(k.into(), shift, key_label)),
                };
                let icon = if let Some(art) = icons.get(states.len()) {
                    if art.reserved != 0 {
                        return Err(-22);
                    }
                    if art.kind == 256 {
                        // SAFETY: the pixel span is borrowed for the entire run.
                        let pixels = unsafe { art.pixels.get()? };
                        MenuIcon::Custom(pixels.try_into().map_err(|_| -22)?)
                    } else {
                        if art.pixels.len != 0 {
                            return Err(-22);
                        }
                        MenuIcon::standard(art.kind.try_into().map_err(|_| -22)?).ok_or(-22)?
                    }
                } else {
                    MenuIcon::Generic
                };
                items.push(Item {
                    icon,
                    label,
                    action: Some(states.len()),
                    shortcut,
                });
                states.push(State {
                    command: e.command,
                    group: e.group,
                    flags: e.flags,
                });
            }
            if i == 0 {
                items.push(Item {
                    icon: MenuIcon::Exit,
                    label: "Exit",
                    action: Some(EXIT),
                    shortcut: Some(Shortcut::WINDOW_CLOSE),
                });
            }
        }
        let mut start = 0;
        for (i, m) in menus.iter().enumerate() {
            let end = start + m.items.len + if i == 0 { 1 + usize::from(about) } else { 0 };
            let label = if i == 0 {
                title
            } else {
                // SAFETY: menu labels are retained by the caller until return.
                unsafe { m.label.utf8()? }
            };
            if i != 0
                && m.parent == ROOT
                && (label.is_empty()
                    || label.len() > 256
                    || views
                        .iter()
                        .any(|v| v.parent.is_none() && u32::from(v.mnemonic) == m.mnemonic))
            {
                return Err(-22);
            }
            views.push(MenuView {
                about: (i == 0 && about).then_some(info),
                label,
                mnemonic: if i == 0 { b'a' } else { m.mnemonic as u8 },
                parent: (m.parent != ROOT).then(|| {
                    (
                        m.parent as usize,
                        m.row as usize + usize::from(m.parent == 0 && about),
                    )
                }),
                items: &items[start..end],
            });
            start = end;
        }
        Ok(Self {
            views,
            states,
            callback,
        })
    }
}

#[cfg(test)]
#[test]
fn hosted_artwork_and_metadata_are_explicit_and_size_checked() {
    let entries = [Entry {
        label: b"Delete"[..].into(),
        shortcut: Span::default(),
        command: 7,
        flags: 0,
        group: 0,
        key: 0,
    }];
    let roots = [Menu {
        label: Span::default(),
        items: entries.as_slice().into(),
        mnemonic: 0,
        parent: ROOT,
        row: 0,
        reserved: 0,
    }];
    let pixels = [0xff; crate::desktop::menu_icon::ART_BYTES];
    let mut art = [Artwork {
        kind: 256,
        reserved: 0,
        pixels: pixels.as_slice().into(),
    }];
    let mut config = Extended {
        base: Config {
            size: size_of::<Extended>(),
            menus: roots.as_slice().into(),
            callback: None,
            flags: 0,
            reserved: 0,
        },
        description: b"Example"[..].into(),
        about_icon: Span::default(),
        icons: art.as_slice().into(),
    };
    let check = |config: &Extended| -> Result<bool> {
        let mut items = Buffer::new();
        // SAFETY: this call borrows the complete record and the arrays above.
        let menus =
            unsafe { Menus::build("Any name", core::ptr::from_ref(config).cast(), &mut items)? };
        let menu = &menus.views[0];
        Ok(menu.about.unwrap().description == "Example"
            && menu.items[1].icon == MenuIcon::Custom(&pixels))
    };
    assert_eq!(check(&config), Ok(true));
    art[0].pixels.len -= 1;
    config.icons = art.as_slice().into();
    assert_eq!(check(&config), Err(-22));
    config.base.size = size_of::<Config>();
    assert_eq!(check(&config), Ok(false));
}
