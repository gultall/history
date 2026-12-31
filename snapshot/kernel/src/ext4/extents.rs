//! Local extent-tree updates. A write changes one branch. Splits are bounded
//! by ext4's on-disk tree depth, and all new nodes remain transaction-private.

use super::*;

const HEADER: usize = 12;
const RECORD: usize = 12;
const INLINE: usize = 4;
const UNWRITTEN: u32 = 32768;

type Record = [u8; RECORD];

#[derive(Clone, Copy)]
struct Extent {
    logical: u32,
    physical: u32,
    len: u32,
    unwritten: bool,
}

impl Extent {
    fn parse(entry: &Record) -> Self {
        let raw = u32::from(word(entry, 4));
        Self {
            logical: dword(entry, 0),
            physical: dword(entry, 8),
            len: if raw > UNWRITTEN {
                raw - UNWRITTEN
            } else {
                raw
            },
            unwritten: raw > UNWRITTEN,
        }
    }

    fn record(self) -> Record {
        let mut entry = [0; RECORD];
        put_dword(&mut entry, 0, self.logical);
        put_word(
            &mut entry,
            4,
            (self.len + u32::from(self.unwritten) * UNWRITTEN) as u16,
        );
        put_dword(&mut entry, 8, self.physical);
        entry
    }

    fn end(self) -> u64 {
        u64::from(self.logical) + u64::from(self.len)
    }
}

fn index(key: u32, block: u32) -> Record {
    let mut entry = [0; RECORD];
    put_dword(&mut entry, 0, key);
    put_dword(&mut entry, 4, block);
    entry
}

struct Edit {
    start: usize,
    remove: usize,
    entries: [Record; 3],
    count: usize,
}

impl Edit {
    fn new(start: usize, remove: usize) -> Self {
        Self {
            start,
            remove,
            entries: [[0; RECORD]; 3],
            count: 0,
        }
    }

    fn push(&mut self, entry: Record) {
        self.entries[self.count] = entry;
        self.count += 1;
    }

    fn splice<'a>(&'a self, old: &'a [Record]) -> impl Iterator<Item = Record> + Clone + 'a {
        old[..self.start]
            .iter()
            .copied()
            .chain(self.entries[..self.count].iter().copied())
            .chain(old[self.start + self.remove..].iter().copied())
    }
}

struct Child {
    left: u32,
    right: Option<Record>,
}

pub(super) struct AllocationResult {
    pub(super) block: u32,
    pub(super) clear: bool,
    pub(super) sectors: u32,
}

/// Keep an already allocated unwritten block, returning it as a zero-filled
/// data block. A hole obtains a new block. Existing initialized data is kept.
pub(super) fn materialize(
    reader: &mut Reader<'_>,
    tx: &mut Transaction<'_>,
    inode: &mut Inode,
    logical: u32,
) -> FsResult<AllocationResult> {
    let mut update = TreeUpdate {
        preferred: (inode.number - 1) / tx.volume.inodes_per_group,
        logical,
        data: None,
        allocated: 0,
        seed: inode.seed,
    };
    let root = inode.root;
    let depth = word(&root, 6);
    require(depth <= MAX_EXTENT_DEPTH)?;
    let window = Window {
        start: None,
        end: 1u64 << 32,
    };
    let (edit, maximum, count) = update.plan(reader, tx, &root, depth, window, false)?;
    if let Some(edit) = edit {
        let old = records(&root, count);
        let entries = count - edit.remove + edit.count;
        let encoded = edit.splice(old);
        if entries <= maximum {
            encode(&mut inode.root, depth, INLINE, entries, encoded, None);
        } else {
            if depth == MAX_EXTENT_DEPTH {
                return Err(FsError::Overflow);
            }
            let nodes = update.split(tx, depth, entries, encoded, None)?;
            encode(
                &mut inode.root,
                depth + 1,
                INLINE,
                2,
                nodes.into_iter(),
                None,
            );
        }
    }
    let (block, clear) = update.data.expect("leaf reserves the data block");
    Ok(AllocationResult {
        block,
        clear,
        sectors: update.allocated * 8,
    })
}

