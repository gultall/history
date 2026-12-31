//! USB Mass Storage Bulk-Only Transport and shared SCSI disk commands.
//! The endpoint owner serializes a BOT CBW/data/CSW exchange. Stream-capable
//! pipes issue the same disk commands through UAS Information Units.
use gultall_core::Error;

pub(super) trait Bulk {
    fn scsi(&mut self, tag: u32, cdb: &[u8], data: Data<'_>) -> Result<Status, Error>
    where
        Self: Sized,
    {
        bot_command(self, tag, cdb, data)
    }

    fn take_sense(&mut self) -> Option<Sense> {
        None
    }

    fn streamed(&self) -> bool {
        false
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), Error>;
    fn receive(&mut self, bytes: &mut [u8]) -> Result<(), Error>;
    fn receive_short(&mut self, bytes: &mut [u8]) -> Result<usize, Error>;
    #[cfg(feature = "m44c-io-trace")]
    fn trace_command(&self, tag: u32, cdb: &[u8], bytes: u32, result: &str);
}

pub(super) enum Data<'a> {
    None,
    In(&'a mut [u8]),
    InShort(&'a mut [u8], &'a mut usize),
    Out(&'a [u8]),
}

impl Data<'_> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::None => 0,
            Self::In(bytes) | Self::InShort(bytes, _) => bytes.len(),
            Self::Out(bytes) => bytes.len(),
        }
    }
}

pub(super) enum Status {
    Passed,
    Failed,
}

impl Status {
    pub(super) fn passed(self) -> Result<(), CommandError> {
        match self {
            Self::Passed => Ok(()),
            Self::Failed => Err(CommandError::Rejected),
        }
    }
}

/// A validated command failure leaves the BOT exchange synchronized. A
/// transport fault can leave data or status pending and requires retirement.
#[derive(Debug)]
pub(super) enum CommandError {
    InvalidRange,
    Rejected,
    FlushRejected { cdb_bytes: u8, sense: Option<Sense> },
    Transport(Error),
}

impl From<CommandError> for Error {
    // Probe releases the slot on any failure, so it only needs the cause.
    fn from(error: CommandError) -> Self {
        match error {
            CommandError::InvalidRange
            | CommandError::Rejected
            | CommandError::FlushRejected { .. } => Self::Invalid,
            CommandError::Transport(cause) => cause,
        }
    }
}

/// Normalized fixed or descriptor SCSI sense header.
#[derive(Debug)]
pub(super) struct Sense {
    current: bool,
    key: u8,
    asc: u8,
    ascq: u8,
}

impl Sense {
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let response = bytes.first()? & 0x7f;
        let current = matches!(response, 0x70 | 0x72);
        match response {
            0x70 | 0x71 if bytes.len() >= 14 && bytes[7] >= 6 => Some(Self {
                current,
                key: bytes[2] & 15,
                asc: bytes[12],
                ascq: bytes[13],
            }),
            0x72 | 0x73 if bytes.len() >= 8 => Some(Self {
                current,
                key: bytes[1] & 15,
                asc: bytes[2],
                ascq: bytes[3],
            }),
            _ => None,
        }
    }

    fn invalid_opcode(&self) -> bool {
        self.current && (self.key, self.asc, self.ascq) == (5, 0x20, 0)
    }
}

