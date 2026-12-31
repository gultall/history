//! Native ext4 extended attributes (`trusted.gultall.acl` and
//! `security.quarantine`) occupy the inline inode xattr area and/or a single
//! exclusive ext4 xattr block. Transactions own all changes to the pointer,
//! sector count, block allocation, and attribute bytes.
use super::*;
use gultall_core::acl::Acl;

const MAGIC: u32 = 0xea02_0000;
const ACL_KEY: &[u8] = b"gultall.acl";
const POSIX_ACL_ACCESS: u8 = 2;
const POSIX_ACL_DEFAULT: u8 = 3;
const TRUSTED: u8 = 4;
const QUARANTINE_KEY: &[u8] = b"quarantine";
const SECURITY: u8 = 6;
const INODE_HEADER: usize = 4;
const BLOCK_HEADER: usize = 32;
const ENTRY_BYTES: usize = 16;
const ACL_ENTRY_BYTES: usize = ENTRY_BYTES + ACL_KEY.len().next_multiple_of(4);
const QUARANTINE_ENTRY_BYTES: usize = ENTRY_BYTES + QUARANTINE_KEY.len().next_multiple_of(4);
const TERMINATOR: usize = 4;

const fn acl_overhead(header: usize) -> usize {
    header + ACL_ENTRY_BYTES + TERMINATOR
}

const fn entries_overhead(header: usize, has_acl: bool, quarantined: bool) -> usize {
    let mut bytes = header + TERMINATOR;
    if has_acl {
        bytes += ACL_ENTRY_BYTES;
    }
    if quarantined {
        bytes += QUARANTINE_ENTRY_BYTES;
    }
    bytes
}

fn inline_offset(raw: &[u8]) -> usize {
    128 + usize::from(word(raw, 128))
}

fn block_checksum(seed: u32, number: u32, bytes: &[u8]) -> u32 {
    let seed = crc32c(seed, &u64::from(number).to_le_bytes());
    crc32c(crc32c(crc32c(seed, &bytes[..16]), &[0; 4]), &bytes[20..])
}

fn entry_hash(name: &[u8], value: &[u8]) -> u32 {
    let mut hash = name
        .iter()
        .fold(0u32, |hash, &byte| hash.rotate_left(5) ^ u32::from(byte));
    for chunk in value.chunks(4) {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        hash = hash.rotate_left(16) ^ u32::from_le_bytes(word);
    }
    hash
}

fn combine_block_hash(current: u32, entry: u32) -> u32 {
    if entry == 0 {
        current
    } else {
        current.rotate_left(16) ^ entry
    }
}

pub(super) struct Parsed<'a> {
    pub(super) acl: Option<&'a [u8]>,
    pub(super) quarantined: bool,
    pub(super) foreign: bool,
    posix_acl: bool,
}

fn parse_xattrs(bytes: &[u8], header: usize) -> FsResult<Parsed<'_>> {
    let base = if header == INODE_HEADER { header } else { 0 };
    let mut at = header;
    let mut first_value = bytes.len();
    let mut acl = None;
    let mut quarantined = false;
    let mut foreign = false;
    let mut posix_acl = false;
    let mut block_hash = 0u32;
    loop {
        let marker = bytes.get(at..at + TERMINATOR).ok_or(FsError::Io)?;
        if marker == [0; TERMINATOR] {
            require(at + TERMINATOR <= first_value)?;
            if header == BLOCK_HEADER && !foreign {
                require(dword(bytes, 12) == block_hash)?;
            }
            return Ok(Parsed {
                acl,
                quarantined,
                foreign,
                posix_acl,
            });
        }
        let name_len = usize::from(marker[0]);
        let end = at + ENTRY_BYTES + name_len.next_multiple_of(4);
        require(end <= first_value)?;
        if dword(bytes, at + 4) != 0 {
            return Err(FsError::Unsupported);
        }
        let size = dword(bytes, at + 8) as usize;
        let value = if size == 0 {
            // ext4 allows an arbitrary e_value_offs (such as e2fsprogs's
            // current min_offs) when e_value_size is 0; no value bytes are read.
            &bytes[..0]
        } else {
            let offset = base + usize::from(word(bytes, at + 2));
            require(offset.is_multiple_of(4) && offset >= end)?;
            let padded = size.checked_add(3).ok_or(FsError::Io)? & !3;
            let limit = offset.checked_add(padded).ok_or(FsError::Io)?;
            require(limit <= bytes.len())?;
            first_value = first_value.min(offset);
            &bytes[offset..offset + size]
        };
        let name = &bytes[at + ENTRY_BYTES..at + ENTRY_BYTES + name_len];
        if marker[1] == TRUSTED && name == ACL_KEY {
            require(acl.is_none())?;
            if header == BLOCK_HEADER {
                let hash = entry_hash(ACL_KEY, value);
                require(dword(bytes, at + 12) == hash)?;
                block_hash = combine_block_hash(block_hash, hash);
            }
            acl = Some(value);
        } else if marker[1] == SECURITY && name == QUARANTINE_KEY {
            require(!quarantined && value.is_empty())?;
            if header == BLOCK_HEADER {
                let hash = entry_hash(QUARANTINE_KEY, value);
                require(dword(bytes, at + 12) == hash)?;
                block_hash = combine_block_hash(block_hash, hash);
            }
            quarantined = true;
        } else {
            foreign = true;
            posix_acl |= matches!(marker[1], POSIX_ACL_ACCESS | POSIX_ACL_DEFAULT);
        }
        at = end;
    }
}

