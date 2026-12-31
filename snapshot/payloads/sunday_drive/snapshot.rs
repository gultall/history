//! Versioned, endian-independent snapshot of the simulation.
use super::world::*;

const VERSION_ONE: &[u8; 8] = b"SUNDAY\0\x01";
const VERSION_TWO: &[u8; 8] = b"SUNDAY\0\x02";
const VERSION_THREE: &[u8; 8] = b"SUNDAY\0\x03";
const VERSION_FOUR: &[u8; 8] = b"SUNDAY\0\x04";
const MAGIC: &[u8; 8] = b"SUNDAY\0\x05";
const HEADER: usize = 23;
const RECORD: usize = 19;
const LEGACY_FLEET: usize = 64;
const LEGACY_PHASES: usize = HEADER + CELLS + LEGACY_FLEET * RECORD;
const LEGACY_STALLS: usize = LEGACY_PHASES + CELLS * 2;
const LEGACY_SIZE: usize = LEGACY_STALLS + LEGACY_FLEET;
const PHASES: usize = HEADER + CELLS + FLEET * RECORD;
const STALLS: usize = PHASES + CELLS * 2;
pub const SIZE: usize = STALLS + FLEET;

pub fn encode(world: &World) -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..16].copy_from_slice(&world.rng.to_le_bytes());
    bytes[16..20].copy_from_slice(&world.tick.to_le_bytes());
    bytes[20..22].copy_from_slice(&world.home.to_le_bytes());
    bytes[22] = world.driver;
    for (dst, tile) in bytes[HEADER..HEADER + CELLS].iter_mut().zip(world.tiles) {
        *dst = tile.terrain as u8 | (u8::from(tile.road) << 2) | ((tile.sign as u8) << 3);
    }
    for (dst, car) in bytes[HEADER + CELLS..PHASES]
        .as_chunks_mut::<RECORD>()
        .0
        .iter_mut()
        .zip(world.cars)
    {
        let Some(car) = car else {
            dst[0] = NONE;
            continue;
        };
        dst[0] = car.kind as u8;
        dst[1..3].copy_from_slice(&(car.pos.0 as i16).to_le_bytes());
        dst[3..5].copy_from_slice(&(car.pos.1 as i16).to_le_bytes());
        dst[5] = car.heading;
        dst[6] = car.speed as u8;
        dst[7] = u8::from(car.paused) | (u8::from(car.wreck) << 1);
        dst[8..10].copy_from_slice(&car.from.to_le_bytes());
        dst[10..12].copy_from_slice(&car.next.to_le_bytes());
        dst[12..14].copy_from_slice(&car.gate.to_le_bytes());
        dst[14] = car.wait;
        dst[15] = car.job as u8;
        dst[16] = car.target;
        dst[17..19].copy_from_slice(&car.depot.to_le_bytes());
    }
    for (dst, tile) in bytes[PHASES..STALLS]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(world.tiles)
    {
        *dst = tile.light_phase.to_le_bytes();
    }
    for (dst, car) in bytes[STALLS..].iter_mut().zip(&world.cars) {
        *dst = car.map_or(0, |car| car.stalled);
    }
    bytes
}

