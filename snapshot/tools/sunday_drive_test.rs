#[path = "../payloads/sunday_drive/snapshot.rs"]
mod snapshot;
#[path = "../payloads/sunday_drive/world.rs"]
mod world;

use world::*;

fn cell(x: usize, y: usize) -> usize {
    y * COLS + x
}

fn straight() -> World {
    let mut table = World::new(Scene::Blank, 27);
    for x in 2..=17 {
        assert!(table.edit(cell(x, 5), true));
    }
    table.cars[0].as_mut().unwrap().heading = 8;
    table
}

fn tick(table: &mut World, count: usize) {
    for _ in 0..count {
        table.step(Keys::default());
    }
}

// The first four formats stored 64 records, with optional phases and stalls.
fn legacy_snapshot(world: &World, version: u8) -> Vec<u8> {
    let bytes = snapshot::encode(world);
    let header_and_tiles = 23 + CELLS;
    let phases = header_and_tiles + FLEET * 19;
    let stalls = phases + 2 * CELLS;
    let mut legacy = bytes[..header_and_tiles + 64 * 19].to_vec();
    legacy[7] = version;
    if version >= 2 {
        legacy.extend_from_slice(&bytes[phases..stalls]);
    }
    if version >= 4 {
        legacy.extend_from_slice(&bytes[stalls..stalls + 64]);
    }
    legacy
}

#[test]
fn grid_worlds_share_rectangular_blocks_and_preserve_their_terrain() {
    let city = World::new(Scene::GridSystem, 42);
    let canals = World::new(Scene::Netherlands, 42);
    for y in 0..ROWS {
        for x in 0..COLS {
            let id = cell(x, y);
            let road = (2..=20).contains(&x) && [2, 5, 8, 11].contains(&y)
                || (2..=11).contains(&y) && [2, 8, 14, 20].contains(&x);
            assert_eq!(city.tiles[id].open_road(), road);
            assert_eq!(canals.tiles[id].open_road(), road);
            assert_ne!(city.tiles[id].terrain, Terrain::Water);
            assert_eq!(canals.tiles[id].terrain, Terrain::Water);
        }
    }
    for mut world in [city, canals] {
        assert_eq!(
            world.cars[world.driver as usize].unwrap().pos,
            center(world.home as usize)
        );
        tick(&mut world, 180);
        assert_eq!(snapshot::decode(&snapshot::encode(&world)), Some(world));
    }
}

#[test]
fn netherlands_boat_sails_under_a_street_and_out_the_other_side() {
    let mut world = World::new(Scene::Netherlands, 42);
    let boat = world
        .cars
        .iter()
        .position(|car| {
            car.is_some_and(|car| car.kind == Vehicle::Boat && car.pos == center(cell(5, 3)))
        })
        .unwrap();
    world.drive(boat);
    let mut crossed = false;
    for _ in 0..50 {
        world.step(Keys {
            up: true,
            ..Keys::default()
        });
        let tile = world.cars[boat].unwrap().pos.tile().unwrap();
        crossed |= world.tiles[tile].road;
        if tile == cell(5, 1) {
            assert!(crossed);
            return;
        }
    }
    panic!("boat failed to emerge from the bridge");
}

#[test]
fn scenery_presets_open_with_a_car_and_moving_traffic() {
    for (index, scene) in [
        Scene::Town,
        Scene::Countryside,
        Scene::Downtown,
        Scene::Random,
    ]
    .into_iter()
    .enumerate()
    {
        let mut world = World::new(scene, 239 + index as u64);
        assert_eq!(
            world.cars[world.driver as usize].unwrap().pos.tile(),
            Some(world.home as usize)
        );
        assert!(
            world
                .tiles
                .iter()
                .any(|tile| tile.terrain == Terrain::Water && tile.road)
        );
        let start = world.cars;
        tick(&mut world, 180);
        assert!(
            world
                .cars
                .iter()
                .zip(start)
                .skip(1)
                .filter(|(a, b)| **a != *b)
                .count()
                >= 5
        );
        assert!(
            world
                .cars
                .iter()
                .flatten()
                .all(|car| world.road_at(car.pos, 0))
        );
    }
    assert_ne!(
        World::new(Scene::Random, 42).tiles,
        World::new(Scene::Random, 143).tiles
    );
    let blank = World::new(Scene::Blank, 41);
    assert_eq!(blank.driver, NONE);
    assert!(blank.tiles.iter().all(|tile| *tile == Tile::default()));
}

