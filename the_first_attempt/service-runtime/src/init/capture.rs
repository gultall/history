//! Native immutable configuration and launch input capture. Entry-set and all
//! mutable content fences overlap; source handles never become path-based aliases.
use super::io::{self, Io, Result};
use pingu_native_api::{launch, mutable as fs, services, storage};
pub(super) const FILES: usize = 8;
#[derive(Clone, Copy)]
pub(super) struct Text {
    pub name: [u8; 134],
    pub name_len: usize,
    pub bytes: [u8; 4096],
    pub length: usize,
    pub local: bool,
}
impl Text {
    pub const fn empty() -> Self {
        Self {
            name: [0; 134],
            name_len: 0,
            bytes: [0; 4096],
            length: 0,
            local: false,
        }
    }
}
pub(super) fn system(io: &mut Io, path: &str, rights: u64) -> Result<u64> {
    let relative = path.strip_prefix("/system/").ok_or(4u64)?;
    io.invoke(storage::ROOT, [16, 0, 0, 0, 0, 0, 0], &[])?;
    let mut directory = io.value(0);
    let mut parts = relative.split('/').peekable();
    while let Some(name) = parts.next() {
        if name.is_empty() || name == "." || name == ".." {
            io::close(directory)?;
            return Err(1);
        }
        let result = io.invoke(
            storage::OPEN,
            [
                directory,
                name.len() as u64,
                if parts.peek().is_some() { 16 } else { rights },
                0,
                0,
                0,
                0,
            ],
            name.as_bytes(),
        );
        io::close(directory)?;
        result?;
        directory = io.value(0);
    }
    Ok(directory)
}
pub(super) fn open_local(
    io: &mut Io,
    root: u64,
    directory: u64,
    name: &[u8],
    rights: u64,
) -> Result<u64> {
    io.rpc(
        fs::COMMAND_OPEN,
        [root, directory, name.len() as u64, rights, 0, 0],
        name,
    )?;
    Ok(io.value(1))
}
pub(super) fn child_directory(io: &mut Io, root: u64, parent: u64, name: &str) -> Result<u64> {
    match open_local(io, root, parent, name.as_bytes(), 504) {
        Ok(handle) => Ok(handle),
        Err(15) => {
            io.rpc(
                fs::COMMAND_CREATE,
                [parent, name.len() as u64, 0o700, 0, 504, 1],
                name.as_bytes(),
            )?;
            Ok(io.value(1))
        }
        Err(error) => Err(error),
    }
}
pub(super) fn sealed(
    io: &mut Io,
    source: u64,
    executable: bool,
    local: bool,
    expected: u64,
) -> Result<(u64, u64)> {
    io.invoke(
        launch::CAPTURE,
        [source, u64::from(executable), expected, 0, 0, 0, 0],
        &[],
    )?;
    let construction = io.value(0);
    if !local {
        return Ok((construction, 0));
    }
    let result = (|| {
        io.rpc(fs::COMMAND_INFO, [construction, 0, 0, 0, 0, 0], &[])?;
        for position in (0..expected).step_by(4096) {
            io.rpc(
                fs::COMMAND_READ,
                [
                    construction,
                    position,
                    (expected - position).min(4096),
                    1,
                    0,
                    0,
                ],
                &[],
            )?;
        }
        io.invoke(launch::SEAL, [construction, 0, 0, 0, 0, 0, 0], &[])?;
        Ok((io.value(0), construction))
    })();
    if result.is_err() {
        io::close(construction)?;
    }
    result
}
fn copy_text(io: &mut Io, source: u64, local: bool, text: &mut Text) -> Result<u64> {
    let expected = if local {
        io.rpc(fs::COMMAND_INFO, [source, 0, 0, 0, 0, 0], &[])?;
        if io.value(5) != 0 {
            return Err(5);
        }
        io.value(4)
    } else {
        u64::MAX
    };
    if local && expected > 4096 {
        return Err(8);
    }
    let (snapshot, fence) = sealed(io, source, false, local, expected)?;
    let result = (|| {
        io.invoke(launch::INFO, [snapshot, 0, 0, 0, 0, 0, 0], &[])?;
        let length = usize::try_from(io.value(0)).map_err(|_| 8u64)?;
        if length > 4096 {
            return Err(8);
        }
        io.invoke(launch::READ, [snapshot, 0, length as u64, 1, 0, 0, 0], &[])?;
        if io.value(0) != length as u64 {
            return Err(2);
        }
        text.bytes[..length].copy_from_slice(&io.output[64..64 + length]);
        text.length = length;
        Ok(())
    })();
    io::close(snapshot)?;
    if let Err(error) = result {
        if fence != 0 {
            io::close(fence)?;
        }
        return Err(error);
    }
    Ok(fence)
}
/// Native profile: at most four defaults plus four local files, each <=4096.
/// Larger snapshots fail visibly before any desired revision is published.
pub(super) fn configuration(
    io: &mut Io,
    control: u64,
    root: u64,
    local: u64,
    texts: &mut [Text; FILES],
) -> Result<usize> {
    io.rpc(fs::COMMAND_INFO, [local, 0, 0, 0, 0, 0], &[])?;
    if io.value(5) != 1 {
        return Err(5);
    }
    let generation = io::Owned::new(system(io, "/system/services", 16 | 32)?);
    io.invoke(
        services::NAMESPACE_FENCE,
        [control, local, 0, 0, 0, 0, 0],
        &[],
    )?;
    let directory_fence = io::Owned::new(io.value(0));
    let mut fences = [const { io::Owned::empty() }; FILES];
    let mut count = 0;
    let result = (|| {
        for (directory, is_local) in [(generation.raw(), false), (local, true)] {
            let mut cursor = 0;
            loop {
                if is_local {
                    io.rpc(fs::COMMAND_ENUMERATE, [directory, cursor, 0, 0, 0, 0], &[])?;
                    if io.value(6) == 0 {
                        break;
                    }
                } else {
                    io.invoke(storage::ENUMERATE, [directory, cursor, 0, 0, 0, 0, 0], &[])?;
                    if io.value(3) == 0 {
                        break;
                    }
                }
                let length = io.value(if is_local { 2 } else { 0 }) as usize;
                cursor = io.value(if is_local { 3 } else { 1 });
                if length > 134 {
                    return Err(8);
                }
                let name = &io.output[64..64 + length];
                if name == b"." || name == b".." {
                    continue;
                }
                if count == FILES {
                    return Err(8);
                }
                texts[count].name[..length].copy_from_slice(name);
                texts[count].name_len = length;
                texts[count].local = is_local;
                // Copy the bounded name before mutating the syscall buffers.
                let name = texts[count].name;
                let source = if is_local {
                    open_local(io, root, directory, &name[..length], 1 | 8)?
                } else {
                    io.invoke(
                        storage::OPEN,
                        [directory, length as u64, 1, 0, 0, 0, 0],
                        &name[..length],
                    )?;
                    io.value(0)
                };
                let captured = copy_text(io, source, is_local, &mut texts[count]);
                io::close(source)?;
                fences[count] = io::Owned::new(captured?);
                count += 1;
            }
        }
        Ok(count)
    })();
    drop(fences);
    drop(directory_fence);
    drop(generation);
    result
}
pub(super) fn executable(io: &mut Io, root: u64, path: &str) -> Result<u64> {
    let local = path.starts_with("/config/");
    let source = if local {
        // Resolution is rooted in the retained protected machine namespace.
        io.rpc(
            fs::COMMAND_RESOLVE,
            [root, root, path.len() as u64, 1 | 4 | 8, 0, 0],
            path.as_bytes(),
        )?;
        io.value(1)
    } else {
        system(io, path, 1 | 4)?
    };
    let source = io::Owned::new(source);
    let expected = if local {
        io.rpc(fs::COMMAND_INFO, [source.raw(), 0, 0, 0, 0, 0], &[])?;
        io.value(4)
    } else {
        u64::MAX
    };
    let result = sealed(io, source.raw(), true, local, expected);
    drop(source);
    let (snapshot, fence) = result?;
    if fence != 0 {
        io::close(fence)?;
    }
    Ok(snapshot)
}