fn validate_value(value: &[u8], directory: bool) -> FsResult<Acl<'_>> {
    Acl::decode(value, directory).map_err(|_| FsError::Io)
}

impl Reader<'_> {
    pub(super) fn raw_inode(&mut self, number: u32) -> FsResult<[u8; INODE_BYTES]> {
        let group = self.group((number - 1) / self.volume.inodes_per_group)?;
        let (block, offset) = self.volume.inode_address(group, number);
        Ok(self.scratch(block)?[offset..offset + INODE_BYTES]
            .try_into()
            .unwrap())
    }

    pub(super) fn inline_xattrs<'a>(
        raw: &'a [u8; INODE_BYTES],
        inode: &Inode,
    ) -> FsResult<Parsed<'a>> {
        let bytes = &raw[inline_offset(raw)..];
        if bytes.len() < INODE_HEADER || dword(bytes, 0) == 0 {
            return Ok(Parsed {
                acl: None,
                quarantined: false,
                foreign: false,
                posix_acl: false,
            });
        }
        require(dword(bytes, 0) == MAGIC)?;
        let parsed = parse_xattrs(bytes, INODE_HEADER)?;
        if let Some(value) = parsed.acl {
            validate_value(value, inode.file_type == 2)?;
        }
        Ok(parsed)
    }

    pub(super) fn external_xattrs(&mut self, inode: &Inode) -> FsResult<Parsed<'_>> {
        let number = inode.external_xattr;
        require(number != 0 && inode.sectors >= self.volume.block_bytes as u64 / 512)?;
        if self
            .volume
            .journal()
            .is_some_and(|j| (j.first..j.end).contains(&number))
        {
            return Err(FsError::Io);
        }
        self.data_block(number)?;
        let seed = self.volume.seed;
        let bytes = self.scratch(number)?;
        require(dword(bytes, 0) == MAGIC && dword(bytes, 4) != 0)?;
        if dword(bytes, 4) != 1 || dword(bytes, 8) != 1 {
            return Err(FsError::Unsupported);
        }
        require(
            dword(bytes, 16) == block_checksum(seed, number, bytes) && bytes[20..32] == [0; 12],
        )?;
        let parsed = parse_xattrs(bytes, BLOCK_HEADER)?;
        if parsed.foreign {
            return Err(FsError::Unsupported);
        }
        if parsed.acl.is_none() && !parsed.quarantined {
            return Err(FsError::Unsupported);
        }
        if let Some(value) = parsed.acl {
            validate_value(value, inode.file_type == 2)?;
        }
        Ok(parsed)
    }

    pub(super) fn validate_acl(&mut self, inode: &Inode) -> FsResult<()> {
        let raw = self.raw_inode(inode.number)?;
        let inline = Self::inline_xattrs(&raw, inode)?;
        if inode.external_xattr != 0 {
            let external = self.external_xattrs(inode)?;
            require(!(inline.acl.is_some() && external.acl.is_some()))?;
            require(!(inline.quarantined && external.quarantined))?;
        }
        Ok(())
    }

    pub(super) fn quarantined(&mut self, inode: &Inode) -> FsResult<bool> {
        let raw = self.raw_inode(inode.number)?;
        let inline = Self::inline_xattrs(&raw, inode)?;
        if inode.external_xattr != 0 {
            let external = self.external_xattrs(inode)?;
            require(!(inline.acl.is_some() && external.acl.is_some()))?;
            require(!(inline.quarantined && external.quarantined))?;
            return Ok(inline.quarantined || external.quarantined);
        }
        Ok(inline.quarantined)
    }
}

