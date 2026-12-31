//! Native ACL value shared by the kernel, image tooling and userspace.
//! UUIDs are compared as opaque bytes. The nil UUID is reserved for the system.

pub type Uuid = [u8; 16];
pub const SYSTEM: Uuid = [0; 16];

/// For directories these rights mean enumerate, modify entries and search.
pub const READ: u8 = 1;
pub const WRITE: u8 = 2;
pub const EXECUTE: u8 = 4;
pub const METADATA: u8 = 8;
pub const ALL: u8 = READ | WRITE | EXECUTE | METADATA;

const TAG_ONLY_VERSION: u8 = 1;
const TYPED_VERSION: u8 = 2;
const HEADER: usize = 20;
const POLICY_HEADER: usize = 4;
const ENTRY: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Invalid,
    NoSpace,
}

/// A UUID identifies a user or a tag in its own namespace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Principal {
    Tag(Uuid),
    User(Uuid),
}

impl Principal {
    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let uuid = bytes[..16].try_into().unwrap();
        match (bytes[18], bytes[19]) {
            (0, 0) => Ok(Self::Tag(uuid)),
            (1, 0) => Ok(Self::User(uuid)),
            _ => Err(Error::Invalid),
        }
    }

    fn uuid(self) -> Uuid {
        match self {
            Self::Tag(uuid) | Self::User(uuid) => uuid,
        }
    }

    fn kind(self) -> u8 {
        match self {
            Self::Tag(_) => 0,
            Self::User(_) => 1,
        }
    }

    fn key(self) -> (Uuid, u8) {
        (self.uuid(), self.kind())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rule {
    pub principal: Principal,
    pub allow: u8,
    pub deny: u8,
}

/// An access policy for one inode kind. Encoded rules are sorted by UUID then kind and
/// immutable for the lifetime of this borrowed view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy<'a> {
    owner: u8,
    world: u8,
    rules: &'a [u8],
}

impl Policy<'_> {
    pub const DEFAULT_FILE: Self = Self {
        owner: READ | WRITE | METADATA,
        world: READ | METADATA,
        rules: &[],
    };
    pub const DEFAULT_DIRECTORY: Self = Self {
        owner: ALL,
        ..Self::DEFAULT_FILE
    };

    pub const fn basic(owner: u8, world: u8) -> Result<Self, Error> {
        if (owner | world) & !ALL != 0 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            owner,
            world,
            rules: &[],
        })
    }

    pub fn owner(self) -> u8 {
        self.owner
    }

    pub fn world(self) -> u8 {
        self.world
    }

    pub fn rules(&self) -> impl ExactSizeIterator<Item = Rule> + '_ {
        self.rules.as_chunks::<ENTRY>().0.iter().map(|bytes| Rule {
            principal: Principal::decode(bytes).expect("validated principal"),
            allow: bytes[16],
            deny: bytes[17],
        })
    }

    /// The owner mask takes precedence. For other callers, matching user and
    /// tag denies override both explicit allowances and the world mask.
    pub fn permits(
        self,
        owns: bool,
        user: Option<Uuid>,
        member: impl Fn(Uuid) -> bool,
        requested: u8,
    ) -> bool {
        let effective = if owns {
            self.owner
        } else {
            let (mut allow, mut deny) = (0, 0);
            for rule in self.rules().filter(|rule| match rule.principal {
                Principal::Tag(uuid) => member(uuid),
                Principal::User(uuid) => user == Some(uuid),
            }) {
                allow |= rule.allow;
                deny |= rule.deny;
            }
            (allow | self.world) & !deny
        };
        requested & !effective == 0
    }

    /// Whether this policy requires a reader that understands named users.
    pub fn has_users(self) -> bool {
        self.rules
            .as_chunks::<ENTRY>()
            .0
            .iter()
            .any(|rule| rule[18] == 1)
    }

    /// Decode a complete serialized policy without an inode owner.
    pub fn decode(bytes: &[u8]) -> Result<Policy<'_>, Error> {
        let mut remaining = bytes;
        let policy = Self::take(&mut remaining)?;
        if !remaining.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(policy)
    }

    /// Encode rules already ordered by UUID then kind. An empty mask is valid and
    /// distinct from an absent policy, such as inheritance on creation.
    pub fn encode(owner: u8, world: u8, rules: &[Rule], output: &mut [u8]) -> Result<usize, Error> {
        Self::basic(owner, world)?;
        let count = u16::try_from(rules.len()).map_err(|_| Error::NoSpace)?;
        let length = POLICY_HEADER + usize::from(count) * ENTRY;
        let output = output.get_mut(..length).ok_or(Error::NoSpace)?;
        output[..POLICY_HEADER].copy_from_slice(&[owner, world, count as u8, (count >> 8) as u8]);
        let mut previous = None;
        for (rule, bytes) in rules
            .iter()
            .zip(output[POLICY_HEADER..].as_chunks_mut::<ENTRY>().0)
        {
            validate_rule(previous, rule.principal, rule.allow, rule.deny, false)?;
            bytes[..16].copy_from_slice(&rule.principal.uuid());
            bytes[16..].copy_from_slice(&[rule.allow, rule.deny, rule.principal.kind(), 0]);
            previous = Some(rule.principal.key());
        }
        Ok(length)
    }

    fn take<'a>(input: &mut &'a [u8]) -> Result<Policy<'a>, Error> {
        let (header, tail) = input
            .split_at_checked(POLICY_HEADER)
            .ok_or(Error::Invalid)?;
        let (rules, remaining) = take_rules(header, tail, false)?;
        Policy::basic(header[0], header[1])?;
        *input = remaining;
        Ok(Policy {
            owner: header[0],
            world: header[1],
            rules,
        })
    }

    fn store(self, output: &mut [u8]) {
        let count = (self.rules.len() / ENTRY) as u16;
        output[..2].copy_from_slice(&[self.owner, self.world]);
        output[2..4].copy_from_slice(&count.to_le_bytes());
        output[POLICY_HEADER..].copy_from_slice(self.rules);
    }

    pub fn bytes(self) -> usize {
        POLICY_HEADER + self.rules.len()
    }
}

