//! The evaluator owns a standard output binding to an unnamed ramfs file.
//! The waiting shell holds its own positional read handle. No bounded pipe
//! can stall the job or prevent the shell from observing a job stop.
use super::{
    Buffer, Handle, Result, extend, open, reserve,
    session::{Effect, Session},
    status,
};
use gultall_syscall as p;

pub(super) const RUN: &[u8] = b"--capture-command";

pub(super) fn output() -> Result<Handle> {
    let rights = p::FS_READ | p::FS_WRITE;
    match open(b"/tmp", p::FS_TEMPORARY, rights) {
        // The legacy ramfs image mounts its scratch filesystem at /mount.
        Err(-2) => open(b"/mount", p::FS_TEMPORARY, rights),
        other => other,
    }
}

pub(super) fn read(output: &Handle) -> Result<Buffer<u8>> {
    let mut result = Buffer::new();
    let mut chunk = Buffer::new();
    reserve(&mut chunk, 4096)?;
    for _ in 0..4096 {
        chunk.push(0);
    }
    loop {
        let call = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: output.0,
            buffer: chunk.as_mut_ptr() as u64,
            bytes: chunk.len() as u64,
            offset: result.len() as u64,
        };
        // SAFETY: the descriptor and exclusive output are resident and the
        // parent pins the retained file handle throughout collection.
        let count = status(unsafe { p::fs_read(&call as *const _ as u64) })? as usize;
        if count == 0 {
            let end = result
                .iter()
                .rposition(|&byte| byte != b'\n')
                .map_or(0, |i| i + 1);
            result.truncate_bytes(end);
            return Ok(result);
        }
        let bytes = chunk.get(..count).ok_or(-5)?;
        if bytes.contains(&0) {
            return Err(-22);
        }
        extend(&mut result, bytes)?;
    }
}

fn number(bytes: &[u8]) -> Result<usize> {
    if bytes.is_empty() {
        return Err(-22);
    }
    bytes.iter().try_fold(0usize, |n, &b| {
        if !b.is_ascii_digit() {
            return Err(-22);
        }
        n.checked_mul(10)
            .and_then(|n| n.checked_add(usize::from(b - b'0')))
            .ok_or(-22)
    })
}

/// # Safety
/// Caller pins the startup header and all referenced arrays and strings.
#[inline(never)]
pub(super) unsafe fn invocation(startup: &p::Startup, argv: &[&[u8]]) -> Option<Result<u32>> {
    if argv.first().copied() != Some(RUN) {
        return None;
    }
    Some((|| {
        let [_, source, previous, vars, aliases, rest @ ..] = argv else {
            return Err(-22);
        };
        let previous = u32::try_from(number(previous)?).map_err(|_| -22)?;
        let (vars, rest) = rest.split_at_checked(number(vars)?).ok_or(-22)?;
        let aliases = number(aliases)?.checked_mul(2).ok_or(-22)?;
        let (aliases, args) = rest.split_at_checked(aliases).ok_or(-22)?;
        // SAFETY: caller pins the startup record and its environment.
        let (mut session, _) = unsafe { Session::new(startup, args, true)? };
        session.set_capture_context(previous, vars, aliases.as_chunks::<2>().0)?;
        if let Effect::Exit(code) = session.evaluate(source)? {
            Ok(code)
        } else {
            Ok(session.status)
        }
    })())
}
