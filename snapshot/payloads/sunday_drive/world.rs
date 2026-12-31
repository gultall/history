//! Fixed-step toy traffic on a grid. Positions are in 1/256 tile units.
#[path = "world/boats.rs"]
mod boats;
#[path = "world/nearby.rs"]
mod nearby;
use nearby::Nearby;

pub const COLS: usize = 22;
pub const ROWS: usize = 14;
pub const CELLS: usize = COLS * ROWS;
pub const TILE: i32 = 256;
pub const ROAD_HALF: i32 = 121;
pub const LIGHT_INTERVAL: u16 = 150;
pub const LIGHT_CYCLE: u16 = LIGHT_INTERVAL * 2;
const RESCUE_REACH: i32 = 155;
pub const WINCH_TICKS: u8 = 38;
pub const FLEET: usize = 99;
pub const NONE: u8 = u8::MAX;
pub const NO_TILE: u16 = u16::MAX;
const LANE: i32 = 58;
const BUMPER_OFFSET: i32 = 34;
const COLLISION_DIAMETER: i32 = 54;
const COLLISION_REACH: i32 = 2 * BUMPER_OFFSET + COLLISION_DIAMETER;
const STEP: [Point; 4] = [Point(0, -1), Point(1, 0), Point(0, 1), Point(-1, 0)];

pub const HEADINGS: [Point; 32] = [
    Point(0, -256),
    Point(50, -251),
    Point(98, -237),
    Point(142, -213),
    Point(181, -181),
    Point(213, -142),
    Point(237, -98),
    Point(251, -50),
    Point(256, 0),
    Point(251, 50),
    Point(237, 98),
    Point(213, 142),
    Point(181, 181),
    Point(142, 213),
    Point(98, 237),
    Point(50, 251),
    Point(0, 256),
    Point(-50, 251),
    Point(-98, 237),
    Point(-142, 213),
    Point(-181, 181),
    Point(-213, 142),
    Point(-237, 98),
    Point(-251, 50),
    Point(-256, 0),
    Point(-251, -50),
    Point(-237, -98),
    Point(-213, -142),
    Point(-181, -181),
    Point(-142, -213),
    Point(-98, -237),
    Point(-50, -251),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point(pub i32, pub i32);

impl Point {
    pub fn tile(self) -> Option<usize> {
        let (x, y) = (self.0.div_euclid(TILE), self.1.div_euclid(TILE));
        (x >= 0 && y >= 0 && x < COLS as i32 && y < ROWS as i32)
            .then(|| y as usize * COLS + x as usize)
    }

    pub fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1)
    }

    pub fn sub(self, b: Self) -> Self {
        Self(self.0 - b.0, self.1 - b.1)
    }

    pub fn scale(self, units: i32) -> Self {
        Self(self.0 * units / TILE, self.1 * units / TILE)
    }

    fn dot(self, b: Self) -> i32 {
        self.0 * b.0 + self.1 * b.1
    }

    fn dist(self, b: Self) -> i32 {
        let diff = self.sub(b);
        diff.0.abs().max(diff.1.abs())
    }

    fn heading(self) -> u8 {
        HEADINGS
            .iter()
            .enumerate()
            .max_by_key(|(_, direction)| self.dot(**direction))
            .map_or(0, |(i, _)| i as u8)
    }
}

pub fn center(tile: usize) -> Point {
    Point(
        (tile % COLS) as i32 * TILE + TILE / 2,
        (tile / COLS) as i32 * TILE + TILE / 2,
    )
}

