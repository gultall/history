//! Boot-local executable associations. Only the index operation holds the
//! registry lock. A selected path stays pinned even if concurrently removed.
use super::{Shebang, Source};
use crate::{
    directory_index::{Index, Node},
    fs_ref::Strong,
    heap::Segmented,
    process::{descriptor, errno, input, load_errno},
    sync::Lock,
    task::Task,
};
use gultall_core::account::ADMIN_ID;

// Keep prefix lookup bounded independently of the file and registry sizes.
const LIMIT: usize = 32;
struct Rule {
    magic: [u8; LIMIT],
    len: usize,
    launcher: Strong<Segmented>,
}
impl Rule {
    fn key(&self) -> &[u8] {
        &self.magic[..self.len]
    }
}
static RULES: Lock<Index<Rule>> = Lock::new(Index::new());

pub(crate) fn update(t: &Task, address: u64) -> Result<u64, i64> {
    if !t
        .space
        .principal
        .as_ref()
        .is_some_and(|p| p.account == ADMIN_ID)
    {
        return Err(-13);
    }
    let session = t.space.login.as_ref().ok_or(-13)?;
    let [_, _, op, ptr, len, path, size] = descriptor::<7>(t, address)?;
    if len == 0 || len > LIMIT as u64 || !matches!((op, path, size), (1, _, 1..) | (2, 0, 0)) {
        return Err(-22);
    }
    let mut magic = [0; LIMIT];
    let key = &mut magic[..len as usize];
    t.space
        .resident()
        .map_err(|_| -125)?
        .read(ptr, key)
        .map_err(|_| -14)?;
    if key.starts_with(b"#!") || key.starts_with(b"\x7fELF") {
        return Err(-22);
    }
    if op == 2 {
        let mut rules = RULES.lock();
        if !session.active() {
            return Err(-125);
        }
        let cmp = |r: &Rule| (&*key).cmp(r.key());
        rules.find(cmp).ok_or(-2)?;
        let removed = rules.remove(cmp);
        drop(rules);
        drop(removed);
        return Ok(0);
    }
    let bytes = input(t, path, size)?;
    let mut first = [0];
    bytes.read(0, &mut first).map_err(errno)?;
    if first[0] != b'/' || bytes.segments().any(|chunk| chunk.contains(&0)) {
        return Err(-22);
    }
    let rule = Node::prepare(Rule {
        magic,
        len: len as usize,
        launcher: Strong::new(bytes).map_err(errno)?,
    })
    .map_err(errno)?;
    let mut rules = RULES.lock();
    if !session.active() {
        return Err(-125);
    }
    if rules.find(|r| rule.value.key().cmp(r.key())).is_some() {
        return Err(-17);
    }
    rules.insert(rule, |a, b| a.key().cmp(b.key()));
    Ok(0)
}

/// Called only after shebang parsing. Native ELF always wins, even over
/// shorter overlapping matches. Neither kind of launcher is dispatched again.
pub(super) fn select(prefix: &[u8]) -> Result<Option<Shebang>, super::LoadError> {
    if prefix.starts_with(b"\x7fELF") {
        return Ok(None);
    }
    let path = {
        let rules = RULES.lock();
        (1..=prefix.len().min(LIMIT)).rev().find_map(|n| {
            rules
                .find(|r| prefix[..n].cmp(r.key()))
                .map(|r| r.launcher.clone())
        })
    };
    let Some(path) = path else { return Ok(None) };
    let mut interpreter = Segmented::new(path.len()).map_err(super::LoadError::Allocation)?;
    for (dst, src) in interpreter.segments_mut().zip(path.segments()) {
        dst.copy_from_slice(src);
    }
    Ok(Some(Shebang {
        interpreter,
        operand: None,
    }))
}

pub(crate) fn read(t: &Task, offset: u64, out: u64, length: u64) -> Result<u64, i64> {
    let source: Source<'_> = t.space.format_input.as_ref().ok_or(-2)?.source();
    let count = length.min((source.len() as u64).saturating_sub(offset));
    if count == 0 {
        return Ok(0);
    }
    gultall_core::user_range(out, count).map_err(|_| -14)?;
    let mut buf = [0; 512];
    let mut done = 0;
    while done < count {
        if t.cancellation_requested() {
            return Err(-125);
        }
        let n = (count - done).min(buf.len() as u64) as usize;
        source
            .read((offset + done) as usize, &mut buf[..n])
            .map_err(load_errno)?;
        t.space
            .resident()
            .map_err(|_| -125)?
            .write(out + done, &buf[..n])
            .map_err(|_| -14)?;
        done += n as u64;
    }
    Ok(done)
}
