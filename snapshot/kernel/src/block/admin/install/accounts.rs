//! Validate the account store while Bitblast holds the retained disk reservation.
use crate::{
    directory_index::{Index, Node},
    filesystem::errno,
    heap::IndexedBuffer,
    vfs::{AccessContext, FsError, Namespace},
};
use gultall_core::{
    account::{self, Account, Header, NAME_BYTES, Provisioning},
    runas, tags,
};

fn decode_error(error: account::Error) -> i64 {
    match error {
        account::Error::Corrupt => -74,
        account::Error::Unsupported => -95,
    }
}

pub(super) fn validate(namespace: &Namespace, partition: [u8; 16]) -> Result<(), i64> {
    match namespace.install_entry(b"state/account-intent") {
        Err(crate::vfs::FsError::NotFound) => (),
        Ok(_) => return Err(-16),
        Err(error) => return Err(errno(error)),
    }
    let database = namespace.install_entry(b"state/accounts").map_err(errno)?;
    let binding = database.install_binding().map_err(errno)?;
    if binding.file_type != 1 || binding.owner != 0 || binding.permissions != 0o600 {
        return Err(-13);
    }
    let state = namespace.install_entry(b"state").map_err(errno)?;
    let state = state.install_binding().map_err(errno)?;
    if state.file_type != 2 || state.owner != 0 || state.permissions != 0o700 {
        return Err(-13);
    }
    let home = namespace.install_entry(b"home").map_err(errno)?;
    let home = home.install_binding().map_err(errno)?;
    if home.file_type != 2 || home.owner != 0 || home.permissions != 0o755 {
        return Err(-13);
    }
    let read = |offset, bytes: &mut [u8]| -> Result<(), i64> {
        let count = namespace
            .read(&AccessContext::Kernel, &database, offset, bytes)
            .map_err(errno)?;
        if count == bytes.len() {
            Ok(())
        } else {
            Err(-74)
        }
    };
    let mut header = [0; account::HEADER_BYTES];
    read(0, &mut header)?;
    let header = Header::decode(&header, binding.size).map_err(decode_error)?;
    if header.provisioning == Provisioning::PendingV1 {
        return Err(-16);
    }
    validate_policy(namespace, header.provisioning)?;
    if header.partition != partition {
        return Err(-116);
    }
    let mut ids = Index::<u32>::new();
    let mut uuids = Index::<[u8; 16]>::new();
    let mut previous = [0; NAME_BYTES];
    let mut previous_len = 0;
    let mut owner = false;
    let mut admin = false;
    let mut record = [0; account::RECORD_BYTES];
    for index in 0..u64::from(header.count) {
        read(
            header.byte_len() as u64 + index * account::RECORD_BYTES as u64,
            &mut record,
        )?;
        let account = Account::decode(&record).map_err(decode_error)?;
        if account.name <= &previous[..previous_len]
            || ids.find(|id| account.id.cmp(id)).is_some()
            || uuids.find(|id| account.uuid.cmp(id)).is_some()
        {
            return Err(-74);
        }
        ids.insert(Node::prepare(account.id).map_err(|_| -12)?, u32::cmp);
        uuids.insert(
            Node::prepare(account.uuid).map_err(|_| -12)?,
            <[u8; 16]>::cmp,
        );
        previous_len = account.name.len();
        previous[..previous_len].copy_from_slice(account.name);
        admin |= account.id == account::ADMIN_ID;
        owner |= account.id == header.owner && account.enabled;
        if account.id == account::ADMIN_ID && account.home.is_none() {
            if header.provisioning == Provisioning::ReadyV1 {
                return Err(-74);
            }
            match namespace.install_entry(b"home/Administrator") {
                Err(FsError::NotFound) => (),
                Ok(_) => return Err(-116),
                Err(error) => return Err(errno(error)),
            }
        }
        if let Some(expected) = account.home {
            let mut path = [0; 5 + NAME_BYTES];
            path[..5].copy_from_slice(b"home/");
            path[5..5 + previous_len].copy_from_slice(account.name);
            let directory =
                namespace
                    .install_entry(&path[..5 + previous_len])
                    .map_err(|error| {
                        if error == crate::vfs::FsError::NotFound {
                            -116
                        } else {
                            errno(error)
                        }
                    })?;
            let actual = directory.install_binding().map_err(errno)?;
            if actual.file_type != 2
                || actual.permissions != 0o700
                || actual.owner != account.id
                || actual.number != expected.inode
                || actual.generation != expected.generation
                || directory.native_acl_owner().map_err(errno)? != Some(account.uuid)
            {
                return Err(-116);
            }
        }
    }
    if !admin || !owner {
        return Err(-74);
    }
    validate_tags(namespace, &uuids)
}

