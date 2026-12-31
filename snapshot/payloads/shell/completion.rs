use super::{
    Buffer, Handle, Result, copy, extend, language, open, push, report,
    session::{BUILTINS, Session, join_path},
    status, write,
};
use gultall_syscall as p;

struct Candidate {
    name: Buffer<u8>,
    directory: bool,
}

#[derive(Default)]
pub(super) struct Change {
    pub edit: Option<(Buffer<u8>, usize)>,
    pub listed: bool,
}

fn add(matches: &mut Buffer<Candidate>, prefix: &[u8], name: &[u8], directory: bool) -> Result<()> {
    if !name.starts_with(prefix)
        || name.iter().any(|b| !(b' '..=b'~').contains(b))
        || matches.iter().any(|entry| &entry.name[..] == name)
    {
        return Ok(());
    }
    push(
        matches,
        Candidate {
            name: copy(name)?,
            directory,
        },
    )
}

fn read(handle: &Handle, offset: u64, output: &mut [u8]) -> Result<usize> {
    let call = p::FsIoDesc {
        size: 56,
        version: 1,
        flags: 0,
        handle: handle.0,
        buffer: output.as_mut_ptr() as u64,
        bytes: output.len() as u64,
        offset,
    };
    // SAFETY: local descriptor and output slice remain live and exclusively writable.
    status(unsafe { p::fs_read(&call as *const _ as u64) }).map(|n| n as usize)
}

// Probe the executable prefix through the same pathname and access context.
// Spawn validates the complete directive or native ELF image.
fn executable(path: &[u8]) -> Result<bool> {
    let handle = match open(path, 0, p::FS_METADATA | p::FS_READ) {
        Ok(handle) => handle,
        Err(-12) => return Err(-12),
        Err(_) => return Ok(false),
    };
    let mut metadata = p::FsMetadata {
        inode: 0,
        instance: 0,
        kind: 0,
        bytes: 0,
    };
    let stat = p::FsMetadataDesc {
        size: 40,
        version: 1,
        flags: 0,
        handle: handle.0,
        output: &mut metadata as *mut _ as u64,
    };
    // SAFETY: local, resident descriptor and exclusive stat output.
    let result = unsafe { p::fs_stat(&stat as *const _ as u64) };
    if result == -12 {
        return Err(-12);
    }
    if result < 0 || metadata.kind != p::FS_FILE_KIND {
        return Ok(false);
    }
    let mut header = [0; 64];
    match read(&handle, 0, &mut header) {
        Ok(n) if n >= 2 && header.starts_with(b"#!") => Ok(true),
        Ok(64) => {
            let offset = u64::from_le_bytes(header[32..40].try_into().unwrap());
            let count = u16::from_le_bytes([header[56], header[57]]);
            if header[..7] != *b"\x7fELF\x02\x01\x01"
                || header[7] != 0 && (header[7] != 3 || header[16] != 3)
                || header[8] != 0
                || !matches!(header[16], 2 | 3)
                || header[17..24] != [0, 62, 0, 1, 0, 0, 0]
                || header[48..56] != [0, 0, 0, 0, 64, 0, 56, 0]
                || !(1..u16::MAX).contains(&count)
                || !offset
                    .checked_add(u64::from(count) * 56)
                    .is_some_and(|end| end <= metadata.bytes)
            {
                return Ok(false);
            }
            if header[16] == 2 {
                return Ok(true);
            }
            let mut program = [0; 56];
            for i in 0..u64::from(count) {
                match read(&handle, offset + i * 56, &mut program) {
                    Ok(56) if program[..4] == [3, 0, 0, 0] => {
                        let at = u64::from_le_bytes(program[8..16].try_into().unwrap());
                        let bytes = u64::from_le_bytes(program[32..40].try_into().unwrap());
                        return Ok(bytes > 1
                            && at
                                .checked_add(bytes)
                                .is_some_and(|end| end <= metadata.bytes));
                    }
                    Ok(56) => (),
                    Err(-12) => return Err(-12),
                    _ => return Ok(false),
                }
            }
            Ok(false)
        }
        Err(-12) => Err(-12),
        _ => Ok(false),
    }
}

fn enumerate(
    directory: &[u8],
    base: &[u8],
    path_prefix: &[u8],
    command: bool,
    navigation: bool,
    matches: &mut Buffer<Candidate>,
) -> Result<()> {
    let directory = if directory.is_empty() {
        b"."
    } else {
        directory
    };
    let handle = match open(directory, p::FS_DIRECTORY, p::FS_ENUMERATE) {
        Ok(handle) => handle,
        Err(-12) => return Err(-12),
        Err(_) => return Ok(()),
    };
    let mut entries = super::directory::Entries::new();
    loop {
        let name = match entries.next(&handle) {
            Ok(Some((name, _))) => name,
            Err(-12) => return Err(-12),
            _ => break,
        };
        if !name.starts_with(base) || (name.starts_with(b".") && !base.starts_with(b".")) {
            continue;
        }
        let path = join_path(directory, name)?;
        let is_directory = match open(&path, p::FS_DIRECTORY, p::FS_METADATA) {
            Ok(_) => true,
            Err(-12) => return Err(-12),
            Err(_) => false,
        };
        if is_directory {
            if command && !navigation {
                continue;
            }
        } else if command {
            if !executable(&path)? {
                continue;
            }
        } else {
            // Metadata authority also covers dangling link operands used by
            // commands such as rm. Intermediate components still traverse VFS.
            match open(&path, p::FS_NOFOLLOW, p::FS_METADATA) {
                Ok(_) => (),
                Err(-12) => return Err(-12),
                Err(_) => continue,
            }
        }
        let mut spelling = copy(path_prefix)?;
        extend(&mut spelling, name)?;
        add(matches, b"", &spelling, is_directory)?;
    }
    Ok(())
}

