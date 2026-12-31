//! Transport for the existing account and sign-in services. The client reads
//! only the public projection and sends secrets through sensitive endpoints.

use crate::{
    buffer::Buffer,
    desktop::{self, Handle, Result},
    wire::*,
};
use gultall_syscall as p;

pub type Id = [u8; 16];
const PACKET_BYTES: usize = 292;

#[derive(Clone, Copy)]
pub struct User([u8; USER_BYTES]);

impl User {
    pub fn id(&self) -> Id {
        self.0[..16].try_into().unwrap()
    }
    pub fn ordinal(&self) -> u32 {
        u32::from_le_bytes(self.0[16..20].try_into().unwrap())
    }
    pub fn name(&self) -> &[u8] {
        &self.0[24..24 + self.0[21] as usize]
    }
    pub fn full_name(&self) -> &[u8] {
        &self.0[56..56 + self.0[22] as usize]
    }
    pub fn has(&self, flag: u8) -> bool {
        self.0[20] & flag != 0
    }
    pub fn status(&self) -> &'static str {
        match (self.has(ENABLED), self.has(NEEDS_PASSWORD), self.has(ADMIN)) {
            (true, true, _) => "Password change required",
            (true, false, _) => "Active",
            (false, _, true) => "Disabled",
            (false, _, false) => "Retired",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Tag([u8; TAG_BYTES]);

impl Tag {
    pub fn id(&self) -> Id {
        self.0[..16].try_into().unwrap()
    }
    pub fn name(&self) -> &[u8] {
        let name = &self.0[16..];
        &name[..name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len())]
    }
}

pub struct Snapshot {
    pub users: Buffer<User>,
    pub tags: Buffer<Tag>,
    members: Buffer<[u8; MEMBERSHIP_BYTES]>,
    pub manage: bool,
}

impl Snapshot {
    pub fn empty() -> Self {
        Self {
            users: Buffer::new(),
            tags: Buffer::new(),
            members: Buffer::new(),
            manage: false,
        }
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let (header, tail) = bytes.split_first_chunk::<HEADER_BYTES>().ok_or(-74)?;
        let size = |at, width: usize| {
            let count = u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
            (count as usize).checked_mul(width).ok_or(-75)
        };
        let (users, tail) = tail.split_at_checked(size(0, USER_BYTES)?).ok_or(-74)?;
        let (tags, members) = tail.split_at_checked(size(4, TAG_BYTES)?).ok_or(-74)?;
        if members.len() != size(8, MEMBERSHIP_BYTES)? || header[12] > 1 {
            return Err(-74);
        }
        let mut result = Self {
            manage: header[12] == 1,
            ..Self::empty()
        };
        for row in users.as_chunks::<USER_BYTES>().0 {
            if !(1..=32).contains(&row[21]) || row[22] as usize > FULL_NAME_BYTES {
                return Err(-74);
            }
            result.users.reserve_additional(1)?;
            result.users.push(User(*row));
        }
        for row in tags.as_chunks::<TAG_BYTES>().0 {
            result.tags.reserve_additional(1)?;
            result.tags.push(Tag(*row));
        }
        for row in members.as_chunks::<MEMBERSHIP_BYTES>().0 {
            result.members.reserve_additional(1)?;
            result.members.push(*row);
        }
        result.tags.sort_unstable_by(|a, b| a.name().cmp(b.name()));
        Ok(result)
    }

    pub fn assigned(&self, user: Id, tag: Id) -> bool {
        let mut key = [0; MEMBERSHIP_BYTES];
        key[..16].copy_from_slice(&user);
        key[16..].copy_from_slice(&tag);
        self.members.binary_search(&key).is_ok()
    }
}

struct Request([u8; PACKET_BYTES]);

impl Drop for Request {
    fn drop(&mut self) {
        crate::secret::erase(&mut self.0);
    }
}

pub struct Service {
    directory: u64,
    accounts: Handle,
}

impl Service {
    pub fn new(directory: u64) -> Result<Self> {
        Ok(Self {
            directory,
            accounts: Self::open(directory, b"account-management")?,
        })
    }

    fn open(directory: u64, name: &[u8]) -> Result<Handle> {
        let request = p::OpenDesc {
            size: 64,
            version: 1,
            flags: 0,
            directory,
            name: name.as_ptr() as u64,
            name_bytes: name.len() as u64,
            object_type: p::ENDPOINT,
            rights: p::SEND,
        };
        // SAFETY: the descriptor and counted name are readable through the call.
        Handle::new(unsafe { p::object_open(&request as *const _ as u64) })
    }