#[test]
fn wrecks_create_a_queue_and_clear_without_removing_waiting_cars() {
    let mut world = straight();
    let victim = world.spawn(Vehicle::Taxi, cell(5, 5)).unwrap() as usize;
    let follower = world.spawn(Vehicle::Van, cell(3, 5)).unwrap() as usize;
    world.cars[victim].as_mut().unwrap().paused = true;
    world.cars[follower].as_mut().unwrap().paused = true;
    world.cars[follower].as_mut().unwrap().pos.1 += 100;
    // Keep the parked follower clear of the player until the collision.
    for _ in 0..50 {
        world.step(Keys {
            up: true,
            ..Keys::default()
        });
    }
    assert!(world.cars[0].unwrap().wreck);
    assert!(world.cars[victim].unwrap().wreck);
    assert!(!world.cars[follower].unwrap().wreck);
    world.cars[follower].as_mut().unwrap().pos.1 -= 100;
    let follower_car = world.cars[follower].as_mut().unwrap();
    follower_car.paused = false;
    follower_car.from = cell(3, 5) as u16;
    follower_car.next = cell(4, 5) as u16;
    tick(&mut world, 90);
    let queued = world.cars[follower].unwrap().pos;
    assert!(queued.0 < world.cars[0].unwrap().pos.0);
    assert_eq!(world.cars[follower].unwrap().speed, 0);
    assert!(world.dispatch());
    tick(&mut world, 420);
    assert_eq!(world.driver as usize, follower);
    assert!(world.cars[victim].is_none());
}

#[test]
fn player_stays_on_the_pavement_and_can_reverse() {
    let mut world = straight();
    for _ in 0..240 {
        world.step(Keys {
            up: true,
            ..Keys::default()
        });
    }
    let end = world.cars[0].unwrap().pos;
    assert_eq!(end.tile(), Some(cell(17, 5)));
    assert!(world.road_at(end, 19));
    for _ in 0..8 {
        world.step(Keys {
            down: true,
            ..Keys::default()
        });
    }
    assert!(world.cars[0].unwrap().pos.0 < end.0);
}

#[test]
fn live_road_edits_keep_occupied_cells_and_redirect_traffic() {
    let mut world = straight();
    let car = world.spawn(Vehicle::Taxi, cell(8, 5)).unwrap() as usize;
    assert!(!world.edit(cell(8, 5), false));
    assert!(world.edit(cell(9, 5), false));
    world.cars[car].as_mut().unwrap().heading = 24;
    tick(&mut world, 24);
    assert!(world.cars[car].unwrap().pos.0 < center(cell(8, 5)).0);
    let previous = world.cars[car].unwrap().pos;
    world.drive(car);
    tick(&mut world, 16);
    assert_eq!(world.driver as usize, car);
    assert_eq!(world.cars[car].unwrap().pos, previous);
}

#[test]
fn traffic_stops_for_both_kinds_of_sign() {
    let mut world = straight();
    let taxi = world.spawn(Vehicle::Taxi, cell(6, 5)).unwrap() as usize;
    // Only one outgoing route when the taxi first chooses a path.
    world.edit(cell(5, 5), false);
    world.tiles[cell(7, 5)].sign = Sign::Stop;
    tick(&mut world, 14);
    let stopped = world.cars[taxi].unwrap();
    assert_eq!(stopped.speed, 0);
    assert_ne!(stopped.wait, 0);
    tick(&mut world, 45);
    assert!(world.cars[taxi].unwrap().pos.0 > center(cell(7, 5)).0);

    let mut world = straight();
    let taxi = world.spawn(Vehicle::Taxi, cell(6, 5)).unwrap() as usize;
    world.edit(cell(5, 5), false);
    world.tiles[cell(7, 5)].sign = Sign::Light;
    tick(&mut world, 80);
    assert_eq!(world.cars[taxi].unwrap().speed, 0);
    tick(&mut world, 105);
    assert!(world.cars[taxi].unwrap().pos.0 > center(cell(7, 5)).0);
}