pub(super) fn bot_command(
    pipe: &mut impl Bulk,
    tag: u32,
    cdb: &[u8],
    data: Data<'_>,
) -> Result<Status, Error> {
    if cdb.is_empty() || cdb.len() > 16 {
        return Err(Error::Invalid);
    }
    let direction = if matches!(data, Data::In(_) | Data::InShort(..)) {
        0x80
    } else {
        0
    };
    let length = u32::try_from(data.len()).map_err(|_| Error::Invalid)?;
    let mut wrapper = [0; 31];
    wrapper[..4].copy_from_slice(b"USBC");
    wrapper[4..8].copy_from_slice(&tag.to_le_bytes());
    wrapper[8..12].copy_from_slice(&length.to_le_bytes());
    wrapper[12] = direction;
    wrapper[14] = cdb.len() as u8;
    wrapper[15..15 + cdb.len()].copy_from_slice(cdb);
    let result = exchange(pipe, tag, &wrapper, length, data);
    #[cfg(feature = "m44c-io-trace")]
    pipe.trace_command(
        tag,
        cdb,
        length,
        match &result {
            Ok(Status::Passed) => "passed",
            Ok(Status::Failed) => "rejected",
            Err(_) => "transport-error",
        },
    );
    result
}

fn exchange(
    pipe: &mut impl Bulk,
    tag: u32,
    wrapper: &[u8; 31],
    length: u32,
    data: Data<'_>,
) -> Result<Status, Error> {
    pipe.send(wrapper)?;
    let mut expected_residue = 0;
    match data {
        Data::None => (),
        Data::In(bytes) => pipe.receive(bytes)?,
        Data::InShort(bytes, size) => {
            *size = pipe.receive_short(bytes)?;
            let actual = u32::try_from(*size).map_err(|_| Error::Invalid)?;
            expected_residue = length.checked_sub(actual).ok_or(Error::Invalid)?;
        }
        Data::Out(bytes) => pipe.send(bytes)?,
    }
    let mut status = [0; 13];
    pipe.receive(&mut status)?;
    if status[..4] == *b"USBS" && status[4..8] == tag.to_le_bytes() {
        let residue = u32::from_le_bytes(status[8..12].try_into().unwrap());
        match status[12] {
            0 if residue == expected_residue => return Ok(Status::Passed),
            1 if residue <= length => return Ok(Status::Failed),
            _ => (),
        }
    }
    crate::log!(
        "M27 BOT unexpected status tag={:#x} wrapper={:02x?}\n",
        tag,
        status
    );
    Err(Error::Invalid)
}

/// Geometry, BOT tag sequence and flush mode for one SCSI logical unit.
/// Callers retire the attachment after a transport error.
pub(super) struct Disk {
    tag: u32,
    flush_mode: FlushMode,
    geometry: gultall_core::block::Geometry,
}

#[cfg(not(feature = "qualification"))]
#[derive(Default)]
pub(super) struct Probe {
    tag: u32,
    start_sent: bool,
}

#[cfg(not(feature = "qualification"))]
impl Probe {
    /// A completed readiness poll leaves the pipe synchronized while a
    /// spinning-up disk waits for its next poll.
    pub(super) fn poll(&mut self, pipe: &mut impl Bulk) -> Result<Option<Disk>, Error> {
        self.tag = self.tag.wrapping_add(1);
        if let Status::Failed = pipe.scsi(self.tag, &[0; 6], Data::None)? {
            let sense = if pipe.streamed() {
                pipe.take_sense().ok_or(Error::Invalid)?
            } else {
                let mut bytes = [0; 18];
                let mut size = 0;
                self.tag = self.tag.wrapping_add(1);
                pipe.scsi(
                    self.tag,
                    &[0x03, 0, 0, 0, 18, 0],
                    Data::InShort(&mut bytes, &mut size),
                )?
                .passed()?;
                Sense::decode(&bytes[..size]).ok_or(Error::Invalid)?
            };
            match (sense.current, sense.key, sense.asc, sense.ascq) {
                (true, 6, _, _) | (true, 2, 0x04, 0x01) => return Ok(None),
                (true, 2, 0x04, 0x00 | 0x02) => {
                    if !self.start_sent {
                        // IMMED and START let the drive spin up independently.
                        self.tag = self.tag.wrapping_add(1);
                        pipe.scsi(self.tag, &[0x1b, 1, 0, 0, 1, 0], Data::None)?
                            .passed()?;
                        self.start_sent = true;
                    }
                    return Ok(None);
                }
                _ if sense.invalid_opcode() => {}
                _ => return Err(Error::Unsupported),
            }
        }
        Disk::probe_capacity(pipe, self.tag).map(Some)
    }
}

