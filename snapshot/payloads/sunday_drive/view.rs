use super::{Tool, Window, world::*};
use crate::{
    app_menu::{BAR_HEIGHT, Item, Menu, Shortcut},
    desktop::Result,
};
use gultall_text::{Font, Surface};

const PAPER: u32 = 0x00f1e8d6;
const INK: u32 = 0x0026362d;
const MUTED: u32 = 0x005a6252;
const HEADER: u32 = 0x00233b31;
const CREAM: u32 = 0x00fff5de;
const GOLD: u32 = 0x00fcce70;
const ASPHALT: u32 = 0x00535451;
const ROAD_EDGE: u32 = 0x0042453e;
const STRIPE: u32 = 0x00e9c778;
const SHELF: usize = 66;
const INSET: usize = 16;
const BUTTON_HEIGHT: usize = 34;
const PICKER_WIDTH: usize = 100;
const PICKER_ROW: usize = 28;
const SPRITE_UNIT: i32 = 1 << 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Play,
    Build,
    Add,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Play, Self::Build, Self::Add];

    pub fn label(self) -> &'static str {
        ["Play", "Build", "Add"][self as usize]
    }

    pub fn default_tool(self) -> Tool {
        match self {
            Self::Play => Tool::Drive,
            Self::Build => Tool::Road,
            Self::Add => Tool::Add(Vehicle::Car),
        }
    }

    pub fn shift(self, delta: isize) -> Self {
        Self::ALL[(self as isize + delta).rem_euclid(Self::ALL.len() as isize) as usize]
    }

    fn buttons(self) -> &'static [Button] {
        match self {
            Self::Play => PLAY,
            Self::Build => BUILD,
            Self::Add => CARS,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Tool(Tool),
    Scene(Scene),
    Hook,
    Dispatch,
    ToggleModes,
    Mode(Mode),
    Save,
    Open,
    Exit,
}

#[derive(Clone, Copy)]
struct Button {
    label: &'static str,
    action: Action,
}

const fn tool(label: &'static str, tool: Tool) -> Button {
    Button {
        label,
        action: Action::Tool(tool),
    }
}

const fn item(label: &'static str, action: Action) -> Item<'static, Action> {
    Item {
        icon: crate::app_menu::MenuIcon::New,
        label,
        action: Some(action),
        shortcut: None,
    }
}

pub const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "Sunday Drive",
        crate::app_menu::metadata!(
            "Drive cars and boats through a toy town.",
            "../../build/about-sunday-drive.rgba"
        ),
        Action::Exit,
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::New,
                label: "New World",
                action: None,
                shortcut: None,
            },
            Item {
                icon: crate::app_menu::MenuIcon::Folder,
                label: "Open…",
                action: Some(Action::Open),
                shortcut: Some(Shortcut::ctrl(24, false, "Ctrl+O")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save…",
                action: Some(Action::Save),
                shortcut: Some(Shortcut::ctrl(31, false, "Ctrl+S")),
            },
        ],
    },
    Menu {
        about: None,
        label: "New World",
        parent: Some((1, 0)),
        mnemonic: 0,
        items: &[
            item("Town", Action::Scene(Scene::Town)),
            item("Countryside", Action::Scene(Scene::Countryside)),
            item("Downtown", Action::Scene(Scene::Downtown)),
            item("Grid System", Action::Scene(Scene::GridSystem)),
            item("Netherlands", Action::Scene(Scene::Netherlands)),
            item("Blank Table", Action::Scene(Scene::Blank)),
            item("Random World", Action::Scene(Scene::Random)),
        ],
    },
];
const PLAY: &[Button] = &[
    tool("Drive", Tool::Drive),
    tool("Pause", Tool::Pause),
    Button {
        label: "Dispatch tow",
        action: Action::Dispatch,
    },
    tool("Remove", Tool::Remove),
];
const BUILD: &[Button] = &[
    tool("Road", Tool::Road),
    tool("Erase road", Tool::Erase),
    tool("Grass", Tool::Terrain(Terrain::Grass)),
    tool("Water", Tool::Terrain(Terrain::Water)),
    tool("Park", Tool::Terrain(Terrain::Park)),
    tool("Trees", Tool::Terrain(Terrain::Trees)),
    tool("Stop sign", Tool::Sign(Sign::Stop)),
    tool("Light", Tool::Sign(Sign::Light)),
    tool("Roadblock", Tool::Sign(Sign::Block)),
    tool("No sign", Tool::Sign(Sign::None)),
];
const CARS: &[Button] = &[
    tool("Car", Tool::Add(Vehicle::Car)),
    tool("Taxi", Tool::Add(Vehicle::Taxi)),
    tool("Police", Tool::Add(Vehicle::Police)),
    tool("Ambulance", Tool::Add(Vehicle::Ambulance)),
    tool("Fire engine", Tool::Add(Vehicle::Fire)),
    tool("Tow truck", Tool::Add(Vehicle::Tow)),
    tool("Van", Tool::Add(Vehicle::Van)),
    tool("Kart", Tool::Add(Vehicle::Kart)),
    tool("Boat", Tool::Add(Vehicle::Boat)),
    tool("Blue Rally", Tool::Add(Vehicle::Rally)),
    tool("Corvette", Tool::Add(Vehicle::Corvette)),
];

