//! Disk directory records and staged namespace changes. The VFS holds the
//! affected directory lock while the transaction and its in-memory publication
//! are prepared, so an unsuccessful mutation leaves both representations intact.

pub(crate) enum NewEntry<'a> {
    File(u16),
    Directory(u16, u32),
    #[cfg_attr(feature = "qualification", allow(dead_code))]
    PrivateHome(u32, gultall_core::acl::Uuid),
    Symlink(&'a [u8]),
}

#[derive(Default)]
pub(crate) struct CreateAttrs<'a> {
    pub(crate) acl: Option<gultall_core::acl::Acl<'a>>,
    pub(crate) quarantined: bool,
    pub(crate) linux_uid: Option<u32>,
}

use super::*;

const DIRENT_HEADER: usize = 8;
const DIRENT_TAIL: usize = 12;
const INDEXED_DIRECTORY: u32 = 0x1000;

pub(crate) struct RenameSource<'a> {
    pub parent: u32,
    pub name: &'a [u8],
    pub inode: u32,
}

pub(crate) struct RenameTarget<'a> {
    pub parent: u32,
    pub name: &'a [u8],
    pub inode: Option<u32>,
}

impl Volume {
    pub(crate) fn rename_entry(
        &self,
        source: RenameSource<'_>,
        target: RenameTarget<'_>,
        acl: Option<gultall_core::acl::Acl<'_>>,
    ) -> FsResult<()> {
        validate_name(source.name)?;
        validate_name(target.name)?;
        let guard = self.write_checkpoint()?;
        let mut tx = {
            #[cfg(feature = "m33-tests")]
            let _fault = crate::m33_tests::account_replacement(self, &source, &target);
            Transaction::new(self)?
        };
        let mut reader = Reader::new(self)?;
        let old = reader.inode(source.parent)?;
        let mut new = reader.inode(target.parent)?;
        writable_directory(&old)?;
        writable_directory(&new)?;
        let child = reader.inode(source.inode)?;
        if child.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let moving_directory = child.file_type == 2 && old.number != new.number;
        if moving_directory {
            self.check_move(&mut reader, child.number, new.number)?;
        }
        if let Some(acl) = acl {
            let mut raw = reader.raw_inode(child.number)?;
            let inline = Reader::inline_xattrs(&raw, &child)?;
            if inline.foreign {
                return Err(FsError::Unsupported);
            }
            let quarantined = if child.external_xattr != 0 {
                let external = reader.external_xattrs(&child)?;
                require(!(inline.acl.is_some() && external.acl.is_some()))?;
                require(!(inline.quarantined && external.quarantined))?;
                inline.quarantined || external.quarantined
            } else {
                inline.quarantined
            };
            self.stage_xattrs(&mut tx, &mut raw, child.number, Some(acl), quarantined)?;
            update_inode_checksum(&mut raw, child.seed);
            let group = reader.group((child.number - 1) / self.inodes_per_group)?;
            let (table, offset) = self.inode_address(group, child.number);
            tx.edit(table, false)?[offset..offset + INODE_BYTES].copy_from_slice(&raw);
        }
        self.linearize_directory(&mut reader, &mut tx, &old)?;
        self.linearize_directory(&mut reader, &mut tx, &new)?;
        self.unlink_record(&mut reader, &mut tx, &old, source.name, child.number)?;
        if let Some(number) = target.inode {
            let replaced = reader.inode(number)?;
            require((replaced.file_type == 2) == (child.file_type == 2))?;
            self.unlink_record(&mut reader, &mut tx, &new, target.name, number)?;
            self.drop_link(&mut reader, &mut tx, &new, &replaced)?;
        }
        if moving_directory {
            self.linearize_directory(&mut reader, &mut tx, &child)?;
            let (physical, offset, parent) = self.dotdot(&mut reader, &child)?;
            require(parent == old.number)?;
            let block = tx.edit(physical, false)?;
            put_dword(block, offset, new.number);
            sign_directory(child.seed, block);
            self.change_links(&mut reader, &mut tx, &old, -1)?;
            self.change_links(&mut reader, &mut tx, &new, 1)?;
        }
        self.insert_entry(
            &mut reader,
            &mut tx,
            &mut new,
            target.name,
            child.number,
            child.file_type,
        )?;
        tx.commit(&guard)
    }

