//! Protected tag registry and membership record format. CRCs detect storage
//! damage. The installer and init validate ordering and foreign references.
use crate::{account, crc32c::crc32c};

pub const HEADER_BYTES: usize = 24;
pub const TAG_BYTES: usize = 56;
pub const MEMBER_BYTES: usize = 36;
pub type Id = [u8; 16];

fn verify(bytes: &[u8]) -> Result<(), account::Error> {
    let end = bytes.len() - 4;
    if !crc32c(u32::MAX, &bytes[..end]) != u32::from_le_bytes(bytes[end..].try_into().unwrap()) {
        return Err(account::Error::Corrupt);
    }
    Ok(())
}

fn seal(bytes: &mut [u8]) {
    let (payload, crc) = bytes.split_at_mut(bytes.len() - 4);
    crc.copy_from_slice(&(!crc32c(u32::MAX, payload)).to_le_bytes());
}

pub struct Header {
    pub tags: u32,
    pub memberships: u32,
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_BYTES] {
        let mut bytes = [0; HEADER_BYTES];
        bytes[..8].copy_from_slice(b"PNGTAGS\0");
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.tags.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.memberships.to_le_bytes());
        seal(&mut bytes);
        bytes
    }

    pub fn decode(bytes: &[u8; HEADER_BYTES], length: u64) -> Result<Self, account::Error> {
        verify(bytes)?;
        if &bytes[..8] != b"PNGTAGS\0" {
            return Err(account::Error::Corrupt);
        }
        if bytes[8..12] != 1u32.to_le_bytes() {
            return Err(account::Error::Unsupported);
        }
        let tags = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let memberships = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
        if length
            != HEADER_BYTES as u64
                + u64::from(tags) * TAG_BYTES as u64
                + u64::from(memberships) * MEMBER_BYTES as u64
        {
            return Err(account::Error::Corrupt);
        }
        Ok(Self { tags, memberships })
    }
}

#[derive(Clone, Copy)]
pub struct Tag {
    pub uuid: Id,
    name: [u8; account::NAME_BYTES],
    len: u8,
    pub active: bool,
}

impl Tag {
    pub fn new(uuid: Id, name: &[u8]) -> Result<Self, account::Error> {
        if uuid == [0; 16] || !account::ordinary_name(name) {
            return Err(account::Error::Corrupt);
        }
        let mut stored = [0; account::NAME_BYTES];
        stored[..name.len()].copy_from_slice(name);
        Ok(Self {
            uuid,
            name: stored,
            len: name.len() as u8,
            active: true,
        })
    }

    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.len)]
    }

    pub fn encode(self) -> [u8; TAG_BYTES] {
        let mut bytes = [0; TAG_BYTES];
        bytes[..16].copy_from_slice(&self.uuid);
        bytes[16..48].copy_from_slice(&self.name);
        bytes[48] = self.len;
        bytes[49] = u8::from(self.active);
        seal(&mut bytes);
        bytes
    }

    pub fn decode(bytes: &[u8; TAG_BYTES]) -> Result<Self, account::Error> {
        verify(bytes)?;
        let len = usize::from(bytes[48]);
        if len > account::NAME_BYTES
            || bytes[49] > 1
            || bytes[16 + len..48].iter().any(|&byte| byte != 0)
            || bytes[50..52] != [0; 2]
        {
            return Err(account::Error::Corrupt);
        }
        let mut tag = Self::new(bytes[..16].try_into().unwrap(), &bytes[16..16 + len])?;
        tag.active = bytes[49] != 0;
        Ok(tag)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Member {
    pub user: Id,
    pub tag: Id,
}

impl Member {
    pub fn encode(self) -> [u8; MEMBER_BYTES] {
        let mut bytes = [0; MEMBER_BYTES];
        bytes[..16].copy_from_slice(&self.user);
        bytes[16..32].copy_from_slice(&self.tag);
        seal(&mut bytes);
        bytes
    }

    pub fn decode(bytes: &[u8; MEMBER_BYTES]) -> Result<Self, account::Error> {
        verify(bytes)?;
        let result = Self {
            user: bytes[..16].try_into().unwrap(),
            tag: bytes[16..32].try_into().unwrap(),
        };
        if result.user == [0; 16] || result.tag == [0; 16] {
            return Err(account::Error::Corrupt);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_sizes_and_corruption() {
        let tag = Tag::new([1; 16], b"project").unwrap();
        let mut data = tag.encode();
        assert_eq!(Tag::decode(&data).unwrap().name(), b"project");
        data[17] ^= 1;
        assert!(Tag::decode(&data).is_err());
        let member = Member {
            user: [2; 16],
            tag: tag.uuid,
        };
        assert_eq!(Member::decode(&member.encode()).unwrap(), member);
        let header = Header {
            tags: 1,
            memberships: 1,
        }
        .encode();
        let length = (HEADER_BYTES + TAG_BYTES + MEMBER_BYTES) as u64;
        assert!(Header::decode(&header, length).is_ok());
        assert!(Header::decode(&header, length - 1).is_err());
    }
}
