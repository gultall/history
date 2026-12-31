//! Descriptor identities from the native xHCI root-port inventory.
use crate::system_report::{self, Report, Text};

pub(super) struct Device {
    pub controller: Text<16>,
    pub path: Text<8>,
    pub speed: Text<24>,
    pub vendor: u16,
    pub product: u16,
    pub kind: Text<16>,
    pub transport: Option<Text<16>>,
    pub manufacturer: Option<Text<378>>,
    pub name: Option<Text<378>>,
}

pub(super) fn enumerate(mut visit: impl FnMut(Device) -> Result<(), i64>) -> Result<(), i64> {
    let mut report = Report::array(b"/sys/usb", b"{\"version\":2,\"devices\":[")?;
    let mut bytes = [0; 1536];
    while let Some(len) = report.next(&mut bytes)? {
        let (mut controller, mut path, mut speed, mut vendor, mut product, mut kind) =
            (None, None, None, None, None, None);
        let (mut manufacturer, mut name, mut transport) = (None, None, None);
        system_report::fields(&mut bytes[..len], |key, value| {
            match key {
                b"controller" => controller = value.text(),
                b"path" => path = value.text(),
                b"speed" => speed = value.text(),
                b"vendor" => vendor = value.number().and_then(|n| u16::try_from(n).ok()),
                b"product" => product = value.number().and_then(|n| u16::try_from(n).ok()),
                b"kind" => kind = value.text(),
                b"manufacturer" => manufacturer = value.text(),
                b"name" => name = value.text(),
                b"transport" => transport = value.text(),
                _ => {}
            }
            Ok(())
        })?;
        visit(Device {
            controller: controller.ok_or(-22)?,
            path: path.ok_or(-22)?,
            speed: speed.ok_or(-22)?,
            vendor: vendor.ok_or(-22)?,
            product: product.ok_or(-22)?,
            kind: kind.ok_or(-22)?,
            transport,
            manufacturer,
            name,
        })?;
    }
    Ok(())
}

impl Device {
    pub fn fallback(&self) -> &'static str {
        match self.kind.as_str() {
            "keyboard" => "USB keyboard",
            "mouse" => "USB mouse",
            "keyboard-mouse" => "USB keyboard and mouse",
            "hub" => "USB hub",
            "storage" => "USB storage",
            _ => "USB device",
        }
    }
}
