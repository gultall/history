//! Resolve names through the active login's authenticated account service.
//! A request addresses one object and returns only its public label.
use crate::{
    buffer::Buffer,
    desktop::{self, Handle, Result},
    desktop_client::send_until,
};
use gultall_syscall as p;

#[path = "../lib/identity_wire.rs"]
mod wire;

pub(super) use wire::{ACCOUNT_NAME, TAG_NAME};

pub(super) struct Names(Handle);

impl Names {
    pub fn new(directory: u64) -> Result<Self> {
        let name = b"account-management";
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
        // SAFETY: the counted name and complete descriptor remain resident.
        Handle::new(unsafe { p::object_open(&request as *const _ as u64) }).map(Self)
    }

    fn request<const N: usize>(&self, operation: u8, key: &[u8], deadline: u64) -> Result<[u8; N]> {
        let mut request = [0; 292];
        if key.len() > 32 {
            return Err(-22);
        }
        request[0] = operation;
        request[1] = key.len() as u8;
        request[2..2 + key.len()].copy_from_slice(key);
        let reply = desktop::endpoint(1, N, 0)?;
        let attachment = p::Attachment {
            handle: reply.0,
            rights: p::SEND | p::SHUTDOWN,
        };
        send_until(self.0.0, &request, Some(&attachment), deadline)?;
        let mut result = [0; N];
        loop {
            match desktop::try_receive(reply.0, &mut result, false) {
                Ok((n, _)) if n == N => return Ok(result),
                Ok(_) => return Err(-5),
                Err(-11) if p::monotonic_time() < deadline => desktop::sleep(1_000_000)?,
                Err(-11) => return Err(-110),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn label(&self, operation: u8, id: &[u8; 16], deadline: u64) -> Result<Buffer<u8>> {
        let reply = self.request::<{ wire::NAME_REPLY }>(operation, id, deadline)?;
        let count = i64::from_le_bytes(reply[..8].try_into().unwrap());
        if count < 0 {
            return Err(count);
        }
        let name = reply
            .get(8..8 + count as usize)
            .filter(|name| !name.is_empty())
            .ok_or(-5)?;
        super::bytes(&[name])
    }

    pub fn uuid(&self, name: &[u8], user: bool) -> Result<[u8; 16]> {
        let reply = self.request::<24>(
            if user { wire::ACCOUNT_UUID } else { 6 },
            name,
            p::monotonic_time().saturating_add(1_000_000_000),
        )?;
        let status = i64::from_le_bytes(reply[..8].try_into().unwrap());
        if status != 0 {
            return Err(status);
        }
        Ok(reply[8..].try_into().unwrap())
    }
}