impl Volume {
    pub(crate) const MAX_ACL_BYTES: usize = MAX_BLOCK_BYTES - acl_overhead(BLOCK_HEADER);

    /// Read a coherent ACL snapshot under the same checkpoint used by
    /// inode I/O. The returned allocation belongs to the caller.
    pub(crate) fn native_acl(&self, number: u32) -> FsResult<Option<Allocation>> {
        let _guard = self.read_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let inode = reader.open_inode(number)?;
        let raw = reader.raw_inode(number)?;
        let inline = Reader::inline_xattrs(&raw, &inode)?;
        if self.linux_mode_permissions() && inline.posix_acl {
            return Err(FsError::AccessDenied);
        }
        let value = if inode.external_xattr != 0 {
            let external = reader.external_xattrs(&inode)?;
            require(!(inline.acl.is_some() && external.acl.is_some()))?;
            require(!(inline.quarantined && external.quarantined))?;
            inline.acl.or(external.acl)
        } else {
            inline.acl
        };
        value
            .map(|bytes| {
                let mut result = Allocation::new(bytes.len(), 1)?;
                result.as_mut_slice().copy_from_slice(bytes);
                Ok(result)
            })
            .transpose()
    }

    /// Read the persistent `security.quarantine` mark under the read checkpoint.
    pub(crate) fn quarantined(&self, number: u32) -> FsResult<bool> {
        let _guard = self.read_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let inode = reader.open_inode(number)?;
        reader.quarantined(&inode)
    }

    /// Update the persistent `security.quarantine` mark while preserving any
    /// existing native ACL. The VFS orders edits with pathname mutations and
    /// checks authority on the selected inode before calling.
    pub(crate) fn set_quarantine(&self, number: u32, marked: bool) -> FsResult<()> {
        let guard = self.write_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let inode = reader.open_inode(number)?;
        if inode.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let mut raw = reader.raw_inode(number)?;
        let inline = Reader::inline_xattrs(&raw, &inode)?;
        if inline.foreign {
            return Err(FsError::Unsupported);
        }
        let (acl_bytes, currently_marked) = if inode.external_xattr != 0 {
            let external = reader.external_xattrs(&inode)?;
            require(!(inline.acl.is_some() && external.acl.is_some()))?;
            require(!(inline.quarantined && external.quarantined))?;
            (
                inline.acl.or(external.acl),
                inline.quarantined || external.quarantined,
            )
        } else {
            (inline.acl, inline.quarantined)
        };
        if currently_marked == marked {
            return Ok(());
        }
        let staged_acl = acl_bytes
            .map(|bytes| {
                let mut copy = Allocation::new(bytes.len(), 1)?;
                copy.as_mut_slice().copy_from_slice(bytes);
                Ok::<_, FsError>(copy)
            })
            .transpose()?;
        let existing_acl = staged_acl
            .as_ref()
            .map(|bytes| validate_value(bytes.as_slice(), inode.file_type == 2))
            .transpose()?;
        let mut tx = Transaction::new(self)?;
        self.stage_xattrs(&mut tx, &mut raw, number, existing_acl, marked)?;
        update_inode_checksum(&mut raw, inode.seed);
        let group = reader.group((number - 1) / self.inodes_per_group)?;
        let (table, offset) = self.inode_address(group, number);
        tx.edit(table, false)?[offset..offset + INODE_BYTES].copy_from_slice(&raw);
        tx.commit(&guard)
    }

    /// The VFS orders edits with pathname mutations and checks authority
    /// on the selected inode before calling. Publication is one checkpoint.
    pub(crate) fn set_native_acl(&self, number: u32, acl: Acl<'_>) -> FsResult<()> {
        let guard = self.write_checkpoint()?;
        let mut reader = Reader::new(self)?;
        let inode = reader.open_inode(number)?;
        if inode.flags & (IMMUTABLE | APPEND_ONLY) != 0 {
            return Err(FsError::Unsupported);
        }
        let mut raw = reader.raw_inode(number)?;
        let inline = Reader::inline_xattrs(&raw, &inode)?;
        if inline.foreign {
            return Err(FsError::Unsupported);
        }
        let quarantined = if inode.external_xattr != 0 {
            let external = reader.external_xattrs(&inode)?;
            require(!(inline.acl.is_some() && external.acl.is_some()))?;
            require(!(inline.quarantined && external.quarantined))?;
            inline.quarantined || external.quarantined
        } else {
            inline.quarantined
        };
        let mut tx = {
            #[cfg(feature = "m33-tests")]
            let _fault = crate::m33_tests::acl_replacement(self);
            Transaction::new(self)?
        };
        self.stage_xattrs(&mut tx, &mut raw, number, Some(acl), quarantined)?;
        update_inode_checksum(&mut raw, inode.seed);
        let group = reader.group((number - 1) / self.inodes_per_group)?;
        let (table, offset) = self.inode_address(group, number);
        tx.edit(table, false)?[offset..offset + INODE_BYTES].copy_from_slice(&raw);
        tx.commit(&guard)
    }

