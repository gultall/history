//! The simulation runs on a fixed grid. Window geometry belongs to the view.
pub(super) const WIDTH: usize = 192;
pub(super) const HEIGHT: usize = 112;
const CELLS: usize = WIDTH * HEIGHT;
const MAGIC: &[u8; 8] = b"SPARKS01";
pub(super) const SAVE_BYTES: usize = 12 + 2 * CELLS;
pub(super) const SKY: u32 = 0x00141e2d;
const SPROUT: u8 = 32;
const PACK_COLORS: [u32; 6] = [
    0x0064394f, 0x00d26d60, 0x00f08f70, 0x009c4e59, 0x00f4bc80, 0x00b96a61,
];
const PACK: [&[u8; 7]; 8] = [
    b"  000  ", b" 02 20 ", b" 22222 ", b"0111110", b"0133310", b"0134310", b"0155510", b" 00000 ",
];
const BLOOM_COLORS: [u32; 5] = [0x00fa84ac, 0x00d298f5, 0x00ffa260, 0x00fff1dc, 0x00ffdc55];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Kind {
    Empty,
    Sand,
    Water,
    Stone,
    Soil,
    Seed,
    Wood,
    Fire,
    Lava,
    Leaf,
    Ash,
    Steam,
    Spring,
    Vent,
    FlowerSeed,
    FlowerStem,
    Blossom,
    BackpackSeed,
    Backpack,
    Slime,
    Star,
    Meteor,
    ToySeed,
    ToyTree,
    Bear,
    Train,
    Pine,
}

impl Kind {
    // Saved worlds store these discriminants. Append new kinds at the end.
    const ALL: [Self; 27] = [
        Self::Empty,
        Self::Sand,
        Self::Water,
        Self::Stone,
        Self::Soil,
        Self::Seed,
        Self::Wood,
        Self::Fire,
        Self::Lava,
        Self::Leaf,
        Self::Ash,
        Self::Steam,
        Self::Spring,
        Self::Vent,
        Self::FlowerSeed,
        Self::FlowerStem,
        Self::Blossom,
        Self::BackpackSeed,
        Self::Backpack,
        Self::Slime,
        Self::Star,
        Self::Meteor,
        Self::ToySeed,
        Self::ToyTree,
        Self::Bear,
        Self::Train,
        Self::Pine,
    ];

    pub(super) const MATERIALS: [Self; 13] = [
        Self::Sand,
        Self::Water,
        Self::Stone,
        Self::Soil,
        Self::Seed,
        Self::Wood,
        Self::Fire,
        Self::Lava,
        Self::FlowerSeed,
        Self::BackpackSeed,
        Self::Slime,
        Self::Star,
        Self::ToySeed,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Star => "Star",
            Self::ToySeed => "Toy Tree",
            Self::Sand => "Sand",
            Self::Water => "Water",
            Self::Stone => "Stone",
            Self::Soil => "Soil",
            Self::Seed => "Tree Seed",
            Self::FlowerSeed => "Flower Seed",
            Self::BackpackSeed => "Backpack Seed",
            Self::Slime => "Slime",
            Self::Wood => "Wood",
            Self::Fire => "Fire",
            Self::Lava => "Lava",
            _ => "",
        }
    }

    pub(super) fn source(self) -> Option<Self> {
        match self {
            Self::Water => Some(Self::Spring),
            Self::Lava => Some(Self::Vent),
            _ => None,
        }
    }

    pub(super) fn color(self) -> u32 {
        match self {
            Self::Star | Self::Meteor => 0xffe276,
            Self::ToySeed | Self::ToyTree | Self::Bear | Self::Train => 0xff789c,
            Self::Pine => 0x89d287,
            Self::Empty => SKY,
            Self::Sand => 0x00e8c076,
            Self::Water => 0x003e9edc,
            Self::Stone => 0x008f9db4,
            Self::Soil => 0x00906347,
            Self::Seed => 0x00c3db58,
            Self::Wood => 0x00c68652,
            Self::Fire => 0x00ffad4a,
            Self::Lava => 0x00fa603a,
            Self::Leaf => 0x0059b576,
            Self::Ash => 0x00656b7b,
            Self::Steam => 0x00a7becd,
            Self::Spring => 0x009eefff,
            Self::Vent => 0x00ffdf8a,
            Self::FlowerSeed => BLOOM_COLORS[0],
            Self::FlowerStem => 0x006caf58,
            Self::Blossom => BLOOM_COLORS[0],
            Self::BackpackSeed => PACK_COLORS[2],
            Self::Backpack => PACK_COLORS[1],
            Self::Slime => 0x0093c947,
        }
    }

    fn flammable(self) -> bool {
        matches!(
            self,
            Self::Leaf
                | Self::ToySeed
                | Self::ToyTree
                | Self::Bear
                | Self::Train
                | Self::Pine
                | Self::Wood
                | Self::Seed
                | Self::FlowerSeed
                | Self::FlowerStem
                | Self::Blossom
                | Self::BackpackSeed
                | Self::Backpack
        )
    }

    pub(super) fn seed(self) -> bool {
        matches!(
            self,
            Self::Seed | Self::ToySeed | Self::FlowerSeed | Self::BackpackSeed
        )
    }

    fn grow_through(self) -> bool {
        matches!(
            self,
            Self::Empty | Self::Steam | Self::Sand | Self::Soil | Self::Water | Self::Leaf
        )
    }

    fn solid(self) -> bool {
        !matches!(
            self,
            Self::Empty | Self::Steam | Self::Fire | Self::Water | Self::Lava | Self::Slime
        )
    }
}

use Kind::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Cell {
    kind: Kind,
    age: u8,
}

// Keep the toy budget and timer in the saved age byte. The top two bits
// count toys after the current one. The timer advances every four ticks,
// with the world clock supplying the intervening animation frames.
const TOY_TIMER: u8 = 0x3f;

