//! Class requests and interrupt status endpoint for one external hub.
use super::xhci::Endpoint;
use gultall_core::Error;

// A single xHCI route tier encodes a downstream port in four bits.
pub(super) const ROUTED_PORTS: usize = 15;

#[derive(Clone, Copy)]
pub(super) struct Interface {
    pub configuration: u8,
    pub status: Endpoint,
    pub interval: u8,
}

impl Interface {
    pub fn parse(config: &[u8], superspeed: bool, full: bool) -> Result<Self, Error> {
        // BOT's descriptor walk has already validated lengths.
        let mut hub = false;
        let mut status = None;
        let mut interval = 0;
        let mut bytes = &config[9..];
        while !bytes.is_empty() {
            let (descriptor, rest) = bytes.split_at(usize::from(bytes[0]));
            bytes = rest;
            match descriptor[1] {
                4 => hub = descriptor[3] == 0 && descriptor[5] == 9,
                5 if hub => {
                    if descriptor.len() < 7 || status.is_some() {
                        return Err(Error::Invalid);
                    }
                    let address = descriptor[2];
                    let packet = u16::from_le_bytes([descriptor[4], descriptor[5]]);
                    if address & 0xf0 != 0x80
                        || address & 15 == 0
                        || descriptor[3] & 3 != 3
                        || !(1..=super::xhci::HID_PACKET as u16).contains(&packet)
                    {
                        return Err(Error::Invalid);
                    }
                    interval = match descriptor[6] {
                        n @ 1..=255 if full => (u16::from(n) * 8).ilog2() as u8,
                        n @ 1..=16 => n - 1,
                        _ => return Err(Error::Invalid),
                    };
                    status = Some(Endpoint {
                        dci: (address & 15) * 2 + 1,
                        packet,
                        burst: 0,
                    });
                }
                0x30 if hub && superspeed && (descriptor.len() < 6 || descriptor[2] != 0) => {
                    return Err(Error::Unsupported);
                }
                _ => {}
            }
        }
        Ok(Self {
            configuration: config[5],
            status: status.ok_or(Error::Unsupported)?,
            interval,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Hub {
    pub status: Endpoint,
    pub ports: u8,
    pub ready_at: u64,
    pub high_speed: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Status {
    pub flags: u16,
    pub changes: u16,
}

impl Status {
    pub fn connected(self) -> bool {
        self.flags & 1 != 0
    }

    pub fn enabled(self) -> bool {
        self.flags & 2 != 0
    }

    /// Check the hub's latched connection state without acknowledging it.
    pub fn same_device(self) -> bool {
        self.connected() && self.enabled() && !self.connection_changed()
    }

    pub fn connection_changed(self) -> bool {
        self.changes & 1 != 0
    }
}