    pub(super) fn stage_xattrs(
        &self,
        tx: &mut Transaction<'_>,
        raw: &mut [u8; INODE_BYTES],
        number: u32,
        acl: Option<Acl<'_>>,
        quarantined: bool,
    ) -> FsResult<()> {
        if let Some(acl) = acl {
            require((word(raw, 0) & 0xf000 == 0x4000) == acl.defaults.is_some())?;
            if acl.bytes() > self.block_bytes - acl_overhead(BLOCK_HEADER) {
                return Err(FsError::NoSpace);
            }
        }
        // Writable profiles always have 512-byte sectors and 4 KiB blocks.
        require(word(raw, 118) == 0)?;
        let previous = dword(raw, 104);
        let inline = inline_offset(raw);
        let inline_cap = raw.len() - inline;
        raw[inline..].fill(0);
        let acl_len = acl.map_or(0, |a| a.bytes());
        let has_acl = acl.is_some();
        let next = if !has_acl && !quarantined {
            if previous != 0 {
                tx.release_blocks(previous, 1)?;
            }
            0
        } else if acl_len + entries_overhead(INODE_HEADER, has_acl, quarantined) <= inline_cap {
            store_xattrs(&mut raw[inline..], INODE_HEADER, acl, quarantined)?;
            if previous != 0 {
                tx.release_blocks(previous, 1)?;
            }
            0
        } else {
            let combined_fits_block =
                acl_len + entries_overhead(BLOCK_HEADER, has_acl, quarantined) <= self.block_bytes;
            let (block_quarantined, inline_quarantined) = if combined_fits_block {
                (quarantined, false)
            } else {
                // Keep security.quarantine inline when a maximum-size ACL uses
                // the full external block so MAX_ACL_BYTES never shrinks.
                require(entries_overhead(INODE_HEADER, false, true) <= inline_cap)?;
                (false, quarantined)
            };
            if inline_quarantined {
                store_xattrs(&mut raw[inline..], INODE_HEADER, None, true)?;
            }
            let block = if previous == 0 {
                tx.allocate_block((number - 1) / self.inodes_per_group)?
            } else {
                previous
            };
            let bytes = tx.edit(block, previous == 0)?;
            bytes.fill(0);
            store_xattrs(bytes, BLOCK_HEADER, acl, block_quarantined)?;
            put_dword(bytes, 16, block_checksum(self.seed, block, bytes));
            block
        };
        let sectors = self.block_bytes as i64 / 512;
        let change = i64::from(next != 0) - i64::from(previous != 0);
        self.adjust_inode_blocks(raw, sectors * change)?;
        put_dword(raw, 104, next);
        if has_acl || quarantined {
            tx.enable_xattrs()?;
        }
        Ok(())
    }
}

#[cfg(not(feature = "qualification"))]
pub(super) fn format_directory(
    raw: &mut [u8],
    owner: gultall_core::acl::Uuid,
    world: u8,
    seed: u32,
) -> FsResult<()> {
    use gultall_core::acl::{ALL, Defaults, Policy};

    let inline = inline_offset(raw);
    let acl = Acl {
        owner,
        access: Policy::basic(ALL, world).map_err(|_| FsError::Invalid)?,
        defaults: Some(Defaults::BUILTIN),
    };
    store_xattrs(&mut raw[inline..], INODE_HEADER, Some(acl), false)?;
    update_inode_checksum(raw, seed);
    Ok(())
}