pub(super) fn complete(session: &Session, input: &[u8], cursor: usize) -> Result<Change> {
    let parsed = match language::lex(input, true) {
        Ok(parsed) => parsed,
        Err(syntax) if syntax.reason == b"allocation failed" => return Err(-12),
        Err(_) => return Ok(Change::default()),
    };
    if parsed.background.is_some_and(|at| cursor > at) {
        return Ok(Change::default());
    }
    let stage = parsed
        .operators
        .iter()
        .rev()
        .find(|op| op.at + op.operator.width() <= cursor && !op.operator.redirect())
        .map_or(0, |op| op.at + op.operator.width());
    let index = parsed
        .words
        .iter()
        .take_while(|word| word.span.end < cursor)
        .count();
    let active = parsed
        .words
        .get(index)
        .filter(|word| word.span.start <= cursor);
    let (start, end) = active.map_or((cursor, cursor), |word| (word.span.start, word.span.end));
    let redirect =
        parsed.operators.iter().rev().any(|op| {
            op.at >= stage && op.at < cursor && op.word == index && op.operator.redirect()
        });
    let preceding = &input[stage..start];
    let mut prefix_line = match language::lex(preceding, true) {
        Ok(line) => line,
        Err(syntax) if syntax.reason == b"allocation failed" => return Err(-12),
        Err(_) => return Ok(Change::default()),
    };
    let command = if redirect {
        false
    } else {
        if let Err(syntax) = prefix_line.take_redirects() {
            return if syntax.reason == b"allocation failed" {
                Err(-12)
            } else {
                Ok(Change::default())
            };
        }
        prefix_line.command_index() == prefix_line.words.len()
    };
    if command && active.is_some_and(|word| word.assignment.is_some()) {
        return Ok(Change::default());
    }
    let suppress_alias = command && active.is_some_and(|word| word.literal.is_none());
    let mut fields = Buffer::new();
    if start < cursor {
        let parsed = match language::lex(&input[start..cursor], true) {
            Ok(parsed) => parsed,
            Err(syntax) if syntax.reason == b"allocation failed" => return Err(-12),
            Err(_) => return Ok(Change::default()),
        };
        if let Some(word) = parsed.words.first() {
            match parsed.expand_word(word, session.expansion(), false, true, &mut fields) {
                Ok(()) => (),
                Err(super::session::EvalError::Local(-12)) => return Err(-12),
                Err(_) => return Ok(Change::default()),
            }
        }
    }
    let prefix = fields.first().map_or(&[][..], |word| &word[..]);
    let slash = prefix.iter().rposition(|&byte| byte == b'/');
    let mut matches = Buffer::new();
    if command && slash.is_none() {
        for &name in BUILTINS {
            add(&mut matches, prefix, name, false)?;
        }
        if !suppress_alias {
            for name in session.alias_names() {
                add(&mut matches, prefix, name, false)?;
            }
        }
        let scope = match session.completion_scope(&prefix_line, preceding) {
            Ok(scope) => scope,
            Err(-22) => return Ok(Change::default()),
            Err(code) => return Err(code),
        };
        if let Some(path) = scope.as_ref().unwrap_or(&session.variables).get(b"PATH")? {
            for directory in path.split(|&byte| byte == b':') {
                enumerate(directory, prefix, b"", true, false, &mut matches)?;
            }
        }
    } else {
        let after_slash = slash.map_or(0, |slash| slash + 1);
        let (directory, base) = prefix.split_at(after_slash);
        enumerate(directory, base, directory, command, true, &mut matches)?;
    }
    if matches.is_empty() {
        return Ok(Change::default());
    }
    matches.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    let first = &matches[0];
    let common = matches.iter().skip(1).fold(first.name.len(), |n, item| {
        first.name[..n]
            .iter()
            .zip(item.name.iter())
            .take_while(|(a, b)| a == b)
            .count()
    });
    let unique = matches.len() == 1;
    let edit = if unique || common > prefix.len() {
        let mut line = copy(&input[..start])?;
        language::quote(&first.name[..common], &mut line, suppress_alias)?;
        if unique {
            if first.directory {
                push(&mut line, b'/')?;
            } else if end == input.len() {
                push(&mut line, b' ')?;
            }
        }
        let position = line.len();
        extend(&mut line, &input[end..])?;
        Some((line, position))
    } else {
        None
    };
    if !unique {
        write(b"\n")?;
        for item in matches.iter() {
            write(&item.name)?;
            if item.directory {
                write(b"/")?;
            }
            write(b"\n")?;
        }
    }
    Ok(Change {
        edit,
        listed: !unique,
    })
}

pub(super) fn failure(code: i64) -> Result<()> {
    write(b"\n")?;
    report(b"shell", b"completion", code);
    Ok(())
}
