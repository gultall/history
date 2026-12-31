//! Full-frame software savers. The active display owner supplies the backing
//! store and cadence. No desktop pixels, application handles or input are shared.
use gultall_settings::timezone::LiveZone;
use gultall_syscall as p;
#[path = "lib/timezone/civil.rs"]
#[allow(dead_code)]
mod civil;

pub struct Screen<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub stride: usize,
}

// Smooth periodic parabolic approximation, one revolution per 4096 units.
fn wave(phase: i32) -> i32 {
    let x = (phase & 2047) - 1024;
    let y = 1024 - x * x / 1024;
    if phase & 2048 == 0 { y } else { -y }
}
fn hue(phase: i32) -> [u32; 3] {
    [0, 1365, 2731].map(|offset| ((wave(phase + offset) + 1024) / 6).min(255) as u32)
}
fn rgb([r, g, b]: [u32; 3]) -> u32 {
    (r << 16) | (g << 8) | b
}

pub fn clock_sample(zone: &mut LiveZone) -> Option<[u32; 6]> {
    // SAFETY: wall_time has no user memory arguments.
    let utc = unsafe { p::wall_time() };
    zone.at(utc)
        .map(|local| local.fields)
        .or_else(|| civil::fields(utc))
}

impl Screen<'_> {
    pub fn draw(&mut self, flurry: bool, fields: Option<[u32; 6]>, now: u64) {
        self.pixels.fill(0);
        if flurry {
            self.flurry((now / 1_000_000 % 4_096_000) as i32);
        } else if let Some(fields) = fields {
            self.clock(fields, now / 5_000_000_000);
        }
    }
    fn clock(&mut self, [year, month, day, hour, minute, second]: [u32; 6], period: u64) {
        // Three-by-five digital face. Date and time share a fully visible box.
        const GLYPHS: [u16; 12] = [
            0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757,
            0o75717, 0o00700, 0o02020,
        ];
        let height = self.pixels.len() / self.stride;
        let scale = (self.width / 52).min(height / 22).clamp(1, 16);
        if self.width < 39 * scale || height < 12 * scale {
            return;
        }
        let mut seed = period.wrapping_mul(0x9e3779b97f4a7c15);
        seed = (seed ^ (seed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let x = seed as usize % (self.width - 39 * scale + 1);
        let y = (seed >> 32) as usize % (height - 12 * scale + 1);
        let color = rgb(hue((seed & 4095) as i32).map(|c| c.max(64)));
        let date = [
            year / 1000 % 10,
            year / 100 % 10,
            year / 10 % 10,
            year % 10,
            10,
            month / 10,
            month % 10,
            10,
            day / 10,
            day % 10,
        ];
        let time = [
            hour / 10,
            hour % 10,
            11,
            minute / 10,
            minute % 10,
            11,
            second / 10,
            second % 10,
        ];
        for (line, offset, top) in [(date.as_slice(), 0, 0), (time.as_slice(), 4, 7)] {
            for (index, digit) in line.iter().enumerate() {
                for bit in 0..15 {
                    if GLYPHS[*digit as usize] & (1 << (14 - bit)) == 0 {
                        continue;
                    }
                    let left = x + (offset + 4 * index + bit % 3) * scale;
                    let row = y + (top + bit / 3) * scale;
                    for r in row..row + scale {
                        let start = r * self.stride + left;
                        self.pixels[start..start + scale].fill(color);
                    }
                }
            }
        }
    }

    fn flurry(&mut self, ms: i32) {
        // Evaluate emitted particles by age so a slow display drops frames
        // without slowing the motion. Twisting filaments fan out and fade.
        let (w, h) = (self.width as i32, (self.pixels.len() / self.stride) as i32);
        for stream in 0..6 {
            for particle in 0..900 {
                let age = (particle * 13 + ms / 3) % 900;
                let born = ms - age * 3;
                let seed = stream * 683;
                let angle = seed + born / 2 + wave(born / 3 + seed) + age * 2;
                let radius = age + wave(seed + born / 2) / 6;
                let twist = particle * 307 + age * 5 + seed;
                let spread = 18 + age / 9;
                let x = w / 2
                    + w * (wave(born / 3) * 3 / 10
                        + wave(angle) * radius / 1024
                        + wave(twist) * spread / 1024)
                        / 2048;
                let y = h / 2
                    + h * (wave(born / 4 + 1024) / 3
                        + wave(angle + 1024) * radius / 1024
                        + wave(twist + 1024) * spread / 1024)
                        / 2048;
                let color = hue(ms / 3 + seed + age);
                let energy = (age.min(100) * (900 - age) / 100) as u32;
                for dy in -3..=3 {
                    for dx in -3..=3 {
                        if !(0..w).contains(&(x + dx)) || !(0..h).contains(&(y + dy)) {
                            continue;
                        }
                        let distance = (dx * dx + dy * dy) as u32;
                        let pixel =
                            &mut self.pixels[(y + dy) as usize * self.stride + (x + dx) as usize];
                        let mut out = [0; 3];
                        for i in 0..3 {
                            let old = (*pixel >> (16 - i * 8)) & 255;
                            out[i] = (old + color[i] * energy / (1100 * (1 + distance * distance)))
                                .min(255);
                        }
                        *pixel = rgb(out);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animation_changes_and_never_draws_in_padding() {
        let mut data = [0u32; 167 * 90];
        let mut screen = Screen {
            pixels: &mut data,
            width: 160,
            stride: 167,
        };
        for frame in 0..32 {
            screen.pixels.fill(0);
            screen.clock([2026, 12, 31, 23, 59, 59], frame);
            assert!(screen.pixels.iter().any(|&p| p != 0));
            assert!(screen.pixels.chunks(167).all(|row| row[160..] == [0; 7]));
        }
        screen.pixels.fill(0);
        screen.flurry(410);
        let first = screen.pixels.to_vec();
        screen.pixels.fill(0);
        screen.flurry(450);
        assert_ne!(&first[..], screen.pixels);
        assert!(screen.pixels.chunks(167).all(|row| row[160..] == [0; 7]));
    }
}
