//! An interactive shell's private, per-session cwd channel. The first message
//! is an optional absolute directory (empty means the inherited startup cwd).
//! Later requests carry only a fresh send-only reply endpoint. No descriptors
//! for filesystem objects cross IPC. Rechecking chdir in the new shell also
//! handles paths detached or made inaccessible after the snapshot.
use crate::{buffer::Buffer, desktop::*};
use gultall_syscall as p;

// Bound the optional UI request and reply budget independently of VFS path limits.
const MAX: usize = 64 * 1024;
pub const RIGHTS: u64 = p::RECEIVE | p::SHUTDOWN;

fn read(endpoint: u64) -> Result<Buffer<u8>> {
    let mut bytes = Buffer::new();
    bytes.reserve(4096)?;
    loop {
        for _ in bytes.len()..bytes.capacity() {
            bytes.push(0);
        }
        match try_receive(endpoint, &mut bytes, false) {
            Err(-90) if bytes.len() < MAX => bytes.reserve(bytes.len() * 2)?,
            Err(error) => return Err(error),
            Ok((n, _)) => {
                bytes.truncate_bytes(n);
                return Ok(bytes);
            }
        }
    }
}

pub fn channel(origin: Option<u64>) -> Result<Handle> {
    let endpoint = endpoint(2, MAX, 1)?;
    let path = origin.and_then(|source| request(source).ok());
    send(endpoint.0, path.as_deref().unwrap_or_default(), None)?;
    Ok(endpoint)
}

fn request(source: u64) -> Result<Buffer<u8>> {
    let reply = endpoint(1, MAX, 0)?;
    send(
        source,
        b"?",
        Some(&p::Attachment {
            handle: reply.0,
            rights: p::SEND,
        }),
    )?;
    let deadline = p::monotonic_time().saturating_add(250_000_000);
    loop {
        match read(reply.0) {
            Err(-11) if p::monotonic_time() < deadline => sleep(1_000_000)?,
            result => return result,
        }
    }
}

pub struct Service(Handle, Handle);
impl Service {
    pub fn start(
        startup: &p::Startup,
        change: fn(&[u8]) -> Result<()>,
        worker: extern "C" fn(),
    ) -> Result<Self> {
        let index = startup.grant_count.checked_sub(1).ok_or(-13)?;
        let channel = grant(startup, index as usize, p::ENDPOINT, RIGHTS)?;
        let path = read(channel.0)?;
        if path.starts_with(b"/") {
            let _ = change(&path);
        }
        let task = thread(worker, channel.0)?;
        Ok(Self(channel, task))
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        shutdown(self.0.0);
        let _ = join(&self.1);
    }
}

pub fn serve(channel: u64, cwd: fn() -> Result<Buffer<u8>>) -> ! {
    let mut bytes = [0u8; 1];
    while let Ok((1, Some(reply))) = receive(channel, &mut bytes, true) {
        let path = cwd().ok().filter(|p| p.len() <= MAX);
        let _ = send(reply.0, path.as_deref().unwrap_or_default(), None);
    }
    thread_exit()
}
