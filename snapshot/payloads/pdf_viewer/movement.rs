//! Discrete vertical input, in screen pixels. Preserve fractional pixels
//! over successive events so the same series of steps can be reversed.
#[derive(Default)]
pub struct Movement {
    remainder: i64,
}
pub enum Input {
    Arrow,
    Wheel,
}
impl Movement {
    pub fn distance(&mut self, input: Input, height: usize, steps: isize) -> isize {
        // Xreader's GTK adjustment uses 10% for a key step and the
        // viewport height raised to 2/3 for a wheel notch. Work in
        // thousandths of a pixel without a floating-point math library.
        let h = height as i128;
        let unit = match input {
            Input::Arrow => h * 100,
            Input::Wheel => {
                let target = h * h * 1_000_000_000;
                let (mut lo, mut hi) = (0, h * 1000 + 1);
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if mid * mid * mid <= target {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                lo
            }
        };
        let total = self.remainder as i128 + steps as i128 * unit;
        let pixels = (total + total.signum() * 500) / 1000;
        self.remainder = (total - pixels * 1000) as i64;
        pixels as isize
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xreader_steps_and_reversal() {
        for (height, wheel, arrows) in [(388, 532, 388), (720, 803, 720)] {
            let mut m = Movement::default();
            let forward: isize = (0..10).map(|_| m.distance(Input::Wheel, height, 1)).sum();
            assert_eq!(forward, wheel);
            assert_eq!(m.distance(Input::Wheel, height, -10), -wheel);
            assert_eq!(m.distance(Input::Arrow, height, 10), arrows);
            assert_eq!(m.distance(Input::Arrow, height, -10), -arrows);
        }
    }
}