fn validate_policy(namespace: &Namespace, provisioning: Provisioning) -> Result<(), i64> {
    let file = namespace.install_entry(b"state/runas.jsonc");
    if provisioning == Provisioning::Legacy {
        return match file {
            Err(FsError::NotFound) => Ok(()),
            Ok(_) => Err(-74),
            Err(error) => Err(errno(error)),
        };
    }
    let file = file.map_err(errno)?;
    file.protected_state_file().map_err(errno)?;
    let bytes = file.data_snapshot(&AccessContext::Kernel).map_err(errno)?;
    let mut indexed = IndexedBuffer::new(bytes).map_err(|_| -12)?;
    runas::validate_backing(&mut indexed).map_err(|_| -74)
}

fn validate_tags(namespace: &Namespace, users: &Index<[u8; 16]>) -> Result<(), i64> {
    let entry = match namespace.install_entry(b"state/tags") {
        Ok(entry) => entry,
        Err(crate::vfs::FsError::NotFound) => return Ok(()),
        Err(error) => return Err(errno(error)),
    };
    let disk = entry.install_binding().map_err(errno)?;
    if disk.file_type != 1 || disk.owner != 0 || disk.permissions != 0o600 {
        return Err(-13);
    }
    let read = |offset, bytes: &mut [u8]| -> Result<(), i64> {
        if namespace
            .read(&AccessContext::Kernel, &entry, offset, bytes)
            .map_err(errno)?
            != bytes.len()
        {
            return Err(-74);
        }
        Ok(())
    };
    let mut bytes = [0; tags::HEADER_BYTES];
    read(0, &mut bytes)?;
    let header = tags::Header::decode(&bytes, disk.size).map_err(decode_error)?;
    let mut offset = tags::HEADER_BYTES as u64;
    let mut ids = Index::new();
    let mut names = Index::new();
    let mut last = [0; 16];
    for _ in 0..header.tags {
        let mut bytes = [0; tags::TAG_BYTES];
        read(offset, &mut bytes)?;
        offset += tags::TAG_BYTES as u64;
        let tag = tags::Tag::decode(&bytes).map_err(decode_error)?;
        if tag.uuid <= last || users.find(|id| tag.uuid.cmp(id)).is_some() {
            return Err(-74);
        }
        last = tag.uuid;
        ids.insert(Node::prepare(tag.uuid).map_err(|_| -12)?, <[u8; 16]>::cmp);
        if tag.active {
            let mut name = [0; NAME_BYTES];
            name[..tag.name().len()].copy_from_slice(tag.name());
            if names.find(|other| name.cmp(other)).is_some() {
                return Err(-74);
            }
            names.insert(
                Node::prepare(name).map_err(|_| -12)?,
                <[u8; NAME_BYTES]>::cmp,
            );
        }
    }
    let mut last = None;
    for _ in 0..header.memberships {
        let mut bytes = [0; tags::MEMBER_BYTES];
        read(offset, &mut bytes)?;
        offset += tags::MEMBER_BYTES as u64;
        let pair = tags::Member::decode(&bytes).map_err(decode_error)?;
        if last.is_some_and(|last| last >= pair)
            || users.find(|id| pair.user.cmp(id)).is_none()
            || ids.find(|id| pair.tag.cmp(id)).is_none()
        {
            return Err(-74);
        }
        last = Some(pair);
    }
    Ok(())
}