#[test]
fn manual_and_dispatched_tows_move_wrecks() {
    let mut world = straight();
    let wreck = world.spawn(Vehicle::Police, cell(9, 5)).unwrap() as usize;
    let truck = world.spawn(Vehicle::Tow, cell(8, 5)).unwrap() as usize;
    world.cars[wreck].as_mut().unwrap().wreck = true;
    world.drive(truck);
    world.cars[truck].as_mut().unwrap().pos.0 += 145;
    world.cars[truck].as_mut().unwrap().heading = 24;
    assert!(world.hook());
    let before = world.cars[wreck].unwrap().pos;
    for _ in 0..20 {
        world.step(Keys {
            up: true,
            ..Keys::default()
        });
    }
    assert!(world.cars[wreck].unwrap().pos.0 < before.0);
    assert!(world.hook());
    assert_eq!(world.cars[truck].unwrap().job, Job::Free);

    let mut world = straight();
    let wreck = world.spawn(Vehicle::Police, cell(11, 5)).unwrap() as usize;
    world.cars[wreck].as_mut().unwrap().wreck = true;
    assert!(world.dispatch());
    tick(&mut world, 450);
    assert!(world.cars[wreck].is_none());
    assert_eq!(world.rescue_job(), None);
}

#[test]
fn a_snapshot_replays_traffic_and_rejects_invalid_records() {
    let mut world = straight();
    let wreck = world.spawn(Vehicle::Police, cell(11, 5)).unwrap() as usize;
    world.spawn(Vehicle::Tow, cell(8, 5));
    world.cars[wreck].as_mut().unwrap().wreck = true;
    world.tiles[cell(11, 5)].terrain = Terrain::Water;
    world.tiles[cell(12, 5)].sign = Sign::Light;
    assert!(world.dispatch());
    world.cars[0].as_mut().unwrap().paused = true;
    tick(&mut world, 66);
    let mut bytes = snapshot::encode(&world);
    let mut copy = snapshot::decode(&bytes).unwrap();
    assert_eq!(world, copy);
    tick(&mut world, 230);
    tick(&mut copy, 230);
    assert_eq!(world, copy);
    assert!(snapshot::decode(&bytes[..bytes.len() - 1]).is_none());
    bytes[22] = 100;
    assert!(snapshot::decode(&bytes).is_none());
}

#[test]
fn the_opposite_lane_can_be_used_to_pass() {
    let mut world = straight();
    let parked = world.spawn(Vehicle::Van, cell(5, 5)).unwrap() as usize;
    let van = world.cars[parked].as_mut().unwrap();
    van.pos.1 += 54;
    van.heading = 8;
    van.paused = true;
    world.cars[0].as_mut().unwrap().pos.1 -= 54;
    for _ in 0..48 {
        world.step(Keys {
            up: true,
            ..Keys::default()
        });
    }
    assert!(world.cars[0].unwrap().pos.0 > world.cars[parked].unwrap().pos.0);
    assert!(!world.cars[0].unwrap().wreck);
}

#[test]
fn traffic_keeps_circulating_without_a_jam_at_the_driveway() {
    let mut world = World::new(Scene::Town, 2026);
    for _ in 0..10 {
        let before = world.cars;
        tick(&mut world, 300);
        for (old, car) in before.into_iter().zip(world.cars).skip(1).take(7) {
            assert_ne!(old.unwrap().pos, car.unwrap().pos);
        }
    }
}

#[test]
fn clicking_a_light_gives_its_new_direction_a_full_turn() {
    let mut world = straight();
    let taxi = world.spawn(Vehicle::Taxi, cell(6, 5)).unwrap() as usize;
    world.edit(cell(5, 5), false);
    let light = cell(7, 5);
    let other = cell(12, 5);
    world.set_sign(light, Sign::Light);
    world.set_sign(other, Sign::Light);
    tick(&mut world, 130);
    assert!(world.tiles[light].light_vertical());
    let stopped = world.cars[taxi].unwrap().pos;
    assert_eq!(world.cars[taxi].unwrap().speed, 0);
    world.flip_light(light);
    assert!(world.tiles[other].light_vertical());
    assert!(!world.tiles[light].light_vertical());
    tick(&mut world, 1);
    assert!(world.cars[taxi].unwrap().pos.0 > stopped.0);
    tick(&mut world, 148);
    assert!(!world.tiles[light].light_vertical());
    tick(&mut world, 1);
    assert!(world.tiles[light].light_vertical());
}

