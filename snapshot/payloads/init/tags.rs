//! A protected UUID registry and sorted membership relation. Tag policy
//! edits replace one filesystem object before publishing the already funded
//! projection for the active user.
use super::{Budget, Result, Storage, account, login, p, password, status, tag_format as wire};
use wire::{HEADER_BYTES, Id, MEMBER_BYTES, Member, TAG_BYTES, Tag};

const PATH: &[u8] = b"/data/state/tags";

pub(super) struct Store {
    entries: Storage<Tag>,
    members: Storage<Member>,
}

struct NameSuffix<'a>(&'a mut [u8], usize);

impl core::fmt::Write for NameSuffix<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.1 + text.len();
        self.0
            .get_mut(self.1..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.1 = end;
        Ok(())
    }
}

impl Store {
    pub(super) fn load(accounts: &login::Store) -> Result<Self> {
        let mut store = Self {
            entries: Storage::new(),
            members: Storage::new(),
        };
        let (file, metadata) = match login::private_file(PATH) {
            Ok(file) => file,
            Err(-2) => return Ok(store),
            Err(error) => return Err(error),
        };
        let mut header = [0; HEADER_BYTES];
        login::read_exact(&file, 0, &mut header)?;
        let header = wire::Header::decode(&header, metadata.bytes).map_err(login::invalid)?;
        let mut budget = Budget::default();
        let mut names = Storage::new();
        let mut users = Storage::new();
        store.entries.reserve(header.tags as usize, &mut budget)?;
        store
            .members
            .reserve(header.memberships as usize, &mut budget)?;
        names.reserve(header.tags as usize, &mut budget)?;
        users.reserve(accounts.records.len(), &mut budget)?;
        for record in accounts.records.iter() {
            let user = account::Account::decode(record).map_err(login::invalid)?;
            users.push(user.uuid, &mut budget)?;
        }
        users.sort_unstable();
        let mut offset = HEADER_BYTES;
        let mut previous = [0; 16];
        for _ in 0..header.tags {
            let mut bytes = [0; TAG_BYTES];
            login::read_exact(&file, offset, &mut bytes)?;
            offset += TAG_BYTES;
            let tag = Tag::decode(&bytes).map_err(login::invalid)?;
            if tag.uuid <= previous || users.binary_search(&tag.uuid).is_ok() {
                return Err(-74);
            }
            if tag.active {
                let mut name = [0; account::NAME_BYTES];
                name[..tag.name().len()].copy_from_slice(tag.name());
                names.push(name, &mut budget)?;
            }
            previous = tag.uuid;
            store.entries.push(tag, &mut budget)?;
        }
        names.sort_unstable();
        if names.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(-74);
        }
        for _ in 0..header.memberships {
            let mut bytes = [0; MEMBER_BYTES];
            login::read_exact(&file, offset, &mut bytes)?;
            offset += MEMBER_BYTES;
            let member = Member::decode(&bytes).map_err(login::invalid)?;
            if store
                .members
                .last()
                .is_some_and(|previous| *previous >= member)
                || users.binary_search(&member.user).is_err()
                || store.index(member.tag).is_err()
            {
                return Err(-74);
            }
            store.members.push(member, &mut budget)?;
        }
        Ok(store)
    }

    fn index(&self, id: Id) -> core::result::Result<usize, usize> {
        self.entries.binary_search_by_key(&id, |tag| tag.uuid)
    }

    /// Active names are unique. Retired records deliberately retain their
    /// original name and UUID, so number them independently of active tags.
    pub(super) fn write_name(&self, id: Id, output: &mut [u8]) -> Result<usize> {
        let index = self.index(id).map_err(|_| -2)?;
        let tag = &self.entries[index];
        let name = tag.name();
        output
            .get_mut(..name.len())
            .ok_or(-34)?
            .copy_from_slice(name);
        if tag.active {
            return Ok(name.len());
        }
        let ordinal = self.entries[..=index]
            .iter()
            .filter(|prior| !prior.active && prior.name() == name)
            .count();
        let mut writer = NameSuffix(&mut output[name.len()..], 0);
        use core::fmt::Write;
        write!(writer, " (retired {ordinal})").map_err(|_| -34)?;
        Ok(name.len() + writer.1)
    }

    pub(super) fn has_uuid(&self, id: Id) -> bool {
        self.index(id).is_ok()
    }

    fn named(&self, name: &[u8]) -> Option<usize> {
        self.entries
            .iter()
            .position(|tag| tag.active && tag.name() == name)
    }

    pub(super) fn prepare(&self, session: u64, user: Id) -> Result<()> {
        let mut ids = Storage::<Id>::new();
        let mut budget = Budget::default();
        let start = self.members.partition_point(|member| member.user < user);
        for member in self.members[start..]
            .iter()
            .take_while(|member| member.user == user)
        {
            let tag = self.entries[self.index(member.tag).map_err(|_| -74)?];
            if tag.active {
                ids.push(tag.uuid, &mut budget)?;
            }
        }
        let flat = ids.as_flattened();
        let request = p::LoginDesc {
            size: 96,
            version: 1,
            operation: p::LOGIN_PREPARE_TAGS,
            handle: session,
            name: flat.as_ptr() as u64,
            name_bytes: flat.len() as u64,
            partition: user,
            ..p::LoginDesc::default()
        };
        // SAFETY: descriptor and sorted UUID vector remain readable.
        status(unsafe { p::login_control(&request) }).map(|_| ())
    }

    pub(super) fn update(
        &mut self,
        accounts: &login::Store,
        sender: &p::MessageSender,
        session: u64,
        operation: u8,
        name: &[u8],
        user: &[u8],
    ) -> Result<Id> {
        if !account::ordinary_name(name) {
            return Err(-22);
        }
        let existing = self.named(name);
        let mut budget = Budget::default();
        let mut affected = Storage::<Id>::new();
        let tag = match operation {
            4 if user.is_empty() => {
                if existing.is_some() {
                    return Err(-17);
                }
                let uuid = password::uuid()?;
                let index = self.index(uuid).err().ok_or(-5)?;
                if accounts.find(|entry| entry.uuid == uuid).is_some() {
                    return Err(-5);
                }
                self.entries
                    .push(Tag::new(uuid, name).map_err(login::invalid)?, &mut budget)?;
                self.entries[index..].rotate_right(1);
                uuid
            }
            5 | 6 if user.is_empty() => {
                let index = existing.ok_or(-2)?;
                let uuid = self.entries[index].uuid;
                if operation == 6 {
                    return Ok(uuid);
                }
                self.entries[index].active = false;
                for member in self.members.iter().filter(|member| member.tag == uuid) {
                    affected.push(member.user, &mut budget)?;
                }
                uuid
            }
            7 | 8 if account::ordinary_name(user) => {
                let entry = accounts
                    .find(|entry| entry.enabled && entry.name == user)
                    .ok_or(-2)?;
                let tag = self.entries[existing.ok_or(-2)?].uuid;
                let member = Member {
                    user: entry.uuid,
                    tag,
                };
                match (operation, self.members.binary_search(&member)) {
                    (7, Err(index)) => {
                        self.members.push(member, &mut budget)?;
                        self.members[index..].rotate_right(1);
                    }
                    (8, Ok(index)) => {
                        self.members[index..].rotate_left(1);
                        self.members.pop();
                    }
                    _ => return Ok(tag),
                }
                affected.push(entry.uuid, &mut budget)?;
                tag
            }
            _ => return Err(-22),
        };
        self.publish(session, sender, &mut affected)?;
        Ok(tag)
    }

    pub(super) fn manager_snapshot(
        &self,
        only: Option<Id>,
        bytes: &mut Storage<u8>,
        budget: &mut Budget,
    ) -> Result<(u32, u32)> {
        use super::account_admin::manager;
        let mut tags = 0u32;
        for tag in self.entries.iter().filter(|tag| tag.active) {
            if let Some(user) = only
                && self
                    .members
                    .binary_search(&Member {
                        user,
                        tag: tag.uuid,
                    })
                    .is_err()
            {
                continue;
            }
            let mut row = [0; manager::TAG_BYTES];
            row[..16].copy_from_slice(&tag.uuid);
            let name = tag.name();
            // Registry names are nonempty ASCII and have at most 32 bytes.
            row[16..16 + name.len()].copy_from_slice(name);
            bytes.extend(&row, budget)?;
            tags = tags.checked_add(1).ok_or(-75)?;
        }
        let mut members = 0u32;
        for member in &self.members[..] {
            if only.is_some_and(|user| member.user != user)
                || !self.entries[self.index(member.tag).map_err(|_| -74)?].active
            {
                continue;
            }
            let mut row = [0; manager::MEMBERSHIP_BYTES];
            row[..16].copy_from_slice(&member.user);
            row[16..].copy_from_slice(&member.tag);
            bytes.extend(&row, budget)?;
            members = members.checked_add(1).ok_or(-75)?;
        }
        Ok((tags, members))
    }

    pub(super) fn membership(
        &mut self,
        accounts: &login::Store,
        sender: &p::MessageSender,
        session: u64,
        assign: bool,
        user: Id,
        tag: Id,
    ) -> Result<()> {
        if !accounts
            .find(|entry| entry.uuid == user)
            .is_some_and(|entry| entry.enabled && entry.id != account::ADMIN_ID)
            || !self
                .index(tag)
                .is_ok_and(|index| self.entries[index].active)
        {
            return Err(-2);
        }
        let mut budget = Budget::default();
        let member = Member { user, tag };
        match (assign, self.members.binary_search(&member)) {
            (true, Err(index)) => {
                self.members.push(member, &mut budget)?;
                self.members[index..].rotate_right(1);
            }
            (false, Ok(index)) => {
                self.members[index..].rotate_left(1);
                self.members.pop();
            }
            _ => return Ok(()),
        }
        self.publish(session, sender, &mut [user])
    }

    fn publish(&self, session: u64, sender: &p::MessageSender, affected: &mut [Id]) -> Result<()> {
        let encoded = self.encode()?;
        let generation = status(p::runas_tag_update(session, p::RUNAS_TAG_BEGIN, 0))?;
        let result = self.publish_memberships(session, sender, affected, &encoded);
        let finished = status(p::runas_tag_update(
            session,
            p::RUNAS_TAG_FINISH,
            generation,
        ));
        if finished.is_err() {
            login::control(p::LOGIN_CLOSE, session);
        }
        result.and_then(|()| finished.map(|_| ()))
    }

    fn publish_memberships(
        &self,
        session: u64,
        sender: &p::MessageSender,
        affected: &mut [Id],
        encoded: &[u8],
    ) -> Result<()> {
        // Compact the prepared list without allocating after any kernel
        // snapshots have been staged. Inactive accounts read the new store
        // at admission.
        let mut prepared = 0;
        for index in 0..affected.len() {
            let uuid = affected[index];
            match self.prepare(session, uuid) {
                Ok(()) => {
                    affected[prepared] = uuid;
                    prepared += 1;
                }
                Err(-2) => (),
                Err(error) => {
                    discard(session, &affected[..prepared]);
                    return Err(error);
                }
            }
        }
        let prepared = &affected[..prepared];
        let result = login::check_sender(session, sender).and_then(|()| {
            gultall_settings::replace_machine_file(b"/data/state", b"tags", encoded)
        });
        if let Err(error) = result {
            discard(session, prepared);
            if error == -5 {
                login::control(p::LOGIN_CLOSE, session);
            }
            return Err(error);
        }
        for (index, &uuid) in prepared.iter().enumerate() {
            if let Err(error) = login::uuid_operation(session, uuid, p::LOGIN_PUBLISH_TAGS) {
                discard(session, &prepared[index..]);
                login::control(p::LOGIN_CLOSE, session);
                return Err(error);
            }
        }
        Ok(())
    }

    fn encode(&self) -> Result<Storage<u8>> {
        let mut buffer = Storage::new();
        let mut budget = Budget::default();
        let header = wire::Header {
            tags: u32::try_from(self.entries.len()).map_err(|_| -75)?,
            memberships: u32::try_from(self.members.len()).map_err(|_| -75)?,
        };
        buffer.extend(&header.encode(), &mut budget)?;
        for tag in self.entries.iter() {
            buffer.extend(&tag.encode(), &mut budget)?;
        }
        for member in self.members.iter() {
            buffer.extend(&member.encode(), &mut budget)?;
        }
        Ok(buffer)
    }
}

fn discard(session: u64, prepared: &[Id]) {
    for &uuid in prepared {
        if login::uuid_operation(session, uuid, p::LOGIN_DISCARD_TAGS).is_err() {
            login::control(p::LOGIN_CLOSE, session);
        }
    }
}