pub fn neighbor(tile: usize, direction: usize) -> Option<usize> {
    let Point(dx, dy) = STEP[direction];
    center(tile).add(Point(dx * TILE, dy * TILE)).tile()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Terrain {
    #[default]
    Grass,
    Water,
    Park,
    Trees,
}

impl Terrain {
    pub const ALL: [Self; 4] = [Self::Grass, Self::Water, Self::Park, Self::Trees];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Sign {
    #[default]
    None,
    Stop,
    Light,
    Block,
}

impl Sign {
    pub const ALL: [Self; 4] = [Self::None, Self::Stop, Self::Light, Self::Block];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tile {
    pub terrain: Terrain,
    pub road: bool,
    pub sign: Sign,
    pub light_phase: u16,
}

impl Tile {
    pub fn open_road(self) -> bool {
        self.road && self.sign != Sign::Block
    }

    pub fn light_vertical(self) -> bool {
        self.light_phase < LIGHT_INTERVAL
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Vehicle {
    #[default]
    Car,
    Taxi,
    Police,
    Ambulance,
    Fire,
    Tow,
    Van,
    Kart,
    Boat,
    Rally,
    Corvette,
}

impl Vehicle {
    pub const ALL: [Self; 11] = [
        Self::Car,
        Self::Taxi,
        Self::Police,
        Self::Ambulance,
        Self::Fire,
        Self::Tow,
        Self::Van,
        Self::Kart,
        Self::Boat,
        Self::Rally,
        Self::Corvette,
    ];
    fn driving_speed(self) -> i8 {
        match self {
            Self::Boat => 15,
            Self::Fire | Self::Tow => 23,
            Self::Van => 24,
            Self::Taxi | Self::Ambulance => 26,
            Self::Police | Self::Kart | Self::Rally => 28,
            Self::Corvette => 30,
            Self::Car => 27,
        }
    }

    fn speed(self) -> i8 {
        match self {
            Self::Fire | Self::Tow | Self::Van => 9,
            Self::Police | Self::Kart | Self::Rally => 14,
            Self::Corvette => 15,
            _ => 11,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Job {
    #[default]
    Free,
    Dispatch,
    Winch,
    Manual,
    Depart,
}

impl Job {
    pub const ALL: [Self; 5] = [
        Self::Free,
        Self::Dispatch,
        Self::Winch,
        Self::Manual,
        Self::Depart,
    ];

    pub fn rescue(self) -> bool {
        matches!(self, Self::Dispatch | Self::Winch | Self::Depart)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Car {
    pub kind: Vehicle,
    pub pos: Point,
    pub heading: u8,
    pub speed: i8,
    pub paused: bool,
    pub wreck: bool,
    pub from: u16,
    pub next: u16,
    pub gate: u16,
    pub wait: u8,
    pub stalled: u8,
    pub job: Job,
    pub target: u8,
    pub depot: u16,
}

impl Car {
    fn new(kind: Vehicle, pos: Point, heading: u8) -> Self {
        Self {
            kind,
            pos,
            heading,
            speed: 0,
            paused: false,
            wreck: false,
            from: NO_TILE,
            next: NO_TILE,
            gate: NO_TILE,
            wait: 0,
            stalled: 0,
            job: Job::Free,
            target: NONE,
            depot: NO_TILE,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Town,
    Countryside,
    Downtown,
    Blank,
    Random,
    GridSystem,
    Netherlands,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct World {
    pub tiles: [Tile; CELLS],
    pub cars: [Option<Car>; FLEET],
    pub driver: u8,
    pub home: u16,
    pub tick: u32,
    pub rng: u64,
}

impl World {
    pub fn new(scene: Scene, seed: u64) -> Self {
        let mut world = Self {
            tiles: [Tile::default(); CELLS],
            cars: [None; FLEET],
            driver: NONE,
            home: (9 * COLS + 4) as u16,
            tick: 0,
            rng: seed.max(1),
        };
        if scene == Scene::Blank {
            return world;
        }

        let (left, right, top, bottom) = match scene {
            Scene::Town => (4, 17, 3, 10),
            Scene::Countryside => (3, 18, 2, 11),
            Scene::Downtown => (2, 19, 2, 11),
            Scene::Random => (
                2 + world.random(4),
                16 + world.random(4),
                2 + world.random(3),
                9 + world.random(3),
            ),
            Scene::GridSystem | Scene::Netherlands => {
                world.grid(scene);
                return world;
            }
            Scene::Blank => unreachable!(),
        };
        let middle = (left + right) / 2;
        let middle_y = (top + bottom) / 2;
        for y in 0..ROWS {
            let bend = if scene == Scene::Random {
                (y / 3 + seed as usize % 3) % 3
            } else {
                (y / 4) % 2
            };
            let river = middle + 2 + bend;
            for x in 0..COLS {
                let tile = &mut world.tiles[y * COLS + x];
                if x == river
                    || (scene == Scene::Countryside && x == river + 1)
                    || (scene == Scene::Random && y > bottom && x == middle + 3)
                {
                    tile.terrain = Terrain::Water;
                } else if x < left && y < top + 2 && x > 0 && y > 0 {
                    tile.terrain = Terrain::Park;
                }
            }
        }
        // Keep the river connected through its bends.
        for y in 1..ROWS {
            let first = (0..COLS).find(|&x| world.tiles[y * COLS + x].terrain == Terrain::Water);
            let previous =
                (0..COLS).find(|&x| world.tiles[(y - 1) * COLS + x].terrain == Terrain::Water);
            if let (Some(a), Some(b)) = (first, previous) {
                for x in a.min(b)..=a.max(b) {
                    world.tiles[y * COLS + x].terrain = Terrain::Water;
                }
            }
        }
        for y in 2..top + 3 {
            for x in right + 1..COLS - 1 {
                if (x - right) + y > 4 {
                    world.tiles[y * COLS + x].terrain = Terrain::Water;
                }
            }
        }
        for tile in 0..CELLS {
            if world.tiles[tile].terrain == Terrain::Grass && world.random(100) < 14 {
                world.tiles[tile].terrain = Terrain::Trees;
            }
        }
        for y in [top, bottom, middle_y] {
            world.street(left, y, right, y);
        }
        for x in [left, right, middle] {
            world.street(x, top, x, bottom);
        }
        if scene == Scene::Downtown || scene == Scene::Random && world.random(2) == 0 {
            world.street(left, top + 2, right, top + 2);
            world.street(left + 3, top, left + 3, bottom);
        }
        let spur = (bottom + 2).min(ROWS - 1);
        world.street(left, bottom, left, spur);
        world.home = (spur * COLS + left) as u16;
        world.tiles[usize::from(world.home)].terrain = Terrain::Grass;
        world.tiles[middle_y * COLS + middle].sign = Sign::Light;
        world.tiles[bottom * COLS + left].sign = Sign::Stop;
        world.driver = world.spawn(Vehicle::Car, world.home as usize).unwrap();
        for (kind, x, y) in [
            (Vehicle::Taxi, left + 2, top),
            (Vehicle::Police, right, top + 2),
            (Vehicle::Van, left + 4, bottom),
            (Vehicle::Tow, right - 2, middle_y),
            (Vehicle::Fire, middle, top + 1),
            (Vehicle::Ambulance, right - 2, bottom),
            (Vehicle::Kart, left, middle_y),
        ] {
            world.spawn(kind, y * COLS + x);
        }
        world
    }

    fn grid(&mut self, scene: Scene) {
        // Long east-west blocks between avenues, with shorter north-south sides.
        for y in [2, 5, 8, 11] {
            self.street(2, y, 20, y);
        }
        for x in [2, 8, 14, 20] {
            self.street(x, 2, x, 11);
            for y in [5, 8] {
                self.tiles[y * COLS + x].sign = Sign::Light;
            }
        }
        if scene == Scene::Netherlands {
            // Keep water continuous even under intersections and the starting car.
            for tile in &mut self.tiles {
                tile.terrain = Terrain::Water;
            }
        } else {
            for y in [6, 7] {
                for x in 9..=13 {
                    self.tiles[y * COLS + x].terrain = Terrain::Park;
                }
            }
        }

        self.home = (11 * COLS + 4) as u16;
        self.driver = self.spawn(Vehicle::Car, self.home as usize).unwrap();
        for (kind, x, y) in [
            (Vehicle::Taxi, 5, 2),
            (Vehicle::Police, 20, 4),
            (Vehicle::Van, 11, 11),
            (Vehicle::Tow, 17, 5),
            (Vehicle::Fire, 8, 3),
            (Vehicle::Ambulance, 14, 10),
            (Vehicle::Kart, 5, 8),
        ] {
            self.spawn(kind, y * COLS + x);
        }
        if scene == Scene::Netherlands {
            for (x, y) in [(5, 3), (11, 6), (17, 9)] {
                self.spawn(Vehicle::Boat, y * COLS + x);
            }
        }
    }

    fn street(&mut self, x1: usize, y1: usize, x2: usize, y2: usize) {
        for y in y1..=y2 {
            for x in x1..=x2 {
                self.tiles[y * COLS + x].road = true;
            }
        }
    }

    fn random(&mut self, bound: usize) -> usize {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % bound as u64) as usize
    }

    // A closure preserves the pavement up to the tile boundary, so a car
    // already at that edge can always back away from a new barricade.
    pub fn pavement(&self, tile: usize) -> [bool; 4] {
        core::array::from_fn(|d| neighbor(tile, d).is_some_and(|n| self.tiles[n].road))
    }

    fn links(&self, tile: usize) -> [Option<usize>; 4] {
        core::array::from_fn(|d| neighbor(tile, d).filter(|&n| self.tiles[n].open_road()))
    }

    pub fn road_at(&self, pos: Point, margin: i32) -> bool {
        let Some(tile) = pos.tile() else { return false };
        if !self.tiles[tile].open_road() {
            return false;
        }
        let local = pos.sub(center(tile));
        let wide = ROAD_HALF - margin;
        let (x, y) = (local.0, local.1);
        let repeated = if y < 0 { 0 } else { 2 };
        let across = if x < 0 { 3 } else { 1 };
        let links = self.pavement(tile);
        (x.abs() <= wide && (y.abs() <= wide || links[repeated]))
            || (y.abs() <= wide && links[across])
    }

    fn occupied(&self, tile: usize, water: bool) -> bool {
        self.cars
            .iter()
            .flatten()
            .any(|car| (car.kind == Vehicle::Boat) == water && car.pos.tile() == Some(tile))
    }

    pub fn paint(&mut self, tile: usize, terrain: Terrain) -> bool {
        if terrain != Terrain::Water && self.occupied(tile, true) {
            return false;
        }
        self.tiles[tile].terrain = terrain;
        true
    }

    fn redirect(&mut self, tile: usize) {
        for car in self.cars.iter_mut().flatten() {
            if car.kind != Vehicle::Boat
                && (car.next as usize == tile
                    || car.from as usize == tile
                    || car.gate as usize == tile)
            {
                car.next = NO_TILE;
                car.from = NO_TILE;
                car.gate = NO_TILE;
                car.stalled = 0;
            }
        }
    }

    pub fn edit(&mut self, tile: usize, road: bool) -> bool {
        if !road && self.occupied(tile, false) {
            return false;
        }
        if self.tiles[tile].road == road {
            return true;
        }
        self.tiles[tile].road = road;
        if !road {
            self.tiles[tile].sign = Sign::None;
            self.tiles[tile].light_phase = 0;
            self.redirect(tile);
        }
        if road && self.driver == NONE {
            self.home = tile as u16;
            self.driver = self.spawn(Vehicle::Car, tile).unwrap_or(NONE);
        }
        true
    }

    pub fn set_sign(&mut self, tile: usize, sign: Sign) -> bool {
        if !self.tiles[tile].road || (sign == Sign::Block && self.occupied(tile, false)) {
            return false;
        }
        if sign == Sign::Block {
            self.redirect(tile);
        }
        let tile = &mut self.tiles[tile];
        if tile.sign != sign {
            tile.sign = sign;
            tile.light_phase = 0;
        }
        true
    }

    pub fn flip_light(&mut self, tile: usize) {
        let light = &mut self.tiles[tile];
        debug_assert_eq!(light.sign, Sign::Light);
        light.light_phase = if light.light_vertical() {
            LIGHT_INTERVAL
        } else {
            0
        };
    }

    pub fn spawn(&mut self, kind: Vehicle, tile: usize) -> Option<u8> {
        let boat = kind == Vehicle::Boat;
        let ground = self.tiles[tile];
        if boat {
            if ground.road
                || ground.terrain != Terrain::Water
                || self
                    .cars
                    .iter()
                    .flatten()
                    .any(|car| car.boat_occupies(tile))
            {
                return None;
            }
        } else if !ground.open_road() {
            return None;
        }
        let pos = center(tile);
        if self
            .cars
            .iter()
            .flatten()
            .any(|car| (car.kind == Vehicle::Boat) == boat && car.pos.dist(pos) < 94)
        {
            return None;
        }
        // Keep a space for the automatic rescue truck even on a full table.
        let slot = self.cars[..FLEET - 1].iter().position(Option::is_none)?;
        let direction = if boat {
            (0..4)
                .find(|&d| {
                    neighbor(tile, d).is_some_and(|n| self.tiles[n].terrain == Terrain::Water)
                })
                .unwrap_or(0)
        } else {
            self.links(tile)
                .iter()
                .position(Option::is_some)
                .unwrap_or(0)
        };
        self.cars[slot] = Some(Car::new(kind, pos, (direction * 8) as u8));
        Some(slot as u8)
    }

    fn linked(&self, id: usize) -> bool {
        self.cars
            .iter()
            .flatten()
            .any(|car| car.job == Job::Manual && usize::from(car.target) == id)
    }

    pub fn drive(&mut self, id: usize) {
        if self.driver as usize == id || self.cars[id].is_none_or(|car| car.job.rescue()) {
            return;
        }
        if let Some(old) = self
            .cars
            .get_mut(self.driver as usize)
            .and_then(Option::as_mut)
        {
            old.next = NO_TILE;
            old.speed = 0;
            if old.job == Job::Manual {
                old.job = Job::Free;
                old.target = NONE;
            }
        }
        if let Some(car) = &mut self.cars[id] {
            self.driver = id as u8;
            car.paused = false;
            if car.kind == Vehicle::Boat {
                car.next = NO_TILE;
            }
            car.stalled = 0;
            car.speed = 0;
        }
    }

    fn release_target(&mut self, id: usize) {
        for car in self.cars.iter_mut().flatten() {
            if car.target as usize == id {
                car.job = if car.job.rescue() {
                    Job::Depart
                } else {
                    Job::Free
                };
                car.target = NONE;
                car.next = NO_TILE;
            }
        }
    }

    pub fn remove(&mut self, id: usize) {
        self.release_target(id);
        self.cars[id] = None;
        if self.driver as usize == id {
            self.driver = self
                .cars
                .iter()
                .position(|car| car.is_some_and(|car| !car.wreck && !car.job.rescue()))
                .or_else(|| {
                    self.cars
                        .iter()
                        .position(|car| car.is_some_and(|car| !car.job.rescue()))
                })
                .map_or(NONE, |i| i as u8);
            if self.driver == NONE && self.tiles[self.home as usize].road {
                self.driver = self.spawn(Vehicle::Car, self.home as usize).unwrap_or(NONE);
            }
            if self.driver != NONE {
                let selected = self.driver;
                self.driver = NONE;
                self.drive(selected as usize);
            }
        }
    }

    fn route(&self, from: usize, goal: usize) -> Option<(usize, usize)> {
        if from == goal {
            return Some((from, 0));
        }
        let mut queue = [(0u16, 0u16, 0u16); CELLS];
        let mut visited = [false; CELLS];
        visited[from] = true;
        let (mut read, mut write) = (0, 0);
        for next in self.links(from).into_iter().flatten() {
            queue[write] = (next as u16, next as u16, 1);
            visited[next] = true;
            write += 1;
        }
        while read < write {
            let (tile, first, distance) = queue[read];
            read += 1;
            if tile as usize == goal {
                return Some((first as usize, distance as usize));
            }
            for next in self.links(tile as usize).into_iter().flatten() {
                if !visited[next] {
                    queue[write] = (next as u16, first, distance + 1);
                    visited[next] = true;
                    write += 1;
                }
            }
        }
        None
    }

    pub fn rescue_job(&self) -> Option<Job> {
        self.cars
            .iter()
            .flatten()
            .filter_map(|car| car.job.rescue().then_some(car.job))
            .min_by_key(|job| *job as u8)
    }

    fn nearest_wreck(&self, point: Point, reach: i32) -> Option<usize> {
        self.cars
            .iter()
            .enumerate()
            .filter_map(|(id, car)| {
                let car = car.filter(|car| {
                    car.wreck
                        && !self
                            .cars
                            .iter()
                            .flatten()
                            .any(|truck| truck.target as usize == id)
                })?;
                let distance = car.pos.dist(point);
                (distance <= reach).then_some((distance, id))
            })
            .min()
            .map(|(_, id)| id)
    }

    fn rescue_start(&self, wreck: Point) -> Point {
        let goal = wreck.tile().unwrap();
        let start =
            self.tiles
                .iter()
                .enumerate()
                .filter_map(|(tile, ground)| {
                    let pos = center(tile);
                    // Pick a nearby road with room for the truck to drive in visibly.
                    if !ground.open_road()
                        || wreck.dist(pos) > TILE * 4
                        || self.cars.iter().flatten().any(|car| {
                            car.kind != Vehicle::Boat && car.pos.dist(pos) <= RESCUE_REACH
                        })
                    {
                        return None;
                    }
                    let (_, distance) = self.route(tile, goal)?;
                    (distance != 0).then_some((distance.abs_diff(3), tile))
                })
                .min();
        if let Some((_, tile)) = start {
            return center(tile);
        }
        // Small or heavily congested road networks may only have room at the scene.
        [Point(90, 0), Point(-90, 0), Point(0, 90), Point(0, -90)]
            .map(|offset| center(goal).add(offset))
            .into_iter()
            .max_by_key(|point| point.dist(wreck))
            .unwrap()
    }

    pub fn dispatch(&mut self) -> bool {
        if matches!(self.rescue_job(), Some(Job::Dispatch | Job::Winch)) {
            return false;
        }
        let origin = self
            .cars
            .get(self.driver as usize)
            .and_then(|car| *car)
            .map_or_else(|| center(self.home as usize), |car| car.pos);
        let Some(target) = self.nearest_wreck(origin, i32::MAX) else {
            return false;
        };
        let slot = self
            .cars
            .iter()
            .position(|car| car.is_some_and(|car| car.job == Job::Depart))
            .or_else(|| self.cars.iter().position(Option::is_none));
        let Some(slot) = slot else { return false };
        let wreck = self.cars[target].unwrap().pos;
        let pos = self.rescue_start(wreck);
        let mut truck = Car::new(Vehicle::Tow, pos, wreck.sub(pos).heading());
        truck.job = Job::Dispatch;
        truck.target = target as u8;
        truck.depot = pos.tile().unwrap() as u16;
        self.cars[slot] = Some(truck);
        true
    }

    fn rescue_destination(&self, pos: Point, goal: Point) -> Option<Point> {
        let here = pos.tile()?;
        let there = goal.tile()?;
        if here == there {
            Some(goal)
        } else {
            self.route(here, there).map(|(next, _)| center(next))
        }
    }

    fn rescue_step(&mut self, mut car: Car) -> Option<Car> {
        let dest = match car.job {
            Job::Depart => {
                let depot = car.depot as usize;
                let destination = center(depot);
                if !self.tiles[depot].open_road() || car.pos.dist(destination) < 18 {
                    return None;
                }
                self.rescue_destination(car.pos, destination)?
            }
            Job::Dispatch => {
                let wreck = self.cars[car.target as usize]?.pos;
                if car.pos.dist(wreck) <= RESCUE_REACH {
                    car.heading = car.pos.sub(wreck).heading();
                    car.job = Job::Winch;
                    car.wait = 0;
                    return Some(car);
                }
                match self.rescue_destination(car.pos, wreck) {
                    Some(dest) => dest,
                    // A road edit can split an incident from the original route.
                    None => {
                        car.pos = self.rescue_start(wreck);
                        car.depot = car.pos.tile()? as u16;
                        return Some(car);
                    }
                }
            }
            Job::Winch => {
                car.wait += 1;
                let target = car.target as usize;
                let wreck = self.cars[target]?.pos;
                if car.wait >= WINCH_TICKS {
                    self.remove(target);
                    if let Some(next) = self.nearest_wreck(wreck, TILE + RESCUE_REACH + 64) {
                        car.job = Job::Dispatch;
                        car.target = next as u8;
                    } else {
                        car.job = Job::Depart;
                        car.target = NONE;
                    }
                } else if car.wait > 8 {
                    let next = move_toward(wreck, car.pos, 7);
                    if self.road_at(next, 0) {
                        self.cars[target].as_mut()?.pos = next;
                    }
                }
                return Some(car);
            }
            _ => unreachable!(),
        };
        let current = car.pos.tile()?;
        let upcoming = dest.tile()?;
        if current != upcoming {
            let direction = center(upcoming).sub(center(current));
            if self.signal_holds(&mut car, upcoming, direction) {
                return Some(car);
            }
        }
        // The service truck follows the center of the road, between the
        // stopped traffic lanes, so a pileup never stops its own cleanup.
        let mut next = move_toward(car.pos, dest, 19);
        if !self.road_at(next, 5) {
            next = move_toward(car.pos, center(car.pos.tile()?), 19);
        }
        car.heading = next.sub(car.pos).heading();
        car.pos = next;
        Some(car)
    }

    pub fn hook(&mut self) -> bool {
        let id = self.driver as usize;
        let Some(Some(truck)) = self.cars.get(id).copied() else {
            return false;
        };
        if truck.kind != Vehicle::Tow || truck.wreck {
            return false;
        }
        if truck.job == Job::Manual {
            let truck = self.cars[id].as_mut().unwrap();
            truck.job = Job::Free;
            truck.target = NONE;
            return true;
        }
        let Some((_, target)) = self
            .cars
            .iter()
            .enumerate()
            .filter_map(|(i, car)| {
                let car = (*car)?;
                let distance = car.pos.dist(truck.pos);
                (car.wreck && distance <= 150 && !self.linked(i)).then_some((distance, i))
            })
            .min()
        else {
            return false;
        };
        self.release_target(target);
        let truck = self.cars[id].as_mut().unwrap();
        truck.job = Job::Manual;
        truck.target = target as u8;
        true
    }

    fn leads_to_driveway(&self, mut previous: usize, mut tile: usize) -> bool {
        let home = self.home as usize;
        if !self.tiles[home].road || self.links(home).into_iter().flatten().count() != 1 {
            return false;
        }
        for _ in 0..CELLS {
            if tile == home {
                return true;
            }
            let links = self.links(tile);
            let mut onward = links.into_iter().flatten().filter(|&next| next != previous);
            let Some(next) = onward.next() else {
                return false;
            };
            if onward.next().is_some() {
                return false;
            }
            (previous, tile) = (tile, next);
        }
        false
    }

    fn turn_choice(&mut self, tile: usize, car: Car) -> Option<usize> {
        let links = self.links(tile);
        let mut options = [0; 4];
        let mut count = 0;
        for n in links.into_iter().flatten() {
            if n != car.from as usize && !self.leads_to_driveway(tile, n) {
                options[count] = n;
                count += 1;
            }
        }
        if count == 0 {
            // On a single stretch of road, returning from a jam may leave
            // only the driveway ahead. Don't turn straight back into the jam.
            links
                .into_iter()
                .flatten()
                .find(|&n| n != car.from as usize)
                .or_else(|| links.into_iter().flatten().next())
        } else {
            Some(options[self.random(count)])
        }
    }

    fn waypoint(&self, from: usize, next: usize) -> (Point, Point) {
        let direction = center(next).sub(center(from));
        let right = Point(-direction.1, direction.0).scale(LANE);
        (center(next).add(right), direction)
    }

    fn signal_holds(&self, car: &mut Car, tile: usize, direction: Point) -> bool {
        if self.tiles[tile].sign == Sign::None {
            return false;
        }
        let before = center(tile).sub(car.pos).dot(direction) / TILE;
        if !(138..=174).contains(&before) {
            return false;
        }
        if car.gate != tile as u16 {
            car.gate = tile as u16;
            car.wait = 0;
        }
        if self.tiles[tile].sign == Sign::Light {
            return (direction.0 == 0) != self.tiles[tile].light_vertical();
        }
        car.wait = car.wait.saturating_add(1);
        car.wait < 22
    }

    fn junction_holds(&self, nearby: &Nearby, id: usize, car: Car, direction: Point) -> bool {
        let tile = car.next as usize;
        let links = self.links(tile);
        let straight = (links[0].is_some() && links[2].is_some())
            || (links[1].is_some() && links[3].is_some());
        if straight && links.into_iter().flatten().count() == 2 {
            return false;
        }
        let location = center(tile);
        let before = location.sub(car.pos).dot(direction) / TILE;
        if !(135..=170).contains(&before) {
            return false;
        }
        // Gate approaching cars outside the junction while an earlier arrival
        // goes through it. A stopped car in the far lane can still be passed
        // on a straight road.
        nearby.around(location, 134).any(|other_id| {
            let other = self.cars[other_id].unwrap();
            if id == other_id
                || other.kind == Vehicle::Boat
                || other.job.rescue()
                || other.pos.dist(location) >= 135
            {
                return false;
            }
            other.next == car.next || other.from == car.next || other.pos.tile() == Some(tile)
        })
    }

    fn throttle_and_steer(&self, car: &mut Car, keys: Keys) {
        if keys.up {
            car.speed =
                (car.speed + if car.speed < 0 { 3 } else { 1 }).min(car.kind.driving_speed());
        } else if keys.down {
            car.speed = (car.speed - if car.speed > 0 { 4.min(car.speed) } else { 1 }).max(-11);
        } else if self.tick.is_multiple_of(4) {
            car.speed -= car.speed.signum();
        }
        if self.tick.is_multiple_of(2) {
            let steer = i32::from(keys.right) - i32::from(keys.left);
            car.heading = (i32::from(car.heading) + steer * if car.speed < 0 { -1 } else { 1 })
                .rem_euclid(32) as u8;
        }
    }

    fn player(&self, car: &mut Car, keys: Keys) -> Point {
        self.throttle_and_steer(car, keys);
        let delta = HEADINGS[car.heading as usize].scale(i32::from(car.speed));
        let dest = car.pos.add(delta);
        if self.road_at(dest, 19) {
            return dest;
        }

        // Keep the forward component along the shoulder when a shallow angle
        // would put the full move onto grass. The tile check still enforces
        // dead ends and roadblocks.
        let mut along = [Point(delta.0, 0), Point(0, delta.1)];
        if delta.1.abs() > delta.0.abs() {
            along.swap(0, 1);
        }
        for slide in along {
            if slide != Point::default() && self.road_at(car.pos.add(slide), 19) {
                return car.pos.add(slide);
            }
        }
        // A car taking over from traffic or a tow can start on the shoulder.
        // Allow it to creep inward while it is still on the paved tile.
        let Some(tile) = car.pos.tile() else {
            return car.pos;
        };
        if self.road_at(dest, 0) && dest.dist(center(tile)) < car.pos.dist(center(tile)) {
            return dest;
        }
        car.speed = 0;
        car.pos
    }

    fn blocked(&mut self, id: usize, car: &mut Car, tile: usize) -> Point {
        car.speed = 0;
        // Give normal queues three seconds to clear. Stagger retries so a
        // whole line of cars doesn't turn around on the same frame.
        car.stalled = car.stalled.saturating_add(1);
        if car.stalled < 90 + (id * 17 % 30) as u8 {
            return car.pos;
        }
        car.stalled = 0;
        // A car can already be inside its destination tile when it stops.
        // Choose a side street or the return lane from its actual position.
        let forward = center(car.next as usize).sub(center(car.from as usize));
        let mut exits = [0; 4];
        let mut count = 0;
        for next in self.links(tile).into_iter().flatten() {
            if center(next).sub(center(tile)).dot(forward) <= 0 {
                exits[count] = next;
                count += 1;
            }
        }
        if count != 0 {
            car.from = tile as u16;
            car.next = exits[self.random(count)] as u16;
            car.gate = NO_TILE;
            car.wait = 0;
        }
        car.pos
    }

    fn autopilot(&mut self, nearby: &Nearby, id: usize, car: &mut Car) -> Point {
        let Some(tile) = car.pos.tile() else {
            return car.pos;
        };
        if car.next == NO_TILE {
            let Some(next) = self.turn_choice(tile, *car) else {
                car.speed = 0;
                return car.pos;
            };
            car.next = next as u16;
            car.from = tile as u16;
        }
        let (target, direction) = self.waypoint(car.from as usize, car.next as usize);
        if self.signal_holds(car, car.next as usize, direction) {
            car.speed = 0;
            return car.pos;
        }
        if self.junction_holds(nearby, id, *car, direction) {
            return self.blocked(id, car, tile);
        }
        let speed = i32::from(car.kind.speed());
        let mut dest = move_toward(car.pos, target, speed);
        if !self.road_at(dest, 10) {
            // Aim through the tile center when an inside turn clips the grass.
            dest = move_toward(car.pos, center(tile), speed);
        }
        let delta = dest.sub(car.pos);
        if delta != Point::default() {
            car.heading = delta.heading();
        }
        // Include the next step's bumper reach and the diagonal lane gap.
        if !self.road_at(dest, 10)
            || nearby
                .around(car.pos, COLLISION_REACH + 28)
                .any(|other_id| {
                    let other = self.cars[other_id].unwrap();
                    if id == other_id || other.kind == Vehicle::Boat || other.job.rescue() {
                        return false;
                    }
                    let gap = car.pos.dist(other.pos);
                    let ahead = other.pos.sub(car.pos);
                    let forward = HEADINGS[car.heading as usize];
                    let forward_gap = ahead.dot(forward) / TILE;
                    let lateral_gap = ahead.dot(Point(-forward.1, forward.0)).abs() / TILE;
                    let getting_closer = dest.dist(other.pos) < gap;
                    let in_lane = forward.dot(HEADINGS[other.heading as usize]) > 42_000
                        || other.wreck
                        || other.paused
                        || other_id == self.driver as usize;
                    (getting_closer
                        && overlap(dest, car.heading, other.pos, other.heading)
                        && (!overlap(car.pos, car.heading, other.pos, other.heading) || gap > 38))
                        || (getting_closer
                            && in_lane
                            && (0..114).contains(&forward_gap)
                            && lateral_gap < 59)
                })
        {
            return self.blocked(id, car, tile);
        }
        if dest == target {
            let arrived = car.next as usize;
            car.next = self
                .turn_choice(arrived, *car)
                .map_or(NO_TILE, |next| next as u16);
            car.from = arrived as u16;
            car.gate = NO_TILE;
            car.wait = 0;
        }
        car.stalled = 0;
        car.speed = car.kind.speed();
        dest
    }

    pub fn step(&mut self, keys: Keys) {
        self.tick = self.tick.wrapping_add(1);
        for tile in &mut self.tiles {
            if tile.sign == Sign::Light {
                tile.light_phase = (tile.light_phase + 1) % LIGHT_CYCLE;
            }
        }
        let mut nearby = Nearby::new(&self.cars);
        for id in 0..FLEET {
            let Some(mut car) = self.cars[id] else {
                continue;
            };
            if car.job.rescue() {
                let target = car.target as usize;
                let before = self.cars.get(target).copied().flatten();
                self.cars[id] = self.rescue_step(car);
                if car.job == Job::Winch && car.wait + 1 >= WINCH_TICKS {
                    // Removing the selected wreck can also spawn a new car.
                    nearby = Nearby::new(&self.cars);
                } else {
                    nearby.update(id, Some(car), self.cars[id]);
                    if before.is_some() {
                        nearby.update(target, before, self.cars[target]);
                    }
                }
                continue;
            }
            if car.wreck || car.paused {
                continue;
            }
            if car.kind == Vehicle::Boat {
                let before = car;
                if id == self.driver as usize {
                    self.steer_boat(&nearby, id, &mut car, keys);
                } else {
                    self.sail(&nearby, id, &mut car);
                }
                nearby.update(id, Some(before), Some(car));
                self.cars[id] = Some(car);
                continue;
            }
            let previous = car.pos;
            let dest = if id == self.driver as usize {
                self.player(&mut car, keys)
            } else {
                self.autopilot(&nearby, id, &mut car)
            };
            if id == self.driver as usize
                && dest != previous
                && let Some(other_id) = nearby.around(dest, COLLISION_REACH).find(|&other_id| {
                    other_id != id
                        && other_id != car.target as usize
                        && self.cars[other_id].is_some_and(|other| {
                            other.kind != Vehicle::Boat
                                && !other.job.rescue()
                                && overlap(dest, car.heading, other.pos, other.heading)
                                && !overlap(previous, car.heading, other.pos, other.heading)
                        })
                })
            {
                car.pos = dest;
                car.wreck = true;
                car.speed = 0;
                car.job = Job::Free;
                car.target = NONE;
                if let Some(other) = &mut self.cars[other_id] {
                    other.wreck = true;
                    other.speed = 0;
                    other.job = Job::Free;
                    other.target = NONE;
                }
            } else {
                car.pos = dest;
            }
            if car.job == Job::Manual
                && let Some(wreck) = &mut self.cars[car.target as usize]
                && car.pos.dist(wreck.pos) > 116
            {
                let diff = car.pos.sub(wreck.pos);
                let speed = previous.dist(car.pos).min(car.pos.dist(wreck.pos) - 116);
                if speed > 0 {
                    let direction = diff.heading();
                    let next = wreck.pos.add(HEADINGS[direction as usize].scale(speed));
                    if self.road_at(next, 4) {
                        let wreck = self.cars[car.target as usize].as_mut().unwrap();
                        let before = *wreck;
                        wreck.pos = next;
                        wreck.heading = direction;
                        nearby.update(car.target as usize, Some(before), Some(*wreck));
                    }
                }
            }
            nearby.update(id, self.cars[id], Some(car));
            self.cars[id] = Some(car);
        }
    }
}

fn move_toward(pos: Point, target: Point, speed: i32) -> Point {
    let delta = target.sub(pos);
    let distance = pos.dist(target);
    if distance <= speed {
        target
    } else {
        pos.add(Point(
            delta.0 * speed / distance,
            delta.1 * speed / distance,
        ))
    }
}

fn overlap(a: Point, a_dir: u8, b: Point, b_dir: u8) -> bool {
    let a_axis = HEADINGS[a_dir as usize];
    let b_axis = HEADINGS[b_dir as usize];
    [-BUMPER_OFFSET, BUMPER_OFFSET].into_iter().any(|end| {
        let a = a.add(a_axis.scale(end));
        [-BUMPER_OFFSET, BUMPER_OFFSET].into_iter().any(|end| {
            let diff = a.sub(b.add(b_axis.scale(end)));
            diff.dot(diff) < COLLISION_DIAMETER * COLLISION_DIAMETER
        })
    })
}
