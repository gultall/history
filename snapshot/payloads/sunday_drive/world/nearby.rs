//! Per-tick spatial index. Each tile holds a bit for every vehicle centered in it.
use super::{CELLS, COLS, Car, FLEET, Point, ROWS, TILE};

const _: () = assert!(FLEET <= u128::BITS as usize);

pub(super) struct Nearby([u128; CELLS]);

impl Nearby {
    pub(super) fn new(cars: &[Option<Car>; FLEET]) -> Self {
        let mut index = Self([0; CELLS]);
        for (id, &car) in cars.iter().enumerate() {
            index.update(id, None, car);
        }
        index
    }

    pub(super) fn update(&mut self, id: usize, before: Option<Car>, after: Option<Car>) {
        let before = before.and_then(|car| car.pos.tile());
        let after = after.and_then(|car| car.pos.tile());
        if before == after {
            return;
        }
        let bit = 1 << id;
        if let Some(tile) = before {
            self.0[tile] &= !bit;
        }
        if let Some(tile) = after {
            self.0[tile] |= bit;
        }
    }

    pub(super) fn around(&self, pos: Point, radius: i32) -> impl Iterator<Item = usize> + use<> {
        let tile_x = |x: i32| (x / TILE).clamp(0, COLS as i32 - 1) as usize;
        let tile_y = |y: i32| (y / TILE).clamp(0, ROWS as i32 - 1) as usize;
        let min_x = tile_x(pos.0 - radius);
        let max_x = tile_x(pos.0 + radius);
        let mut candidates = 0u128;
        for y in tile_y(pos.1 - radius)..=tile_y(pos.1 + radius) {
            for x in min_x..=max_x {
                candidates |= self.0[y * COLS + x];
            }
        }
        // Visit in slot order so collision ties resolve as before.
        core::iter::from_fn(move || {
            if candidates == 0 {
                return None;
            }
            let id = candidates.trailing_zeros() as usize;
            candidates &= candidates - 1;
            Some(id)
        })
    }
}