    fn exchange(
        endpoint: u64,
        bytes: &mut [u8],
        output: &mut [u8],
        carrier: bool,
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<Option<Handle>> {
        let reply = desktop::endpoint(1, output.len(), u64::from(carrier))?;
        let attachment = p::Attachment {
            handle: reply.0,
            rights: p::SEND | p::SHUTDOWN,
        };
        let deadline = p::monotonic_time().saturating_add(65_000_000_000);
        let sent = crate::desktop_client::send_until(endpoint, bytes, Some(&attachment), deadline);
        crate::secret::erase(bytes);
        sent?;
        loop {
            match desktop::try_receive(reply.0, output, carrier) {
                Ok((len, handle)) if len == output.len() => return Ok(handle),
                Ok(_) => return Err(-74),
                Err(-11) if p::monotonic_time() < deadline => {
                    progress()?;
                    desktop::sleep(10_000_000)?;
                }
                Err(-11) => return Err(-110),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn snapshot(&self, progress: &mut dyn FnMut() -> Result<()>) -> Result<Snapshot> {
        let mut bytes = [0; PACKET_BYTES];
        bytes[0] = SNAPSHOT;
        let mut reply = [0; 8];
        let handle = Self::exchange(self.accounts.0, &mut bytes, &mut reply, true, progress)?;
        let count = desktop::status(i64::from_le_bytes(reply))? as usize;
        let mut buffer = Buffer::new();
        buffer.reserve(count)?;
        for _ in 0..count {
            buffer.push(0);
        }
        let handle = handle.ok_or(-74)?;
        let (received, _) = desktop::receive(handle.0, &mut buffer, false)?;
        if received != count {
            return Err(-74);
        }
        Snapshot::decode(&buffer)
    }

    pub fn change(
        &self,
        operation: u8,
        name: &[u8],
        current: &[u8],
        new: &[u8],
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        if name.len() > 32 || current.len() > 128 || new.len() > 128 {
            return Err(-22);
        }
        let mut request = Request([0; PACKET_BYTES]);
        request.0[0] = operation;
        request.0[1] = name.len() as u8;
        request.0[2..2 + name.len()].copy_from_slice(name);
        request.0[34] = current.len() as u8;
        request.0[35] = new.len() as u8;
        request.0[36..36 + current.len()].copy_from_slice(current);
        request.0[164..164 + new.len()].copy_from_slice(new);
        let mut reply = [0; 24];
        let size = if (4..=8).contains(&operation) { 24 } else { 8 };
        Self::exchange(
            self.accounts.0,
            &mut request.0,
            &mut reply[..size],
            false,
            progress,
        )?;
        desktop::status(i64::from_le_bytes(reply[..8].try_into().unwrap())).map(drop)
    }

    pub fn automatic(
        &self,
        name: &[u8],
        enabled: bool,
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        let mut request = [0; 33];
        request[0] = if enabled { 2 } else { 1 };
        let length = if enabled {
            request[1..1 + name.len()].copy_from_slice(name);
            1 + name.len()
        } else {
            1
        };
        self.sign_in(&mut request[..length], progress).map(drop)
    }

    #[allow(dead_code)] // Used by the separate Automatic Login applet.
    pub fn automatic_id(&self, progress: &mut dyn FnMut() -> Result<()>) -> Result<Option<u32>> {
        self.sign_in(&mut [4], progress)?
            .checked_sub(1)
            .map(|id| u32::try_from(id).map_err(|_| -74))
            .transpose()
    }

    #[allow(dead_code)] // Used by the separate Automatic Login applet.
    pub fn save_automatic_id(
        &self,
        id: u32,
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        if id == 0 {
            return self.sign_in(&mut [1], progress).map(drop);
        }
        let mut request = [5; 5];
        request[1..].copy_from_slice(&id.to_le_bytes());
        self.sign_in(&mut request, progress).map(drop)
    }

    fn sign_in(&self, request: &mut [u8], progress: &mut dyn FnMut() -> Result<()>) -> Result<u64> {
        let service = Self::open(self.directory, b"sign-in-settings")?;
        let mut reply = [0; 8];
        Self::exchange(service.0, request, &mut reply, false, progress)?;
        desktop::status(i64::from_le_bytes(reply))
    }

    pub fn membership(
        &self,
        user: Id,
        tag: Id,
        assign: bool,
        progress: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        let operation = if assign {
            ADD_MEMBERSHIP
        } else {
            REMOVE_MEMBERSHIP
        };
        self.change(operation, &user, &tag, &[], progress)
    }
}