struct TreeUpdate {
    preferred: u32,
    logical: u32,
    data: Option<(u32, bool)>,
    allocated: u32,
    seed: u32,
}

#[derive(Clone, Copy)]
struct Window {
    start: Option<u32>,
    end: u64,
}

impl TreeUpdate {
    fn reserve(&mut self, tx: &mut Transaction<'_>) -> FsResult<u32> {
        let block = tx.allocate_block(self.preferred)?;
        self.allocated += 1;
        Ok(block)
    }

    fn plan(
        &mut self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        bytes: &[u8],
        depth: u16,
        window: Window,
        external: bool,
    ) -> FsResult<(Option<Edit>, usize, usize)> {
        let (maximum, entries) = checked_records(
            tx.volume,
            bytes,
            depth,
            window,
            external.then_some(self.seed),
        )?;
        let count = entries.len();
        let at = entries.partition_point(|entry| dword(entry, 0) <= self.logical);
        if depth == 0 {
            return Ok((self.leaf(reader, tx, entries, at)?, maximum, count));
        }
        let child_at = at.saturating_sub(1);
        let entry = &entries[child_at];
        let key = dword(entry, 0);
        let block = dword(entry, 4);
        let upper = entries
            .get(child_at + 1)
            .map_or(window.end, |entry| u64::from(dword(entry, 0)));
        let result = self.branch(
            reader,
            tx,
            block,
            depth - 1,
            Window {
                start: Some(key),
                end: upper,
            },
        )?;
        let edited = if result.left != key || result.right.is_some() {
            let mut edit = Edit::new(child_at, 1);
            edit.push(index(result.left, block));
            if let Some(right) = result.right {
                edit.push(right);
            }
            Some(edit)
        } else {
            None
        };
        Ok((edited, maximum, count))
    }

    fn leaf(
        &mut self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        entries: &[Record],
        at: usize,
    ) -> FsResult<Option<Edit>> {
        let prior = at.checked_sub(1).map(|i| Extent::parse(&entries[i]));
        if let Some(ext) = prior
            && u64::from(self.logical) < ext.end()
        {
            let prefix = self.logical - ext.logical;
            let block = ext.physical + prefix;
            reader.data_block(block)?;
            self.data = Some((block, ext.unwritten));
            if !ext.unwritten {
                return Ok(None);
            }
            let mut edit = Edit::new(at - 1, 1);
            if prefix != 0 {
                edit.push(Extent { len: prefix, ..ext }.record());
            }
            edit.push(self.single(block).record());
            if prefix + 1 < ext.len {
                edit.push(
                    Extent {
                        logical: self.logical + 1,
                        physical: block + 1,
                        len: ext.len - prefix - 1,
                        unwritten: true,
                    }
                    .record(),
                );
            }
            return Ok(Some(edit));
        }
        let block = self.reserve(tx)?;
        self.data = Some((block, true));
        let mut single = self.single(block);
        let mut start = at;
        let mut remove = 0;
        if let Some(ext) = prior
            && !ext.unwritten
            && ext.len < UNWRITTEN
            && ext.end() == u64::from(single.logical)
            && ext.physical + ext.len == block
        {
            single = Extent {
                len: ext.len + 1,
                ..ext
            };
            start -= 1;
            remove += 1;
        }
        if let Some(entry) = entries.get(at) {
            let next = Extent::parse(entry);
            if !next.unwritten
                && single.len + next.len <= UNWRITTEN
                && single.end() == u64::from(next.logical)
                && single.physical + single.len == next.physical
            {
                single.len += next.len;
                remove += 1;
            }
        }
        let mut edit = Edit::new(start, remove);
        edit.push(single.record());
        Ok(Some(edit))
    }

    fn single(&self, block: u32) -> Extent {
        Extent {
            logical: self.logical,
            physical: block,
            len: 1,
            unwritten: false,
        }
    }

