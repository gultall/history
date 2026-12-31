//! Anonymous-region ABI validation. Intervals are half-open and page aligned.
use crate::{Error, PAGE, USER_END, user_range};

/// Decode supported CPL3 nonpresent x86 faults. Protection/reserved-bit and
/// unsupported architectural fault classes must never cause demand population.
pub fn demand_access(error: u64) -> Result<u64, Error> {
    match error {
        4 => Ok(1),
        6 => Ok(2),
        20 => Ok(4),
        _ => Err(Error::Invalid),
    }
}
/// Decode ordinary CPL3 present protection faults for a non-populating retry.
pub fn protection_access(error: u64) -> Result<u64, Error> {
    match error {
        5 => Ok(1),
        7 => Ok(2),
        21 => Ok(4),
        _ => Err(Error::Invalid),
    }
}

pub fn interval(base: u64, length: u64) -> Result<u64, Error> {
    if length == 0 || base & (PAGE - 1) != 0 || length & (PAGE - 1) != 0 {
        return Err(Error::Invalid);
    }
    user_range(base, length)?;
    Ok(base + length)
}
pub fn permissions(bits: u64) -> Result<(bool, bool), Error> {
    match bits {
        1 => Ok((false, false)),
        3 => Ok((true, false)),
        5 => Ok((false, true)),
        _ => Err(Error::Invalid),
    }
}
/// First-fit gap in sorted, disjoint occupied intervals. No dynamic host allocator.
pub fn placement(length: u64, occupied: impl Iterator<Item = (u64, u64)>) -> Result<u64, Error> {
    if length == 0 || length & (PAGE - 1) != 0 {
        return Err(Error::Invalid);
    }
    let mut base = PAGE;
    for (start, end) in occupied {
        if start.saturating_sub(base) >= length {
            return Ok(base);
        }
        base = end;
    }
    if USER_END - base >= length {
        Ok(base)
    } else {
        Err(Error::Exhausted)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demand_faults_require_user_nonpresent_supported_access() {
        assert_eq!(demand_access(4), Ok(1));
        assert_eq!(demand_access(6), Ok(2));
        assert_eq!(demand_access(20), Ok(4));
        for error in [0, 2, 5, 7, 12, 14, 16, 21, 22, 36, 68, 32772, u64::MAX] {
            assert_eq!(demand_access(error), Err(Error::Invalid));
        }
    }
    #[test]
    fn protection_fault_codes_are_disjoint_from_demand_faults() {
        for (error, access) in [(5, 1), (7, 2), (21, 4)] {
            assert_eq!(protection_access(error), Ok(access));
            assert_eq!(demand_access(error), Err(Error::Invalid));
        }
        for error in [0, 1, 4, 6, 13, 20, 29, 37, u64::MAX] {
            assert_eq!(protection_access(error), Err(Error::Invalid));
        }
    }

    #[test]
    fn rejects_ranges_and_permissions_without_rounding() {
        for (p, n) in [
            (0, PAGE),
            (PAGE, 0),
            (PAGE, 1),
            (1, PAGE),
            (PAGE, u64::MAX),
            (USER_END - PAGE, 2 * PAGE),
        ] {
            assert_eq!(interval(p, n), Err(Error::Invalid));
        }
        assert_eq!(interval(USER_END - PAGE, PAGE), Ok(USER_END));
        for p in [0, 2, 4, 6, 7, 8, u64::MAX] {
            assert!(permissions(p).is_err());
        }
        assert_eq!(permissions(3), Ok((true, false)));
        assert_eq!(permissions(5), Ok((false, true)));
    }
    #[test]
    fn first_fit_respects_holes_and_exhaustion() {
        assert_eq!(
            placement(
                2 * PAGE,
                [(PAGE, 3 * PAGE), (6 * PAGE, USER_END)].into_iter()
            ),
            Ok(3 * PAGE)
        );
        assert_eq!(
            placement(
                4 * PAGE,
                [(PAGE, 3 * PAGE), (6 * PAGE, USER_END)].into_iter()
            ),
            Err(Error::Exhausted)
        );
        assert_eq!(
            placement(USER_END, core::iter::empty()),
            Err(Error::Exhausted)
        );
    }
}