fn store_xattrs(
    bytes: &mut [u8],
    header: usize,
    acl: Option<Acl<'_>>,
    quarantined: bool,
) -> FsResult<()> {
    put_dword(bytes, 0, MAGIC);
    let base = if header == INODE_HEADER { header } else { 0 };
    let mut at = header;
    let mut block_hash = 0u32;
    if let Some(acl) = acl {
        let offset = bytes.len() - acl.bytes();
        acl.encode(&mut bytes[offset..])
            .map_err(|_| FsError::NoSpace)?;
        bytes[at] = ACL_KEY.len() as u8;
        bytes[at + 1] = TRUSTED;
        put_word(bytes, at + 2, (offset - base) as u16);
        put_dword(bytes, at + 8, acl.bytes() as u32);
        bytes[at + ENTRY_BYTES..at + ENTRY_BYTES + ACL_KEY.len()].copy_from_slice(ACL_KEY);
        if header == BLOCK_HEADER {
            let hash = entry_hash(ACL_KEY, &bytes[offset..]);
            put_dword(bytes, at + 12, hash);
            block_hash = combine_block_hash(block_hash, hash);
        }
        at += ACL_ENTRY_BYTES;
    }
    if quarantined {
        bytes[at] = QUARANTINE_KEY.len() as u8;
        bytes[at + 1] = SECURITY;
        put_word(bytes, at + 2, 0);
        put_dword(bytes, at + 8, 0);
        bytes[at + ENTRY_BYTES..at + ENTRY_BYTES + QUARANTINE_KEY.len()]
            .copy_from_slice(QUARANTINE_KEY);
        if header == BLOCK_HEADER {
            let hash = entry_hash(QUARANTINE_KEY, &[]);
            put_dword(bytes, at + 12, hash);
            block_hash = combine_block_hash(block_hash, hash);
        }
    }
    if header == BLOCK_HEADER {
        put_dword(bytes, 4, 1);
        put_dword(bytes, 8, 1);
        put_dword(bytes, 12, block_hash);
    }
    Ok(())
}

#[cfg(feature = "m23-tests")]
impl Volume {
    /// Run on a disposable data partition before boot publishes any users.
    pub(crate) fn qualify_acl_storage(&self) -> FsResult<()> {
        use crate::ext4::NewEntry;
        use gultall_core::acl::{Defaults, Policy, READ, Rule};

        let mut bytes = [0; 128];
        let rules = [1, 2, 3, 4, 5].map(|tag| Rule {
            principal: gultall_core::acl::Principal::Tag([tag; 16]),
            allow: READ,
            deny: 0,
        });
        let len = Policy::encode(READ, 0, &rules, &mut bytes).map_err(|_| FsError::Io)?;
        let policy = Policy::decode(&bytes[..len]).map_err(|_| FsError::Io)?;
        let content = Acl {
            owner: [42; 16],
            access: policy,
            defaults: None,
        };
        let short = Acl {
            access: Policy::DEFAULT_FILE,
            ..content
        };
        let dir = self.create_entry(
            2,
            b"m33-storage",
            NewEntry::Directory(0o755, 0),
            CreateAttrs {
                acl: Some(Acl {
                    owner: [42; 16],
                    access: Policy::DEFAULT_DIRECTORY,
                    defaults: Some(Defaults::BUILTIN),
                }),
                ..Default::default()
            },
            Ok,
        )?;
        let dir_attrs = self.native_acl(dir.number)?.ok_or(FsError::Io)?;
        require(Acl::decode(dir_attrs.as_slice(), true).is_ok())?;
        require(dir.external_xattr == 0)?;
        let file = self.create_entry(
            dir.number,
            b"durable",
            NewEntry::File(0o600),
            CreateAttrs {
                acl: Some(short),
                ..Default::default()
            },
            Ok,
        )?;
        require(file.external_xattr == 0)?;
        for acl in [content, short, content] {
            self.set_native_acl(file.number, acl)?;
            let inode = Reader::new(self)?.inode(file.number)?;
            let expected_external = acl == content;
            require((inode.external_xattr != 0) == expected_external)?;
            require(inode.sectors == if expected_external { 8 } else { 0 })?;
            let stored = self.native_acl(file.number)?.ok_or(FsError::Io)?;
            require(Acl::decode(stored.as_slice(), false) == Ok(acl))?;
        }
        let link = self.create_entry(
            dir.number,
            b"link",
            NewEntry::Symlink(b"durable"),
            CreateAttrs {
                acl: Some(content),
                ..Default::default()
            },
            Ok,
        )?;
        require(link.external_xattr != 0 && link.link_inline(self.block_bytes)?)?;
        self.remove_entry(dir.number, b"link", link.number, false)?;
        self.recover_orphans(false)?;
        require(Reader::new(self)?.data_block(link.external_xattr).is_err())?;
        crate::log!("M33 ext4 ACL storage PASS\n");
        Ok(())
    }
}