    fn branch(
        &mut self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        block: u32,
        depth: u16,
        window: Window,
    ) -> FsResult<Child> {
        let mut original = Allocation::new(tx.volume.block_bytes, 1)?;
        let bytes = match tx.staged(block) {
            Some(bytes) => bytes,
            None => {
                reader.data_block(block)?;
                reader.scratch(block)?
            }
        };
        original.as_mut_slice().copy_from_slice(bytes);
        let source = original.as_slice();
        let (edit, maximum, count) = self.plan(reader, tx, source, depth, window, true)?;
        let Some(edit) = edit else {
            return Ok(Child {
                left: window.start.unwrap(),
                right: None,
            });
        };
        let entries = count - edit.remove + edit.count;
        let encoded = edit.splice(records(source, count));
        if entries <= maximum {
            let key = dword(&encoded.clone().next().unwrap(), 0);
            let bytes = tx.edit(block, false)?;
            encode(bytes, depth, maximum, entries, encoded, Some(self.seed));
            Ok(Child {
                left: key,
                right: None,
            })
        } else {
            let nodes = self.split(tx, depth, entries, encoded, Some(block))?;
            Ok(Child {
                left: dword(&nodes[0], 0),
                right: Some(nodes[1]),
            })
        }
    }

    fn split(
        &mut self,
        tx: &mut Transaction<'_>,
        depth: u16,
        count: usize,
        entries: impl Iterator<Item = Record> + Clone,
        existing: Option<u32>,
    ) -> FsResult<[Record; 2]> {
        let maximum = (tx.volume.block_bytes - HEADER - 4) / RECORD;
        let middle = count / 2;
        let left_key = dword(&entries.clone().next().unwrap(), 0);
        let right_key = dword(&entries.clone().nth(middle).unwrap(), 0);
        let left = match existing {
            Some(block) => block,
            None => self.reserve(tx)?,
        };
        let right = self.reserve(tx)?;
        encode(
            tx.edit(left, existing.is_none())?,
            depth,
            maximum,
            middle,
            entries.clone().take(middle),
            Some(self.seed),
        );
        encode(
            tx.edit(right, true)?,
            depth,
            maximum,
            count - middle,
            entries.skip(middle),
            Some(self.seed),
        );
        Ok([index(left_key, left), index(right_key, right)])
    }
}

fn checked_records<'a>(
    volume: &Volume,
    bytes: &'a [u8],
    depth: u16,
    window: Window,
    seed: Option<u32>,
) -> FsResult<(usize, &'a [Record])> {
    require(word(bytes, 0) == EXTENT_MAGIC && word(bytes, 6) == depth)?;
    let count = usize::from(word(bytes, 2));
    let maximum = usize::from(word(bytes, 4));
    let tail = HEADER + maximum * RECORD;
    require(
        maximum != 0
            && count <= maximum
            && tail <= bytes.len() - if seed.is_some() { 4 } else { 0 }
            && (count != 0 || (seed.is_none() && depth == 0)),
    )?;
    if let Some(seed) = seed {
        require(crc32c(seed, &bytes[..tail]) == dword(bytes, tail))?;
    }
    let entries = records(bytes, count);
    let mut end = u64::from(window.start.unwrap_or(0));
    for (i, entry) in entries.iter().enumerate() {
        let key = dword(entry, 0);
        require(u64::from(key) >= end && u64::from(key) < window.end)?;
        if i == 0
            && let Some(start) = window.start
        {
            require(key == start)?;
        }
        if depth == 0 {
            let ext = Extent::parse(entry);
            end = ext.end();
            require(
                ext.len != 0
                    && word(entry, 6) == 0
                    && end <= window.end
                    && ext.physical >= volume.first.max(1)
                    && ext
                        .physical
                        .checked_add(ext.len)
                        .is_some_and(|end| end <= volume.blocks),
            )?;
        } else {
            require(word(entry, 8) == 0)?;
            end = u64::from(key) + 1;
        }
    }

    Ok((maximum, entries))
}

fn records(bytes: &[u8], count: usize) -> &[Record] {
    bytes[HEADER..HEADER + count * RECORD]
        .as_chunks::<RECORD>()
        .0
}