    /// Resolve ownership for a directory whose VFS ancestry has detached.
    /// Read the current ext4 parent chain from one checkpoint generation.
    #[cfg(not(feature = "qualification"))]
    pub(crate) fn current_home_owner(&self, mut number: u32, home: u32) -> FsResult<Option<u32>> {
        let _stable = self.read_checkpoint()?;
        let mut reader = Reader::new(self)?;
        for _ in 0..self.inodes {
            if number == 2 || number == home {
                return Ok(None);
            }
            // A retained directory can be unlinked but still pin its inode.
            let dir = reader.open_inode(number)?;
            number = self.dotdot(&mut reader, &dir)?.2;
            if number == home {
                return Ok(Some(dir.owner).filter(|&owner| owner != 0));
            }
        }
        Err(FsError::Io)
    }

    fn check_move(&self, reader: &mut Reader<'_>, source: u32, mut parent: u32) -> FsResult<()> {
        for _ in 0..self.inodes {
            if parent == source {
                return Err(FsError::Invalid);
            }
            if parent == 2 {
                return Ok(());
            }
            let dir = reader.inode(parent)?;
            parent = self.dotdot(reader, &dir)?.2;
        }
        Err(FsError::Io)
    }

    pub(super) fn dotdot(
        &self,
        reader: &mut Reader<'_>,
        dir: &Inode,
    ) -> FsResult<(u32, usize, u32)> {
        require(dir.file_type == 2 && directory_blocks(self, dir)? != 0)?;
        let Mapping::Data(physical) = reader.map(dir, 0)? else {
            return Err(FsError::Io);
        };
        let block = reader.scratch(physical)?;
        let mut records = if dir.flags & INDEXED_DIRECTORY != 0 {
            Records::indexed(block, dir.seed, true)?
        } else {
            Records::new(block, dir.seed)?
        };
        let dot = records.next()?.ok_or(FsError::Io)?;
        let parent = records.next()?.ok_or(FsError::Io)?;
        require(
            dot.name == b"."
                && dot.number == dir.number
                && parent.name == b".."
                && (2..=self.inodes).contains(&parent.number),
        )?;
        Ok((physical, parent.offset, parent.number))
    }

    pub(crate) fn remove_entry(
        &self,
        parent: u32,
        name: &[u8],
        number: u32,
        directory: bool,
    ) -> FsResult<()> {
        validate_name(name)?;
        let guard = self.write_checkpoint()?;
        let mut tx = Transaction::new(self)?;
        let mut reader = Reader::new(self)?;
        let parent = reader.inode(parent)?;
        let child = reader.inode(number)?;
        writable_directory(&parent)?;
        require((child.file_type == 2) == directory)?;
        self.linearize_directory(&mut reader, &mut tx, &parent)?;
        self.unlink_record(&mut reader, &mut tx, &parent, name, number)?;
        self.drop_link(&mut reader, &mut tx, &parent, &child)?;
        tx.commit(&guard)
    }

    fn drop_link(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        parent: &Inode,
        child: &Inode,
    ) -> FsResult<()> {
        if child.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        if child.file_type == 2 {
            require(child.links == 2 || (child.links == 1 && self.directory_links_unknown(child)))?;
            self.change_links(reader, tx, parent, -1)?;
        } else if child.links > 1 {
            return self.change_links(reader, tx, child, -1);
        }
        reader.validate_acl(child)?;
        if child.file_type == 7 {
            child.link_inline(self.block_bytes)?;
        } else if !child.extents {
            return Err(FsError::Unsupported);
        }
        let head = tx.last_orphan();
        self.stage_orphan_fields(reader, tx, child, 0, head)?;
        tx.set_last_orphan(child.number)
    }