#[test]
fn one_dispatch_clears_a_pileup_without_a_tow_truck_or_an_open_lane() {
    let mut world = straight();
    let first = world.spawn(Vehicle::Taxi, cell(8, 5)).unwrap() as usize;
    let second = world.spawn(Vehicle::Van, cell(9, 5)).unwrap() as usize;
    let waiting = world.spawn(Vehicle::Fire, cell(6, 5)).unwrap() as usize;
    world.cars[first].as_mut().unwrap().wreck = true;
    world.cars[second].as_mut().unwrap().wreck = true;
    world.cars[waiting].as_mut().unwrap().paused = true;
    assert!(world.dispatch());
    assert!(!world.dispatch());
    assert_eq!(world.rescue_job(), Some(Job::Dispatch));
    let truck = world
        .cars
        .iter()
        .position(|car| car.is_some_and(|car| car.job.rescue()))
        .unwrap();
    assert_eq!(world.cars[truck].unwrap().kind, Vehicle::Tow);
    let start = world.cars[truck].unwrap().pos;
    for _ in 0..240 {
        if world.rescue_job() == Some(Job::Winch) {
            break;
        }
        tick(&mut world, 1);
    }
    assert_eq!(world.rescue_job(), Some(Job::Winch));
    assert_ne!(world.cars[truck].unwrap().pos, start);
    assert!(world.cars[first].is_some());
    let wreck = world.cars[first].unwrap().pos;
    tick(&mut world, 15);
    assert_ne!(world.cars[first].unwrap().pos, wreck);
    let mut restored = snapshot::decode(&snapshot::encode(&world)).unwrap();
    let mut legacy = snapshot::decode(&legacy_snapshot(&world, 2)).unwrap();
    assert_eq!(legacy.rescue_job(), Some(Job::Winch));
    tick(&mut legacy, 420);
    assert!(legacy.cars[first].is_none());
    tick(&mut world, 420);
    tick(&mut restored, 420);
    assert_eq!(restored, world);
    assert!(world.cars[first].is_none());
    assert!(world.cars[second].is_none());
    assert!(world.cars[waiting].is_some());
    assert_eq!(world.rescue_job(), None);
}

#[test]
fn automatic_tow_still_clears_a_wreck_when_live_edits_cut_off_the_route() {
    let mut world = straight();
    let wreck = world.spawn(Vehicle::Van, cell(9, 5)).unwrap() as usize;
    world.cars[wreck].as_mut().unwrap().wreck = true;
    assert!(world.dispatch());
    assert!(world.edit(cell(8, 5), false));
    assert!(world.edit(cell(10, 5), false));
    tick(&mut world, 420);
    assert!(world.cars[wreck].is_none());
    assert_eq!(world.rescue_job(), None);
}

#[test]
fn snapshots_keep_independent_light_phases_and_load_original_saves() {
    let mut world = straight();
    let first = cell(7, 5);
    let second = cell(12, 5);
    world.set_sign(first, Sign::Light);
    world.set_sign(second, Sign::Light);
    tick(&mut world, 98);
    world.flip_light(first);
    tick(&mut world, 19);
    let bytes = snapshot::encode(&world);
    assert_eq!(snapshot::decode(&bytes).unwrap(), world);
    assert_ne!(
        world.tiles[first].light_phase,
        world.tiles[second].light_phase
    );

    let mut old = legacy_snapshot(&world, 1);
    old[16..20].copy_from_slice(&157u32.to_le_bytes());
    let loaded = snapshot::decode(&old).unwrap();
    assert_eq!(loaded.tiles[first].light_phase, 157);
    assert_eq!(loaded.tiles[second].light_phase, 157);
}