/// Visit every allocated data run and external tree block exactly once.
/// Validation covers branches beyond EOF and unwritten extents.
#[cfg(not(feature = "qualification"))]
pub(super) fn visit_blocks(
    reader: &mut Reader<'_>,
    inode: &Inode,
    visit: &mut impl FnMut(u32, u32, Option<u32>) -> FsResult<()>,
) -> FsResult<()> {
    let depth = word(&inode.root, 6);
    require(depth <= MAX_EXTENT_DEPTH)?;
    walk_blocks(
        reader,
        inode.seed,
        depth,
        Window {
            start: None,
            end: 1u64 << 32,
        },
        None,
        &inode.root,
        visit,
    )
}

#[cfg(not(feature = "qualification"))]
fn walk_blocks(
    reader: &mut Reader<'_>,
    seed: u32,
    depth: u16,
    window: Window,
    checksum: Option<u32>,
    bytes: &[u8],
    visit: &mut impl FnMut(u32, u32, Option<u32>) -> FsResult<()>,
) -> FsResult<()> {
    let (_, entries) = checked_records(reader.volume, bytes, depth, window, checksum)?;
    if depth == 0 {
        for entry in entries {
            let extent = Extent::parse(entry);
            for block in extent.physical..extent.physical + extent.len {
                reader.data_block(block)?;
            }
            visit(
                extent.physical,
                extent.len,
                (!extent.unwritten).then_some(extent.logical),
            )?;
        }
    } else {
        let mut child = Allocation::new(reader.volume.block_bytes, 1)?;
        for (i, entry) in entries.iter().enumerate() {
            let block = dword(entry, 4);
            reader.data_block(block)?;
            visit(block, 1, None)?;
            reader.volume.read_block(block, child.as_mut_slice())?;
            let window = Window {
                start: Some(dword(entry, 0)),
                end: entries
                    .get(i + 1)
                    .map_or(window.end, |next| u64::from(dword(next, 0))),
            };
            walk_blocks(
                reader,
                seed,
                depth - 1,
                window,
                Some(seed),
                child.as_slice(),
                visit,
            )?;
        }
    }
    Ok(())
}

fn encode(
    bytes: &mut [u8],
    depth: u16,
    maximum: usize,
    count: usize,
    records: impl Iterator<Item = Record>,
    seed: Option<u32>,
) {
    bytes.fill(0);
    put_word(bytes, 0, EXTENT_MAGIC);
    put_word(bytes, 2, count as u16);
    put_word(bytes, 4, maximum as u16);
    put_word(bytes, 6, depth);
    for (dst, entry) in bytes[HEADER..HEADER + count * RECORD]
        .as_chunks_mut::<RECORD>()
        .0
        .iter_mut()
        .zip(records)
    {
        *dst = entry;
    }
    if let Some(seed) = seed {
        let tail = HEADER + maximum * RECORD;
        let checksum = crc32c(seed, &bytes[..tail]);
        put_dword(bytes, tail, checksum);
    }
}

/// Drop all mappings starting at or beyond `keep`. Return the sectors
/// removed from the inode's allocation count, including vacated tree nodes.
pub(super) fn trim(
    reader: &mut Reader<'_>,
    tx: &mut Transaction<'_>,
    inode: &mut Inode,
    keep: u64,
) -> FsResult<i64> {
    let root = inode.root;
    let depth = word(&root, 6);
    require(depth <= MAX_EXTENT_DEPTH)?;
    let mut tree = Trimmer {
        keep,
        seed: inode.seed,
        released: 0,
    };
    let window = Window {
        start: None,
        end: 1u64 << 32,
    };
    let mut resized = root;
    let (count, _) = tree.node(reader, tx, &mut resized, depth, window, false)?;
    if count == 0 {
        encode(&mut inode.root, 0, INLINE, 0, core::iter::empty(), None);
    } else {
        inode.root = resized;
    }
    while word(&inode.root, 2) == 1 && word(&inode.root, 6) != 0 {
        let block = dword(&inode.root, HEADER + 4);
        let key = dword(&inode.root, HEADER);
        let depth = word(&inode.root, 6) - 1;
        reader.data_block(block)?;
        let bytes = match tx.staged(block) {
            Some(bytes) => bytes,
            None => reader.scratch(block)?,
        };
        let (_, entries) = checked_records(
            tx.volume,
            bytes,
            depth,
            Window {
                start: Some(key),
                end: 1u64 << 32,
            },
            Some(inode.seed),
        )?;
        if entries.len() > INLINE {
            break;
        }
        encode(
            &mut inode.root,
            depth,
            INLINE,
            entries.len(),
            entries.iter().copied(),
            None,
        );
        tx.release_blocks(block, 1)?;
        tree.released += 1;
    }
    Ok(tree.released * 8)
}

