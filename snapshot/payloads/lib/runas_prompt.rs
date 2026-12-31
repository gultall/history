//! Private protocol between one login's runasd and init seat worker.
//! The request endpoint carries a read-only carrier with the absolute source
//! pathname from the executable witness. Its header and returned comparison
//! timestamp are never exposed to clients.

use gultall_syscall as p;

pub const REQUEST_BYTES: usize = 136;
pub const REPLY_BYTES: usize = 56;

pub struct Request {
    pub id: [u8; 32],
    pub sender: p::MessageSender,
    pub context: p::LoginLaunchContext,
    pub deadline: u64,
    pub target: [u8; 16],
    pub path_bytes: u64,
    pub policy: u64,
}

impl Request {
    pub fn encode(&self) -> [u8; REQUEST_BYTES] {
        let mut bytes = [0; REQUEST_BYTES];
        bytes[..32].copy_from_slice(&self.id);
        bytes[32..48].copy_from_slice(&self.sender.effective);
        bytes[48..64].copy_from_slice(&self.target);
        for (slot, value) in bytes[64..].as_chunks_mut::<8>().0.iter_mut().zip([
            self.sender.process,
            self.sender.session,
            self.sender.terminal,
            self.context.verification,
            self.context.terminal_verification,
            self.context.job_generation,
            self.deadline,
            self.path_bytes,
            self.policy,
        ]) {
            *slot = value.to_le_bytes();
        }
        bytes
    }

    pub fn decode(bytes: &[u8; REQUEST_BYTES]) -> Self {
        let word = |i: usize| u64::from_le_bytes(bytes[64 + i * 8..72 + i * 8].try_into().unwrap());
        Self {
            id: bytes[..32].try_into().unwrap(),
            sender: p::MessageSender {
                effective: bytes[32..48].try_into().unwrap(),
                process: word(0),
                session: word(1),
                terminal: word(2),
                ..p::MessageSender::default()
            },
            target: bytes[48..64].try_into().unwrap(),
            context: p::LoginLaunchContext {
                verification: word(3),
                terminal_verification: word(4),
                job_generation: word(5),
            },
            deadline: word(6),
            path_bytes: word(7),
            policy: word(8),
        }
    }
}

pub fn reply(id: [u8; 32], result: Result<u64, i64>, rejected: u64) -> [u8; REPLY_BYTES] {
    let mut bytes = [0; REPLY_BYTES];
    bytes[..32].copy_from_slice(&id);
    match result {
        Ok(compared) => bytes[40..48].copy_from_slice(&compared.to_le_bytes()),
        Err(error) => bytes[32..40].copy_from_slice(&error.to_le_bytes()),
    }
    bytes[48..].copy_from_slice(&rejected.to_le_bytes());
    bytes
}

pub fn result(bytes: &[u8; REPLY_BYTES]) -> ([u8; 32], Result<u64, i64>, u64) {
    let id = bytes[..32].try_into().unwrap();
    let status = i64::from_le_bytes(bytes[32..40].try_into().unwrap());
    let comparison = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
    let result = match (status, comparison) {
        (0, 1..) => Ok(comparison),
        (-4095..=-1, 0) => Err(status),
        _ => Err(-74),
    };
    (
        id,
        result,
        u64::from_le_bytes(bytes[48..].try_into().unwrap()),
    )
}
