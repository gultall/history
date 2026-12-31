//! Shared car kit sprites. Validate their full extent once, before drawing.
use crate::{buffer::Buffer, desktop::Result, fs};
use gultall_syscall as p;

const SPRITE_BYTES: usize = 48 * 48 * 4;

pub(super) struct Art {
    pub vehicles: Buffer<u8>,
    pub vehicle_half_width: i32,
    pub boat: Buffer<u8>,
    pub boat_half_width: i32,
    pub roadblock: Buffer<u8>,
}

impl Art {
    pub fn load() -> Result<Self> {
        let vehicles = sprites(b"/usr/share/car-kit/vehicles.rgba", 10)?;
        let boat = sprites(b"/usr/share/car-kit/boat.rgba", 1)?;
        Ok(Self {
            vehicle_half_width: half_width(&vehicles),
            vehicles,
            boat_half_width: half_width(&boat),
            boat,
            roadblock: sprites(b"/usr/share/car-kit/roadblock.rgba", 1)?,
        })
    }
}

fn sprites(path: &[u8], count: usize) -> Result<Buffer<u8>> {
    let expected = SPRITE_BYTES * count;
    let read = || {
        let file = fs::open(
            path,
            p::FS_REGULAR | p::FS_NOFOLLOW,
            p::FS_READ | p::FS_METADATA,
            None,
        )?;
        let bytes = fs::read_regular_bytes_limited(&file, expected as u64)?;
        if bytes.len() != expected {
            return Err(-74);
        }
        Ok(bytes)
    };
    read().inspect_err(|_| {
        crate::desktop::log(b"sunday-drive: could not load sprite data from ");
        crate::desktop::log(path);
        crate::desktop::log(b"\n");
    })
}

// Width about the center pixel for clipping rotated sprite scanlines.
fn half_width(pixels: &[u8]) -> i32 {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, rgba)| rgba[3] != 0)
        .map(|(pixel, _)| ((pixel % 48) as i32 - 24).abs())
        .max()
        .unwrap_or(0)
}
