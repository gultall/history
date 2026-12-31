//! Read-only category tree. PCI and published seat nodes are independent
//! observations. Grouping by function does not imply a driver is attached.
use super::{
    Buffer, Paint, PixelRect, Result, Text, contains, icon48::Icon, p, paint, pci_names, rect,
    usb_inventory,
};
use core::fmt::Write;

use pci_names::{Database, Group, Group::*, classify, entries};

const GROUPS: [(Group, &str); 10] = [
    (Display, "Display adapters"),
    (Storage, "Storage controllers"),
    (Network, "Network adapters"),
    (Audio, "Sound and multimedia"),
    (Usb, "USB controllers"),
    (UsbDevice, "USB devices"),
    (InputController, "Input controllers"),
    (System, "System devices"),
    (Other, "Other PCI devices"),
    (Input, "Keyboards and pointing devices"),
];

// Decode one native-size image per graphic. The two input categories
// share the keyboard artwork, with a separate graphic for pointer nodes.
pub(super) struct Icons {
    display: Icon,
    storage: Icon,
    network: Icon,
    audio: Icon,
    usb: Icon,
    keyboard: Icon,
    chip: Icon,
    card: Icon,
    mouse: Icon,
}

impl Icons {
    pub(super) fn load() -> Result<Self> {
        Ok(Self {
            display: Icon::decode(include_bytes!("../../config/icons/large/display.png"))?,
            storage: Icon::decode(include_bytes!("../../config/icons/large/storage.png"))?,
            network: Icon::decode(include_bytes!("../../config/icons/large/network.png"))?,
            audio: Icon::decode(include_bytes!("../../config/icons/large/audio.png"))?,
            usb: Icon::decode(include_bytes!("../../config/icons/large/usb.png"))?,
            keyboard: Icon::decode(include_bytes!("../../config/icons/large/keyboard.png"))?,
            chip: Icon::decode(include_bytes!("../../config/icons/large/chip.png"))?,
            card: Icon::decode(include_bytes!("../../config/icons/large/card.png"))?,
            mouse: Icon::decode(include_bytes!("../../config/icons/large/mouse.png"))?,
        })
    }

    fn get(&self, group: Group, pointer: bool) -> &Icon {
        match group {
            Display => &self.display,
            Storage => &self.storage,
            Network => &self.network,
            Audio => &self.audio,
            Usb | UsbDevice => &self.usb,
            System => &self.chip,
            Other => &self.card,
            Input if pointer => &self.mouse,
            InputController | Input => &self.keyboard,
        }
    }

    fn for_device(&self, device: &Device, name: &str) -> &Icon {
        if let Some(usb) = &device.usb {
            return match usb.kind.as_str() {
                "storage" => &self.storage,
                "keyboard" | "keyboard-mouse" => &self.keyboard,
                "mouse" => &self.mouse,
                _ => &self.usb,
            };
        }
        self.get(device.group, device.group == Input && name != "Keyboard")
    }
}

struct Device {
    group: Group,
    ids: Option<(u16, u16)>,
    name: &'static str,
    usb: Option<usb_inventory::Device>,
    // Accommodate the complete VFS entry name and the /dev/ prefix.
    location: Text<261>,
}

impl Device {
    fn pci(address: &str, class: u64, vendor: u16, device: u16) -> Result<Self> {
        let (group, fallback) = classify(class, vendor, device);
        let mut location = Text::new();
        write!(location, "{vendor:04x}:{device:04x}    PCI {address}").map_err(|_| -75)?;
        Ok(Self {
            group,
            ids: Some((vendor, device)),
            name: fallback,
            usb: None,
            location,
        })
    }

    fn input(node: &str) -> Result<Self> {
        let mut location = Text::new();
        write!(location, "/dev/{node}").map_err(|_| -75)?;
        let name = match node {
            "relmouse-elan" => "ELAN touchpad",
            "relmouse-trackpoint" => "TrackPoint",
            _ if node.starts_with("keyboard") => "Keyboard",
            _ => "Relative pointer",
        };
        Ok(Self {
            group: Input,
            ids: None,
            name,
            usb: None,
            location,
        })
    }

