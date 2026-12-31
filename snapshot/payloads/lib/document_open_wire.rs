//! Private signed-in account-service request for a desktop file launch.
//! The request carries SEND on the client's reply endpoint and RECEIVE on a
//! carrier. Two queued messages give the payload length and payload. The
//! payload is a u64 descriptor length, descriptor bytes, then the counted
//! absolute file path. A zero descriptor length requests direct execution
//! of the program at that path. The reply is a signed errno.
pub(crate) const OPERATION: u8 = 23;
pub(crate) const SERVICE: &[u8] = b"account-management";
/// The longest launcher directory prefix and a 255-byte VFS component.
pub(crate) const MAX_ID: usize = b"/usr/local/launcher/".len() + 255;

/// The worker checks the descriptor syntax and file eligibility under the
/// user's own authority after decoding the counted fields.
pub(crate) fn decode(packet: &[u8]) -> Option<(&[u8], &[u8])> {
    let (size, rest) = packet.split_first_chunk::<8>()?;
    let size = usize::try_from(u64::from_le_bytes(*size)).ok()?;
    let (id, path) = rest.split_at_checked(size)?;
    (size <= MAX_ID && path.starts_with(b"/") && !path.contains(&0)).then_some((id, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_and_document_paths_remain_literal() {
        let path = &b"/bin/a program"[..];
        for id in [&b""[..], b"editor"] {
            let packet = [&(id.len() as u64).to_le_bytes()[..], id, path].concat();
            assert_eq!(decode(&packet), Some((id, path)));
        }
    }

    #[test]
    fn reject_malformed_launches() {
        assert_eq!(decode(&[0; 7]), None);
        assert_eq!(decode(&u64::MAX.to_le_bytes()), None);
        for path in [&b""[..], b"relative", b"/bin/a\0b"] {
            assert_eq!(decode(&[&[0; 8][..], path].concat()), None);
        }
    }
}
