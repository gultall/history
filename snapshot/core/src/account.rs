//! Local account database records. The database is private state.
//! CRCs detect corruption and do not authenticate an untrusted volume.

use crate::crc32c::crc32c;

pub const LEGACY_HEADER_BYTES: usize = 40;
pub const HEADER_BYTES: usize = 48;
const LEGACY_FORMAT: u32 = 2;
const PROVISIONED_FORMAT: u32 = 3;
const INITIAL_PROVISIONING_VERSION: u32 = 1;
pub const RECORD_BYTES: usize = 132;
pub const ADMIN_ID: u32 = 1;
pub const FIRST_ORDINARY_ID: u32 = 1000;
pub const ADMIN_NAME: &[u8] = b"Administrator";
pub const NAME_BYTES: usize = 32;
pub const ARGON2_MEMORY_KIB: u32 = 65_536;
pub const ARGON2_PASSES: u32 = 3;
pub const ARGON2_LANES: u32 = 4;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Corrupt,
    Unsupported,
}

/// Durable provisioning witness. A legacy database has no witness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provisioning {
    Legacy,
    PendingV1,
    ReadyV1,
}

pub struct Header {
    pub partition: [u8; 16],
    pub owner: u32,
    pub count: u32,
    pub provisioning: Provisioning,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn checksum_valid(bytes: &[u8]) -> bool {
    let end = bytes.len() - 4;
    !crc32c(u32::MAX, &bytes[..end]) == word(bytes, end)
}

fn put(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn seal(bytes: &mut [u8]) {
    let end = bytes.len() - 4;
    put(bytes, end, !crc32c(u32::MAX, &bytes[..end]));
}

impl Header {
    /// Byte offset of the first record for this header revision.
    pub const fn byte_len(&self) -> usize {
        match self.provisioning {
            Provisioning::Legacy => LEGACY_HEADER_BYTES,
            Provisioning::PendingV1 | Provisioning::ReadyV1 => HEADER_BYTES,
        }
    }

    /// Encode the header into scratch storage and return the occupied prefix.
    pub fn encode<'a>(&self, buffer: &'a mut [u8; HEADER_BYTES]) -> Result<&'a [u8], Error> {
        let bytes = &mut buffer[..self.byte_len()];
        bytes[..8].copy_from_slice(b"PNGUACCT");
        let format = match self.provisioning {
            Provisioning::Legacy => LEGACY_FORMAT,
            Provisioning::PendingV1 | Provisioning::ReadyV1 => PROVISIONED_FORMAT,
        };
        put(bytes, 8, format);
        put(bytes, 12, self.owner);
        bytes[16..32].copy_from_slice(&self.partition);
        put(bytes, 32, self.count);
        if self.provisioning != Provisioning::Legacy {
            put(bytes, 36, INITIAL_PROVISIONING_VERSION);
            let phase = match self.provisioning {
                Provisioning::Legacy => unreachable!("checked provisioning revision"),
                Provisioning::PendingV1 => 1,
                Provisioning::ReadyV1 => 2,
            };
            put(bytes, 40, phase);
        }
        seal(bytes);
        Self::decode(
            bytes,
            self.byte_len() as u64 + u64::from(self.count) * RECORD_BYTES as u64,
        )?;
        Ok(bytes)
    }

    /// Decode either supported revision. A read of the maximum header size
    /// can include the start of a legacy record. Its bytes are ignored here.
    pub fn decode(bytes: &[u8], size: u64) -> Result<Self, Error> {
        if bytes.len() < LEGACY_HEADER_BYTES || &bytes[..8] != b"PNGUACCT" {
            return Err(Error::Corrupt);
        }
        let header_len = match word(bytes, 8) {
            LEGACY_FORMAT => LEGACY_HEADER_BYTES,
            PROVISIONED_FORMAT => HEADER_BYTES,
            _ => return Err(Error::Unsupported),
        };
        let bytes = bytes.get(..header_len).ok_or(Error::Corrupt)?;
        if !checksum_valid(bytes) {
            return Err(Error::Corrupt);
        }
        let provisioning = if header_len == LEGACY_HEADER_BYTES {
            Provisioning::Legacy
        } else {
            if word(bytes, 36) != INITIAL_PROVISIONING_VERSION {
                return Err(Error::Unsupported);
            }
            match word(bytes, 40) {
                1 => Provisioning::PendingV1,
                2 => Provisioning::ReadyV1,
                _ => return Err(Error::Corrupt),
            }
        };
        let result = Self {
            owner: word(bytes, 12),
            partition: bytes[16..32].try_into().unwrap(),
            count: word(bytes, 32),
            provisioning,
        };
        if result.owner < FIRST_ORDINARY_ID
            || result.partition == [0; 16]
            || result.count < 2
            || size != header_len as u64 + u64::from(result.count) * RECORD_BYTES as u64
        {
            return Err(Error::Corrupt);
        }
        Ok(result)
    }
}