    fn usb(device: usb_inventory::Device) -> Result<Self> {
        let mut location = Text::new();
        write!(
            location,
            "{:04x}:{:04x}    USB {} port {} ({})",
            device.vendor,
            device.product,
            device.controller.as_str(),
            device.path.as_str(),
            device.speed.as_str()
        )
        .map_err(|_| -75)?;
        if let Some(transport) = &device.transport {
            write!(location, " [{}]", transport.as_str()).map_err(|_| -75)?;
        }
        Ok(Self {
            group: UsbDevice,
            ids: None,
            name: device.fallback(),
            usb: Some(device),
            location,
        })
    }

    fn names<'a>(&'a self, database: Option<&'a Database>) -> (&'a str, &'a str) {
        if let Some(device) = &self.usb {
            let maker = device
                .manufacturer
                .as_ref()
                .map_or("", |text| text.as_str().trim());
            let model = device.name.as_ref().map(|text| text.as_str().trim());
            return (
                maker,
                model.filter(|text| !text.is_empty()).unwrap_or(self.name),
            );
        }
        let (vendor, model) = match (database, self.ids) {
            (Some(database), Some((vendor, device))) => database.lookup(vendor, device),
            _ => (None, None),
        };
        (vendor.unwrap_or(""), model.unwrap_or(self.name))
    }

    fn label<'a>(vendor: &'a str, name: &'a str) -> impl Iterator<Item = char> + Clone + 'a {
        let prefix = vendor.trim_end_matches(" Corporation");
        let prefix = if name.starts_with(prefix) { "" } else { prefix };
        prefix
            .chars()
            .chain((!prefix.is_empty()).then_some(' '))
            .chain(name.chars())
    }
}

fn pci() -> Result<Buffer<Device>> {
    let mut records = Buffer::new();
    pci_names::enumerate(|address, class, vendor, device| {
        records.reserve_additional(1)?;
        records.push(Device::pci(address, class, vendor, device)?);
        Ok(())
    })?;
    records.sort_unstable_by(|a, b| {
        (a.group, a.location.as_str()).cmp(&(b.group, b.location.as_str()))
    });
    Ok(records)
}

fn inputs() -> Result<Buffer<Device>> {
    let mut records = Buffer::new();
    entries(b"/dev", |name, kind| {
        if kind == p::FS_DEVICE_KIND
            && (name.starts_with(b"keyboard") || name.starts_with(b"relmouse"))
        {
            records.reserve_additional(1)?;
            records.push(Device::input(core::str::from_utf8(name).map_err(|_| -22)?)?);
        }
        Ok(())
    })?;
    Ok(records)
}

fn usb_devices() -> Result<Buffer<Device>> {
    let mut records = Buffer::new();
    usb_inventory::enumerate(|device| {
        records.reserve_additional(1)?;
        records.push(Device::usb(device)?);
        Ok(())
    })?;
    Ok(records)
}

const TOP: usize = 52;
const HEIGHT: usize = 52;

