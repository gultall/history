//! Private init/greeter protocol. Every greeter receives new anonymous channels.
//! Credential records never carry handles, account IDs, or variable pointers.

use gultall_syscall as p;

use crate::secret;

pub const USER_BYTES: usize = 32;
pub const PASSWORD_BYTES: usize = 128;
const PASSWORD: usize = 3 + USER_BYTES;
pub const PACKET_BYTES: usize = PASSWORD + PASSWORD_BYTES;
pub const READY: u8 = 1;
const ATTEMPT: u8 = 2;
pub const REJECTED: u8 = 3;
pub const START_UNLOCK: u8 = 4;
// Value 5 was used by the earlier probe, which checked the bootstrap power ABI.
pub const UNLOCK_CONFINEMENT_PROBED: u8 = 6;
pub const CANCEL: u8 = 7;
pub const CHANGE_REQUIRED: u8 = 8;
const CHANGE: u8 = 9;
pub const CHANGE_REJECTED: u8 = 10;
/// Trusted prompt process exit status for cancellation. This complements the
/// cancel packet when process completion becomes observable first.
pub const PROMPT_CANCELLED_STATUS: u64 = 2;

pub struct Packet([u8; PACKET_BYTES]);

impl Packet {
    pub const fn new() -> Self {
        Self([0; PACKET_BYTES])
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        &mut self.0
    }

    pub fn attempt(&mut self) -> Option<(&[u8], &mut [u8])> {
        let (headers, password) = self.0.split_at_mut(PASSWORD);
        if headers[0] != ATTEMPT {
            return None;
        }
        let name = headers.get(3..3 + usize::from(headers[1]))?;
        let password = password.get_mut(..usize::from(headers[2]))?;
        Some((name, password))
    }

    pub fn replacement(&mut self) -> Option<&mut [u8]> {
        if self.0[0] != CHANGE || self.0[1] != 0 {
            return None;
        }
        let length = usize::from(self.0[2]);
        self.0[PASSWORD..]
            .get_mut(..length)
            .filter(|bytes| !bytes.is_empty())
    }

    pub fn submit_replacement(&mut self, channel: u64, repeated: &Self) -> Result<(), i64> {
        let mut difference = self.0[2] ^ repeated.0[2];
        for (a, b) in self.0[PASSWORD..].iter().zip(&repeated.0[PASSWORD..]) {
            difference |= a ^ b;
        }
        if self.0[2] == 0 || difference != 0 {
            self.clear_password();
            return Err(-22);
        }
        self.0[0] = CHANGE;
        let result = send(channel, &self.0);
        self.clear_password();
        result
    }

    pub fn visible(&self) -> (&[u8], usize) {
        (
            &self.0[3..3 + usize::from(self.0[1])],
            usize::from(self.0[2]),
        )
    }

    pub fn push(&mut self, password: bool, byte: u8) {
        let (size, start, max) = if password {
            (2, PASSWORD, PASSWORD_BYTES)
        } else {
            (1, 3, USER_BYTES)
        };
        let used = usize::from(self.0[size]);
        if used < max {
            self.0[start + used] = byte;
            self.0[size] += 1;
        }
    }

    pub fn backspace(&mut self, password: bool) {
        let (size, start) = if password { (2, PASSWORD) } else { (1, 3) };
        if self.0[size] != 0 {
            self.0[size] -= 1;
            let at = start + usize::from(self.0[size]);
            secret::erase(&mut self.0[at..at + 1]);
        }
    }

    pub fn submit(&mut self, channel: u64) -> Result<(), i64> {
        self.0[0] = ATTEMPT;
        let result = send(channel, &self.0);
        self.clear_password();
        result
    }

    pub fn clear_password(&mut self) {
        self.0[2] = 0;
        secret::erase(&mut self.0[PASSWORD..]);
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        secret::erase(&mut self.0);
    }
}

pub fn send(handle: u64, bytes: &[u8]) -> Result<(), i64> {
    let desc = p::MessageDesc {
        size: 48,
        version: 1,
        flags: 0,
        endpoint: handle,
        buffer: bytes.as_ptr() as u64,
        bytes: bytes.len() as u64,
    };
    // SAFETY: descriptor and readable bytes are stable through the synchronous call.
    match unsafe { p::message_send(&desc as *const _ as u64) } {
        n if n == bytes.len() as i64 => Ok(()),
        n if n < 0 => Err(n),
        _ => Err(-5),
    }
}

pub fn receive(handle: u64, bytes: &mut [u8]) -> Result<usize, i64> {
    let desc = p::MessageDesc {
        size: 48,
        version: 1,
        flags: 0,
        endpoint: handle,
        buffer: bytes.as_mut_ptr() as u64,
        bytes: bytes.len() as u64,
    };
    // SAFETY: descriptor and writable resident bytes are disjoint and exclusive.
    match unsafe { p::message_receive(&desc as *const _ as u64) } {
        n if n < 0 => Err(n),
        n if n <= bytes.len() as i64 => Ok(n as usize),
        _ => Err(-5),
    }
}