impl Cell {
    fn waiting_tree(after: u8, random: u32) -> Self {
        // Wait 20–35 groups of four ticks before each surprise.
        Self {
            kind: ToyTree,
            age: (after << 6) | (20 + (random % 16) as u8),
        }
    }

    fn toy_frame(self, tick: u32) -> u8 {
        (self.age & TOY_TIMER) * 4 + (tick % 4) as u8
    }

    const fn new(kind: Kind) -> Self {
        Self { kind, age: 0 }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Scene {
    Forest,
    Flood,
    Volcano,
}

impl Scene {
    pub(super) const ALL: [Self; 3] = [Self::Forest, Self::Flood, Self::Volcano];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Forest => "Forest Fire",
            Self::Flood => "Broken Dam",
            Self::Volcano => "Volcano",
        }
    }
}

#[derive(Clone)]
pub(super) struct World {
    cells: [Cell; CELLS],
    tick: u32,
}

fn index(x: isize, y: isize) -> Option<usize> {
    if (0..WIDTH as isize).contains(&x) && (0..HEIGHT as isize).contains(&y) {
        Some(y as usize * WIDTH + x as usize)
    } else {
        None
    }
}

fn mix(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb_352d);
    n ^= n >> 15;
    n.wrapping_mul(0x846c_a68b) ^ (n >> 16)
}

impl World {
    pub(super) const fn blank() -> Self {
        Self {
            cells: [Cell::new(Empty); CELLS],
            tick: 0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.cells.fill(Cell::new(Empty));
        self.tick = 0;
    }

    pub(super) fn encode(&self, bytes: &mut [u8; SAVE_BYTES]) {
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..12].copy_from_slice(&self.tick.to_le_bytes());
        for (out, cell) in bytes[12..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&self.cells)
        {
            out[0] = cell.kind as u8;
            out[1] = cell.age;
        }
    }

    pub(super) fn decode(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() != SAVE_BYTES
            || &bytes[..8] != MAGIC
            || bytes[12..]
                .as_chunks::<2>()
                .0
                .iter()
                .any(|v| v[0] as usize >= Kind::ALL.len())
        {
            return false;
        }
        self.tick = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        for (cell, data) in self.cells.iter_mut().zip(bytes[12..].as_chunks::<2>().0) {
            *cell = Cell {
                kind: Kind::ALL[data[0] as usize],
                age: data[1],
            };
        }
        true
    }

    pub(super) fn sky(y: usize) -> u32 {
        SKY + (y as u32 / 9) * 0x00010101
    }

    pub(super) fn color(&self, x: usize, y: usize) -> u32 {
        let i = y * WIDTH + x;
        let cell = self.cells[i];
        let base = cell.kind.color();
        let grain = mix(i as u32 + 1);
        match cell.kind {
            Empty => Self::sky(y),
            Wood if x > 0
                && x + 1 < WIDTH
                && [i - 1, i + 1].iter().any(|&j| {
                    self.cells[j].kind == Leaf && self.cells[j].age as usize == x + 1
                }) =>
            {
                0x245c45
            }
            Leaf if cell.age > 0 => [0x236551, 0x33835c, 0x439663, 0x66ae70][grain as usize % 4],
            Fire => [0x00ff6536, 0x00ff983e, 0x00ffcb57, 0x00fff1a4]
                [mix(grain ^ (self.tick / 2)) as usize % 4],
            Water => base - (y as u32 / 9) * 0x00010202,
            Backpack => PACK_COLORS[usize::from(cell.age).min(PACK_COLORS.len() - 1)],
            Blossom => BLOOM_COLORS[usize::from(cell.age).min(BLOOM_COLORS.len() - 1)],
            Lava | Steam => {
                let glint = mix(grain ^ (self.tick / 4)).is_multiple_of(9);
                if glint { base + 0x00051a10 } else { base }
            }
            Spring | Vent => base,
            Soil if cell.age != 0 => 0x00704735 - (grain % 6) * 0x00020202,
            Soil => [0x00885a3f, 0x0095684a, 0x009e7152, 0x00ad7f57][(grain & 3) as usize],
            Slime => base - u32::from(cell.age.min(5)) * 0x000a0200 - (grain % 3) * 0x00010201,
            _ => base - (grain % 6) * 0x00020202,
        }
    }