enum Row<'a> {
    Header(usize, usize),
    Leaf(&'a Device),
    Status(&'static str),
}

pub(super) struct Hardware {
    database: Option<Database>,
    pci: Result<Buffer<Device>>,
    inputs: Result<Buffer<Device>>,
    usb: Result<Buffer<Device>>,
    collapsed: [bool; GROUPS.len()],
    selected: usize,
    offset: usize,
}

impl Hardware {
    pub(super) fn read() -> Self {
        Self {
            database: Database::load().ok(),
            usb: usb_devices(),
            ..Self::new(pci(), inputs())
        }
    }

    fn new(pci: Result<Buffer<Device>>, inputs: Result<Buffer<Device>>) -> Self {
        Self {
            database: None,
            pci,
            inputs,
            usb: Ok(Buffer::new()),
            collapsed: [false; GROUPS.len()],
            selected: 0,
            offset: 0,
        }
    }

    pub(super) fn refresh_usb(&mut self, size: (usize, usize)) {
        self.usb = usb_devices();
        self.reveal(size);
    }

    fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        let pci = self.pci.as_deref().unwrap_or_default();
        let inputs = self.inputs.as_deref().unwrap_or_default();
        let usb = self.usb.as_deref().unwrap_or_default();
        let status = [
            self.usb.is_err().then_some("USB inventory unavailable"),
            pci.is_empty().then_some(if self.pci.is_err() {
                "PCI inventory unavailable"
            } else {
                "No PCI devices discovered"
            }),
            inputs.is_empty().then_some(if self.inputs.is_err() {
                "Input inventory unavailable"
            } else {
                "No input devices discovered"
            }),
        ];
        let groups = GROUPS
            .iter()
            .enumerate()
            .flat_map(move |(index, &(group, _))| {
                let devices = match group {
                    Input => inputs,
                    UsbDevice => usb,
                    _ => {
                        &pci[pci.partition_point(|d| d.group < group)
                            ..pci.partition_point(|d| d.group <= group)]
                    }
                };
                let children = if self.collapsed[index] {
                    &[][..]
                } else {
                    devices
                };
                (!devices.is_empty())
                    .then_some(Row::Header(index, devices.len()))
                    .into_iter()
                    .chain(children.iter().map(Row::Leaf))
            });
        status.into_iter().flatten().map(Row::Status).chain(groups)
    }

    fn visible(size: (usize, usize)) -> usize {
        size.1.saturating_sub(TOP + 50) / HEIGHT
    }

    pub(super) fn bounds(&self, index: usize, size: (usize, usize)) -> PixelRect {
        rect(
            18,
            TOP + index.saturating_sub(self.offset) * HEIGHT,
            size.0.saturating_sub(44),
            HEIGHT,
        )
    }

    pub(super) fn hit(&self, x: usize, y: usize, size: (usize, usize)) -> Option<usize> {
        let pos = y.checked_sub(TOP)? / HEIGHT;
        let index = self.offset + pos;
        (pos < Self::visible(size)
            && contains(self.bounds(index, size), x, y)
            && self.rows().nth(index).is_some())
        .then_some(index)
    }

    pub(super) fn activate(&mut self, index: usize, size: (usize, usize)) {
        self.selected = index;
        let group = match self.rows().nth(index) {
            Some(Row::Header(group, _)) => Some(group),
            _ => None,
        };
        if let Some(group) = group {
            self.collapsed[group] ^= true;
        }
        self.reveal(size);
    }

    pub(super) fn reveal(&mut self, size: (usize, usize)) {
        let visible = Self::visible(size).max(1);
        let count = self.rows().count();
        self.selected = self.selected.min(count - 1);
        self.offset = self
            .offset
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(visible))
            .min(count.saturating_sub(visible));
    }

    pub(super) fn scroll(&mut self, delta: i32, size: (usize, usize)) {
        let visible = Self::visible(size).max(1);
        self.offset = self
            .offset
            .saturating_add_signed(delta as isize)
            .min(self.rows().count().saturating_sub(visible));
    }

    pub(super) fn key(&mut self, code: u64, repeat: bool, size: (usize, usize)) -> bool {
        let page = Self::visible(size).saturating_sub(1).max(1);
        match code {
            28 | 57 if !repeat => self.activate(self.selected, size),
            102 => self.selected = 0,
            107 => self.selected = self.rows().count() - 1,
            103 => self.selected = self.selected.saturating_sub(1),
            108 => self.selected += 1,
            104 => self.selected = self.selected.saturating_sub(page),
            109 => self.selected += page,
            _ => return false,
        }
        self.reveal(size);
        true
    }

    pub(super) fn draw(&self, paint: &mut Paint, icons: &Icons) -> Result<()> {
        let (w, h) = paint.size;
        let visible = Self::visible(paint.size);
        let count = self.rows().count();
        paint.panel(
            rect(16, TOP - 2, w.saturating_sub(32), visible * HEIGHT + 4),
            paint::INSET,
        );
        let mut hint = "Click a group or press Enter to expand or collapse.";
        for (pos, row) in self.rows().skip(self.offset).take(visible).enumerate() {
            let index = pos + self.offset;
            let bounds = self.bounds(index, paint.size);
            let selected = self.selected == index;
            let y = bounds.y;
            let muted = if selected { paint::INK } else { paint::MUTED };
            if selected {
                paint.fill(bounds, paint::BLUE);
            }
            match row {
                Row::Status(message) => {
                    paint.text(rect(26, y, w.saturating_sub(60), HEIGHT), message, muted)?;
                }
                Row::Header(i, n) => {
                    let (group, title) = GROUPS[i];
                    let mut text = Text::<64>::new();
                    write!(text, "{title}  ({n})").map_err(|_| -75)?;
                    paint.panel(rect(25, y + 21, 11, 11), paint::INSET);
                    paint.fill(rect(27, y + 26, 7, 1), paint::INK);
                    if self.collapsed[i] {
                        paint.fill(rect(30, y + 23, 1, 7), paint::INK);
                    }
                    icons.get(group, false).draw(paint, 43, y + 2)?;
                    paint.text(
                        rect(101, y, w.saturating_sub(131), HEIGHT),
                        text.as_str(),
                        paint::INK,
                    )?;
                }
                Row::Leaf(device) => {
                    let width = w.saturating_sub(164);
                    paint.fill(rect(65, y, 1, 26), paint::EDGE);
                    paint.fill(rect(65, y + 26, 9, 1), paint::EDGE);
                    let (vendor, name) = device.names(self.database.as_ref());
                    icons.for_device(device, name).draw(paint, 76, y + 2)?;
                    label(
                        paint,
                        rect(134, y + 4, width, 22),
                        Device::label(vendor, name),
                    )?;
                    paint.chars_at(
                        rect(134, y + 26, width, 20),
                        device.location.as_str().chars(),
                        muted,
                        13,
                    )?;
                    if selected {
                        hint = name;
                    }
                }
            }
        }
        if count > visible && visible != 0 {
            let height = visible * HEIGHT;
            let thumb = (height * visible / count).max(10);
            let y = (height - thumb) * self.offset / (count - visible);
            paint.fill(rect(w.saturating_sub(24), TOP, 6, height), paint::FACE);
            paint.fill(rect(w.saturating_sub(24), TOP + y, 6, thumb), paint::MUTED);
        }
        paint.chars_at(
            rect(18, h.saturating_sub(40), w.saturating_sub(134), 26),
            hint.chars(),
            paint::MUTED,
            13,
        )
    }
}

