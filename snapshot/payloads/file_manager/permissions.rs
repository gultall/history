//! Editable native ACLs. Access edits send only changed fields and principal rules,
//! so independent edits to untouched fields survive in the kernel's merge.
use crate::{
    buffer::Buffer,
    desktop::{Result, status},
};
use gultall_syscall as p;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Access,
    DefaultFile,
    DefaultDirectory,
}

impl Scope {
    fn index(self) -> usize {
        match self {
            Self::Access => 0,
            Self::DefaultFile => 1,
            Self::DefaultDirectory => 2,
        }
    }
    fn operation(self) -> u64 {
        match self {
            Self::Access => p::ACL_EDIT_ACCESS,
            Self::DefaultFile => p::ACL_SET_DEFAULT_FILE,
            Self::DefaultDirectory => p::ACL_SET_DEFAULT_DIRECTORY,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Principal {
    pub uuid: [u8; 16],
    pub user: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Rule {
    pub principal: Principal,
    pub allow: u8,
    pub deny: u8,
}

pub(super) struct Policy {
    pub owner: u8,
    pub world: u8,
    pub rules: Buffer<Rule>,
}

impl Policy {
    pub fn add(&mut self, principal: Principal) -> Result<()> {
        if self.rules.iter().any(|rule| rule.principal == principal) {
            return Err(-17);
        }
        self.rules.reserve_additional(1)?;
        self.rules.push(Rule {
            principal,
            allow: 0,
            deny: 0,
        });
        self.rules.sort_unstable_by_key(|rule| rule.principal);
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        self.rules.swap_remove(index);
        self.rules.sort_unstable_by_key(|rule| rule.principal);
    }

    fn copy(&self) -> Result<Self> {
        let mut rules = Buffer::new();
        rules.reserve(self.rules.len())?;
        for &rule in self.rules.iter() {
            rules.push(rule);
        }
        Ok(Self {
            owner: self.owner,
            world: self.world,
            rules,
        })
    }

    fn decode(input: &mut &[u8]) -> Result<Self> {
        let header = input.get(..4).ok_or(-74)?;
        let count = usize::from(u16::from_le_bytes([header[2], header[3]]));
        let data = input.get(4..4 + count * 20).ok_or(-74)?;
        let mut rules = Buffer::new();
        rules.reserve(count)?;
        for entry in data.as_chunks::<20>().0 {
            rules.push(Rule {
                principal: Principal {
                    uuid: entry[..16].try_into().unwrap(),
                    user: entry[18] == 1,
                },
                allow: entry[16],
                deny: entry[17],
            });
        }
        *input = &input[4 + data.len()..];
        Ok(Self {
            owner: header[0],
            world: header[1],
            rules,
        })
    }
}

pub(super) struct Acl {
    pub owner: [u8; 16],
    pub directory: bool,
    policies: [Option<Policy>; 3],
}

impl Acl {
    pub fn get(&self, scope: Scope) -> &Policy {
        self.policies[scope.index()].as_ref().unwrap()
    }
    pub fn get_mut(&mut self, scope: Scope) -> &mut Policy {
        self.policies[scope.index()].as_mut().unwrap()
    }

    pub fn copy(&self) -> Result<Self> {
        let [access, files, folders] = &self.policies;
        let copy = |policy: &Option<Policy>| policy.as_ref().map(Policy::copy).transpose();
        Ok(Self {
            owner: self.owner,
            directory: self.directory,
            policies: [copy(access)?, copy(files)?, copy(folders)?],
        })
    }

    /// Rebase only the applied policy. Other drafts still compare against
    /// the snapshot those controls originally displayed.
    pub fn refresh_scope(&mut self, scope: Scope, current: &Self) -> Result<()> {
        let fresh = current.policies[scope.index()]
            .as_ref()
            .ok_or(-116)?
            .copy()?;
        self.policies[scope.index()] = Some(fresh);
        Ok(())
    }

    pub fn read(path: &[u8]) -> Result<Self> {
        Self::inspect(|buffer, len| request(path, p::ACL_INSPECT, buffer, len))
    }

    pub fn read_handle(handle: &crate::desktop::Handle) -> Result<Self> {
        Self::inspect(|buffer, len| handle_request(handle, p::ACL_INSPECT, buffer, len))
    }

    fn inspect(descriptor: impl FnOnce(u64, usize) -> p::FsAclDesc) -> Result<Self> {
        let mut data = [0; p::ACL_MAX_BYTES];
        let descriptor = descriptor(data.as_mut_ptr() as u64, data.len());
        // SAFETY: the optional counted path and private output are resident.
        let size = status(unsafe { p::fs_acl(&descriptor) })? as usize;
        let input = data
            .get(..size)
            .filter(|data| data.len() >= 20 && matches!(data[0], 1 | 2))
            .ok_or(-74)?;
        let directory = input[1] == 1;
        let mut policies = &input[20..];
        let access = Policy::decode(&mut policies)?;
        let (files, directories) = if directory {
            (
                Some(Policy::decode(&mut policies)?),
                Some(Policy::decode(&mut policies)?),
            )
        } else {
            (None, None)
        };
        if !policies.is_empty() {
            return Err(-74);
        }
        Ok(Self {
            owner: input[4..20].try_into().unwrap(),
            directory,
            policies: [Some(access), files, directories],
        })
    }
}

fn handle_request(
    handle: &crate::desktop::Handle,
    operation: u64,
    buffer: u64,
    size: usize,
) -> p::FsAclDesc {
    p::FsAclDesc {
        flags: p::ACL_HANDLE | p::ACL_TYPED,
        path: handle.0,
        ..request(b"", operation, buffer, size)
    }
}

pub(super) fn transfer_owner(
    handle: &crate::desktop::Handle,
    expected: [u8; 16],
    name: &[u8],
) -> Result<()> {
    let mut input = [0; 16 + p::ACL_OWNER_NAME_MAX];
    let size = 16 + name.len();
    input.get_mut(16..size).ok_or(-22)?.copy_from_slice(name);
    input[..16].copy_from_slice(&expected);
    let mut descriptor = handle_request(handle, p::ACL_TRANSFER_OWNER, input.as_ptr() as u64, size);
    descriptor.flags = p::ACL_HANDLE;
    // SAFETY: the descriptor and transfer input are immutable and resident.
    status(unsafe { p::fs_acl(&descriptor) }).map(drop)
}

fn request(path: &[u8], operation: u64, buffer: u64, size: usize) -> p::FsAclDesc {
    p::FsAclDesc {
        size: size_of::<p::FsAclDesc>() as u64,
        version: 1,
        flags: p::ACL_NOFOLLOW | p::ACL_TYPED,
        operation,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        buffer,
        bytes: size as u64,
    }
}

pub(super) fn apply(
    file: &crate::desktop::Handle,
    scope: Scope,
    baseline: &Policy,
    edited: &Policy,
) -> Result<()> {
    let mut data = Buffer::new();
    data.append(&[edited.owner, edited.world, 0, 0])?;
    let mut before = baseline.rules.iter().peekable();
    let mut after = edited
        .rules
        .iter()
        .filter(|rule| rule.allow | rule.deny != 0)
        .peekable();
    loop {
        let (old, new) = (before.peek().copied(), after.peek().copied());
        let entry = match (old, new) {
            (_, Some(new))
                if scope != Scope::Access
                    || old.is_none_or(|old| new.principal < old.principal) =>
            {
                after.next();
                *new
            }
            (Some(old), Some(new)) if old.principal == new.principal => {
                before.next();
                after.next();
                if old.allow == new.allow && old.deny == new.deny {
                    continue;
                }
                *new
            }
            (Some(old), _) if scope == Scope::Access => {
                before.next();
                Rule {
                    principal: old.principal,
                    allow: 0,
                    deny: 0,
                }
            }
            _ => break,
        };
        if data.len() + 20 > p::ACL_MAX_BYTES {
            return Err(-28);
        }
        data.append(&entry.principal.uuid)?;
        data.append(&[entry.allow, entry.deny, u8::from(entry.principal.user), 0])?;
    }
    if scope == Scope::Access {
        if baseline.owner == edited.owner {
            data[0] = 255;
        }
        if baseline.world == edited.world {
            data[1] = 255;
        }
        if data.len() == 4 && data[0] == 255 && data[1] == 255 {
            return Ok(());
        }
    }
    let count = (data.len() - 4) / 20;
    data[2..4].copy_from_slice(&(count as u16).to_le_bytes());
    let descriptor = handle_request(file, scope.operation(), data.as_ptr() as u64, data.len());
    // SAFETY: the descriptor and encoded policy are immutable and resident.
    status(unsafe { p::fs_acl(&descriptor) }).map(drop)
}
