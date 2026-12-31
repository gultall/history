//! USB class selection runs after the host has addressed the device and
//! read its configuration. A binding owns the endpoint configuration for
//! its class. Unsupported interfaces leave the port unclaimed.
use super::{
    bot, uas,
    xhci::{Controller, Interface, Link, Port},
};
use gultall_core::Error;

#[derive(Clone, Copy)]
pub(super) enum Binding {
    BulkStorage(Interface),
    Uas(uas::Interface),
    #[cfg(not(feature = "qualification"))]
    Hid(super::hid::Interfaces),
    #[cfg(not(feature = "qualification"))]
    Hub(super::hub::Hub),
}

impl Binding {
    pub(super) fn select(
        config: &[u8],
        superspeed: bool,
        low: bool,
        full: bool,
        downstream: bool,
        streams: bool,
    ) -> Result<Self, Error> {
        if superspeed
            && streams
            && let Some(interface) = uas::interface(config)
        {
            return Ok(Self::Uas(interface));
        }
        if let Some(storage) = bot::interface(config, superspeed)?
            && !low
            && (!full || downstream)
        {
            return Ok(Self::BulkStorage(storage));
        }
        #[cfg(not(feature = "qualification"))]
        if !superspeed {
            return super::hid::interfaces(config, low, full).map(Self::Hid);
        }
        Err(Error::Unsupported)
    }

    pub(super) fn configure(
        self,
        host: &mut Controller,
        slot: u8,
        link: Link,
    ) -> Result<Self, Error> {
        match self {
            Self::Uas(interface) => {
                host.configure_uas(slot, link, interface)?;
                crate::klog::public!("USB storage port {}: UAS transport", link.path);
            }
            Self::BulkStorage(interface) => {
                host.configure_bulk(slot, link, interface)?;
                crate::klog::public!(
                    "M27 xHCI enumerated a Bulk-Only Storage interface on port {}",
                    link.path
                );
            }
            #[cfg(not(feature = "qualification"))]
            Self::Hub(_) => unreachable!("hubs are configured by the host"),
            #[cfg(not(feature = "qualification"))]
            Self::Hid(interface) => {
                return host.configure_hid(slot, link, interface).map(Self::Hid);
            }
        }
        Ok(self)
    }
}

/// Configure is part of binding a slot. Probe hands the configured slot
/// to the selected class driver before that driver publishes a device.
pub(super) enum Attached {
    Storage(bot::Disk),
}

pub(super) fn probe(host: &mut Controller, port: Port) -> Result<Attached, Error> {
    match port.binding() {
        Binding::BulkStorage(_) | Binding::Uas(_) => {
            bot::Disk::probe(&mut host.pipe(port, None)).map(Attached::Storage)
        }
        #[cfg(not(feature = "qualification"))]
        Binding::Hid(_) | Binding::Hub(_) => Err(Error::Unsupported),
    }
}