pub struct Account<'a> {
    pub name: &'a [u8],
    pub id: u32,
    pub uuid: [u8; 16],
    pub enabled: bool,
    /// An enabled ordinary account must replace its temporary password at sign-in.
    pub must_change_password: bool,
    pub home: Option<Home>,
    pub verifier: Option<Verifier<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Home {
    pub inode: u32,
    pub generation: u32,
}

pub struct Verifier<'a> {
    pub salt: &'a [u8; 16],
    pub hash: &'a [u8; 32],
}

pub fn ordinary_name(name: &[u8]) -> bool {
    let Some(first) = name.first() else {
        return false;
    };
    name.len() <= NAME_BYTES
        && first.is_ascii_lowercase()
        && name.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
        && !name.eq_ignore_ascii_case(ADMIN_NAME)
}

impl<'a> Account<'a> {
    pub fn encode(&self) -> Result<[u8; RECORD_BYTES], Error> {
        if self.name.len() > NAME_BYTES {
            return Err(Error::Corrupt);
        }
        let mut bytes = [0; RECORD_BYTES];
        put(&mut bytes, 0, self.id);
        if let Some(home) = &self.home {
            put(&mut bytes, 4, home.inode);
            put(&mut bytes, 8, home.generation);
        }
        bytes[12] = u8::from(self.enabled);
        bytes[13] = self.name.len() as u8;
        bytes[14] = u8::from(self.must_change_password);
        bytes[16..16 + self.name.len()].copy_from_slice(self.name);
        if let Some(verifier) = &self.verifier {
            put(&mut bytes, 48, 1);
            put(&mut bytes, 52, ARGON2_MEMORY_KIB);
            put(&mut bytes, 56, ARGON2_PASSES);
            put(&mut bytes, 60, ARGON2_LANES);
            bytes[64..80].copy_from_slice(verifier.salt);
            bytes[80..112].copy_from_slice(verifier.hash);
        }
        bytes[112..128].copy_from_slice(&self.uuid);
        seal(&mut bytes);
        Account::decode(&bytes)?;
        Ok(bytes)
    }

