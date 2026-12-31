//! Shared presentation data from the kernel's versioned hardware report.
use crate::system_report::{self, Text};

#[derive(Default)]
pub(super) struct Identity {
    pub manufacturer: Option<Text<64>>,
    product_name: Option<Text<64>>,
    product_version: Option<Text<64>>,
    pub firmware_vendor: Option<Text<64>>,
    pub firmware_version: Option<Text<64>>,
    pub firmware_date: Option<Text<64>>,
}

impl Identity {
    pub fn read() -> Self {
        let mut identity = Self::default();
        let result = system_report::read(b"/sys/hardware", |key, value| {
            match key {
                b"manufacturer" => identity.manufacturer = value.text(),
                b"product_name" => identity.product_name = value.text(),
                b"product_version" => identity.product_version = value.text(),
                b"firmware_vendor" => identity.firmware_vendor = value.text(),
                b"firmware_version" => identity.firmware_version = value.text(),
                b"firmware_date" => identity.firmware_date = value.text(),
                _ => {}
            }
            Ok(())
        });
        if result.is_ok() {
            identity
        } else {
            Self::default()
        }
    }

    pub fn model(&self) -> Option<&str> {
        let name = self.product_name.as_ref().map(Text::as_str);
        let version = self.product_version.as_ref().map(Text::as_str);
        let lenovo = self
            .manufacturer
            .as_ref()
            .is_some_and(|vendor| vendor.as_str().eq_ignore_ascii_case("Lenovo"));
        let thinkpad = version.is_some_and(|version| {
            version
                .get(..8)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ThinkPad"))
                && (version.len() == 8 || version.as_bytes()[8] == b' ')
        });
        // Lenovo puts the ThinkPad model in the version and the machine type in the name.
        if lenovo && thinkpad {
            version
        } else {
            name.or(version)
        }
    }
}