// Clip long database names at character boundaries inside the tree.
fn label(
    paint: &mut Paint,
    area: PixelRect,
    chars: impl Iterator<Item = char> + Clone,
) -> Result<()> {
    let mut width = 0i64;
    let limit = (area.width as i64 * 64).saturating_sub(6 * 64);
    let reserve = 3 * i64::from(paint.font.advance(14, '.')?);
    let mut keep = 0;
    for (i, ch) in chars.clone().enumerate() {
        width += i64::from(paint.font.advance(14, ch)?).max(0);
        if width > limit {
            return paint.chars_at(area, chars.take(keep).chain("...".chars()), paint::INK, 14);
        }
        if width + reserve <= limit {
            keep = i + 1;
        }
    }
    paint.chars_at(area, chars, paint::INK, 14)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(devices: impl IntoIterator<Item = Device>) -> Buffer<Device> {
        let mut rows = Buffer::new();
        for device in devices {
            rows.reserve_additional(1).unwrap();
            rows.push(device);
        }
        rows
    }

    #[test]
    fn hardware_artwork_decodes_at_native_size_and_rejects_launcher_icons() {
        let icons = Icons::load().unwrap();
        assert!(core::ptr::eq(icons.get(Input, true), &icons.mouse));
        assert!(core::ptr::eq(icons.get(Input, false), &icons.keyboard));
        assert!(core::ptr::eq(icons.get(Storage, false), &icons.storage));
        assert!(Icon::decode(include_bytes!("../../config/icons/keyboard.png")).is_err());
    }

    #[test]
    fn pci_names_are_independent_of_address_and_preserve_unknown_ids() {
        let graphics = Device::pci("03:00.0", 0x030000, 0x8086, 0x56b0).unwrap();
        assert_eq!(graphics.group, Display);
        let database = Database::fixture();
        assert_eq!(graphics.names(None), ("", "Display controller"));
        let (vendor, name) = graphics.names(Some(&database));
        assert_eq!(
            Device::label(vendor, name).collect::<String>(),
            "Intel DG2 [Arc Pro A30M]"
        );
        assert_eq!(graphics.location.as_str(), "8086:56b0    PCI 03:00.0");
        let unknown = Device::pci("0a:0b.7", 0x010802, 0, 0x1042).unwrap();
        assert_eq!(unknown.group, Storage);
        assert_eq!(unknown.names(Some(&database)), ("", "NVMe controller"));
        assert_eq!(unknown.location.as_str(), "0000:1042    PCI 0a:0b.7");
        assert_eq!(classify(0x0c0330, 0, 0), (Usb, "USB xHCI controller"));
        assert_eq!(classify(0xff0000, 0, 0), (Other, "PCI device"));
        assert_eq!(classify(0xff0000, 0x1af4, 0x1052).0, InputController);
    }

    #[test]
    fn usb_identity_uses_descriptor_strings_and_numeric_ids() {
        let device = Device::usb(usb_inventory::Device {
            controller: Text::from_bytes(b"00:14.0").unwrap(),
            path: Text::from_bytes(b"2.1").unwrap(),
            speed: Text::from_bytes(b"low-speed").unwrap(),
            vendor: 0x093a,
            product: 0x2510,
            kind: Text::from_bytes(b"mouse").unwrap(),
            transport: None,
            manufacturer: Text::from_bytes(b"PixArt"),
            name: Text::from_bytes(b"USB Optical Mouse"),
        })
        .unwrap();
        assert_eq!(device.group, UsbDevice);
        assert_eq!(
            device.names(Some(&Database::fixture())),
            ("PixArt", "USB Optical Mouse")
        );
        assert_eq!(
            device.location.as_str(),
            "093a:2510    USB 00:14.0 port 2.1 (low-speed)"
        );
    }

    #[test]
    fn usb_devices_prefer_device_type_artwork_with_generic_fallback() {
        let icons = Icons::load().unwrap();
        let make = |kind: &[u8], transport: Option<&[u8]>| {
            Device::usb(usb_inventory::Device {
                controller: Text::from_bytes(b"00:14.0").unwrap(),
                path: Text::from_bytes(b"1").unwrap(),
                speed: Text::from_bytes(b"super-speed").unwrap(),
                vendor: 0x152d,
                product: 0xa580,
                kind: Text::from_bytes(kind).unwrap(),
                transport: transport.and_then(Text::from_bytes),
                manufacturer: None,
                name: None,
            })
            .unwrap()
        };
        let uas = make(b"storage", Some(b"UAS"));
        let bot = make(b"storage", Some(b"BOT"));
        let keyboard = make(b"keyboard", None);
        let combo = make(b"keyboard-mouse", None);
        let mouse = make(b"mouse", None);
        let hub = make(b"hub", None);
        let unknown = make(b"device", None);

        assert!(core::ptr::eq(icons.for_device(&uas, ""), &icons.storage));
        assert!(core::ptr::eq(icons.for_device(&bot, ""), &icons.storage));
        assert!(uas.location.as_str().ends_with("[UAS]"));
        assert!(bot.location.as_str().ends_with("[BOT]"));
        assert!(core::ptr::eq(
            icons.for_device(&keyboard, ""),
            &icons.keyboard
        ));
        assert!(core::ptr::eq(icons.for_device(&combo, ""), &icons.keyboard));
        assert!(core::ptr::eq(icons.for_device(&mouse, ""), &icons.mouse));
        assert!(core::ptr::eq(icons.for_device(&hub, ""), &icons.usb));
        assert!(core::ptr::eq(icons.for_device(&unknown, ""), &icons.usb));
        assert!(core::ptr::eq(icons.get(UsbDevice, false), &icons.usb));
    }

    #[test]
    fn missing_and_empty_sources_are_distinct_and_independent() {
        let tree = Hardware::new(Err(-12), Ok(Buffer::new()));
        let mut rows = tree.rows();
        assert!(matches!(
            rows.next(),
            Some(Row::Status("PCI inventory unavailable"))
        ));
        assert!(matches!(
            rows.next(),
            Some(Row::Status("No input devices discovered"))
        ));
        assert!(rows.next().is_none());
        let tree = Hardware::new(Ok(Buffer::new()), Err(-13));
        let mut rows = tree.rows();
        assert!(matches!(
            rows.next(),
            Some(Row::Status("No PCI devices discovered"))
        ));
        assert!(matches!(
            rows.next(),
            Some(Row::Status("Input inventory unavailable"))
        ));
        let tree = Hardware::new(
            Err(-2),
            Ok(records([Device::input("relmouse-elan").unwrap()])),
        );
        let mut rows = tree.rows();
        assert!(matches!(rows.next(), Some(Row::Status(_))));
        assert!(matches!(rows.next(), Some(Row::Header(_, 1))));
        let Some(Row::Leaf(device)) = rows.next() else {
            panic!()
        };
        assert_eq!(device.name, "ELAN touchpad");
        assert_eq!(device.location.as_str(), "/dev/relmouse-elan");
    }

    #[test]
    fn disclosure_keyboard_and_wheel_keep_selection_and_visible_rows_consistent() {
        let pci = records((0..20).map(|i| Device::pci("00:00.0", 0x030000, 0, i).unwrap()));
        let inputs = records([Device::input("keyboard0").unwrap()]);
        let mut tree = Hardware::new(Ok(pci), Ok(inputs));
        let size = super::super::EXTENT;
        assert_eq!(tree.rows().count(), 23);
        assert_eq!(tree.hit(30, 78, size), Some(0));
        assert_eq!(tree.hit(30, TOP - 1, size), None);
        assert_eq!(tree.hit(30, TOP + HEIGHT * 7, size), None);
        tree.activate(0, size);
        assert_eq!(tree.rows().count(), 3);
        assert!(!tree.key(57, true, size));
        assert_eq!(tree.rows().count(), 3);
        assert!(tree.key(28, false, size));
        assert_eq!(tree.rows().count(), 23);
        tree.scroll(i32::MAX, size);
        assert_eq!(tree.hit(30, 78, size), Some(16));
        tree.scroll(i32::MIN, size);
        assert_eq!((tree.offset, tree.selected), (0, 0));
        assert!(tree.key(109, false, size));
        assert_eq!(tree.selected, 6);
        assert!(tree.key(107, false, size));
        assert_eq!((tree.offset, tree.selected), (16, 22));
        assert!(tree.key(103, false, size));
        assert!(tree.key(57, false, size));
        assert_eq!((tree.offset, tree.selected), (15, 21));
        tree.reveal((595, 126));
        assert_eq!(tree.offset, 21);
        tree.reveal((595, 1320));
        assert_eq!(tree.offset, 0);
    }
}