    pub fn decode(bytes: &'a [u8; RECORD_BYTES]) -> Result<Self, Error> {
        if !checksum_valid(bytes) || bytes[14] > 1 || bytes[15] != 0 {
            return Err(Error::Corrupt);
        }
        let id = word(bytes, 0);
        let uuid = bytes[112..128].try_into().unwrap();
        if uuid == [0; 16] {
            return Err(Error::Corrupt);
        }
        let enabled = match bytes[12] {
            0 => false,
            1 => true,
            _ => return Err(Error::Corrupt),
        };
        let (name, padding) = bytes[16..48]
            .split_at_checked(usize::from(bytes[13]))
            .ok_or(Error::Corrupt)?;
        let admin = id == ADMIN_ID;
        let must_change_password = bytes[14] == 1;
        if must_change_password && (!enabled || admin) {
            return Err(Error::Corrupt);
        }
        if padding.iter().any(|byte| *byte != 0)
            || if admin {
                name != ADMIN_NAME
            } else {
                id < FIRST_ORDINARY_ID || !ordinary_name(name)
            }
        {
            return Err(Error::Corrupt);
        }
        let inode = word(bytes, 4);
        let generation = word(bytes, 8);
        let home = match inode {
            0 if admin && !enabled && generation == 0 => None,
            11.. => Some(Home { inode, generation }),
            _ => return Err(Error::Corrupt),
        };
        let verifier = match word(bytes, 48) {
            0 if !enabled && bytes[52..112].iter().all(|&byte| byte == 0) => None,
            1 if (word(bytes, 52), word(bytes, 56), word(bytes, 60))
                == (ARGON2_MEMORY_KIB, ARGON2_PASSES, ARGON2_LANES) =>
            {
                Some(Verifier {
                    salt: bytes[64..80].try_into().unwrap(),
                    hash: bytes[80..112].try_into().unwrap(),
                })
            }
            0 | 1 => return Err(Error::Corrupt),
            _ => return Err(Error::Unsupported),
        };
        Ok(Self {
            name,
            id,
            uuid,
            enabled,
            must_change_password,
            home,
            verifier,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_incomplete_database_and_unknown_format() {
        let mut bytes = [0; LEGACY_HEADER_BYTES];
        bytes[..8].copy_from_slice(b"PNGUACCT");
        put(&mut bytes, 8, LEGACY_FORMAT);
        put(&mut bytes, 12, FIRST_ORDINARY_ID);
        bytes[16] = 1;
        put(&mut bytes, 32, 2);
        seal(&mut bytes);
        let length = (LEGACY_HEADER_BYTES + 2 * RECORD_BYTES) as u64;
        assert_eq!(Header::decode(&bytes, length).unwrap().count, 2);
        assert!(matches!(
            Header::decode(&bytes, length - 1),
            Err(Error::Corrupt)
        ));
        bytes[16] ^= 1;
        assert!(matches!(
            Header::decode(&bytes, length),
            Err(Error::Corrupt)
        ));
        put(&mut bytes, 8, 1);
        seal(&mut bytes);
        assert!(matches!(
            Header::decode(&bytes, length),
            Err(Error::Unsupported)
        ));
    }

    #[test]
    fn preserves_each_provisioning_revision_and_checksums_phase() {
        let mut header = Header {
            partition: [3; 16],
            owner: FIRST_ORDINARY_ID,
            count: 2,
            provisioning: Provisioning::Legacy,
        };
        let mut buffer = [0xff; HEADER_BYTES];
        for (provisioning, bytes) in [
            (Provisioning::Legacy, LEGACY_HEADER_BYTES),
            (Provisioning::PendingV1, HEADER_BYTES),
            (Provisioning::ReadyV1, HEADER_BYTES),
        ] {
            header.provisioning = provisioning;
            assert_eq!(header.encode(&mut buffer).unwrap().len(), bytes);
            let length = (bytes + 2 * RECORD_BYTES) as u64;
            let decoded = Header::decode(&buffer, length).unwrap();
            assert_eq!(decoded.provisioning, provisioning);
            assert_eq!(decoded.partition, header.partition);
            assert_eq!(decoded.owner, header.owner);
            assert_eq!(decoded.count, header.count);
        }
        let length = (HEADER_BYTES + 2 * RECORD_BYTES) as u64;
        put(&mut buffer, 40, 1);
        assert!(matches!(
            Header::decode(&buffer, length),
            Err(Error::Corrupt)
        ));
        put(&mut buffer, 40, 0);
        seal(&mut buffer);
        assert!(matches!(
            Header::decode(&buffer, length),
            Err(Error::Corrupt)
        ));
        put(&mut buffer, 36, 2);
        seal(&mut buffer);
        assert!(matches!(
            Header::decode(&buffer, length),
            Err(Error::Unsupported)
        ));
    }

    #[test]
    fn accepts_disabled_administrator_without_credentials() {
        let mut bytes = [0; RECORD_BYTES];
        put(&mut bytes, 0, ADMIN_ID);
        bytes[13] = ADMIN_NAME.len() as u8;
        bytes[16..16 + ADMIN_NAME.len()].copy_from_slice(ADMIN_NAME);
        bytes[112] = 8;
        seal(&mut bytes);
        let record = Account::decode(&bytes).unwrap();
        assert!(!record.enabled && record.home.is_none() && record.verifier.is_none());
        assert_eq!(record.encode().unwrap(), bytes);
        bytes[12] = 1;
        seal(&mut bytes);
        assert!(matches!(Account::decode(&bytes), Err(Error::Corrupt)));
    }

    #[test]
    fn password_change_flag_round_trips_and_requires_an_enabled_ordinary_account() {
        let salt = [7; 16];
        let hash = [8; 32];
        let mut account = Account {
            name: b"sam",
            id: FIRST_ORDINARY_ID,
            uuid: [1; 16],
            enabled: true,
            must_change_password: true,
            home: Some(Home {
                inode: 41,
                generation: 13,
            }),
            verifier: Some(Verifier {
                salt: &salt,
                hash: &hash,
            }),
        };
        let temporary = account.encode().unwrap();
        assert_eq!(temporary[14], 1);
        assert!(Account::decode(&temporary).unwrap().must_change_password);
        account.must_change_password = false;
        assert!(
            !Account::decode(&account.encode().unwrap())
                .unwrap()
                .must_change_password
        );
        account.must_change_password = true;
        account.enabled = false;
        account.verifier = None;
        assert_eq!(account.encode(), Err(Error::Corrupt));
        account.enabled = true;
        account.id = ADMIN_ID;
        account.name = ADMIN_NAME;
        account.verifier = Some(Verifier {
            salt: &salt,
            hash: &hash,
        });
        assert_eq!(account.encode(), Err(Error::Corrupt));
    }

    #[test]
    fn checks_home_name_and_kdf_fields() {
        let mut bytes = [0; RECORD_BYTES];
        put(&mut bytes, 0, FIRST_ORDINARY_ID);
        put(&mut bytes, 4, 41);
        put(&mut bytes, 8, 13);
        bytes[12..14].copy_from_slice(&[1, 3]);
        bytes[16..19].copy_from_slice(b"sam");
        put(&mut bytes, 48, 1);
        put(&mut bytes, 52, 65536);
        put(&mut bytes, 56, 3);
        put(&mut bytes, 60, 4);
        bytes[64..112].fill(9);
        bytes[112] = 7;
        seal(&mut bytes);
        let record = Account::decode(&bytes).unwrap();
        assert_eq!(
            record.home.unwrap(),
            Home {
                inode: 41,
                generation: 13
            }
        );
        assert_eq!(record.verifier.unwrap().hash, &[9; 32]);
        put(&mut bytes, 52, u32::MAX);
        seal(&mut bytes);
        assert!(matches!(Account::decode(&bytes), Err(Error::Corrupt)));
        assert!(!ordinary_name(b"administrator"));
        assert!(!ordinary_name(b"sam/else"));
    }
}
