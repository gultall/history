//! Boats travel between the centers of adjacent water tiles, under any road deck.
use super::*;

impl Car {
    // Keep the whole crossing clear until arrival, even for a paused boat.
    pub(super) fn boat_occupies(&self, tile: usize) -> bool {
        self.kind == Vehicle::Boat
            && (self.pos.tile() == Some(tile)
                || self.next != NO_TILE
                    && (self.next as usize == tile || self.from as usize == tile))
    }
}

impl World {
    // Under a deck, head for open water rather than wandering in the dark.
    // Seed the search with clear forward exits, excluding the way we came.
    fn bridge_exit(&self, tile: usize, exits: &[u16]) -> Option<u16> {
        let mut seen = [false; CELLS];
        let mut queue = [(0, 0); CELLS];
        seen[tile] = true;
        for (index, &exit) in exits.iter().enumerate() {
            seen[exit as usize] = true;
            queue[index] = (exit, exit);
        }
        let (mut head, mut tail) = (0, exits.len());
        while head < tail {
            let (at, first) = queue[head];
            head += 1;
            if !self.tiles[at as usize].road {
                return Some(first);
            }
            for direction in 0..4 {
                if let Some(next) = neighbor(at as usize, direction)
                    && !seen[next]
                    && self.tiles[next].terrain == Terrain::Water
                {
                    seen[next] = true;
                    queue[tail] = (next as u16, first);
                    tail += 1;
                }
            }
        }
        None
    }

    fn water_exit(&mut self, nearby: &Nearby, id: usize, tile: usize, previous: u16) -> u16 {
        let mut exits = [NO_TILE; 4];
        let mut count = 0;
        let mut back = NO_TILE;
        for direction in 0..4 {
            let Some(next) = neighbor(tile, direction) else {
                continue;
            };
            if self.tiles[next].terrain != Terrain::Water || self.channel_occupied(nearby, id, next)
            {
                continue;
            }
            if next as u16 == previous {
                back = previous;
            } else {
                exits[count] = next as u16;
                count += 1;
            }
        }
        if count == 0 {
            return back;
        }
        if self.tiles[tile].road {
            if let Some(exit) = self.bridge_exit(tile, &exits[..count]) {
                return exit;
            }
            if back != NO_TILE {
                return back;
            }
        }
        exits[self.random(count)]
    }

    fn channel_occupied(&self, nearby: &Nearby, id: usize, tile: usize) -> bool {
        // A boat following a channel can reserve either of the two tiles
        // between their centers, at most one tile apart.
        nearby
            .around(center(tile), TILE)
            .any(|other| other != id && self.cars[other].is_some_and(|car| car.boat_occupies(tile)))
    }

    pub(super) fn steer_boat(&self, nearby: &Nearby, id: usize, boat: &mut Car, keys: Keys) {
        self.throttle_and_steer(boat, keys);
        let delta = HEADINGS[boat.heading as usize].scale(i32::from(boat.speed));
        let dest = boat.pos.add(delta);
        let water = |point: Point| {
            point
                .tile()
                .is_some_and(|tile| self.tiles[tile].terrain == Terrain::Water)
        };
        if water(dest)
            && water(Point(boat.pos.0, dest.1))
            && water(Point(dest.0, boat.pos.1))
            && (dest.tile() == boat.pos.tile()
                || !self.channel_occupied(nearby, id, dest.tile().unwrap()))
            && !nearby.around(dest, 94).any(|other| {
                other != id
                    && self.cars[other].is_some_and(|car| {
                        car.kind == Vehicle::Boat
                            && dest.dist(car.pos) < 94
                            && dest.dist(car.pos) < boat.pos.dist(car.pos)
                    })
            })
        {
            boat.pos = dest;
        } else {
            boat.speed = 0;
        }
    }