#[test]
fn a_queue_turns_back_after_waiting_behind_a_parked_car() {
    let mut world = straight();
    let parked = world.spawn(Vehicle::Van, cell(9, 5)).unwrap() as usize;
    world.cars[parked].as_mut().unwrap().paused = true;
    let taxi = world.spawn(Vehicle::Taxi, cell(7, 5)).unwrap() as usize;
    let player_start = world.cars[0];
    let van_start = world.cars[parked];
    tick(&mut world, 75);
    let stopped = world.cars[taxi].unwrap();
    assert_eq!(stopped.speed, 0);
    assert!(stopped.stalled > 0);
    let mut copy = snapshot::decode(&snapshot::encode(&world)).unwrap();
    tick(&mut world, 120);
    tick(&mut copy, 120);
    assert_eq!(world, copy);
    assert!(world.cars[taxi].unwrap().pos.0 < stopped.pos.0 - TILE);
    assert_eq!(world.cars[parked], van_start);
    assert_eq!(world.cars[0], player_start);
}

#[test]
fn crowded_town_keeps_moving_for_several_minutes() {
    let mut world = World::new(Scene::Town, 2026);
    for i in 0..CELLS {
        if world.cars.iter().flatten().count() >= 26 {
            break;
        }
        world.spawn(Vehicle::Car, i * 37 % CELLS);
    }
    assert_eq!(world.cars.iter().flatten().count(), 26);
    // Check each driver for progress, not just the first car to break free.
    let mut idle = [0; FLEET];
    for _ in 0..5400 {
        let previous = world.cars;
        tick(&mut world, 1);
        for (id, entry) in world.cars.iter().enumerate() {
            let Some(car) = entry else { continue };
            if id == world.driver as usize {
                continue;
            }
            let before = previous[id].unwrap().pos;
            assert!(world.road_at(car.pos, 0));
            assert!(!car.wreck);
            if before == car.pos {
                idle[id] += 1;
                assert!(idle[id] < 600, "traffic jam at {:?}", car.pos);
            } else {
                idle[id] = 0;
                assert!((before.0 - car.pos.0).abs() <= 14);
                assert!((before.1 - car.pos.1).abs() <= 14);
            }
        }
    }
}

#[test]
fn a_dead_end_keeps_its_only_exit_when_it_is_temporarily_blocked() {
    let mut world = straight();
    let parked = world.spawn(Vehicle::Van, cell(16, 5)).unwrap() as usize;
    let van = world.cars[parked].as_mut().unwrap();
    van.paused = true;
    van.pos.0 += 80;
    let taxi = world.spawn(Vehicle::Taxi, cell(17, 5)).unwrap() as usize;
    tick(&mut world, 60);
    let stopped = world.cars[taxi].unwrap().pos;
    assert_eq!(stopped.tile(), Some(cell(17, 5)));
    tick(&mut world, 300);
    assert_eq!(world.cars[taxi].unwrap().pos, stopped);
    world.remove(parked);
    tick(&mut world, 60);
    assert!(world.cars[taxi].unwrap().pos.0 < stopped.0 - TILE);
}

#[test]
fn roadblock_closes_a_live_route_and_reopens_without_erasing_the_road() {
    let mut world = straight();
    let block = cell(8, 5);
    let taxi = world.spawn(Vehicle::Taxi, block - 1).unwrap() as usize;
    tick(&mut world, 4);
    assert_eq!(world.cars[taxi].unwrap().next as usize, block);
    assert!(!world.set_sign(block - 1, Sign::Block));
    assert!(!world.set_sign(cell(8, 4), Sign::Block));
    assert!(world.set_sign(block, Sign::Block));
    assert!(world.tiles[block].road);
    assert!(!world.road_at(center(block), 0));
    assert!(world.spawn(Vehicle::Van, block).is_none());
    assert_eq!(world.cars[taxi].unwrap().next, NO_TILE);
    for _ in 0..250 {
        tick(&mut world, 1);
        assert!(world.cars[taxi].unwrap().pos.tile().unwrap() < block);
    }
    world.remove(taxi);
    let forward = Keys {
        up: true,
        ..Keys::default()
    };
    for _ in 0..100 {
        world.step(forward);
    }
    assert_eq!(world.cars[0].unwrap().pos.tile(), Some(block - 1));
    assert!(world.set_sign(block, Sign::None));
    for _ in 0..36 {
        world.step(forward);
    }
    assert!(world.cars[0].unwrap().pos.tile().unwrap() > block);
}