enum FlushMode {
    Cache10,
    Cache16,
    WriteThrough,
}

enum CacheReport {
    Disabled,
    PageAbsent,
    Unverified,
}

fn unsupported_flush(result: &Result<(), CommandError>) -> bool {
    matches!(result, Err(CommandError::FlushRejected { sense: Some(sense), .. })
        if sense.invalid_opcode())
}

impl Disk {
    /// The M27 system image requires 512-byte media. READ CAPACITY(10)'s
    /// saturation value requires READ CAPACITY(16), outside this boot profile.
    pub(super) fn probe(pipe: &mut impl Bulk) -> Result<Self, Error> {
        Self::probe_capacity(pipe, 0)
    }

    fn probe_capacity(pipe: &mut impl Bulk, previous_tag: u32) -> Result<Self, Error> {
        let mut capacity = [0; 8];
        let mut cdb = [0; 10];
        cdb[0] = 0x25; // READ CAPACITY(10).
        let mut tag = previous_tag.wrapping_add(1);
        if let Status::Failed = pipe.scsi(tag, &cdb, Data::In(&mut capacity))? {
            // A device the firmware did not open can report power-on or
            // reset Unit Attention on its first command. Clear it with a
            // fixed-format REQUEST SENSE and retry capacity once.
            if pipe.streamed() {
                if !pipe
                    .take_sense()
                    .is_some_and(|sense| sense.current && sense.key == 6)
                {
                    return Err(Error::Unsupported);
                }
            } else {
                let mut sense = [0; 18];
                tag += 1;
                pipe.scsi(tag, &[0x03, 0, 0, 0, 18, 0], Data::In(&mut sense))?
                    .passed()?;
                if !matches!(sense[0] & 0x7f, 0x70 | 0x71) || sense[2] & 15 != 6 {
                    return Err(Error::Unsupported);
                }
            }
            tag += 1;
            pipe.scsi(tag, &cdb, Data::In(&mut capacity))?.passed()?;
        }
        let last = u32::from_be_bytes(capacity[..4].try_into().unwrap());
        let logical_size = u32::from_be_bytes(capacity[4..].try_into().unwrap());
        if last == u32::MAX || logical_size != 512 {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            tag,
            flush_mode: FlushMode::Cache10,
            geometry: gultall_core::block::Geometry {
                blocks: u64::from(last) + 1,
                logical_size,
            },
        })
    }

    pub(super) fn geometry(&self) -> gultall_core::block::Geometry {
        self.geometry
    }

    fn run(
        &mut self,
        pipe: &mut impl Bulk,
        cdb: &[u8],
        data: Data<'_>,
    ) -> Result<(), CommandError> {
        self.tag = self.tag.wrapping_add(1);
        pipe.scsi(self.tag, cdb, data)
            .map_err(CommandError::Transport)?
            .passed()
    }

    pub(super) fn cdb(
        &self,
        opcode: u8,
        first: u64,
        bytes: usize,
    ) -> Result<[u8; 10], CommandError> {
        let invalid = |_| CommandError::InvalidRange;
        let first = self
            .geometry
            .sector(first, bytes)
            .map_err(|_| CommandError::InvalidRange)?;
        let first = u32::try_from(first).map_err(invalid)?;
        let blocks = u16::try_from(bytes / self.geometry.logical_size as usize).map_err(invalid)?;
        let mut cdb = [0; 10];
        cdb[0] = opcode;
        cdb[2..6].copy_from_slice(&first.to_be_bytes());
        cdb[7..9].copy_from_slice(&blocks.to_be_bytes());
        Ok(cdb)
    }

    pub(super) fn read(
        &mut self,
        pipe: &mut impl Bulk,
        first: u64,
        bytes: &mut [u8],
    ) -> Result<(), CommandError> {
        let cdb = self.cdb(0x28, first, bytes.len())?;
        self.run(pipe, &cdb, Data::In(bytes))
    }

    pub(super) fn write(
        &mut self,
        pipe: &mut impl Bulk,
        first: u64,
        bytes: &[u8],
    ) -> Result<(), CommandError> {
        let cdb = self.cdb(0x2a, first, bytes.len())?;
        self.run(pipe, &cdb, Data::Out(bytes))
    }

    fn sync_cache(&mut self, pipe: &mut impl Bulk, long: bool) -> Result<(), CommandError> {
        // Whole logical unit, with IMMED clear for both command widths.
        let mut cdb = [0; 16];
        let cdb_bytes = if long {
            cdb[0] = 0x91;
            16
        } else {
            cdb[0] = 0x35;
            10
        };
        match self.run(pipe, &cdb[..cdb_bytes], Data::None) {
            Err(CommandError::Rejected) => {
                let mut bytes = [0; 18];
                let mut size = 0;
                let sense = if pipe.streamed() {
                    pipe.take_sense()
                } else {
                    match self.run(
                        pipe,
                        &[0x03, 0, 0, 0, 18, 0],
                        Data::InShort(&mut bytes, &mut size),
                    ) {
                        Ok(()) => Sense::decode(&bytes[..size]),
                        Err(CommandError::Rejected) => None,
                        Err(error) => return Err(error),
                    }
                };
                Err(CommandError::FlushRejected {
                    cdb_bytes: cdb_bytes as u8,
                    sense,
                })
            }
            result => result,
        }
    }

    fn read_cache_mode(
        &mut self,
        pipe: &mut impl Bulk,
        bytes: &mut [u8],
    ) -> Result<usize, CommandError> {
        let mut size = 0;
        // MODE SENSE(6), current values of the caching mode page (08h).
        let cdb = [0x1a, 0, 0x08, 0, bytes.len() as u8, 0];
        self.run(pipe, &cdb, Data::InShort(bytes, &mut size))?;
        Ok(size)
    }

    fn cache_report(&mut self, pipe: &mut impl Bulk) -> Result<CacheReport, CommandError> {
        let mut header = [0; 4];
        if self.read_cache_mode(pipe, &mut header)? != header.len() {
            return Ok(CacheReport::Unverified);
        }
        let length = usize::from(header[0]) + 1;
        // A successful response can explicitly contain only the mode header.
        // A header advertising more data must be followed by a complete reply.
        if length == header.len() && header[3] == 0 {
            return Ok(CacheReport::PageAbsent);
        }
        let mut buffer = [0; u8::MAX as usize];
        // Four header bytes and a complete 20-byte caching page are required.
        if !(24..=buffer.len()).contains(&length) {
            return Ok(CacheReport::Unverified);
        }
        let size = self.read_cache_mode(pipe, &mut buffer[..length])?;
        if size != length || usize::from(buffer[0]) + 1 != length {
            return Ok(CacheReport::Unverified);
        }
        let page_offset = 4 + usize::from(buffer[3]);
        let Some(page) = buffer[..size].get(page_offset..) else {
            return Ok(CacheReport::Unverified);
        };
        if page.len() >= 20
            && page[0] & 0x7f == 0x08
            && (18..=page.len() - 2).contains(&usize::from(page[1]))
            && page[2] & 0x04 == 0
        {
            Ok(CacheReport::Disabled)
        } else {
            Ok(CacheReport::Unverified)
        }
    }

    pub(super) fn flush(&mut self, pipe: &mut impl Bulk) -> Result<(), CommandError> {
        match self.flush_mode {
            FlushMode::WriteThrough => return Ok(()),
            FlushMode::Cache16 => return self.sync_cache(pipe, true),
            FlushMode::Cache10 => {}
        }
        let result = self.sync_cache(pipe, false);
        if !unsupported_flush(&result) {
            return result;
        }
        let result = self.sync_cache(pipe, true);
        if result.is_ok() {
            self.flush_mode = FlushMode::Cache16;
        } else if unsupported_flush(&result) {
            match self.cache_report(pipe) {
                Ok(CacheReport::Disabled) => {
                    self.flush_mode = FlushMode::WriteThrough;
                    crate::klog::public!("USB storage: device reports write cache disabled");
                    return Ok(());
                }
                Ok(CacheReport::PageAbsent) if !pipe.streamed() => {
                    // Compatibility default for devices that implement
                    // neither flush command and omit the caching mode page.
                    self.flush_mode = FlushMode::WriteThrough;
                    crate::klog::public!(
                        "USB storage: no caching mode page and flush unsupported, assuming write-through"
                    );
                    return Ok(());
                }
                Ok(CacheReport::PageAbsent | CacheReport::Unverified)
                | Err(CommandError::Rejected) => {}
                Err(error) => return Err(error),
            }
        }
        result
    }
}