    pub(super) fn animations(&self) -> impl Iterator<Item = (isize, isize, Kind, isize)> + '_ {
        self.cells.iter().enumerate().filter_map(|(i, c)| {
            matches!(c.kind, Star | Meteor | Bear | Train | ToyTree).then_some((
                (i % WIDTH) as isize,
                (i / WIDTH) as isize,
                c.kind,
                isize::from(match c.kind {
                    Bear | Train => c.toy_frame(self.tick),
                    _ => c.age,
                }),
            ))
        })
    }

    pub(super) fn water_edges(&self, x: usize, y: usize) -> [bool; 4] {
        if self.cells[y * WIDTH + x].kind != Water {
            return [false; 4];
        }
        [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(dx, dy)| {
            index(x as isize + dx, y as isize + dy)
                .is_some_and(|i| matches!(self.cells[i].kind, Empty | Steam))
        })
    }

    pub(super) fn stamp(&mut self, center: (usize, usize), radius: isize, kind: Kind) -> bool {
        let mut changed = false;
        let (x, y) = (center.0 as isize, center.1 as isize);
        // Scatter large objects along a stroke, never stack two trees
        // vertically under a single click.
        let radius = if matches!(kind, Seed | Star | ToySeed) {
            0
        } else {
            radius
        };
        // A seed brush scatters individual seeds with room for each plant.
        let spacing = match kind {
            Seed => 7,
            ToySeed => 19,
            Star => 10,
            FlowerSeed => 4,
            BackpackSeed => 8,
            _ => 1,
        };
        let stride = spacing.min(radius.max(1));
        let extent = radius / stride;
        for dy in (-extent..=extent).map(|offset| offset * stride) {
            for dx in (-extent..=extent).map(|offset| offset * stride) {
                if dx * dx + dy * dy <= radius * radius
                    && let Some(i) = index(x + dx, y + dy)
                    && (kind == Empty
                        || matches!(self.cells[i].kind, Empty | Steam)
                        || (kind.seed() && matches!(self.cells[i].kind, Sand | Soil | Water))
                        || (kind == Fire && self.cells[i].kind.flammable()))
                    && self.cells[i].kind != kind
                    && (spacing == 1 || !self.crowded(x + dx, y + dy, spacing - 1, kind))
                {
                    self.cells[i] = Cell::new(kind);
                    changed = true;
                }
            }
        }
        changed
    }

    fn crowded(&self, x: isize, y: isize, distance: isize, kind: Kind) -> bool {
        let rows = if matches!(kind, Star | ToySeed) { 6 } else { 2 };
        (-rows..=rows).any(|dy| {
            (-distance..=distance).any(|dx| {
                index(x + dx, y + dy).is_some_and(|i| {
                    if kind == Star {
                        self.cells[i].kind == Star
                    } else {
                        self.cells[i].kind.seed()
                    }
                })
            })
        })
    }

    pub(super) fn place_source(&mut self, (x, y): (usize, usize), kind: Kind) {
        let cell = &mut self.cells[y * WIDTH + x];
        if matches!(cell.kind, Empty | Water | Lava | Steam) {
            *cell = Cell::new(kind);
        }
    }

    fn set(&mut self, x: isize, y: isize, kind: Kind) {
        if let Some(i) = index(x, y) {
            self.cells[i] = Cell::new(kind);
        }
    }

    fn neighbors(i: usize) -> impl Iterator<Item = usize> {
        let (x, y) = ((i % WIDTH) as isize, (i / WIDTH) as isize);
        [(0, -1), (-1, 0), (1, 0), (0, 1)]
            .into_iter()
            .filter_map(move |(dx, dy)| index(x + dx, y + dy))
    }

    fn tree(&mut self, x: isize, y: isize, height: isize) {
        let mut trunk = 0;
        for dy in 0..height {
            let Some(i) = index(x, y - dy) else { break };
            if !matches!(self.cells[i].kind, Empty | Water | Seed | Leaf | Wood) {
                break;
            }
            self.cells[i] = Cell::new(Wood);
            trunk += 1;
        }
        if trunk > 0 {
            self.pine(x, y - trunk + 1, trunk);
        }
    }

    // A pine tip stores the trunk height. Mark its needles by column so
    // the moving crown sheds only its own lower branches.
    fn pine(&mut self, x: isize, top: isize, height: isize) {
        let tip = index(x, top).unwrap();
        self.cells[tip] = Cell {
            kind: Pine,
            age: height as u8,
        };
        let owner = x as u8 + 1;
        let depth = height * 2 / 3;
        for d in 1..=depth + 1 {
            let tier = 4 + d / 12;
            let reach = 1 + d / 6 + d % tier;
            let span = 1 + d / 6 + tier;
            for dx in -span..=span {
                if dx == 0 {
                    continue;
                }
                let Some(j) = index(x + dx, top + d) else {
                    continue;
                };
                let c = &mut self.cells[j];
                let ours = c.kind == Leaf && c.age == owner;
                let ragged = (mix(j as u32) % 3) as isize;
                if d <= depth && dx.abs() <= reach - ragged.min(d / 3) {
                    if matches!(c.kind, Empty | Steam | Water) {
                        *c = Cell {
                            kind: Leaf,
                            age: owner,
                        };
                    }
                } else if ours {
                    *c = Cell::new(Empty);
                }
            }
        }
    }

    fn grow_pine(&mut self, i: usize, touched: &mut Scratch) -> bool {
        if i < WIDTH
            || !self.tick.wrapping_add(i as u32).is_multiple_of(16)
            || !self.cells[i - WIDTH].kind.grow_through()
        {
            return false;
        }
        let height = usize::from(self.cells[i].age).clamp(1, HEIGHT - i / WIDTH);
        if (1..height).any(|d| self.cells[i + d * WIDTH].kind != Wood) {
            return false;
        }
        self.cells[i] = Cell::new(Wood);
        self.pine(
            (i % WIDTH) as isize,
            (i / WIDTH - 1) as isize,
            height as isize + 1,
        );
        touched[i - WIDTH] = true;
        true
    }

    fn star(&mut self, i: usize, random: u32, touched: &mut Scratch) {
        if self.cells[i].age < 120 {
            self.cells[i].age += 1;
            return;
        }
        self.cells[i] = Cell::new(Meteor);
        // Stagger the arrivals across the top, one per strip of sky.
        for strip in 0..24 {
            let roll = mix(random ^ strip);
            let j = (strip * 8 + roll % 8) as usize;
            if matches!(self.cells[j].kind, Empty | Steam) {
                self.cells[j] = Cell {
                    kind: Meteor,
                    age: (roll % 60) as u8,
                };
                touched[j] = true;
            }
        }
    }

    fn meteor(&mut self, i: usize, random: u32, touched: &mut Scratch) {
        if self.cells[i].age > 0 {
            self.cells[i].age -= 1;
            return;
        }
        self.cells[i] = Cell::new(Empty);
        let dx = if self.tick.is_multiple_of(3) { 1 } else { 0 };
        let Some(j) = index((i % WIDTH) as isize + dx, (i / WIDTH) as isize + 1) else {
            return;
        };
        let kind = self.cells[j].kind;
        if matches!(kind, Empty | Steam) {
            self.cells[j] = Cell::new(Meteor);
        } else if kind.flammable() && random.is_multiple_of(10) {
            self.cells[j] = Cell::new(Fire);
        } else {
            return;
        }
        touched[j] = true;
    }

    fn toy_crown(&mut self, x: isize, y: isize, radius: isize) {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let irregularity = ((x + dx + 2 * dy).rem_euclid(5)) - 2;
                if dx * dx + 2 * dy * dy <= radius * radius + irregularity * 3
                    && let Some(i) = index(x + dx, y + dy)
                    && matches!(self.cells[i].kind, Empty | Water)
                {
                    self.cells[i] = Cell::new(Leaf);
                }
            }
        }
    }

    fn bloom(&mut self, x: isize, y: isize, random: u32) {
        let petal = (random % 4) as u8;
        for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1), (-1, -1), (1, -1)] {
            if let Some(i) = index(x + dx, y + dy)
                && matches!(self.cells[i].kind, Empty | Steam | Water)
            {
                self.cells[i] = Cell {
                    kind: Blossom,
                    age: petal,
                };
            }
        }
        self.cells[index(x, y).unwrap()] = Cell {
            kind: Blossom,
            age: 4,
        };
    }

    fn backpack(&mut self, x: isize, y: isize) {
        for (row, pattern) in PACK.iter().enumerate() {
            for (column, &shade) in pattern.iter().enumerate() {
                if shade != b' '
                    && let Some(i) = index(x + column as isize - 3, y + row as isize - 7)
                    && matches!(
                        self.cells[i].kind,
                        Empty | Steam | Water | Leaf | FlowerStem
                    )
                {
                    self.cells[i] = Cell {
                        kind: Backpack,
                        age: shade - b'0',
                    };
                }
            }
        }
    }

    fn grow_seed(&mut self, i: usize, random: u32, touched: &mut Scratch) -> bool {
        let cell = self.cells[i];
        let stem = if matches!(cell.kind, Seed | ToySeed) {
            Wood
        } else {
            FlowerStem
        };
        let x = (i % WIDTH) as isize;
        let y = (i / WIDTH) as isize;

        if cell.age < SPROUT {
            let settled = index(x, y + 1).is_none_or(|below| {
                let support = self.cells[below].kind;
                support.solid() && !support.seed()
            });
            if settled {
                self.cells[i].age = if cell.age >= 24 {
                    SPROUT
                        + match cell.kind {
                            Seed | ToySeed => 12 + (random % 8) as u8,
                            FlowerSeed => 4 + (random % 4) as u8,
                            _ => 5 + (random % 3) as u8,
                        }
                } else {
                    cell.age + 1
                };
            }
            return false;
        }
        if !(self.tick.wrapping_add(i as u32)).is_multiple_of(4) {
            return false;
        }

        let exposed =
            Self::neighbors(i).any(|j| matches!(self.cells[j].kind, Empty | Steam | Water));
        let side = if random & 1 == 0 { 1 } else { -1 };
        let next = [0, side, -side].into_iter().find_map(|dx| {
            let j = index(x + dx, y - 1)?;
            (self.cells[j].kind.grow_through()
                && (dx == 0 || index(x + dx, y).is_some_and(|k| self.cells[k].kind.grow_through())))
            .then_some(j)
        });
        let pack_obstructed = cell.kind == BackpackSeed
            && !(1..=7).all(|height| {
                index(x, y - height)
                    .is_none_or(|j| matches!(self.cells[j].kind, Empty | Steam | Water | Leaf))
            });
        if let Some(j) = next
            && (cell.age > SPROUT || !exposed || pack_obstructed)
        {
            self.cells[i] = Cell::new(stem);
            self.cells[j] = Cell {
                age: cell.age.saturating_sub(1).max(SPROUT),
                ..cell
            };
            touched[j] = true;
            if cell.kind == FlowerSeed
                && cell.age == SPROUT + 2
                && let Some(k) = index(x + side, y)
                && matches!(self.cells[k].kind, Empty | Steam | Water)
            {
                self.cells[k] = Cell::new(Leaf);
            }
            return true;
        }
        if exposed {
            match cell.kind {
                FlowerSeed => self.bloom(x, y, random),
                BackpackSeed => {
                    self.cells[i] = Cell::new(FlowerStem);
                    self.backpack(x, y);
                }
                ToySeed => {
                    self.cells[i] = Cell::waiting_tree(1 + (random % 3) as u8, random);
                    self.toy_crown(x, y, 7);
                }
                _ => {
                    let mut height = 1;
                    while index(x, y + height).is_some_and(|j| self.cells[j].kind == Wood) {
                        height += 1;
                    }
                    self.pine(x, y, height);
                }
            }
            return true;
        }
        false
    }

    pub(super) fn load_scene(&mut self, scene: Scene) {
        self.clear();
        match scene {
            Scene::Forest => {
                let ridge =
                    |x: isize| 86 - (60 - (x - 76).abs()).max(0) / 4 + (x * 5).rem_euclid(23) / 10;
                for x in 0..WIDTH as isize {
                    for y in ridge(x)..HEIGHT as isize {
                        self.set(x, y, if y >= ridge(x) + 9 { Stone } else { Soil });
                    }
                }
                for x in (10..186).step_by(10) {
                    self.tree(x, ridge(x) - 1, 16 + x.rem_euclid(7));
                }
            }
            Scene::Flood => {
                for x in 0..WIDTH as isize {
                    let floor = if x < 62 {
                        55
                    } else if x < 135 {
                        56 + (x - 62) / 2
                    } else {
                        100
                    };
                    for y in floor..HEIGHT as isize {
                        self.set(x, y, if x >= 135 && y < 104 { Soil } else { Stone });
                    }
                }
                for y in 30..55 {
                    for x in 0..61 {
                        self.set(x, y, Water);
                    }
                    self.set(61, y, Wood);
                }
                for x in (139..190).step_by(8) {
                    self.set(x, 99, Seed);
                }
            }
            Scene::Volcano => {
                let slope = |x: isize| {
                    let distance = (x - 94).abs();
                    if distance < 10 {
                        54
                    } else {
                        (35 + (distance - 10) * 4 / 5).min(103)
                    }
                };
                for x in 0..WIDTH as isize {
                    for y in slope(x)..HEIGHT as isize {
                        // Surface ridges mask the outlet until the lava spills.
                        let kind = if x.abs_diff(94) == 10 && y < 40 {
                            Soil
                        } else {
                            Stone
                        };
                        self.set(x, y, kind);
                    }
                }
                for y in 37..54 {
                    for x in 85..104 {
                        self.set(x, y, Lava);
                    }
                }
                self.set(94, 34, Vent);
                for x in [12isize, 23, 161, 173, 184] {
                    self.tree(x, slope(x) - 1, 13);
                }
            }
        }
    }

    fn react(&mut self, i: usize, random: u32, touched: &mut [bool; CELLS]) -> bool {
        let cell = self.cells[i];
        let near = |kind| Self::neighbors(i).any(|j| self.cells[j].kind == kind);
        let changed = match cell.kind {
            Fire if Self::neighbors(i).any(|j| matches!(self.cells[j].kind, Water | Slime)) => {
                Cell::new(Steam)
            }
            Fire if cell.age >= 22 => Cell::new(if random.is_multiple_of(4) { Ash } else { Empty }),
            Fire => {
                for j in Self::neighbors(i) {
                    if self.cells[j].kind.flammable() && random.is_multiple_of(3) {
                        self.cells[j] = Cell::new(Fire);
                        touched[j] = true;
                    }
                }
                Cell {
                    age: cell.age + 1,
                    ..cell
                }
            }
            Lava if let Some(j) = Self::neighbors(i).find(|&j| self.cells[j].kind == Water) => {
                self.cells[j] = Cell::new(Steam);
                touched[j] = true;
                Cell::new(Stone)
            }
            Lava if random.is_multiple_of(5) => {
                for j in Self::neighbors(i) {
                    if self.cells[j].kind.flammable() {
                        self.cells[j] = Cell::new(Fire);
                        touched[j] = true;
                    }
                }
                return true;
            }
            Soil if cell.age == 0 && near(Water) => Cell { age: 1, ..cell },
            Seed | ToySeed | FlowerSeed | BackpackSeed => {
                return self.grow_seed(i, random, touched);
            }
            Pine => return self.grow_pine(i, touched),
            Star => {
                self.star(i, random, touched);
                return true;
            }
            Meteor => {
                self.meteor(i, random, touched);
                return true;
            }
            ToyTree | Bear | Train if !self.tick.is_multiple_of(4) => {
                return cell.kind != ToyTree;
            }
            ToyTree if cell.age & TOY_TIMER <= 1 => Cell {
                kind: if random & 1 == 0 { Bear } else { Train },
                age: cell.age & !TOY_TIMER,
            },
            ToyTree => Cell {
                age: cell.age - 1,
                ..cell
            },
            Bear | Train if cell.toy_frame(self.tick) >= 128 => {
                // The last toy leaves an ordinary wood trunk and leafy crown.
                let after = cell.age >> 6;
                if after == 0 {
                    Cell::new(Wood)
                } else {
                    Cell::waiting_tree(after - 1, random)
                }
            }
            Bear | Train => Cell {
                age: cell.age + 1,
                ..cell
            },
            Slime if near(Lava) => Cell::new(Ash),
            Slime if near(Water) => {
                if cell.age >= 5 {
                    Cell::new(Water)
                } else {
                    Cell {
                        age: cell.age + 1,
                        ..cell
                    }
                }
            }
            Slime
                if random.is_multiple_of(8)
                    && let Some(j) = Self::neighbors(i).find(|&j| self.cells[j].kind == Sand) =>
            {
                self.cells[j] = Cell { kind: Soil, age: 1 };
                touched[j] = true;
                return true;
            }
            Steam if cell.age >= 40 || i < WIDTH => Cell::new(Empty),
            Steam => Cell {
                age: cell.age + 1,
                ..cell
            },
            Spring | Vent => {
                let liquid = if cell.kind == Spring { Water } else { Lava };
                if liquid == Lava && !self.tick.is_multiple_of(3) {
                    return false;
                }
                let x = (i % WIDTH) as isize;
                let y = (i / WIDTH) as isize;
                let dir = if random & 1 == 0 { 1 } else { -1 };
                for (dx, dy) in [(0, 1), (dir, 0), (-dir, 0), (0, -1)] {
                    if let Some(j) = index(x + dx, y + dy)
                        && self.cells[j].kind == Empty
                    {
                        self.cells[j] = Cell::new(liquid);
                        touched[j] = true;
                        return true;
                    }
                }
                return false;
            }
            _ => return false,
        };
        self.cells[i] = changed;
        true
    }

    fn move_cell(&mut self, i: usize, random: u32, moved: &mut [bool; CELLS]) -> bool {
        let kind = self.cells[i].kind;
        let dx = if random & 1 == 0 { 1 } else { -1 };
        let x = (i % WIDTH) as isize;
        let y = (i / WIDTH) as isize;
        if kind == Water {
            return self.flow_water(i, x, y, dx, moved);
        }
        let diagonals = [(0, 1), (dx, 1), (-dx, 1)];
        let liquid = [(0, 1), (dx, 1), (-dx, 1), (dx, 0), (-dx, 0)];
        let rise = [(0, -1), (dx, -1), (-dx, -1), (dx, 0), (-dx, 0)];
        let offsets: &[(isize, isize)] = match kind {
            Sand | Ash => &diagonals,
            Soil if self.cells[i].age == 0 => &diagonals,
            Soil => &[(0, 1)],
            Seed | ToySeed | FlowerSeed | BackpackSeed if self.cells[i].age < SPROUT => &[(0, 1)],
            Lava if (self.tick % 3 + i as u32 % 3).is_multiple_of(3) => &liquid,
            Slime if self.tick.wrapping_add(i as u32) & 3 == 0 => &liquid,
            Steam => &rise,
            _ => return false,
        };
        for &(ox, oy) in offsets {
            if let Some(j) = index(x + ox, y + oy)
                && match self.cells[j].kind {
                    // Trailing particles can fill the gap left by a moving column.
                    Empty => true,
                    Water => {
                        !moved[j] && (matches!(kind, Sand | Soil | Ash) || kind.seed()) && oy > 0
                    }
                    Steam => !moved[j] && matches!(kind, Sand | Soil | Ash | Lava | Slime),
                    _ => false,
                }
                && (ox == 0
                    || oy == 0
                    || index(x + ox, y).is_some_and(|k| !self.cells[k].kind.solid()))
            {
                self.cells.swap(i, j);
                moved[j] = true;
                moved[i] = true;
                return true;
            }
        }
        false
    }

    fn flow_water(
        &mut self,
        i: usize,
        x: isize,
        y: isize,
        side: isize,
        moved: &mut Scratch,
    ) -> bool {
        let open =
            |j: usize| self.cells[j].kind == Empty || (self.cells[j].kind == Steam && !moved[j]);
        let mut destination = None;
        if y + 1 < HEIGHT as isize {
            let below = i + WIDTH;
            if open(below) {
                destination = Some(below);
            } else {
                for dx in [side, -side] {
                    if (0..WIDTH as isize).contains(&(x + dx)) {
                        let adjacent = (i as isize + dx) as usize;
                        let corner = self.cells[adjacent].kind;
                        if open(adjacent + WIDTH)
                            && (!corner.solid() || matches!(corner, Leaf | FlowerStem | Blossom))
                        {
                            destination = Some(adjacent + WIDTH);
                            break;
                        }
                    }
                }
            }
        }
        if let Some(j) = destination.or_else(|| self.water_outlet(x, y, side, moved)) {
            self.cells.swap(i, j);
            moved[j] = true;
            moved[i] = true;
            return true;
        }
        false
    }

    fn water_outlet(&self, x: isize, y: isize, side: isize, moved: &Scratch) -> Option<usize> {
        let open =
            |j: usize| self.cells[j].kind == Empty || (self.cells[j].kind == Steam && !moved[j]);
        let mut fallback = None;
        for dir in [side, -side] {
            let Some(first) = index(x + dir, y).filter(|&j| open(j)) else {
                continue;
            };
            fallback = fallback.or(Some(first));
            for distance in 1..=8 {
                let nx = x + dir * distance;
                let Some(j) = index(nx, y) else { break };
                if !open(j) {
                    break;
                }
                // Look ahead for a drop, moving across open air one cell at a time.
                if index(nx, y + 1).is_some_and(open) {
                    return Some(first);
                }
            }
        }
        fallback
    }

    pub(super) fn step(&mut self, touched: &mut [bool; CELLS]) -> bool {
        self.tick = self.tick.wrapping_add(1);
        touched.fill(false);
        let mut changed = false;
        let random_seed = self.tick.wrapping_mul(0x9e37_79b9);
        let animate_lava = self.tick.is_multiple_of(4);
        for y in (0..HEIGHT).rev() {
            let left_to_right = (self.tick ^ y as u32) & 1 == 0;
            for column in 0..WIDTH {
                let x = if left_to_right {
                    column
                } else {
                    WIDTH - 1 - column
                };
                let i = y * WIDTH + x;
                let kind = self.cells[i].kind;
                if touched[i]
                    || matches!(
                        kind,
                        Empty | Stone | Wood | Leaf | FlowerStem | Blossom | Backpack
                    )
                {
                    continue;
                }
                // A packed interior has no movement or material contact to process.
                if matches!(kind, Water | Sand | Ash | Soil | Slime | Lava)
                    && (x == 0 || self.cells[i - 1].kind == kind)
                    && (x + 1 == WIDTH || self.cells[i + 1].kind == kind)
                    && (y + 1 == HEIGHT
                        || (self.cells[i + WIDTH].kind == kind
                            && (x == 0 || self.cells[i + WIDTH - 1].kind == kind)
                            && (x + 1 == WIDTH || self.cells[i + WIDTH + 1].kind == kind)))
                    && (!matches!(kind, Soil | Slime | Lava)
                        || y == 0
                        || self.cells[i - WIDTH].kind == kind)
                {
                    changed |= kind == Lava && animate_lava;
                    continue;
                }
                let random = mix(i as u32 ^ random_seed);
                if !matches!(kind, Sand | Water | Ash) {
                    changed |= self.react(i, random, touched);
                }
                changed |= self.move_cell(i, random, touched);
                changed |= kind == Lava && animate_lava;
            }
        }
        changed
    }
}

