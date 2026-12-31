//! Pathname expansion works a component at a time through ordinary VFS opens.
//! Quoting is carried separately from the field bytes through field splitting.
use super::{Buffer, Result, copy, directory::Entries, extend, open, push};
use gultall_syscall as p;

enum Atom<'a> {
    Byte(u8),
    Any,
    Star,
    Class {
        bytes: &'a [u8],
        active: &'a [bool],
        negated: bool,
    },
}

impl Atom<'_> {
    fn accepts(&self, byte: u8) -> bool {
        match self {
            Self::Byte(expected) => byte == *expected,
            Self::Any => true,
            Self::Star => unreachable!(),
            Self::Class {
                bytes,
                active,
                negated,
            } => {
                let mut at = 0;
                let mut found = false;
                while at < bytes.len() {
                    if at + 2 < bytes.len() && bytes[at + 1] == b'-' && active[at + 1] {
                        found |= (bytes[at]..=bytes[at + 2]).contains(&byte);
                        at += 3;
                    } else {
                        found |= bytes[at] == byte;
                        at += 1;
                    }
                }
                found != *negated
            }
        }
    }
}

fn class<'a>(bytes: &'a [u8], active: &'a [bool]) -> Option<(Atom<'a>, usize)> {
    let negated = bytes.get(1) == Some(&b'!') && active[1];
    let start = 1 + usize::from(negated);
    // A right bracket in the first member position is literal.
    let end = (start + 1..bytes.len()).find(|&at| bytes[at] == b']' && active[at])?;
    Some((
        Atom::Class {
            bytes: &bytes[start..end],
            active: &active[start..end],
            negated,
        },
        end + 1,
    ))
}

fn compile<'a>(bytes: &'a [u8], active: &'a [bool]) -> Result<Buffer<Atom<'a>>> {
    let mut atoms = Buffer::new();
    let mut at = 0;
    while at < bytes.len() {
        let (atom, width) = match (active[at], bytes[at]) {
            (true, b'*') => (Atom::Star, 1),
            (true, b'?') => (Atom::Any, 1),
            (true, b'[') => class(&bytes[at..], &active[at..]).unwrap_or((Atom::Byte(b'['), 1)),
            (_, byte) => (Atom::Byte(byte), 1),
        };
        push(&mut atoms, atom)?;
        at += width;
    }
    Ok(atoms)
}

// A mismatch only needs to revisit the most recent star. Earlier stars have
// already matched the shortest prefixes that could reach this one.
fn matches(atoms: &[Atom<'_>], name: &[u8]) -> bool {
    let mut at = 0;
    let mut i = 0;
    let mut star = None;
    while i < name.len() {
        match atoms.get(at) {
            Some(Atom::Star) => {
                at += 1;
                star = Some((at, i));
            }
            Some(atom) if atom.accepts(name[i]) => {
                at += 1;
                i += 1;
            }
            _ => match star {
                Some((next, consumed)) => {
                    at = next;
                    i = consumed + 1;
                    star = Some((next, i));
                }
                None => return false,
            },
        }
    }
    atoms[at..].iter().all(|atom| matches!(atom, Atom::Star))
}

fn directory(path: &[u8]) -> Result<Option<super::Handle>> {
    let path = if path.is_empty() { b"." } else { path };
    match open(path, p::FS_DIRECTORY, p::FS_ENUMERATE) {
        Ok(handle) => Ok(Some(handle)),
        Err(-2 | -20) => Ok(None),
        Err(error) => Err(error),
    }
}

fn exists(path: &[u8], directory: bool) -> Result<bool> {
    let flags = if directory {
        p::FS_DIRECTORY
    } else {
        p::FS_NOFOLLOW
    };
    match open(path, flags, p::FS_METADATA) {
        Ok(_) => Ok(true),
        Err(-21) if !directory => Ok(true), // A file-style open found a directory.
        Err(-2 | -20) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Append the matches for one field in unsigned byte order. False leaves
/// the caller to emit the original field. A failed traversal discards the
/// in-progress paths before returning its error.
#[inline(never)]
pub(super) fn expand(field: &[u8], active: &[bool], out: &mut Buffer<Buffer<u8>>) -> Result<bool> {
    let mut paths = Buffer::new();
    let mut expanded = false;
    let mut start = 0;
    while start < field.len() {
        if field[start] == b'/' {
            start += 1;
            continue;
        }
        let end = field[start..]
            .iter()
            .position(|&b| b == b'/')
            .map_or(field.len(), |n| start + n);
        let mut next = end;
        while field.get(next) == Some(&b'/') {
            next += 1;
        }
        let component = &field[start..end];
        let atoms = compile(component, &active[start..end])?;
        if atoms.iter().any(|atom| !matches!(atom, Atom::Byte(_))) {
            if !expanded {
                push(&mut paths, copy(&field[..start])?)?;
                expanded = true;
            }
            let mut results = Buffer::new();
            let mut entries = Entries::new();
            for prefix in &*paths {
                let Some(handle) = directory(prefix)? else {
                    continue;
                };
                entries.reset();
                while let Some((name, _)) = entries.next(&handle)? {
                    if matches!(name, b"." | b"..")
                        || (name.starts_with(b".") && !component.starts_with(b"."))
                        || !matches(&atoms, name)
                    {
                        continue;
                    }
                    let mut path = copy(prefix)?;
                    extend(&mut path, name)?;
                    extend(&mut path, &field[end..next])?;
                    if next != field.len() || end == next || exists(&path, true)? {
                        push(&mut results, path)?;
                    }
                }
            }
            paths = results;
        } else if expanded {
            if next == field.len() {
                let mut existing = Buffer::new();
                while let Some(mut path) = paths.pop() {
                    extend(&mut path, &field[start..next])?;
                    if exists(&path, end != next)? {
                        push(&mut existing, path)?;
                    }
                }
                paths = existing;
            } else {
                for path in paths.iter_mut() {
                    extend(path, &field[start..next])?;
                }
            }
        }
        if expanded && paths.is_empty() {
            return Ok(false);
        }
        start = next;
    }

    paths.sort_unstable_by(|left, right| left[..].cmp(&right[..]));
    super::reserve(out, paths.len())?;
    let first = out.len();
    paths.reverse();
    while let Some(path) = paths.pop() {
        if out.len() == first || out.last().is_some_and(|before| before[..] != path[..]) {
            out.push(path);
        }
    }
    Ok(expanded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_byte_ranges_and_respects_quoted_atoms() {
        for (pattern, mask, good, bad) in [
            (
                &b"*a?[!b-d]"[..],
                &[true; 10][..],
                &b"xxayz"[..],
                &b"xxayc"[..],
            ),
            (b"[*]", &[true, false, true], b"*", b"a"),
            (b"[*", &[true, false], b"[*", b"[abc"),
            (b"*?", &[false, true], b"*x", b"ax"),
            (b"[]-]", &[true; 4], b"]", b"a"),
        ] {
            let atoms = compile(pattern, mask).unwrap();
            assert!(matches(&atoms, good), "{pattern:?} {good:?}");
            assert!(!matches(&atoms, bad), "{pattern:?} {bad:?}");
        }
    }
}