#[test]
fn boats_and_roadblocks_share_a_bridge_and_survive_a_save() {
    let mut world = straight();
    let bridge = cell(7, 5);
    for row in 4..=6 {
        assert!(world.paint(cell(7, row), Terrain::Water));
    }
    assert!(world.set_sign(bridge, Sign::Block));
    assert!(world.spawn(Vehicle::Boat, bridge).is_none());
    assert!(world.spawn(Vehicle::Boat, cell(4, 5)).is_none());
    let boat = world.spawn(Vehicle::Boat, bridge - COLS).unwrap() as usize;
    tick(&mut world, 22);
    world.drive(boat);
    assert_eq!(world.driver as usize, boat);
    let forward = Keys {
        up: true,
        ..Keys::default()
    };
    for _ in 0..15 {
        world.step(forward);
    }
    assert_eq!(world.cars[boat].unwrap().pos.tile(), Some(bridge));
    assert!(!world.paint(bridge, Terrain::Park));
    let bytes = snapshot::encode(&world);
    let mut copy = snapshot::decode(&bytes).unwrap();
    assert_eq!(world, copy);
    for _ in 0..45 {
        world.step(forward);
        copy.step(forward);
    }
    assert_eq!(world, copy);
    assert_eq!(world.cars[boat].unwrap().pos.tile(), Some(bridge + COLS));
    assert_eq!(world.cars[boat].unwrap().speed, 0);
    let mut old = legacy_snapshot(&world, 4);
    assert!(snapshot::decode(&old).is_none());
    old[22] = 0;
    let restored = snapshot::decode(&old).unwrap();
    assert_eq!(restored.cars[boat], world.cars[boat]);
    world.remove(boat);
    assert_eq!(world.driver, 0);
}

#[test]
fn version_three_worlds_load_with_empty_jam_timers() {
    let world = World::new(Scene::Town, 43);
    assert_eq!(
        snapshot::decode(&legacy_snapshot(&world, 3)).unwrap(),
        world
    );
}

#[test]
fn the_full_table_has_room_for_rescue_and_survives_a_save() {
    let mut world = World::new(Scene::Blank, 1);
    for tile in 0..CELLS {
        world.edit(tile, true);
    }
    for tile in 1..98 {
        assert!(world.spawn(Vehicle::Rally, tile).is_some());
    }
    assert_eq!(world.cars.iter().flatten().count(), 98);
    assert!(world.spawn(Vehicle::Corvette, 98).is_none());
    world.cars[97].as_mut().unwrap().wreck = true;
    assert!(world.dispatch());
    assert_eq!(world.cars[98].unwrap().kind, Vehicle::Tow);
    assert_eq!(world.cars.iter().flatten().count(), 99);
    assert_eq!(snapshot::decode(&snapshot::encode(&world)).unwrap(), world);
}

#[test]
fn a_slightly_angled_car_keeps_moving_along_the_shoulder() {
    let mut world = straight();
    let car = world.cars[0].as_mut().unwrap();
    car.pos = center(cell(4, 5)).add(Point(0, -98));
    car.heading = 7;
    let forward = Keys {
        up: true,
        ..Keys::default()
    };
    for _ in 0..70 {
        world.step(forward);
    }
    let car = world.cars[0].unwrap();
    assert!(car.pos.tile().unwrap() >= cell(9, 5));
    assert!(world.road_at(car.pos, 19));
    assert_eq!(car.heading, 7);
}

#[test]
fn sports_cars_have_distinct_top_speeds() {
    let speed = |kind| {
        let mut world = straight();
        let id = world.spawn(kind, cell(3, 5)).unwrap() as usize;
        world.drive(id);
        for _ in 0..35 {
            world.step(Keys {
                up: true,
                ..Keys::default()
            });
        }
        let car = world.cars[id].unwrap();
        assert_eq!(snapshot::decode(&snapshot::encode(&world)).unwrap(), world);
        car.speed
    };
    assert!(speed(Vehicle::Corvette) > speed(Vehicle::Rally));
    assert!(speed(Vehicle::Rally) > speed(Vehicle::Car));
}