#[derive(Clone, Copy)]
struct Rect(usize, usize, usize, usize);

impl Rect {
    fn hit(self, at: (usize, usize)) -> bool {
        (self.0..self.0 + self.2).contains(&at.0) && (self.1..self.1 + self.3).contains(&at.1)
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    size: (usize, usize),
    board: Rect,
    tile: usize,
}

impl Layout {
    pub fn new((w, h): (usize, usize)) -> Self {
        let height_available = h.saturating_sub(BAR_HEIGHT + SHELF);
        // Keep the whole toy table visible, with room for its wooden frame.
        let tile =
            (w.saturating_sub(INSET * 2) / COLS).min(height_available.saturating_sub(24) / ROWS);
        let width = tile * COLS;
        let height = tile * ROWS;
        let top = BAR_HEIGHT + height_available.saturating_sub(height) / 2;
        Self {
            size: (w, h),
            board: Rect((w - width) / 2, top, width, height),
            tile,
        }
    }

    fn playable(self) -> bool {
        self.size.0 >= 535 && self.tile >= 9
    }

    fn toolbar_top(self) -> usize {
        self.size.1.saturating_sub(SHELF) + 4
    }

    fn picker(self) -> Rect {
        Rect(INSET, self.toolbar_top(), PICKER_WIDTH, BUTTON_HEIGHT)
    }

    fn picker_option(self, index: usize) -> Rect {
        let top = self
            .toolbar_top()
            .saturating_sub(PICKER_ROW * Mode::ALL.len() + 4);
        Rect(INSET, top + index * PICKER_ROW, PICKER_WIDTH, PICKER_ROW)
    }

    fn button(self, number: usize, count: usize) -> Rect {
        let left = INSET + PICKER_WIDTH + 10;
        let stride = self.size.0.saturating_sub(left + INSET - 4) / count;
        Rect(
            left + stride * number,
            self.toolbar_top(),
            stride.saturating_sub(4),
            BUTTON_HEIGHT,
        )
    }

    pub fn action(self, at: (usize, usize), mode: Mode, popup: bool) -> Option<Action> {
        if !self.playable() {
            return None;
        }
        if self.picker().hit(at) {
            return Some(Action::ToggleModes);
        }
        if popup {
            return Mode::ALL
                .into_iter()
                .enumerate()
                .find_map(|(i, mode)| self.picker_option(i).hit(at).then_some(Action::Mode(mode)));
        }
        let buttons = mode.buttons();
        buttons.iter().enumerate().find_map(|(i, button)| {
            self.button(i, buttons.len())
                .hit(at)
                .then_some(button.action)
        })
    }