fn take_rules<'a>(
    header: &[u8],
    tail: &'a [u8],
    removals: bool,
) -> Result<(&'a [u8], &'a [u8]), Error> {
    let count = usize::from(u16::from_le_bytes(header[2..4].try_into().unwrap()));
    let (rules, remaining) = tail.split_at_checked(count * ENTRY).ok_or(Error::Invalid)?;
    let mut previous = None;
    for bytes in rules.as_chunks::<ENTRY>().0 {
        let principal = Principal::decode(bytes)?;
        validate_rule(previous, principal, bytes[16], bytes[17], removals)?;
        previous = Some(principal.key());
    }
    Ok((rules, remaining))
}

/// A sorted set of changes to an existing access policy. The wire format
/// uses 255 for an omitted mask and a zero-mask rule to remove a principal.
pub struct Patch<'a> {
    owner: Option<u8>,
    world: Option<u8>,
    rules: &'a [u8],
}

impl<'a> Patch<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self, Error> {
        let (header, tail) = bytes
            .split_at_checked(POLICY_HEADER)
            .ok_or(Error::Invalid)?;
        let (rules, remaining) = take_rules(header, tail, true)?;
        let mask = |value| match value {
            255 => Ok(None),
            0..=ALL => Ok(Some(value)),
            _ => Err(Error::Invalid),
        };
        let owner = mask(header[0])?;
        let world = mask(header[1])?;
        if !remaining.is_empty() || (owner.is_none() && world.is_none() && rules.is_empty()) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            owner,
            world,
            rules,
        })
    }

    /// Whether this patch addresses any users, including removals.
    pub fn has_users(&self) -> bool {
        self.rules
            .as_chunks::<ENTRY>()
            .0
            .iter()
            .any(|rule| rule[18] == 1)
    }

    /// Merge already validated, sorted rules in one pass into private storage.
    pub fn merge<'b>(&self, policy: Policy<'_>, output: &'b mut [u8]) -> Result<Policy<'b>, Error> {
        let mut old = policy.rules.as_chunks::<ENTRY>().0.iter().peekable();
        let mut changes = self.rules.as_chunks::<ENTRY>().0.iter().peekable();
        let mut used = 0;
        while old.peek().is_some() || changes.peek().is_some() {
            let comparison = match (old.peek(), changes.peek()) {
                (Some(old), Some(change)) => old[..16]
                    .cmp(&change[..16])
                    .then_with(|| old[18].cmp(&change[18])),
                (Some(_), None) => core::cmp::Ordering::Less,
                (None, _) => core::cmp::Ordering::Greater,
            };
            let rule = match comparison {
                core::cmp::Ordering::Less => old.next().unwrap(),
                core::cmp::Ordering::Equal => {
                    old.next();
                    changes.next().unwrap()
                }
                core::cmp::Ordering::Greater => changes.next().unwrap(),
            };
            if rule[16] | rule[17] != 0 {
                output
                    .get_mut(used..used + ENTRY)
                    .ok_or(Error::NoSpace)?
                    .copy_from_slice(rule);
                used += ENTRY;
            }
        }
        if used / ENTRY > usize::from(u16::MAX) {
            return Err(Error::NoSpace);
        }
        Ok(Policy {
            owner: self.owner.unwrap_or(policy.owner),
            world: self.world.unwrap_or(policy.world),
            rules: &output[..used],
        })
    }
}