pub(super) fn last_group_run(reader: &mut Reader<'_>, inode: &Inode) -> FsResult<Option<u64>> {
    let volume = reader.volume;
    let mut depth = word(&inode.root, 6);
    require(depth <= MAX_EXTENT_DEPTH)?;
    let mut window = Window {
        start: None,
        end: 1u64 << 32,
    };
    let mut physical = None;
    loop {
        let bytes = match physical {
            Some(block) => {
                reader.data_block(block)?;
                reader.scratch(block)?
            }
            None => &inode.root,
        };
        let (_, entries) =
            checked_records(volume, bytes, depth, window, physical.map(|_| inode.seed))?;
        let Some(last) = entries.last() else {
            return Ok(None);
        };
        if depth == 0 {
            let extent = Extent::parse(last);
            let physical = extent.physical + extent.len - 1;
            let in_group = (physical - volume.first) % volume.blocks_per_group;
            return Ok(Some(extent.end() - u64::from(extent.len.min(in_group + 1))));
        }
        window.start = Some(dword(last, 0));
        physical = Some(dword(last, 4));
        depth -= 1;
    }
}

struct Trimmer {
    keep: u64,
    seed: u32,
    released: i64,
}

impl Trimmer {
    fn node(
        &mut self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        bytes: &mut [u8],
        depth: u16,
        window: Window,
        external: bool,
    ) -> FsResult<(usize, bool)> {
        let checksum = external.then_some(self.seed);
        let (maximum, entries) = checked_records(tx.volume, bytes, depth, window, checksum)?;
        let mut retained = 0;
        let mut shortened = None;
        for (i, entry) in entries.iter().enumerate() {
            let key = dword(entry, 0);
            if depth == 0 {
                let extent = Extent::parse(entry);
                let keep =
                    (self.keep.saturating_sub(u64::from(key))).min(u64::from(extent.len)) as u32;
                if keep < extent.len {
                    let drop = extent.len - keep;
                    tx.release_blocks(extent.physical + keep, drop)?;
                    self.released += i64::from(drop);
                    if keep != 0 {
                        shortened = Some(
                            Extent {
                                len: keep,
                                ..extent
                            }
                            .record(),
                        );
                    }
                }
                retained += usize::from(keep != 0);
                continue;
            }
            let upper = entries
                .get(i + 1)
                .map_or(window.end, |next| u64::from(dword(next, 0)));
            if upper <= self.keep {
                retained += 1;
                continue;
            }
            let block = dword(entry, 4);
            reader.data_block(block)?;
            let mut child = Allocation::new(tx.volume.block_bytes, 1)?;
            child.as_mut_slice().copy_from_slice(reader.scratch(block)?);
            let (count, changed) = self.node(
                reader,
                tx,
                child.as_mut_slice(),
                depth - 1,
                Window {
                    start: Some(key),
                    end: upper,
                },
                true,
            )?;
            if count != 0 {
                retained += 1;
                if changed {
                    tx.edit(block, false)?.copy_from_slice(child.as_slice());
                }
            } else {
                tx.release_blocks(block, 1)?;
                self.released += 1;
            }
        }
        let changed = retained != entries.len() || shortened.is_some();
        if changed {
            if let Some(record) = shortened {
                let at = HEADER + (retained - 1) * RECORD;
                bytes[at..at + RECORD].copy_from_slice(&record);
            }
            let tail = HEADER + maximum * RECORD;
            bytes[HEADER + retained * RECORD..tail].fill(0);
            put_word(bytes, 2, retained as u16);
            if let Some(seed) = checksum {
                let crc = crc32c(seed, &bytes[..tail]);
                put_dword(bytes, tail, crc);
            }
        }
        Ok((retained, changed))
    }
}