    fn unlink_record(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        dir: &Inode,
        name: &[u8],
        number: u32,
    ) -> FsResult<()> {
        for logical in 0..directory_blocks(self, dir)? {
            let Mapping::Data(physical) = reader.map(dir, logical as u32)? else {
                return Err(FsError::Io);
            };
            let disk = reader.scratch(physical)?;
            let block = tx.staged(physical).unwrap_or(disk);
            let mut records = Records::new(block, dir.seed)?;
            let mut previous = None;
            while let Some(entry) = records.next()? {
                if entry.number != 0 && entry.name == name {
                    require(entry.number == number)?;
                    let (offset, len) = (entry.offset, entry.len);
                    let bytes = tx.edit(physical, false)?;
                    if let Some(previous) = previous {
                        let combined = usize::from(word(bytes, previous + 4)) + len;
                        bytes[offset..offset + len].fill(0);
                        put_word(bytes, previous + 4, combined as u16);
                    } else {
                        put_entry(bytes, offset, len, 0, 0, &[]);
                    }
                    sign_directory(dir.seed, bytes);
                    self.touch(reader, tx, dir, false, super::current_time())?;
                    return Ok(());
                }
                previous = Some(entry.offset);
            }
        }
        Err(FsError::NotFound)
    }

    pub(crate) fn create_entry<T>(
        &self,
        parent: u32,
        name: &[u8],
        entry: NewEntry<'_>,
        attrs: CreateAttrs<'_>,
        prepare: impl FnOnce(Inode) -> FsResult<T>,
    ) -> FsResult<T> {
        let CreateAttrs {
            acl,
            quarantined,
            linux_uid,
        } = attrs;
        validate_name(name)?;
        let directory = matches!(entry, NewEntry::Directory(..) | NewEntry::PrivateHome(..));
        let acl = match entry {
            NewEntry::PrivateHome(_, owner) => Some(gultall_core::acl::Acl {
                owner,
                access: gultall_core::acl::Policy::basic(gultall_core::acl::ALL, 0).unwrap(),
                defaults: Some(gultall_core::acl::Defaults::BUILTIN),
            }),
            _ => acl,
        };
        let (mode, file_type, target, owner) = match entry {
            NewEntry::File(mode) if mode <= 0o777 => (0x8000 | mode, 1, None, 0),
            NewEntry::Directory(mode, owner) if mode <= 0o1777 => (0x4000 | mode, 2, None, owner),
            NewEntry::PrivateHome(owner, uuid)
                if owner != 0 && uuid != gultall_core::acl::SYSTEM =>
            {
                (0x41c0, 2, None, owner)
            }
            NewEntry::Symlink(target) => {
                if target.is_empty() || target.contains(&0) {
                    return Err(FsError::Invalid);
                }
                if target.len() >= self.block_bytes {
                    return Err(FsError::NameTooLong);
                }
                (0xa1ff, 7, Some(target), 0)
            }
            _ => return Err(FsError::Invalid),
        };
        let owner = if self.linux.is_some() {
            linux_uid.unwrap_or(owner)
        } else {
            owner
        };
        let guard = self.write_checkpoint()?;
        let mut tx = Transaction::new(self)?;
        let mut reader = Reader::new(self)?;
        let mut parent = reader.inode(parent)?;
        writable_directory(&parent)?;
        self.linearize_directory(&mut reader, &mut tx, &parent)?;
        let preferred = (parent.number - 1) / self.inodes_per_group;
        let (number, group) = tx.allocate_inode(preferred, directory)?;
        let (table, offset) = self.inode_address(group, number);

        let mut raw = [0u8; INODE_BYTES];
        put_word(&mut raw, 0, mode);
        put_word(&mut raw, 2, owner as u16);
        put_word(&mut raw, 26, if directory { 2 } else { 1 });
        let inline = target.filter(|t| t.len() < INODE_DATA_BYTES);
        if let Some(target) = inline {
            raw[40..40 + target.len()].copy_from_slice(target);
            put_dword(&mut raw, 4, target.len() as u32);
        } else {
            put_dword(&mut raw, 32, EXTENTS);
            put_word(&mut raw, 40, EXTENT_MAGIC);
            put_word(&mut raw, 44, 4);
        }
        put_word(&mut raw, 128, 32);
        super::initialize_times(&mut raw);
        put_word(&mut raw, 120, (owner >> 16) as u16);
        let generation = dword(tx.edit(table, false)?, offset + 100).wrapping_add(1);
        put_dword(&mut raw, 100, generation);
        let seed = crc32c(
            crc32c(self.seed, &number.to_le_bytes()),
            &generation.to_le_bytes(),
        );
        update_inode_checksum(&mut raw, seed);
        let mut child = self.decode_inode(number, raw)?;
        if directory || (target.is_some() && inline.is_none()) {
            let allocation = extents::materialize(&mut reader, &mut tx, &mut child, 0)?;
            let block = tx.edit(allocation.block, true)?;
            let size = if let Some(target) = target {
                block[..target.len()].copy_from_slice(target);
                target.len()
            } else {
                let end = block.len() - DIRENT_TAIL;
                put_entry(block, 0, 12, number, 2, b".");
                put_entry(block, 12, end - 12, parent.number, 2, b"..");
                sign_directory(child.seed, block);
                self.change_links(&mut reader, &mut tx, &parent, 1)?;
                self.block_bytes
            };
            child.size = size as u64;
            child.sectors = u64::from(allocation.sectors);
            put_dword(&mut raw, 4, size as u32);
            put_dword(&mut raw, 28, allocation.sectors);
            raw[40..100].copy_from_slice(&child.root);
            update_inode_checksum(&mut raw, seed);
        }
        if acl.is_some() || quarantined {
            self.stage_xattrs(&mut tx, &mut raw, number, acl, quarantined)?;
            update_inode_checksum(&mut raw, seed);
            child = self.decode_inode(number, raw)?;
        }
        tx.edit(table, false)?[offset..offset + INODE_BYTES].copy_from_slice(&raw);
        self.insert_entry(&mut reader, &mut tx, &mut parent, name, number, file_type)?;
        let result = prepare(child)?;
        tx.commit(&guard)?;
        Ok(result)
    }