    pub fn world_point(self, at: (usize, usize)) -> Option<Point> {
        (self.playable() && self.board.hit(at)).then(|| {
            Point(
                ((at.0 - self.board.0) * TILE as usize / self.tile) as i32,
                ((at.1 - self.board.1) * TILE as usize / self.tile) as i32,
            )
        })
    }

    fn sign_point(self, tile: usize) -> (i32, i32) {
        let (x, y) = self.point(center(tile));
        let offset = self.tile as i32 / 3;
        (x + offset, y - offset)
    }

    pub fn light_at(self, world: &World, (px, py): (usize, usize)) -> Option<usize> {
        let tolerance = (self.tile as i32 / 5).max(5) + 3;
        world
            .tiles
            .iter()
            .enumerate()
            .filter_map(|(index, tile)| {
                if tile.sign != Sign::Light {
                    return None;
                }
                let (x, y) = self.sign_point(index);
                let (dx, dy) = (px as i32 - x, py as i32 - y);
                (dx.abs() <= tolerance && dy.abs() <= tolerance)
                    .then_some((dx * dx + dy * dy, index))
            })
            .min()
            .map(|(_, index)| index)
    }

    fn point(self, at: Point) -> (i32, i32) {
        (
            self.board.0 as i32 + at.0 * self.tile as i32 / TILE,
            self.board.1 as i32 + at.1 * self.tile as i32 / TILE,
        )
    }
}

struct Paint<'a> {
    pixels: &'a mut [u32],
    size: (usize, usize),
    font: &'a mut Font,
    art: &'a super::art::Art,
}