    pub(super) fn sail(&mut self, nearby: &Nearby, id: usize, boat: &mut Car) {
        let Some(tile) = boat.pos.tile() else { return };
        if boat.next != NO_TILE
            && (self.tiles[boat.next as usize].terrain != Terrain::Water
                || (tile != boat.from as usize && tile != boat.next as usize))
        {
            // A live edit removed the intended channel. Return to the center
            // before choosing a turn so we never cut diagonally across land.
            boat.next = NO_TILE;
        }
        if boat.next == NO_TILE && boat.pos == center(tile) {
            boat.next = self.water_exit(nearby, id, tile, boat.from);
            if boat.next == NO_TILE {
                boat.speed = 0;
                return;
            }
            boat.from = tile as u16;
        }
        let target = if boat.next == NO_TILE {
            center(tile)
        } else {
            center(boat.next as usize)
        };
        boat.speed = 7;
        boat.heading = target.sub(boat.pos).heading();
        boat.pos = move_toward(boat.pos, target, i32::from(boat.speed));
        if boat.pos == target {
            boat.next = NO_TILE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn river_bends_and_bridge_ignore_road_traffic() {
        let mut world = World::new(Scene::Blank, 52);
        let mut course = [0, 1, 1 + COLS, 1 + 2 * COLS, 2 + 2 * COLS];
        for tile in course {
            world.tiles[tile].terrain = Terrain::Water;
        }
        assert!(world.edit(1, true));
        // A covered dead end branches off the bridge.
        assert!(world.paint(2, Terrain::Water));
        assert!(world.edit(2, true));
        assert!(world.edit(1 + COLS, true));
        assert!(world.edit(1 + 2 * COLS, true));
        let id = world.spawn(Vehicle::Boat, 0).unwrap() as usize;
        let mut visited = vec![0];
        for _ in 0..320 {
            world.step(Keys::default());
            let boat = world.cars[id].unwrap();
            assert!(!boat.wreck);
            let tile = boat.pos.tile().unwrap();
            if visited.last() != Some(&tile) {
                visited.push(tile);
            }
        }
        assert!(visited.starts_with(&course));
        course.reverse();
        assert!(visited[course.len() - 1..].starts_with(&course));
        assert!(!world.cars[world.driver as usize].unwrap().wreck);
    }

    #[test]
    fn pond_waits_for_channel_and_handles_a_live_shoreline_edit() {
        let mut world = World::new(Scene::Blank, 1);
        world.tiles[0].terrain = Terrain::Water;
        let id = world.spawn(Vehicle::Boat, 0).unwrap() as usize;
        world.step(Keys::default());
        assert_eq!(world.cars[id].unwrap().pos, center(0));
        world.tiles[1].terrain = Terrain::Water;
        for _ in 0..10 {
            world.step(Keys::default());
        }
        assert!(world.cars[id].unwrap().pos.0 > center(0).0);
        assert!(!world.paint(0, Terrain::Grass));
        assert!(world.paint(1, Terrain::Grass));
        assert!(world.paint(COLS, Terrain::Water));
        for _ in 0..40 {
            world.step(Keys::default());
            let pos = world.cars[id].unwrap().pos;
            assert!(pos.0 == center(0).0 || pos.1 == center(0).1);
        }
        assert_eq!(world.cars[id].unwrap().pos.tile(), Some(COLS));
    }

    #[test]
    fn opposing_boats_yield_and_resume_when_the_channel_clears() {
        let mut world = World::new(Scene::Blank, 1);
        for tile in &mut world.tiles[..3] {
            tile.terrain = Terrain::Water;
        }
        let a = world.spawn(Vehicle::Boat, 0).unwrap() as usize;
        let b = world.spawn(Vehicle::Boat, 2).unwrap() as usize;
        world.step(Keys::default());
        assert!(world.spawn(Vehicle::Boat, 1).is_none());
        world.cars[a].as_mut().unwrap().paused = true;
        for _ in 0..60 {
            world.step(Keys::default());
        }
        assert_eq!(world.cars[b].unwrap().pos, center(2));
        world.cars[a].as_mut().unwrap().paused = false;
        let mut moved = false;
        for _ in 0..300 {
            world.step(Keys::default());
            let left = world.cars[a].unwrap().pos;
            let right = world.cars[b].unwrap().pos;
            assert!(right.0 - left.0 >= TILE);
            moved |= right != center(2);
        }
        assert!(moved);
    }
}
