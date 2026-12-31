//! Version 1 tray records. Each connection owns one replaceable icon and menu.
#![allow(dead_code)]

use crate::{desktop::*, desktop_geometry::Title};
use gultall_syscall as p;

pub const NAME: &[u8] = b"gultall.tray";
pub const PUT: u64 = 34;
pub const REMOVE: u64 = 35;
pub const INVOKE: u64 = 36;
pub const SIDE: usize = 16;
pub const PIXELS: usize = SIDE * SIDE;
pub const MAX_ITEMS: usize = 12;
const ENTRY: usize = 16;
pub const PACKET_BYTES: usize = HEADER + PIXELS * 4 + MAX_ITEMS * (ENTRY + WINDOW_TITLE_MAX);

#[derive(Clone, Copy)]
pub struct Item {
    /// Stock menu artwork only. Byte ten was reserved as zero (Generic).
    pub icon: menu_icon::MenuIcon<'static>,
    pub action: u64,
    pub enabled: bool,
    pub label: Title,
}

#[derive(Clone, Copy)]
pub struct Icon {
    pub pixels: [u32; PIXELS],
    items: [Option<Item>; MAX_ITEMS],
    count: usize,
}

impl Icon {
    pub const fn new(pixels: [u32; PIXELS]) -> Self {
        Self {
            pixels,
            items: [None; MAX_ITEMS],
            count: 0,
        }
    }

    pub fn add(&mut self, item: Item) -> Result<()> {
        if item.icon.standard_id().is_none()
            || item.action == 0
            || self.items().any(|other| other.action == item.action)
        {
            return Err(-22);
        }
        *self.items.get_mut(self.count).ok_or(-22)? = Some(item);
        self.count += 1;
        Ok(())
    }

    pub fn items(&self) -> impl ExactSizeIterator<Item = &Item> {
        self.items[..self.count]
            .iter()
            .map(|item| item.as_ref().unwrap())
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self> {
        let (pixels, rest) = bytes.split_at_checked(4 * PIXELS).ok_or(-22)?;
        bytes = rest;
        let mut icon = Self::new([0; PIXELS]);
        for (dst, src) in icon.pixels.iter_mut().zip(pixels.as_chunks::<4>().0) {
            *dst = u32::from_le_bytes(*src);
        }
        while !bytes.is_empty() {
            let (fields, rest) = bytes.split_at_checked(ENTRY).ok_or(-22)?;
            let action = u64::from_le_bytes(fields[..8].try_into().unwrap());
            let enabled = match fields[8] {
                0 => false,
                1 => true,
                _ => return Err(-22),
            };
            if fields[11..].iter().any(|&byte| byte != 0) {
                return Err(-22);
            }
            let (label, remaining) = rest.split_at_checked(fields[9] as usize).ok_or(-22)?;
            let label = Title::new(label).ok_or(-22)?;
            icon.add(Item {
                icon: menu_icon::MenuIcon::standard(fields[10]).ok_or(-22)?,
                action,
                enabled,
                label,
            })?;
            bytes = remaining;
        }
        Ok(icon)
    }

    pub fn encode(&self, bytes: &mut [u8]) -> usize {
        let (pixels, _) = bytes.split_at_mut(4 * PIXELS);
        for (dst, src) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(self.pixels) {
            *dst = src.to_le_bytes();
        }
        let mut end = 4 * PIXELS;
        for item in self.items() {
            let label = item.label.text();
            bytes[end..end + ENTRY].fill(0);
            bytes[end..end + 8].copy_from_slice(&item.action.to_le_bytes());
            bytes[end + 8] = u8::from(item.enabled);
            bytes[end + 9] = label.len() as u8;
            bytes[end + 10] = item.icon.standard_id().unwrap();
            end += ENTRY;
            bytes[end..end + label.len()].copy_from_slice(label);
            end += label.len();
        }
        end
    }
}

#[derive(Clone, Copy)]
pub struct Registration {
    pub id: u64,
    pub revision: u64,
    pub icon: Icon,
}

/// One independently owned tray connection. The application drains events
/// and replies on its UI loop and sends a heartbeat at least every five seconds.
pub struct Client {
    requests: Handle,
    replies: Handle,
}

impl Client {
    pub fn connect(directory: u64) -> Result<Self> {
        let rendezvous = open_name(directory, 0, p::SEND, NAME)?;
        let replies = endpoint_with_flags(8, HEADER, 1, p::ENDPOINT_LOCAL_RECEIVE)?;
        let attachment = p::Attachment {
            handle: replies.0,
            rights: p::SEND,
        };
        let deadline = p::monotonic_time().saturating_add(REPLY_DEADLINE);
        loop {
            match send(rendezvous.0, &header(CONNECT, 0, 0), Some(&attachment)) {
                Err(-11) if p::monotonic_time() < deadline => sleep(TICK)?,
                result => {
                    result?;
                    break;
                }
            }
        }
        let mut packet = [0; HEADER];
        loop {
            match try_receive(replies.0, &mut packet, true) {
                Err(-11) if p::monotonic_time() < deadline => sleep(TICK)?,
                Ok((HEADER, requests)) => {
                    let Some((REPLY, error, CONNECT)) = decode(&packet) else {
                        return Err(-74);
                    };
                    status(error as i64)?;
                    return Ok(Self {
                        requests: requests.ok_or(-74)?,
                        replies,
                    });
                }
                Err(error) => return Err(error),
                Ok(_) => return Err(-74),
            }
        }
    }