    fn directory_links_unknown(&self, dir: &Inode) -> bool {
        dir.flags & INDEXED_DIRECTORY != 0
            && self.linux.as_ref().is_some_and(LinuxLayout::dir_nlink)
    }

    // Keep the ordinary leaf blocks. Turn the index root into a normal
    // dot block and each internal index into a checksummed free block. The
    // directory flag and all these changes become visible together.
    fn linearize_directory(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        dir: &Inode,
    ) -> FsResult<()> {
        if dir.flags & INDEXED_DIRECTORY == 0 {
            return Ok(());
        }
        let group = reader.group((dir.number - 1) / self.inodes_per_group)?;
        let (table, offset) = self.inode_address(group, dir.number);
        if tx
            .staged(table)
            .is_some_and(|bytes| dword(bytes, offset + 32) & INDEXED_DIRECTORY == 0)
        {
            return Ok(());
        }
        let recount = dir.links == 1;
        require(!recount || self.directory_links_unknown(dir))?;
        let mut links = 2_u16;
        let mut types = recount.then(|| Reader::new(self)).transpose()?;
        for logical in 0..directory_blocks(self, dir)? {
            let Mapping::Data(physical) = reader.map(dir, logical as u32)? else {
                return Err(FsError::Io);
            };
            let block = reader.scratch(physical)?;
            let mut records = Records::indexed(block, dir.seed, logical == 0)?;
            if logical == 0 {
                let dot = records.next()?.ok_or(FsError::Io)?;
                let parent = records.next()?.ok_or(FsError::Io)?;
                require(dot.number == dir.number && (2..=self.inodes).contains(&parent.number))?;
                let bytes = tx.edit(physical, false)?;
                let end = bytes.len() - DIRENT_TAIL;
                put_entry(bytes, 0, 12, dot.number, 2, b".");
                put_entry(bytes, 12, end - 12, parent.number, 2, b"..");
                sign_directory(dir.seed, bytes);
            } else if records.body.is_empty() {
                let bytes = tx.edit(physical, false)?;
                put_entry(bytes, 0, bytes.len() - DIRENT_TAIL, 0, 0, &[]);
                sign_directory(dir.seed, bytes);
            } else if let Some(types) = &mut types {
                while let Some(entry) = records.next()? {
                    if entry.number != 0
                        && (entry.kind == 2
                            || (entry.kind == 0 && types.inode(entry.number)?.file_type == 2))
                    {
                        if links == 65_000 {
                            return Err(FsError::LinkLimit);
                        }
                        links += 1;
                    }
                }
            }
        }
        let raw = &mut tx.edit(table, false)?[offset..offset + INODE_BYTES];
        let flags = dword(raw, 32) & !INDEXED_DIRECTORY;
        put_dword(raw, 32, flags);
        if recount {
            put_word(raw, 26, links);
        }
        update_inode_checksum(raw, dir.seed);
        Ok(())
    }