impl Paint<'_> {
    fn rect(&mut self, rect: Rect, color: u32) {
        let Rect(x, y, w, h) = rect;
        if x >= self.size.0 {
            return;
        }
        let end_x = (x + w).min(self.size.0);
        for y in y..(y + h).min(self.size.1) {
            self.pixels[y * self.size.0 + x..y * self.size.0 + end_x].fill(color);
        }
    }

    fn box_at(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let left = x.max(0);
        let top = y.max(0);
        let width = (x + w - left).max(0);
        let height = (y + h - top).max(0);
        self.rect(
            Rect(left as usize, top as usize, width as usize, height as usize),
            color,
        );
    }

    fn dot(&mut self, x: i32, y: i32, color: u32) {
        if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y))
            && x < self.size.0
            && y < self.size.1
        {
            self.pixels[y * self.size.0 + x] = color;
        }
    }

    fn disk(&mut self, x: i32, y: i32, r: i32, color: u32) {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    self.dot(x + dx, y + dy, color);
                }
            }
        }
    }

    fn line(&mut self, (x, y): (i32, i32), (end_x, end_y): (i32, i32), color: u32) {
        let span = (end_x - x).abs().max((end_y - y).abs()).max(1);
        for k in 0..=span {
            self.dot(
                x + (end_x - x) * k / span,
                y + (end_y - y) * k / span,
                color,
            );
        }
    }

    fn text(&mut self, x: usize, y: usize, text: &str, px: u32, color: u32) -> Result<()> {
        Surface::new(self.pixels, self.size.0, self.size.1, self.size.0)?.draw_line(
            self.font,
            px,
            (x as i64, y as i64),
            text,
            color,
        )?;
        Ok(())
    }

    fn tile(&mut self, layout: Layout, world: &World, id: usize) {
        let tile = world.tiles[id];
        let (x, y) = layout.point(center(id));
        let n = layout.tile as i32;
        let ox = layout.board.0 as i32 + (id % COLS) as i32 * n;
        let oy = layout.board.1 as i32 + (id / COLS) as i32 * n;
        let variance = ((id * 17 + id / COLS * 3) % 5) as u32;
        let grass = 0x0085ad63 + variance * 0x00010201;
        let color = match tile.terrain {
            Terrain::Grass | Terrain::Trees => grass,
            Terrain::Park => 0x0091b66e + variance * 0x00010101,
            Terrain::Water => 0x005d9eb6 + variance * 0x00010101,
        };
        self.box_at(ox, oy, n, n, color);
        if tile.terrain == Terrain::Water {
            self.box_at(
                ox + n / 5 + (variance as i32 % 3),
                oy + n / 3,
                (n / 4).max(2),
                1,
                0x007db7c8,
            );
            self.box_at(ox + n / 2, oy + n * 3 / 4, (n / 4).max(2), 1, 0x0073aebf);
        }
        if tile.road {
            return;
        }
        if tile.terrain == Terrain::Trees || (tile.terrain == Terrain::Park && variance == 0) {
            for (dx, dy, r) in [(n / 6, -n / 7, n / 6), (-n / 5, n / 7, n / 5)] {
                self.disk(x + dx + 1, y + dy + 2, r, 0x005b824c);
                self.disk(x + dx, y + dy, r, 0x003b754e);
                self.disk(x + dx - 1, y + dy - 1, (r * 2 / 3).max(1), 0x00538a55);
            }
        } else if tile.terrain == Terrain::Park && variance == 2 {
            self.box_at(x - n / 4, y, n / 2, (n / 10).max(1), 0x00a67a47);
            self.box_at(x - n / 5, y + (n / 10).max(1), n / 3, 1, 0x00644934);
        } else if tile.terrain == Terrain::Grass && variance == 4 {
            self.box_at(x + n / 6, y + n / 5, (n / 9).max(1), 1, 0x00799c58);
        }
    }

    fn road(&mut self, layout: Layout, world: &World, id: usize) {
        if !world.tiles[id].road {
            return;
        }
        let (x, y) = layout.point(center(id));
        let n = layout.tile as i32;
        let half = (n * ROAD_HALF / TILE).max(2);
        let [north, east, south, west] = world.pavement(id);
        let left = if west { n / 2 } else { half };
        let right = if east { (n + 1) / 2 } else { half };
        let top = if north { n / 2 } else { half };
        let bottom = if south { (n + 1) / 2 } else { half };
        let edge = if world.tiles[id].terrain == Terrain::Water {
            0x00d8b390
        } else {
            ROAD_EDGE
        };
        self.box_at(x - left, y - half, left + right, half * 2, edge);
        self.box_at(x - half, y - top, half * 2, top + bottom, edge);
        let inset = 1 + i32::from(world.tiles[id].terrain == Terrain::Water && n >= 22);
        let road_l = left - if west { 0 } else { inset };
        let road_r = right - if east { 0 } else { inset };
        let road_t = top - if north { 0 } else { inset };
        let road_b = bottom - if south { 0 } else { inset };
        self.box_at(
            x - road_l,
            y - half + inset,
            road_l + road_r,
            2 * (half - inset),
            ASPHALT,
        );
        self.box_at(
            x - half + inset,
            y - road_t,
            2 * (half - inset),
            road_t + road_b,
            ASPHALT,
        );
        let arms = [north, east, south, west]
            .into_iter()
            .filter(|&arm| arm)
            .count();
        let mark = (n / 7).max(1);
        let lane_width = (n / 28).max(1);
        if arms < 3 && north && south {
            self.box_at(x, y - mark, lane_width, 2 * mark, STRIPE);
        } else if arms < 3 && east && west {
            self.box_at(x - mark, y, 2 * mark, lane_width, STRIPE);
        } else if arms >= 2 {
            for (yes, dx, dy) in [(north, 0, -1), (east, 1, 0), (south, 0, 1), (west, -1, 0)] {
                if yes {
                    let dist = half + (n / 24).max(1);
                    self.box_at(
                        x + dx * dist - if dx != 0 { mark / 2 } else { 0 },
                        y + dy * dist - if dy != 0 { mark / 2 } else { 0 },
                        if dx != 0 { mark } else { lane_width },
                        if dy != 0 { mark } else { lane_width },
                        STRIPE,
                    );
                }
            }
        }
    }

    fn house(&mut self, layout: Layout, world: &World) {
        let home = world.home as usize;
        if world.cars.iter().all(Option::is_none) || !world.tiles[home].road {
            return;
        }
        let n = layout.tile as i32;
        let (road_x, road_y) = layout.point(center(home));
        let Some((_, (dx, dy))) = [(0, -1), (1, 0), (0, 1), (-1, 0)]
            .into_iter()
            .enumerate()
            .find(|&(d, _)| {
                neighbor(home, d).is_some_and(|tile| {
                    !world.tiles[tile].road && world.tiles[tile].terrain != Terrain::Water
                })
            })
        else {
            return;
        };
        let (x, y) = (road_x + dx * n, road_y + dy * n);
        let porch = n / 8;
        self.box_at(
            x.min(road_x) - porch,
            y.min(road_y) - porch,
            (x - road_x).abs() + porch * 2,
            (y - road_y).abs() + porch * 2,
            0x00d2c7a9,
        );
        self.box_at(x - n / 3 + 2, y - n / 4 + 3, 2 * n / 3, n / 2, 0x00577c52);
        self.box_at(x - n / 3, y - n / 4, 2 * n / 3, 3 * n / 5, 0x00f0dbac);
        self.box_at(x - n / 3 - 1, y - n / 3, 2 * n / 3 + 2, n / 2, 0x00b9533e);
        self.box_at(
            x - n / 3 - 1,
            y - n / 3,
            2 * n / 3 + 2,
            (n / 9).max(1),
            0x00db7655,
        );
        self.box_at(x - n / 10, y + n / 6, n / 5, (n / 6).max(1), 0x00655147);
        self.box_at(
            x + n / 6,
            y - n / 3 - 1,
            (n / 9).max(2),
            (n / 5).max(2),
            0x00694c42,
        );
    }

    fn signs(&mut self, layout: Layout, world: &World) {
        let n = layout.tile as i32;
        for (id, tile) in world.tiles.iter().enumerate() {
            if tile.sign == Sign::None {
                continue;
            }
            if tile.sign == Sign::Block {
                let (x, y) = layout.point(center(id));
                let [north, east, south, west] = world.pavement(id);
                let heading = if (east || west) && !north && !south {
                    8
                } else {
                    0
                };
                self.image((x, y), n, &self.art.roadblock, heading, 24);
                continue;
            }
            let (x, y) = layout.sign_point(id);
            let r = (n / 6).max(2);
            self.box_at(x, y, 1, r + 3, 0x00292e25);
            if tile.sign == Sign::Stop {
                self.disk(x, y, r, CREAM);
                self.disk(x, y, r - 1, 0x00b83d35);
                self.box_at(x - (r / 2), y, r.max(2), 1, CREAM);
            } else {
                self.box_at(x - r - 1, y - r, r * 2 + 3, r * 2 + 1, 0x00292e25);
                let (vertical, horizontal) = if tile.light_vertical() {
                    (0x0099e46d, 0x00ec6656)
                } else {
                    (0x00ec6656, 0x0099e46d)
                };
                self.disk(x - r / 2 - 1, y, (r / 2).max(1), vertical);
                self.disk(x + r / 2 + 1, y, (r / 2).max(1), horizontal);
            }
        }
    }

    fn sprite(&mut self, x: i32, y: i32, n: i32, kind: Vehicle, heading: u8) {
        let (pixels, half_width) = if kind == Vehicle::Boat {
            (&self.art.boat[..], self.art.boat_half_width)
        } else {
            let slot = kind as usize - usize::from(kind as u8 > Vehicle::Boat as u8);
            let pixels = &self.art.vehicles[slot * 48 * 48 * 4..][..48 * 48 * 4];
            (pixels, self.art.vehicle_half_width)
        };
        self.image((x, y), n, pixels, heading, half_width);
    }

    fn image(&mut self, (x, y): (i32, i32), n: i32, pixels: &[u8], heading: u8, half_width: i32) {
        let Point(sin, reverse_cos) = HEADINGS[heading as usize];
        let radius = n * 3 / 4;
        let left = (-radius).max(-x);
        let right = radius.min(self.size.0 as i32 - 1 - x);
        let top = (-radius).max(-y);
        let bottom = radius.min(self.size.1 as i32 - 1 - y);
        // Step through rotated source coordinates in fixed point. Scaling
        // once per sprite avoids two integer divisions for every pixel.
        let du = -reverse_cos * 48 * SPRITE_UNIT / (TILE * n);
        let dv = sin * 48 * SPRITE_UNIT / (TILE * n);
        for sy in top..=bottom {
            let u_origin = sy * dv;
            let v_origin = sy * du;
            let (start, end) = Self::clip_sprite_row(left, right, u_origin, du, half_width);
            let (start, end) = Self::clip_sprite_row(start, end, v_origin, -dv, 24);
            let mut u = start * du + u_origin;
            let mut v = v_origin - start * dv;
            let row = (y + sy) as usize * self.size.0;
            for sx in start..=end {
                let source_x = 24 + u / SPRITE_UNIT;
                let source_y = 24 + v / SPRITE_UNIT;
                u += du;
                v -= dv;
                let rgba = &pixels[(source_y * 48 + source_x) as usize * 4..][..4];
                if rgba[3] == 0 {
                    continue;
                }
                let index = row + (x + sx) as usize;
                if rgba[3] == 255 {
                    self.pixels[index] = u32::from_be_bytes([0, rgba[0], rgba[1], rgba[2]]);
                    continue;
                }
                let bg = self.pixels[index];
                let alpha = u32::from(rgba[3]);
                let mut result = 0;
                for (i, shift) in [16, 8, 0].into_iter().enumerate() {
                    let channel =
                        (u32::from(rgba[i]) * alpha + ((bg >> shift) & 255) * (255 - alpha) + 127)
                            / 255;
                    result |= channel << shift;
                }
                self.pixels[index] = result;
            }
        }
    }

    fn clip_sprite_row(left: i32, right: i32, origin: i32, step: i32, half: i32) -> (i32, i32) {
        let low = -(half + 1) * SPRITE_UNIT + 1;
        // Integer division truncates toward zero. Include the fractional
        // range of the edge texels, and cap the positive edge at texel 47.
        let high = (half + 1).min(24) * SPRITE_UNIT - 1;
        if step == 0 {
            return if (low..=high).contains(&origin) {
                (left, right)
            } else {
                (1, 0)
            };
        }
        let (low, high) = if step > 0 {
            (low - origin, high - origin)
        } else {
            (origin - high, origin - low)
        };
        let step = step.abs();
        (
            left.max(-(-low).div_euclid(step)),
            right.min(high.div_euclid(step)),
        )
    }

    fn boats(&mut self, layout: Layout, world: &World) {
        let n = layout.tile as i32;
        for (id, boat) in world.cars.iter().enumerate() {
            let Some(boat) = boat.filter(|car| car.kind == Vehicle::Boat) else {
                continue;
            };
            let (x, y) = layout.point(boat.pos);
            if boat.speed != 0 && !boat.paused {
                let Point(dx, dy) =
                    HEADINGS[boat.heading as usize].scale(i32::from(boat.speed.signum()) * TILE);
                let tail = Point(x, y).sub(Point(dx, dy).scale(n / 4));
                let length = n * (8 + (world.tick / 4 % 3) as i32) / 20;
                for side in [-1, 1] {
                    let edge = Point(-dy, dx).scale(side * n / 5);
                    let start = tail.add(edge.scale(TILE / 2));
                    let end = Point(x, y).sub(Point(dx, dy).scale(length)).add(edge);
                    self.line((start.0, start.1), (end.0, end.1), 0x00b4e8e8);
                }
            }
            if id == world.driver as usize {
                let r = (n * 7 / 20).max(3);
                self.disk(x, y, r + 2, GOLD);
                self.disk(x, y, r, 0x00265a73);
            }
            self.sprite(x, y, (n * 4 / 5).max(8), boat.kind, boat.heading);
        }
    }

    fn cars(&mut self, layout: Layout, world: &World) {
        let n = layout.tile as i32;
        for car in world.cars.iter().flatten() {
            if matches!(car.job, Job::Manual | Job::Winch)
                && let Some(wreck) = world.cars[car.target as usize]
            {
                self.line(layout.point(car.pos), layout.point(wreck.pos), GOLD);
            }
        }
        for (id, car) in world.cars.iter().enumerate() {
            let Some(car) = car else { continue };
            let (x, y) = layout.point(car.pos);
            let r = (n * 7 / 20).max(3);
            if car.kind == Vehicle::Boat {
                // Keep submerged boats locatable without covering traffic on the deck.
                if car.pos.tile().is_some_and(|t| world.tiles[t].road) {
                    let radius = (n / 9).max(2);
                    if id == world.driver as usize {
                        self.disk(x, y, radius + 2, GOLD);
                    }
                    self.disk(x, y, radius, 0x00265a73);
                    self.disk(x, y, radius - 1, 0x008fe2ed);
                }
            } else {
                if id == world.driver as usize {
                    self.disk(x, y, r + 2, GOLD);
                    self.disk(x, y, r, 0x004c4a3f);
                } else {
                    self.disk(x + 1, y + 1, r - 1, 0x003b4037);
                }
                self.sprite(x, y, (n * 5 / 6).max(9), car.kind, car.heading);
            }
            if car.job.rescue() {
                let flash = if (world.tick / 6).is_multiple_of(2) {
                    GOLD
                } else {
                    0x00b56a2d
                };
                self.disk(x + r, y - r, (n / 8).max(3), 0x0043342b);
                self.disk(x + r, y - r, (n / 10).max(2), flash);
            } else if car.wreck {
                let marker = (n / 8).max(3);
                let (mx, my) = (x + r, y - r);
                self.disk(mx, my, marker, 0x00bc4d34);
                self.box_at(mx, my - 2, 1, 3, CREAM);
                self.dot(mx, my + 2, CREAM);
            } else if car.paused {
                self.box_at(x + r - 2, y - r - 2, 6, 6, HEADER);
                self.box_at(x + r - 1, y - r - 1, 1, 4, CREAM);
                self.box_at(x + r + 1, y - r - 1, 1, 4, CREAM);
            }
        }
    }

    fn controls(&mut self, layout: Layout, window: &Window) -> Result<()> {
        let mode = window.tool.mode();
        let picker = layout.picker();
        let Rect(x, y, w, h) = picker;
        self.rect(picker, HEADER);
        self.text(x + 12, y + 22, mode.label(), 15, CREAM)?;
        for i in 0..4 {
            self.rect(Rect(x + w - 17 + i, y + h / 2 - 1 + i, 9 - i * 2, 1), CREAM);
        }
        let buttons = mode.buttons();
        for (index, button) in buttons.iter().enumerate() {
            let rect = layout.button(index, buttons.len());
            let active = match button.action {
                Action::Tool(tool) => tool == window.tool,
                Action::Dispatch => {
                    matches!(window.world.rescue_job(), Some(Job::Dispatch | Job::Winch))
                }
                _ => false,
            };
            let hovered = matches!(button.action, Action::Tool(Tool::Add(kind)) if window.hover_vehicle == Some(kind));
            let pressed = window.pressed == Some(button.action);
            let bg = if active {
                HEADER
            } else if pressed || hovered {
                0x00d6c3a1
            } else {
                0x00e1d4b9
            };
            self.rect(rect, bg);
            let Rect(x, y, w, h) = rect;
            if let Action::Tool(Tool::Add(kind)) = button.action {
                self.sprite((x + w / 2) as i32, (y + h / 2) as i32, 29, kind, 5);
            } else {
                let label = button.label;
                let mut font_size = 14;
                let mut width = (self.font.measure(font_size, label)?.max(0) as usize).div_ceil(64);
                while width + 6 > w && font_size > 8 {
                    font_size -= 1;
                    width = (self.font.measure(font_size, label)?.max(0) as usize).div_ceil(64);
                }
                self.text(
                    x + w.saturating_sub(width) / 2,
                    y + 22,
                    label,
                    font_size,
                    if active { CREAM } else { INK },
                )?;
            }
        }
        if let Some(focus) = window.mode_popup {
            let Rect(x, y, w, _) = layout.picker_option(0);
            self.rect(
                Rect(x - 1, y - 1, w + 2, PICKER_ROW * Mode::ALL.len() + 2),
                HEADER,
            );
            for (i, mode) in Mode::ALL.into_iter().enumerate() {
                let row = layout.picker_option(i);
                let active = mode == focus;
                self.rect(row, if active { HEADER } else { PAPER });
                self.text(
                    row.0 + 12,
                    row.1 + 19,
                    mode.label(),
                    14,
                    if active { CREAM } else { INK },
                )?;
            }
        }
        Ok(())
    }
}