    pub fn put(&self, icon: &Icon) -> Result<()> {
        let mut packet = [0; PACKET_BYTES];
        packet[..HEADER].copy_from_slice(&header(PUT, 0, 0));
        let end = HEADER + icon.encode(&mut packet[HEADER..]);
        send(self.requests.0, &packet[..end], None)
    }

    pub fn remove(&self) -> Result<()> {
        send(self.requests.0, &header(REMOVE, 0, 0), None)
    }

    pub fn heartbeat(&self) -> Result<()> {
        send(self.requests.0, &header(HEARTBEAT, 0, 0), None)
    }

    pub fn poll(&self) -> Result<Option<Event>> {
        let mut packet = [0; HEADER];
        match try_receive(self.replies.0, &mut packet, false) {
            Err(-11) => Ok(None),
            Ok((HEADER, _)) => match decode(&packet) {
                Some((HEARTBEAT, 0, 0)) => Ok(None),
                Some((INVOKE, action, 0)) => Ok(Some(Event::Invoke(action))),
                Some((REPLY, code, operation @ (PUT | REMOVE))) => Ok(Some(Event::Reply {
                    operation,
                    code: code as i64,
                })),
                _ => Err(-74),
            },
            Err(error) => Err(error),
            Ok(_) => Err(-74),
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        shutdown(self.requests.0);
    }
}

pub enum Event {
    Invoke(u64),
    Reply { operation: u64, code: i64 },
}

#[cfg(all(test, desktop_shell_payload))]
#[test]
fn rejects_invalid_menu_records_and_round_trips_the_maximum() {
    let label = Title::new(&[b'x'; WINDOW_TITLE_MAX]).unwrap();
    let mut icon = Icon::new([0xff12_3456; PIXELS]);
    for action in 1..=MAX_ITEMS as u64 {
        icon.add(Item {
            icon: menu_icon::MenuIcon::Copy,
            action,
            enabled: action != 1,
            label,
        })
        .unwrap();
    }
    assert_eq!(
        icon.add(Item {
            icon: menu_icon::MenuIcon::Generic,
            action: 99,
            enabled: true,
            label
        }),
        Err(-22)
    );
    let mut packet = [0; PACKET_BYTES - HEADER];
    assert_eq!(icon.encode(&mut packet), packet.len());
    let decoded = Icon::decode(&packet).unwrap();
    assert_eq!(decoded.pixels, icon.pixels);
    let fields = |item: &Item| (item.action, item.enabled, item.label, item.icon);
    assert!(decoded.items().map(fields).eq(icon.items().map(fields)));
    assert!(Icon::decode(&packet[..packet.len() - 1]).is_err());
    packet[4 * PIXELS + 10] = 255;
    assert!(Icon::decode(&packet).is_err());
    packet[4 * PIXELS + 10] = 0;
    packet[4 * PIXELS + 8] = 2;
    assert!(Icon::decode(&packet).is_err());
    packet[4 * PIXELS + 8] = 0;
    let second = 4 * PIXELS + ENTRY + WINDOW_TITLE_MAX;
    packet[second..second + 8].copy_from_slice(&1u64.to_le_bytes());
    assert!(Icon::decode(&packet).is_err());
}