/// Capture under the unused recipient's current native identity, billed to its
/// original domain. Root may select trusted system paths, never supply its ACL
/// authority to the content authorization check.
#[cfg(feature = "authenticated-console")]
pub(super) fn executable_for_job(
    io: &mut Io,
    root: u64,
    control: u64,
    job: u64,
    path: &str,
) -> Result<u64> {
    executable_for_context(io, root, root, control, job, path)
}
#[cfg(feature = "authenticated-console")]
pub(super) fn executable_for_context(
    io: &mut Io,
    root: u64,
    cwd: u64,
    control: u64,
    job: u64,
    path: &str,
) -> Result<u64> {
    let local = !path.starts_with("/system/");
    let source = io::Owned::new(if local {
        let mut payload = [0u8; 4096];
        if path.len() > payload.len() - 8 {
            return Err(8);
        }
        payload[..8].copy_from_slice(&0u64.to_le_bytes());
        payload[8..8 + path.len()].copy_from_slice(path.as_bytes());
        io.rpc(
            fs::COMMAND_OPEN_CONTEXT_FOR_JOB,
            [control, job, root, cwd, 1 | 4 | 8, path.len() as u64],
            &payload[..8 + path.len()],
        )?;
        io.value(1)
    } else {
        system(io, path, 1 | 4)?
    });
    let expected = if local {
        io.rpc(fs::COMMAND_INFO, [source.raw(), 0, 0, 0, 0, 0], &[])?;
        io.value(4)
    } else {
        u64::MAX
    };
    io.invoke(
        launch::CAPTURE_FOR_JOB,
        [control, job, source.raw(), 1, expected, 0, 0],
        &[],
    )?;
    let construction = io::Owned::new(io.value(0));
    if !local {
        return Ok(construction.take());
    }
    io.rpc(fs::COMMAND_INFO, [construction.raw(), 0, 0, 0, 0, 0], &[])?;
    for offset in (0..expected).step_by(4096) {
        io.rpc(
            fs::COMMAND_READ,
            [
                construction.raw(),
                offset,
                (expected - offset).min(4096),
                1,
                0,
                0,
            ],
            &[],
        )?;
    }
    io.invoke(launch::SEAL, [construction.raw(), 0, 0, 0, 0, 0, 0], &[])?;
    Ok(io.value(0))
}