    fn change_links(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        inode: &Inode,
        amount: i32,
    ) -> FsResult<()> {
        let group = reader.group((inode.number - 1) / self.inodes_per_group)?;
        let (block, offset) = self.inode_address(group, inode.number);
        let raw = &mut tx.edit(block, false)?[offset..offset + INODE_BYTES];
        let links = i32::from(word(raw, 26)) + amount;
        if links > 65_000 {
            return Err(FsError::LinkLimit);
        }
        require(links > 0)?;
        put_word(raw, 26, links as u16);
        update_inode_checksum(raw, inode.seed);
        Ok(())
    }

    fn insert_entry(
        &self,
        reader: &mut Reader<'_>,
        tx: &mut Transaction<'_>,
        dir: &mut Inode,
        name: &[u8],
        number: u32,
        file_type: u8,
    ) -> FsResult<()> {
        let needed = entry_size(name.len());
        let mut blocks = 0..directory_blocks(self, dir)?;
        let mut spare = None;
        for logical in blocks.by_ref() {
            let Mapping::Data(physical) = reader.map(dir, logical as u32)? else {
                return Err(FsError::Io);
            };
            let disk = reader.scratch(physical)?;
            let block = tx.staged(physical).unwrap_or(disk);
            let mut entries = Records::new(block, dir.seed)?;
            while let Some(entry) = entries.next()? {
                if entry.number != 0 && entry.name == name {
                    return Err(FsError::Exists);
                }
                let used = if entry.number == 0 {
                    0
                } else {
                    entry_size(entry.name.len())
                };
                if spare.is_none() && entry.len - used >= needed {
                    spare = Some((physical, entry.offset, used, entry.len - used));
                }
            }
        }
        if let Some((physical, offset, used, length)) = spare {
            let block = tx.edit(physical, false)?;
            if used != 0 {
                put_word(block, offset + 4, used as u16);
            }
            put_entry(block, offset + used, length, number, file_type, name);
            sign_directory(dir.seed, block);
            return self.touch(reader, tx, dir, false, super::current_time());
        }
        let logical = u32::try_from(blocks.end).map_err(|_| FsError::Overflow)?;
        let allocation = extents::materialize(reader, tx, dir, logical)?;
        require(allocation.clear)?;
        let block = tx.edit(allocation.block, true)?;
        put_entry(block, 0, block.len() - DIRENT_TAIL, number, file_type, name);
        sign_directory(dir.seed, block);
        dir.size += self.block_bytes as u64;
        self.stage_inode(reader, tx, dir, i64::from(allocation.sectors))?;
        self.touch(reader, tx, dir, false, super::current_time())
    }
}

fn directory_blocks(volume: &Volume, dir: &Inode) -> FsResult<u64> {
    let bytes = volume.block_bytes as u64;
    require(
        dir.size != 0
            && dir.size.is_multiple_of(bytes)
            && dir.size <= u64::from(volume.blocks) * bytes,
    )?;
    Ok(dir.size / bytes)
}

fn writable_directory(dir: &Inode) -> FsResult<()> {
    if dir.file_type != 2 {
        return Err(FsError::NotDirectory);
    }
    if !dir.extents || dir.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
        return Err(FsError::Unsupported);
    }
    Ok(())
}

fn validate_name(name: &[u8]) -> FsResult<()> {
    if name.len() > u8::MAX as usize {
        return Err(FsError::NameTooLong);
    }
    if name.is_empty()
        || matches!(name, b"." | b"..")
        || name.iter().any(|byte| matches!(*byte, 0 | b'/'))
    {
        return Err(FsError::Invalid);
    }
    Ok(())
}

fn entry_size(name: usize) -> usize {
    (DIRENT_HEADER + name).next_multiple_of(4)
}