fn validate_rule(
    previous: Option<(Uuid, u8)>,
    principal: Principal,
    allow: u8,
    deny: u8,
    removals: bool,
) -> Result<(), Error> {
    if principal.uuid() == SYSTEM
        || previous.is_some_and(|key| key >= principal.key())
        || (allow | deny) & !ALL != 0
        || allow & deny != 0
        || (!removals && allow | deny == 0)
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Defaults<'a> {
    pub file: Policy<'a>,
    pub directory: Policy<'a>,
}

impl Defaults<'_> {
    pub const BUILTIN: Self = Self {
        file: Policy::DEFAULT_FILE,
        directory: Policy::DEFAULT_DIRECTORY,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Acl<'a> {
    pub owner: Uuid,
    pub access: Policy<'a>,
    pub defaults: Option<Defaults<'a>>,
}

impl<'a> Acl<'a> {
    pub fn decode(input: &'a [u8], directory: bool) -> Result<Self, Error> {
        let (header, mut remaining) = input.split_at_checked(HEADER).ok_or(Error::Invalid)?;
        if !matches!(header[0], TAG_ONLY_VERSION | TYPED_VERSION)
            || header[1..4] != [u8::from(directory), 0, 0]
        {
            return Err(Error::Invalid);
        }
        let access = Policy::take(&mut remaining)?;
        let defaults = if directory {
            Some(Defaults {
                file: Policy::take(&mut remaining)?,
                directory: Policy::take(&mut remaining)?,
            })
        } else {
            None
        };
        if !remaining.is_empty() {
            return Err(Error::Invalid);
        }
        let acl = Self {
            owner: header[4..20].try_into().unwrap(),
            access,
            defaults,
        };
        if header[0] == TAG_ONLY_VERSION && acl.has_users() {
            return Err(Error::Invalid);
        }
        Ok(acl)
    }

    /// Version-one readers can represent this ACL only when all rules are for tags.
    pub fn has_users(self) -> bool {
        self.access.has_users()
            || self
                .defaults
                .is_some_and(|defaults| defaults.file.has_users() || defaults.directory.has_users())
    }

    pub fn bytes(self) -> usize {
        HEADER
            + self.access.bytes()
            + self.defaults.map_or(0, |defaults| {
                defaults.file.bytes() + defaults.directory.bytes()
            })
    }

    pub fn encode(self, output: &mut [u8]) -> Result<usize, Error> {
        let length = self.bytes();
        let output = output.get_mut(..length).ok_or(Error::NoSpace)?;
        let version = if self.has_users() {
            TYPED_VERSION
        } else {
            TAG_ONLY_VERSION
        };
        output[..4].copy_from_slice(&[version, u8::from(self.defaults.is_some()), 0, 0]);
        output[4..HEADER].copy_from_slice(&self.owner);
        let (access, tail) = output[HEADER..].split_at_mut(self.access.bytes());
        self.access.store(access);
        if let Some(defaults) = self.defaults {
            let (file, directory) = tail.split_at_mut(defaults.file.bytes());
            defaults.file.store(file);
            defaults.directory.store(directory);
        }
        Ok(length)
    }

