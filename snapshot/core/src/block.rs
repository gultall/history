//! Block geometry. Virtio capacity and wire addresses count 512-byte sectors.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Geometry {
    pub logical_size: u32,
    pub blocks: u64,
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BlockError {
    InvalidRange,
    Overflow,
    Exhausted,
    DeviceLost,
    Io,
    Cancelled,
    ReadOnly,
    Unsupported,
}
impl Geometry {
    pub fn from_sectors(sectors: u64, logical_size: u32) -> Result<Self, BlockError> {
        if logical_size < 512 || !logical_size.is_power_of_two() {
            return Err(BlockError::InvalidRange);
        }
        let ratio = u64::from(logical_size / 512);
        if !sectors.is_multiple_of(ratio) {
            return Err(BlockError::InvalidRange);
        }
        Ok(Self {
            logical_size,
            blocks: sectors / ratio,
        })
    }
    pub fn sector(self, first: u64, bytes: usize) -> Result<u64, BlockError> {
        if !bytes.is_multiple_of(self.logical_size as usize) {
            return Err(BlockError::InvalidRange);
        }
        let count = bytes as u64 / u64::from(self.logical_size);
        if first.checked_add(count).ok_or(BlockError::Overflow)? > self.blocks {
            return Err(BlockError::InvalidRange);
        }
        first
            .checked_mul(u64::from(self.logical_size / 512))
            .ok_or(BlockError::Overflow)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geometry_and_intervals() {
        let disk = Geometry::from_sectors(16, 4096).unwrap();
        assert_eq!(disk.sector(1, 4096), Ok(8));
        assert_eq!(disk.sector(2, 0), Ok(16));
        assert_eq!(disk.sector(2, 4096), Err(BlockError::InvalidRange));
        assert_eq!(disk.sector(0, 512), Err(BlockError::InvalidRange));
        assert_eq!(disk.sector(u64::MAX, 4096), Err(BlockError::Overflow));
        assert!(Geometry::from_sectors(15, 4096).is_err());
        assert!(Geometry::from_sectors(16, 768).is_err());
    }
}
