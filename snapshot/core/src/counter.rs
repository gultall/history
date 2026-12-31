//! Modulo counter extension. Caller serializes samples and samples more often
//! than half a counter period; backwards/implausibly large deltas fail closed.
use crate::Error;
pub struct Counter {
    mask: u32,
    last: u32,
    ticks: u64,
}
impl Counter {
    pub const fn new(mask: u32, first: u32) -> Self {
        Self {
            mask,
            last: first & mask,
            ticks: 0,
        }
    }
    pub fn sample(&mut self, raw: u32) -> Result<u64, Error> {
        let raw = raw & self.mask;
        let delta = raw.wrapping_sub(self.last) & self.mask;
        if delta > self.mask / 2 {
            return Err(Error::Invalid);
        }
        self.ticks = self
            .ticks
            .checked_add(u64::from(delta))
            .ok_or(Error::Unsupported)?;
        self.last = raw;
        Ok(self.ticks)
    }
}
/// Accept the middle of three modularly ordered reads of a hardware counter.
/// Tolerates counter wraparound and scheduling delays up to half a counter
/// period while rejecting out-of-order chipset ripple glitches.
pub fn verified_sample(
    mask: u32,
    attempts: usize,
    mut read: impl FnMut() -> u32,
) -> Result<u32, Error> {
    let half = mask / 2;
    for _ in 0..attempts {
        let a = read() & mask;
        let b = read() & mask;
        let c = read() & mask;
        let ab = b.wrapping_sub(a) & mask;
        let ac = c.wrapping_sub(a) & mask;
        if ab <= ac && ac <= half {
            return Ok(b);
        }
    }
    Err(Error::Invalid)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrap_and_backwards_both_widths() {
        for mask in [0xffffff, u32::MAX] {
            let mut c = Counter::new(mask, mask - 3);
            assert_eq!(c.sample(mask - 1), Ok(2));
            assert_eq!(c.sample(2), Ok(6));
            assert_eq!(c.sample(2), Ok(6));
            assert_eq!(c.sample(1), Err(Error::Invalid));
            assert_eq!(c.sample(3), Ok(7));
        }
    }
    #[test]
    fn verified_sample_accepts_wraps_and_scheduling_delays() {
        for mask in [0xffffff, u32::MAX] {
            let mut seq = [mask - 2, mask, 3].into_iter();
            assert_eq!(verified_sample(mask, 1, || seq.next().unwrap()), Ok(mask));
            let mut wrap_zero = [mask, 0, 2].into_iter();
            assert_eq!(
                verified_sample(mask, 1, || wrap_zero.next().unwrap()),
                Ok(0)
            );
            // Delay exceeding the previous 10 ms (35,795-tick) threshold still
            // yields an ordered middle sample within half a counter period.
            let mut delayed = [1_000, 50_000, 50_010].into_iter();
            assert_eq!(
                verified_sample(mask, 1, || delayed.next().unwrap()),
                Ok(50_000)
            );
            let mut delayed_wrap = [mask - 10_000, 40_000, 40_010].into_iter();
            assert_eq!(
                verified_sample(mask, 1, || delayed_wrap.next().unwrap()),
                Ok(40_000)
            );
        }
    }
    #[test]
    fn verified_sample_rejects_glitches_and_excessive_spans() {
        for mask in [0xffffff, u32::MAX] {
            // Backwards middle read, forwards middle read, forwards first read,
            // backwards third read, and span > half-period must all be rejected
            // before accepting the subsequent clean triple.
            let reads = [
                100,
                99,
                101, // b glitches backwards
                100,
                200,
                101, // b glitches forwards past c
                200,
                100,
                101, // a glitches forwards
                100,
                101,
                99, // c glitches backwards
                0,
                mask / 4,
                mask / 2 + 1, // span exceeds half a period
                500,
                502,
                505, // clean triple
            ];
            let mut it = reads.into_iter();
            assert_eq!(verified_sample(mask, 6, || it.next().unwrap()), Ok(502));
            let mut broken = [100, 99, 101, 100, 200, 101].into_iter();
            assert_eq!(
                verified_sample(mask, 2, || broken.next().unwrap()),
                Err(Error::Invalid)
            );
        }
    }
}