    pub fn child(self, owner: Uuid, directory: bool, explicit: Option<Policy<'a>>) -> Self {
        let defaults = self.defaults.unwrap_or(Defaults::BUILTIN);
        Self {
            owner,
            access: explicit.unwrap_or(if directory {
                defaults.directory
            } else {
                defaults.file
            }),
            defaults: directory.then_some(defaults),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_preserves_omitted_fields_and_merges_sorted_tag_changes() {
        let rule = |tag, allow| Rule {
            principal: Principal::Tag([tag; 16]),
            allow,
            deny: 0,
        };
        let mut initial = [0; POLICY_HEADER + 3 * ENTRY];
        Policy::encode(
            READ | WRITE,
            METADATA,
            &[rule(1, READ), rule(2, READ), rule(4, METADATA)],
            &mut initial,
        )
        .unwrap();
        let initial = Policy::decode(&initial).unwrap();

        let mut bytes = [0; POLICY_HEADER + 4 * ENTRY];
        bytes[..POLICY_HEADER].copy_from_slice(&[255, 0, 4, 0]);
        for (encoded, change) in bytes[POLICY_HEADER..]
            .as_chunks_mut::<ENTRY>()
            .0
            .iter_mut()
            .zip([rule(1, 0), rule(2, WRITE), rule(3, EXECUTE), rule(5, 0)])
        {
            encoded[..16].copy_from_slice(&change.principal.uuid());
            encoded[16] = change.allow;
        }
        let patch = Patch::decode(&bytes).unwrap();
        let mut merged = [0; 3 * ENTRY];
        assert!(matches!(
            patch.merge(initial, &mut merged[..ENTRY]),
            Err(Error::NoSpace)
        ));
        let result = patch.merge(initial, &mut merged).unwrap();
        assert_eq!(result.owner(), READ | WRITE);
        assert_eq!(result.world(), 0);
        assert!(
            result
                .rules()
                .eq([rule(2, WRITE), rule(3, EXECUTE), rule(4, METADATA)])
        );

        bytes[POLICY_HEADER..POLICY_HEADER + 16].fill(2);
        assert!(matches!(Patch::decode(&bytes), Err(Error::Invalid)));
        assert!(matches!(
            Patch::decode(&[255, 255, 0, 0]),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            Patch::decode(&[16, 255, 0, 0]),
            Err(Error::Invalid)
        ));
    }

    #[test]
    fn per_right_denial_owner_precedence_and_world() {
        let rules = [
            Rule {
                principal: Principal::Tag([1; 16]),
                allow: READ | WRITE,
                deny: 0,
            },
            Rule {
                principal: Principal::Tag([2; 16]),
                allow: EXECUTE,
                deny: WRITE,
            },
        ];
        let mut bytes = [0; 64];
        let len = Policy::encode(WRITE, WRITE | METADATA, &rules, &mut bytes).unwrap();
        let acl = Policy::decode(&bytes[..len]).unwrap();
        assert!(acl.permits(true, None, |_| true, WRITE));
        assert!(!acl.permits(true, None, |_| true, METADATA));
        assert!(acl.permits(false, None, |_| true, READ | METADATA | EXECUTE));
        assert!(!acl.permits(false, None, |_| true, WRITE));
        assert!(acl.permits(false, None, |_| false, WRITE | METADATA));
        assert!(!acl.permits(false, None, |_| false, READ));
    }

    #[test]
    fn typed_rules_use_stable_identity_and_preserve_deny_priority() {
        let uuid = [7; 16];
        let mut policy_bytes = [0; POLICY_HEADER + 2 * ENTRY];
        Policy::encode(
            ALL,
            METADATA,
            &[
                Rule {
                    principal: Principal::Tag(uuid),
                    allow: READ,
                    deny: 0,
                },
                Rule {
                    principal: Principal::User(uuid),
                    allow: WRITE,
                    deny: READ,
                },
            ],
            &mut policy_bytes,
        )
        .unwrap();
        let policy = Policy::decode(&policy_bytes).unwrap();
        assert!(policy.permits(false, Some(uuid), |_| true, WRITE | METADATA));
        assert!(!policy.permits(false, Some(uuid), |_| true, READ));
        assert!(policy.permits(false, Some([8; 16]), |_| true, READ));
        assert!(!policy.permits(false, Some([8; 16]), |_| true, WRITE));
        assert!(policy.permits(true, Some(uuid), |_| true, READ));

        let parent = Acl {
            owner: SYSTEM,
            access: Policy::DEFAULT_DIRECTORY,
            defaults: Some(Defaults {
                file: policy,
                directory: policy,
            }),
        };
        assert_eq!(parent.child([9; 16], false, None).access, policy);
        assert_eq!(parent.child([9; 16], true, None).access, policy);
        let mut value = [0; 256];
        let length = parent.encode(&mut value).unwrap();
        assert_eq!(value[0], TYPED_VERSION);
        assert_eq!(Acl::decode(&value[..length], true), Ok(parent));
        value[0] = TAG_ONLY_VERSION;
        assert_eq!(Acl::decode(&value[..length], true), Err(Error::Invalid));

        let mut patch = [0; POLICY_HEADER + ENTRY];
        patch[..4].copy_from_slice(&[255, 255, 1, 0]);
        patch[4..20].copy_from_slice(&uuid);
        patch[22] = 1;
        let mut merged = [0; ENTRY];
        let updated = Patch::decode(&patch)
            .unwrap()
            .merge(policy, &mut merged)
            .unwrap();
        assert!(!updated.has_users());
        assert!(updated.permits(false, Some(uuid), |_| true, READ));
    }

    #[test]
    fn defaults_snapshot_and_explicit_empty_override() {
        let executable = Policy::basic(READ | EXECUTE, 0).unwrap();
        let parent = Acl {
            owner: SYSTEM,
            access: Policy::DEFAULT_DIRECTORY,
            defaults: Some(Defaults {
                file: executable,
                ..Defaults::BUILTIN
            }),
        };
        let directory = parent.child([1; 16], true, None);
        let inherited = directory.child([2; 16], false, None);
        let explicit = directory.child([2; 16], false, Some(Policy::basic(0, 0).unwrap()));
        assert_eq!(inherited.access.owner(), READ | EXECUTE);
        assert_eq!(explicit.access.owner(), 0);
        assert!(!Policy::DEFAULT_FILE.permits(true, None, |_| false, EXECUTE));
        let mut bytes = [0; 32];
        let len = directory.encode(&mut bytes).unwrap();
        assert_eq!(Ok(directory), Acl::decode(&bytes[..len], true));
        assert_eq!(Err(Error::Invalid), Acl::decode(&bytes[..len], false));
        assert_eq!(Err(Error::Invalid), Acl::decode(&bytes[..len - 1], true));
    }

    #[test]
    fn rejects_duplicate_tags_overlap_and_invalid_bits() {
        let valid = Rule {
            principal: Principal::Tag([1; 16]),
            allow: WRITE,
            deny: READ,
        };
        let mut bytes = [0; 64];
        for rules in [
            [valid, valid],
            [
                valid,
                Rule {
                    principal: Principal::Tag([2; 16]),
                    allow: READ,
                    deny: READ,
                },
            ],
            [
                valid,
                Rule {
                    principal: Principal::Tag([2; 16]),
                    allow: 16,
                    deny: 0,
                },
            ],
        ] {
            assert_eq!(
                Err(Error::Invalid),
                Policy::encode(0, 0, &rules, &mut bytes)
            );
        }
        assert_eq!(
            Err(Error::NoSpace),
            Policy::encode(0, 0, &[valid], &mut bytes[..4])
        );
        assert_eq!(
            Err(Error::Invalid),
            Policy::encode(
                0,
                0,
                &[Rule {
                    principal: Principal::Tag(SYSTEM),
                    ..valid
                }],
                &mut bytes
            )
        );
    }
}