pub fn draw(window: &Window, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let layout = Layout::new(window.size);
    let (w, h) = window.size;
    let mut paint = Paint {
        pixels,
        size: window.size,
        art: &window.art,
        font,
    };
    paint.pixels.fill(PAPER);
    if !layout.playable() {
        paint.text(
            19,
            57,
            "Make the window larger to see the toy table.",
            16,
            INK,
        )?;
        return window.menu.paint(MENUS, paint.pixels, w, h, paint.font);
    }
    let (x, y, map_w, map_h) = (
        layout.board.0,
        layout.board.1,
        layout.board.2,
        layout.board.3,
    );
    paint.rect(Rect(x - 7, y - 6, map_w + 14, map_h + 15), 0x00be9b68);
    paint.rect(Rect(x - 6, y - 6, map_w + 12, map_h + 12), 0x00d0ae77);
    paint.rect(Rect(x - 2, y - 2, map_w + 4, map_h + 4), 0x00788858);
    for id in 0..CELLS {
        paint.tile(layout, &window.world, id);
    }
    paint.boats(layout, &window.world);
    for id in 0..CELLS {
        paint.road(layout, &window.world, id);
    }
    paint.house(layout, &window.world);
    paint.cars(layout, &window.world);
    paint.signs(layout, &window.world);
    paint.controls(layout, window)?;
    let rescue = match window.world.rescue_job() {
        Some(Job::Dispatch) => Some("Tow truck on the way."),
        Some(Job::Winch) => Some("Tow truck winching a wreck off the road."),
        Some(Job::Depart) => Some("Tow truck heading back."),
        _ => None,
    };
    let mut status = window.notice.or(rescue).unwrap_or(window.tool.tip());
    if window.notice.is_none()
        && rescue.is_none()
        && window.tool == Tool::Drive
        && let Some(Some(car)) = window.world.cars.get(window.world.driver as usize)
    {
        status = if car.wreck {
            "Wrecked vehicle. Click another car to drive it, or send a tow."
        } else if car.paused {
            "Your vehicle is paused. Right-click it to resume."
        } else {
            status
        };
        let label = CARS[car.kind as usize].label;
        let width = (paint.font.measure(13, label)?.max(0) as usize).div_ceil(64);
        paint.text(w.saturating_sub(width + INSET), h - 12, label, 13, MUTED)?;
    }
    if let Tool::Add(selected) = window.tool {
        let kind = window.hover_vehicle.unwrap_or(selected);
        let label = CARS[kind as usize].label;
        let width = (paint.font.measure(14, label)?.max(0) as usize).div_ceil(64);
        paint.text(w.saturating_sub(width + INSET), h - 12, label, 14, INK)?;
    }
    if w >= 760 && window.tool == Tool::Drive && window.notice.is_none() && rescue.is_none() {
        let hint = if window
            .world
            .cars
            .get(window.world.driver as usize)
            .is_some_and(|car| car.is_some_and(|car| car.kind == Vehicle::Tow))
        {
            "Arrows drive · Space hooks"
        } else {
            "Arrows drive"
        };
        let width = (paint.font.measure(13, hint)?.max(0) as usize).div_ceil(64);
        paint.text(
            w.saturating_sub(width + INSET + 95),
            h - 12,
            hint,
            13,
            MUTED,
        )?;
    }
    paint.text(INSET, h - 12, status, 14, MUTED)?;
    window.menu.paint(MENUS, paint.pixels, w, h, paint.font)
}