pub(super) type Scratch = [bool; CELLS];

#[cfg(test)]
mod tests {
    use super::*;

    fn count(world: &World, kind: Kind) -> usize {
        world.cells.iter().filter(|cell| cell.kind == kind).count()
    }

    #[test]
    fn a_star_bursts_once_and_the_shower_clears() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        assert!(world.stamp((80, 20), 6, Star));
        for _ in 0..120 {
            assert!(world.step(&mut scratch));
        }
        assert_eq!(count(&world, Star), 1);
        assert_eq!(count(&world, Meteor), 0);
        world.step(&mut scratch);
        assert_eq!(count(&world, Star), 0);
        assert_eq!(count(&world, Meteor), 25);
        for _ in 0..180 {
            world.step(&mut scratch);
        }
        assert_eq!(count(&world, Empty), CELLS);
    }

    #[test]
    fn impacts_roll_once_and_only_ignite_fuel() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.tick = 1;
        for target in [Wood, Leaf, ToyTree, Stone, Water] {
            let mut fires = 0;
            for roll in 0..100 {
                world.cells[0] = Cell::new(Meteor);
                world.cells[WIDTH] = Cell::new(target);
                world.meteor(0, roll, &mut scratch);
                assert_eq!(world.cells[0].kind, Empty);
                if world.cells[WIDTH].kind == Fire {
                    fires += 1;
                } else {
                    assert_eq!(world.cells[WIDTH].kind, target);
                }
            }
            assert_eq!(
                fires,
                if matches!(target, Stone | Water) {
                    0
                } else {
                    10
                }
            );
        }
    }

    #[test]
    fn toy_trees_pause_between_surprises_and_retire() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        let columns = [16, 48, 80, 112, 144, 176];
        let mut counts = [0; WIDTH];
        let mut last = [0; WIDTH];
        let mut gaps = Vec::new();
        let mut toys = Vec::new();
        for x in columns {
            world.stamp((x, 98), 2, ToySeed);
        }
        for tick in 1..=1400 {
            world.step(&mut scratch);
            for (x, _, kind, frame) in world.animations() {
                if matches!(kind, Bear | Train) && frame == 0 {
                    let x = x as usize;
                    if counts[x] > 0 {
                        gaps.push(tick - last[x] - 132);
                    }
                    counts[x] += 1;
                    last[x] = tick;
                    toys.push(kind);
                }
            }
        }
        assert!(toys.contains(&Bear) && toys.contains(&Train));
        assert!(gaps.iter().all(|gap| (80..=140).contains(gap)));
        assert!(gaps.iter().any(|gap| *gap != gaps[0]));
        assert!(columns.iter().all(|&x| (2..=4).contains(&counts[x])));
        assert!(columns.iter().any(|&x| counts[x] != counts[16]));
        assert_eq!(world.animations().count(), 0);
        assert!(count(&world, Wood) > 0 && count(&world, Leaf) > 0);
        assert!(!world.step(&mut scratch));
    }

    #[test]
    fn saving_mid_toy_preserves_the_animation_and_remaining_surprises() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.stamp((80, 98), 2, ToySeed);
        for _ in 0..400 {
            world.step(&mut scratch);
            if matches!(world.animations().next(), Some((_, _, Bear | Train, 57))) {
                break;
            }
        }
        assert!(matches!(
            world.animations().next(),
            Some((_, _, Bear | Train, 57))
        ));
        let mut bytes = [0; SAVE_BYTES];
        world.encode(&mut bytes);
        let mut loaded = World::blank();
        assert!(loaded.decode(&bytes));
        for _ in 0..1000 {
            assert!(loaded.animations().eq(world.animations()));
            world.step(&mut scratch);
            loaded.step(&mut scratch);
        }
        assert_eq!(loaded.animations().count(), 0);
    }

    #[test]
    fn a_pine_resumes_growth_after_loading_and_stops_at_the_skyline() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.stamp((80, 98), 2, Seed);
        assert_eq!(count(&world, Seed), 1);
        for _ in 0..240 {
            world.step(&mut scratch);
        }
        assert_eq!(count(&world, Pine), 1);
        assert!(count(&world, Leaf) > 0);
        let mut bytes = [0; SAVE_BYTES];
        world.encode(&mut bytes);
        world.clear();
        assert!(world.decode(&bytes));
        for _ in 0..1800 {
            world.step(&mut scratch);
        }
        assert_eq!(world.cells[80].kind, Pine);
        assert_eq!(count(&world, Wood), HEIGHT - 1);
        assert!(world.cells[WIDTH * 80..].iter().all(|c| c.kind != Leaf));
        assert!(!world.step(&mut scratch));
    }

    #[test]
    fn a_spark_spreads_and_water_cools_lava() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        for x in 5..30 {
            world.set(x, 40, Wood);
        }
        world.set(5, 40, Fire);
        for _ in 0..250 {
            world.step(&mut scratch);
        }
        assert!(count(&world, Wood) < 3);

        world.clear();
        world.set(52, HEIGHT as isize - 1, Lava);
        world.set(53, HEIGHT as isize - 1, Water);
        world.step(&mut scratch);
        assert_eq!(count(&world, Stone), 1);
        assert_eq!(count(&world, Steam), 1);
    }

    #[test]
    fn falling_sand_and_water_keep_a_continuous_column() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        for kind in [Sand, Water] {
            world.clear();
            for y in 20..30 {
                world.set(40, y, kind);
            }
            world.step(&mut scratch);
            assert_eq!(world.cells[index(40, 20).unwrap()].kind, Empty);
            assert!((21..31).all(|y| world.cells[index(40, y).unwrap()].kind == kind));
            assert_eq!(count(&world, kind), 10);
        }
    }

    #[test]
    fn water_routes_around_a_tree_canopy() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.tree(40, 75, 18);
        world.place_source((40, 42), Spring);
        for _ in 0..80 {
            world.step(&mut scratch);
        }
        assert!(world.cells.chunks_exact(WIDTH).skip(70).any(|row| {
            row[..40].iter().any(|cell| cell.kind == Water)
                && row[41..].iter().any(|cell| cell.kind == Water)
        }));
        assert!(count(&world, Wood) > 18);
    }

    #[test]
    fn both_seed_types_grow_through_cover_and_in_water() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        for medium in [Soil, Sand, Water] {
            world.clear();
            for y in 88..HEIGHT as isize {
                for x in 0..WIDTH as isize {
                    world.set(x, y, medium);
                }
            }
            assert!(world.stamp((60, 100), 2, Seed));
            assert!(world.stamp((120, 100), 2, FlowerSeed));
            // Save after germination to exercise the growing tips stored in a world file.
            for _ in 0..38 {
                world.step(&mut scratch);
            }
            let mut bytes = [0; SAVE_BYTES];
            world.encode(&mut bytes);
            world.clear();
            assert!(world.decode(&bytes));
            for _ in 0..140 {
                world.step(&mut scratch);
            }
            assert!(count(&world, Wood) >= 10, "{medium:?}");
            assert!(count(&world, FlowerStem) >= 4, "{medium:?}");
            let expected = if medium == Water { 107 } else { 88 };
            assert!(
                world
                    .cells
                    .chunks_exact(WIDTH)
                    .take(expected)
                    .any(|row| { row[..90].iter().any(|cell| cell.kind == Leaf) }),
                "{medium:?}"
            );
            assert!(
                world
                    .cells
                    .chunks_exact(WIDTH)
                    .take(expected)
                    .any(|row| { row[90..].iter().any(|cell| cell.kind == Blossom) }),
                "{medium:?}"
            );
        }
    }

    #[test]
    fn a_seed_stroke_grows_multiple_distinct_plants() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        for (seed, plant) in [
            (Seed, Wood),
            (FlowerSeed, Blossom),
            (BackpackSeed, Backpack),
        ] {
            world.clear();
            for x in 30..78 {
                world.stamp((x, 84), 2, seed);
            }
            assert!(count(&world, seed) >= 6);
            for _ in 0..185 {
                world.step(&mut scratch);
            }
            let centers = match seed {
                FlowerSeed | BackpackSeed => world
                    .cells
                    .iter()
                    .filter(|c| c.kind == plant && c.age == 4)
                    .count(),
                _ => world.cells[(HEIGHT - 1) * WIDTH..]
                    .iter()
                    .filter(|c| c.kind == plant)
                    .count(),
            };
            assert!(centers >= 6, "{seed:?} produced {centers} plants");
        }

        world.stamp((110, 106), 2, Slime);
        let mut bytes = [0; SAVE_BYTES];
        world.encode(&mut bytes);
        let mut restored = World::blank();
        assert!(restored.decode(&bytes));
        assert!(restored.cells == world.cells);
    }

    #[test]
    fn soil_falls_and_scatters_into_a_pile() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        for y in 40..80 {
            world.set(45, y, Soil);
        }
        for _ in 0..100 {
            world.step(&mut scratch);
        }
        let floor = &world.cells[(HEIGHT - 1) * WIDTH..];
        assert!(floor[..45].iter().any(|cell| cell.kind == Soil));
        assert!(floor[46..].iter().any(|cell| cell.kind == Soil));
        assert_eq!(count(&world, Soil), 40);
    }

    #[test]
    fn slime_clumps_sand_dissolves_and_chars() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        let floor = HEIGHT as isize - 1;
        // Contain the slime so each material can stay in contact.
        for x in [19, 22, 39, 42, 59, 62, 79, 82] {
            world.set(x, floor, Stone);
        }
        for x in [20, 40, 60, 80] {
            world.set(x, floor, Slime);
        }
        world.set(21, floor, Sand);
        world.set(41, floor, Water);
        world.set(61, floor, Lava);
        world.set(81, floor, Fire);
        assert!(world.step(&mut scratch));
        assert_eq!(count(&world, Steam), 1);
        assert_eq!(count(&world, Fire), 0);
        for _ in 0..79 {
            world.step(&mut scratch);
        }
        assert_eq!(
            world.cells[index(21, floor).unwrap()],
            Cell { kind: Soil, age: 1 }
        );
        assert_eq!(world.cells[index(40, floor).unwrap()].kind, Water);
        assert_eq!(world.cells[index(60, floor).unwrap()].kind, Ash);
        assert_eq!(count(&world, Fire), 0);
    }

    #[test]
    fn opening_the_dam_releases_water_and_grows_trees() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.load_scene(Scene::Flood);
        for _ in 0..45 {
            world.step(&mut scratch);
        }
        assert!(
            world
                .cells
                .chunks_exact(WIDTH)
                .all(|r| r[62..].iter().all(|c| c.kind != Water))
        );
        world.stamp((61, 52), 4, Empty);
        for _ in 0..800 {
            world.step(&mut scratch);
        }
        assert!(
            world
                .cells
                .chunks_exact(WIDTH)
                .any(|r| r[135..].iter().any(|c| c.kind == Water))
        );
        assert!(count(&world, Leaf) > 0);
    }

    #[test]
    fn the_volcano_vent_sends_lava_down_the_slope() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.load_scene(Scene::Volcano);
        for _ in 0..420 {
            world.step(&mut scratch);
        }
        assert!(world.cells.chunks_exact(WIDTH).any(|row| {
            row[..75]
                .iter()
                .chain(&row[113..])
                .any(|cell| cell.kind == Lava)
        }));
    }

    #[test]
    fn saved_sources_continue_and_invalid_files_leave_the_world_intact() {
        let mut world = World::blank();
        let mut scratch = [false; CELLS];
        world.place_source((10, 8), Spring);
        world.place_source((30, 8), Vent);
        world.step(&mut scratch);
        let mut bytes = [0; SAVE_BYTES];
        world.encode(&mut bytes);

        let mut restored = World::blank();
        assert!(restored.decode(&bytes));
        bytes[12] = 255;
        assert!(!restored.decode(&bytes));
        for _ in 0..30 {
            world.step(&mut scratch);
            restored.step(&mut scratch);
        }
        assert!(world.cells == restored.cells);
        assert!(count(&restored, Water) > 20);
        assert!(count(&restored, Lava) > 7);
        restored.stamp((10, 8), 2, Empty);
        assert_eq!(count(&restored, Spring), 0);
    }
}
