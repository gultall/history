//! SuperSpeed USB Attached SCSI interface and Information Unit layout.
use super::xhci::Endpoint;
use gultall_core::Error;

pub(super) const DEPTH: usize = 2;
pub(super) const STREAM_CONTEXTS: usize = 4;
pub(super) const COMMAND_BYTES: usize = 32;
pub(super) const STATUS_BYTES: usize = 272;

#[derive(Clone, Copy)]
pub(super) struct Interface {
    pub(super) configuration: u8,
    pub(super) number: u8,
    pub(super) alternate: u8,
    // Indexed by Pipe Usage ID minus one.
    pub(super) pipes: [Endpoint; 4],
}

pub(super) fn interface(config: &[u8]) -> Option<Interface> {
    let header = config.first_chunk::<9>()?;
    if header[..2] != [9, 2]
        || header[5] == 0
        || usize::from(u16::from_le_bytes([header[2], header[3]])) != config.len()
    {
        return None;
    }

    let mut rest = &config[9..];
    let mut setting = None;
    let mut pipes = [None; 4];
    let mut endpoint = None;
    let mut companion = None;
    let mut count = 0;
    loop {
        if rest.is_empty() || rest.get(1) == Some(&4) {
            if let (Some((number, alternate)), [Some(cmd), Some(status), Some(input), Some(out)]) =
                (setting, pipes)
                && count == 4
                && endpoint.is_none()
                && companion.is_none()
            {
                return Some(Interface {
                    configuration: header[5],
                    number,
                    alternate,
                    pipes: [cmd, status, input, out],
                });
            }
            if rest.is_empty() {
                return None;
            }
        }

        let length = usize::from(rest[0]);
        let (desc, tail) = rest.split_at_checked(length).filter(|_| length >= 2)?;
        rest = tail;
        match desc[1] {
            4 => {
                let desc = desc.first_chunk::<9>()?;
                setting =
                    (desc[4] == 4 && desc[5..8] == [8, 6, 0x62]).then_some((desc[2], desc[3]));
                pipes = [None; 4];
                endpoint = None;
                companion = None;
                count = 0;
            }
            5 if setting.is_some() => {
                let desc = desc.first_chunk::<7>()?;
                let address = desc[2];
                let number = address & 15;
                let packet = u16::from_le_bytes([desc[4], desc[5]]);
                count += 1;
                if endpoint.is_some()
                    || companion.is_some()
                    || count > 4
                    || number == 0
                    || address & 0x70 != 0
                    || desc[3] & 3 != 2
                    || packet != 1024
                {
                    setting = None;
                    continue;
                }
                endpoint = Some(Endpoint {
                    dci: number * 2 + (address >> 7),
                    packet,
                    burst: 0,
                });
            }
            0x30 if setting.is_some() => {
                let desc = desc.first_chunk::<6>()?;
                let Some(mut pipe) = endpoint.take() else {
                    setting = None;
                    continue;
                };
                if desc[2] > 15 || desc[3] > 16 {
                    setting = None;
                    continue;
                }
                pipe.burst = desc[2];
                companion = Some((pipe, desc[3]));
            }
            0x24 if setting.is_some() => {
                let desc = desc.first_chunk::<4>()?;
                let Some((pipe, streams)) = companion.take() else {
                    setting = None;
                    continue;
                };
                let id = usize::from(desc[2]);
                if !(1..=4).contains(&id)
                    || pipes[id - 1].is_some()
                    || pipes
                        .iter()
                        .flatten()
                        .any(|other: &Endpoint| other.dci == pipe.dci)
                    || (pipe.dci & 1 == 1) != matches!(id, 2 | 3)
                    || if id == 1 {
                        streams != 0
                    } else {
                        (1usize << streams) < DEPTH
                    }
                {
                    setting = None;
                    continue;
                }
                pipes[id - 1] = Some(pipe);
            }
            _ => {}
        }
    }
}

pub(super) fn command(tag: u16, cdb: &[u8]) -> Result<[u8; COMMAND_BYTES], Error> {
    if cdb.is_empty() || cdb.len() > 16 {
        return Err(Error::Invalid);
    }
    let mut iu = [0; COMMAND_BYTES];
    iu[0] = 1;
    iu[2..4].copy_from_slice(&tag.to_be_bytes());
    iu[16..16 + cdb.len()].copy_from_slice(cdb);
    Ok(iu)
}

pub(super) fn status(bytes: &[u8], tag: u16) -> Result<(bool, &[u8]), Error> {
    let header = bytes.first_chunk::<16>().ok_or(Error::Invalid)?;
    if header[0] != 3 || header[2..4] != tag.to_be_bytes() {
        return Err(Error::Invalid);
    }
    let sense_bytes = usize::from(u16::from_be_bytes([header[14], header[15]]));
    let sense = bytes.get(16..16 + sense_bytes).ok_or(Error::Invalid)?;
    Ok((header[6] == 0, sense))
}