pub(super) fn put_entry(
    block: &mut [u8],
    offset: usize,
    len: usize,
    number: u32,
    kind: u8,
    name: &[u8],
) {
    let entry = &mut block[offset..offset + len];
    entry.fill(0);
    put_dword(entry, 0, number);
    put_word(entry, 4, len as u16);
    entry[6] = name.len() as u8;
    entry[7] = kind;
    entry[DIRENT_HEADER..DIRENT_HEADER + name.len()].copy_from_slice(name);
}

pub(super) fn sign_directory(seed: u32, block: &mut [u8]) {
    let tail = block.len() - DIRENT_TAIL;
    let crc = crc32c(seed, &block[..tail]);
    put_dword(block, tail, 0);
    put_word(block, tail + 4, DIRENT_TAIL as u16);
    block[tail + 6..tail + 8].copy_from_slice(&[0, 0xde]);
    put_dword(block, tail + 8, crc);
}

pub(super) struct Entry<'a> {
    pub(super) number: u32,
    offset: usize,
    len: usize,
    pub(super) name: &'a [u8],
    pub(super) kind: u8,
}

pub(super) struct Records<'a> {
    body: &'a [u8],
    offset: usize,
}

impl<'a> Records<'a> {
    pub(super) fn new(block: &'a [u8], seed: u32) -> FsResult<Self> {
        let tail = block.len() - DIRENT_TAIL;
        require(
            dword(block, tail) == 0
                && word(block, tail + 4) == DIRENT_TAIL as u16
                && block[tail + 6..tail + 8] == [0, 0xde]
                && dword(block, tail + 8) == crc32c(seed, &block[..tail]),
        )?;
        Ok(Self {
            body: &block[..tail],
            offset: 0,
        })
    }

    pub(super) fn indexed(block: &'a [u8], seed: u32, root: bool) -> FsResult<Self> {
        if !root
            && !(dword(block, 0) == 0
                && usize::from(word(block, 4)) == block.len()
                && block[6..8] == [0, 0])
        {
            return Self::new(block, seed);
        }
        let entries = if root {
            require(
                word(block, 4) == 12
                    && block[6] == 1
                    && block[8] == b'.'
                    && usize::from(word(block, 16)) == block.len() - 12
                    && block[18] == 2
                    && block[20..22] == *b".."
                    && dword(block, 24) == 0
                    && block[28] <= 5
                    && block[29] == 8
                    && block[30] <= 1
                    && block[31] == 0,
            )?;
            32
        } else {
            8
        };
        let limit = usize::from(word(block, entries));
        let count = usize::from(word(block, entries + 2));
        require(limit == (block.len() - entries - 8) / 8 && (1..=limit).contains(&count))?;
        let tail = entries + limit * 8;
        // Linux can keep the old directory tail's record header here when it
        // converts a linear directory into an htree. Hash the bytes on disk.
        let crc = crc32c(seed, &block[..entries + count * 8]);
        let crc = crc32c(crc32c(crc, &block[tail..tail + 4]), &[0; 4]);
        require(crc == dword(block, tail + 4))?;
        Ok(Self {
            body: if root { block } else { &[] },
            offset: 0,
        })
    }

    pub(super) fn next(&mut self) -> FsResult<Option<Entry<'a>>> {
        if self.offset == self.body.len() {
            return Ok(None);
        }
        let record = &self.body[self.offset..];
        require(record.len() >= DIRENT_HEADER)?;
        let number = dword(record, 0);
        let len = usize::from(word(record, 4));
        require((DIRENT_HEADER..=record.len()).contains(&len) && len.is_multiple_of(4))?;
        let kind = record[7];
        let name_len = usize::from(record[6]);
        let name = if number != 0 {
            require(name_len != 0 && entry_size(name_len) <= len && kind <= 7)?;
            let name = &record[DIRENT_HEADER..DIRENT_HEADER + name_len];
            require(!name.iter().any(|byte| matches!(*byte, 0 | b'/')))?;
            name
        } else {
            &[]
        };
        let offset = self.offset;
        self.offset += len;
        Ok(Some(Entry {
            number,
            offset,
            len,
            name,
            kind,
        }))
    }
}