pub(super) fn interface(
    config: &[u8],
    superspeed: bool,
) -> Result<Option<super::xhci::Interface>, Error> {
    use super::xhci::{Endpoint, Interface};
    let header = config.first_chunk::<9>().ok_or(Error::Invalid)?;
    if header[..2] != [9, 2]
        || header[5] == 0
        || usize::from(u16::from_le_bytes([header[2], header[3]])) != config.len()
    {
        return Err(Error::Invalid);
    }
    let mut current = false;
    let mut endpoints = [None, None];
    let mut pending = None;
    let mut chosen = None;
    let mut bytes = &config[9..];
    while !bytes.is_empty() {
        let prefix = bytes.first_chunk::<2>().ok_or(Error::Invalid)?;
        let length = usize::from(prefix[0]);
        let (descriptor, rest) = bytes
            .split_at_checked(length)
            .filter(|_| length >= 2)
            .ok_or(Error::Invalid)?;
        bytes = rest;
        if pending.is_some() && descriptor[1] != 0x30 {
            return Err(Error::Invalid);
        }
        match descriptor[1] {
            4 => {
                if length < 9 {
                    return Err(Error::Invalid);
                }
                if current {
                    return Err(Error::Invalid); // Incomplete BOT settings.
                }
                current = descriptor[3] == 0 && descriptor[5..8] == [8, 6, 80];
                if current && descriptor[4] != 2 {
                    return Err(Error::Unsupported);
                }
            }
            5 if current => {
                if length < 7 {
                    return Err(Error::Invalid);
                }
                let address = descriptor[2];
                let number = address & 15;
                let direction = address >> 7;
                let packet = u16::from_le_bytes([descriptor[4], descriptor[5]]);
                if number == 0
                    || address & 0x70 != 0
                    || descriptor[3] & 3 != 2
                    || packet == 0
                    || packet > if superspeed { 1024 } else { 512 }
                    || endpoints[direction as usize].is_some()
                {
                    return Err(Error::Invalid);
                }
                endpoints[direction as usize] = Some(Endpoint {
                    dci: 2 * number + direction,
                    packet,
                    burst: 0,
                });
                if superspeed {
                    pending = Some(direction as usize);
                }
            }
            0x30 if current => {
                let direction = pending.take().ok_or(Error::Invalid)?;
                if length < 6 || descriptor[2] > 15 {
                    return Err(Error::Invalid);
                }
                endpoints[direction].as_mut().unwrap().burst = descriptor[2];
            }
            _ => {}
        }
        if let [Some(out), Some(read)] = endpoints
            && pending.is_none()
        {
            if chosen.is_some() {
                return Err(Error::Unsupported);
            }
            chosen = Some(Interface {
                configuration: header[5],
                out,
                read,
            });
            current = false;
            endpoints = [None, None];
        }
    }
    if current {
        return Err(Error::Invalid);
    }
    Ok(chosen)
}