pub fn decode(bytes: &[u8]) -> Option<World> {
    let version = match (bytes.get(..8)?, bytes.len()) {
        (header, LEGACY_PHASES) if header == VERSION_ONE => 1,
        (header, LEGACY_STALLS) if header == VERSION_TWO => 2,
        (header, LEGACY_STALLS) if header == VERSION_THREE => 3,
        (header, LEGACY_SIZE) if header == VERSION_FOUR => 4,
        (header, SIZE) if header == MAGIC => 5,
        _ => return None,
    };
    let (phases, stalls) = if version < 5 {
        (LEGACY_PHASES, LEGACY_STALLS)
    } else {
        (PHASES, STALLS)
    };
    let get_u16 = |bytes: &[u8], at| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
    let get_i16 =
        |bytes: &[u8], at| i32::from(i16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()));
    let valid_tile = |n: u16| n == NO_TILE || (n as usize) < CELLS;
    let mut world = World::new(Scene::Blank, 1);
    world.rng = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    world.tick = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    world.home = get_u16(bytes, 20);
    world.driver = bytes[22];
    if world.rng == 0 || world.home as usize >= CELLS {
        return None;
    }
    for (index, (tile, &value)) in world
        .tiles
        .iter_mut()
        .zip(&bytes[HEADER..HEADER + CELLS])
        .enumerate()
    {
        tile.terrain = Terrain::ALL[(value & 3) as usize];
        tile.road = value & 4 != 0;
        tile.sign = *Sign::ALL.get((value >> 3) as usize)?;
        if !tile.road && tile.sign != Sign::None || version < 4 && tile.sign == Sign::Block {
            return None;
        }
        tile.light_phase = if version == 1 {
            if tile.sign == Sign::Light {
                (world.tick % u32::from(LIGHT_CYCLE)) as u16
            } else {
                0
            }
        } else {
            get_u16(bytes, phases + index * 2)
        };
        if tile.light_phase >= LIGHT_CYCLE || (tile.sign != Sign::Light && tile.light_phase != 0) {
            return None;
        }
    }
    for (id, (slot, data)) in world
        .cars
        .iter_mut()
        .zip(bytes[HEADER + CELLS..phases].as_chunks::<RECORD>().0)
        .enumerate()
    {
        if data[0] == NONE {
            continue;
        }
        if version < 5 && data[0] > Vehicle::Boat as u8 {
            return None;
        }
        let job = *Job::ALL.get(data[15] as usize)?;
        if version < 3 && job == Job::Depart {
            return None;
        }
        let car = Car {
            kind: *Vehicle::ALL.get(data[0] as usize)?,
            pos: Point(get_i16(data, 1), get_i16(data, 3)),
            heading: data[5],
            speed: data[6] as i8,
            paused: data[7] & 1 != 0,
            wreck: data[7] & 2 != 0,
            from: get_u16(data, 8),
            next: get_u16(data, 10),
            gate: get_u16(data, 12),
            wait: if version < 3 && job.rescue() {
                0
            } else {
                data[14]
            },
            stalled: if version >= 4 { bytes[stalls + id] } else { 0 },
            job,
            target: data[16],
            depot: get_u16(data, 17),
        };
        let tile = world.tiles[car.pos.tile()?];
        if car.kind == Vehicle::Boat {
            if version < 4
                || tile.terrain != Terrain::Water
                || car.wreck
                || job != Job::Free
                || version < 5 && world.driver as usize == id
            {
                return None;
            }
        } else if !tile.open_road() {
            return None;
        }
        if car.heading >= 32
            || !(-11..=if version < 5 { 27 } else { 30 }).contains(&car.speed)
            || data[7] > 3
            || (car.job == Job::Winch && car.wait >= WINCH_TICKS)
            || ![car.from, car.next, car.gate, car.depot]
                .into_iter()
                .all(valid_tile)
            || car.next != NO_TILE
                && (car.from == NO_TILE
                    || !(0..4).any(|d| neighbor(car.from as usize, d) == Some(car.next as usize)))
        {
            return None;
        }
        *slot = Some(car);
    }
    if world.driver != NONE && world.cars.get(world.driver as usize)?.is_none() {
        return None;
    }
    let mut targets = [false; FLEET];
    for (id, car) in world
        .cars
        .iter()
        .enumerate()
        .filter_map(|(i, car)| Some((i, (*car)?)))
    {
        if car.job.rescue()
            && (car.kind != Vehicle::Tow
                || car.wreck
                || car.depot == NO_TILE
                || world.driver as usize == id)
        {
            return None;
        }
        if matches!(car.job, Job::Free | Job::Depart) {
            if car.target != NONE {
                return None;
            }
            continue;
        }
        let target = car.target as usize;
        let wreck = (*world.cars.get(target)?)?;
        if car.kind != Vehicle::Tow
            || car.wreck
            || !wreck.wreck
            || target == id
            || core::mem::replace(&mut targets[target], true)
            || (car.job != Job::Manual && car.depot == NO_TILE)
            || (car.job == Job::Manual && world.driver as usize != id)
        {
            return None;
        }
    }
    Some(world)
}
