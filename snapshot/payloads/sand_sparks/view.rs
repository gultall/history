//! Layout shared by rendering and pointer hit testing.
#[path = "effects.rs"]
mod effects;
use super::world::{HEIGHT, Kind, Scene, WIDTH, World};
use super::{Action, PREVIEW_H, PREVIEW_W, Rect, SCENE_CARDS, Window};
use crate::app_menu::{BAR_HEIGHT, fill};
use gultall_text::{Font, Surface};

const PANEL: u32 = 0x001b2637;
const EDGE: u32 = 0x0038475f;
const CARD: u32 = 0x00263348;
const ACTIVE: u32 = 0x00443c30;
const GOLD: u32 = 0x00ffd58a;
const INK: u32 = 0x00f3f5fa;
const MUTED: u32 = 0x0099abc2;
const MARGIN: usize = 12;
const GAP: usize = 5;
const TOOL_COUNT: usize = Kind::MATERIALS.len();
const TOOL_ROWS: usize = TOOL_COUNT.div_ceil(2);

pub(super) struct Layout {
    pub(super) tools: [Rect; TOOL_COUNT],
    pub(super) actions: [Rect; 4],
    pub(super) canvas: Rect,
    sidebar: Rect,
    viewport: Rect,
    pub(super) footer: usize,
    pub(super) cards: [Rect; SCENE_CARDS],
    pub(super) back: Rect,
}

fn row<const N: usize>(
    width: usize,
    y: usize,
    columns: usize,
    height: usize,
    max_width: usize,
) -> [Rect; N] {
    let space = width.saturating_sub(2 * MARGIN + (columns - 1) * GAP);
    let tile = (space / columns).min(max_width);
    let left = (width.saturating_sub(columns * tile + (columns - 1) * GAP)) / 2;
    core::array::from_fn(|i| Rect {
        x: left + (i % columns) * (tile + GAP),
        y: y + (i / columns) * (height + GAP),
        w: tile,
        h: height,
    })
}

impl Layout {
    pub(super) fn new((w, h): (usize, usize)) -> Self {
        let sidebar_width = if w >= 550 { 208 } else { 154 };
        let sidebar_width = sidebar_width.min(w);
        let sidebar = Rect {
            x: w - sidebar_width,
            y: BAR_HEIGHT,
            w: sidebar_width,
            h: h.saturating_sub(BAR_HEIGHT),
        };
        let control_height = 30;
        let reserved = 3 * MARGIN + 2 * control_height + TOOL_ROWS * GAP;
        let tool_height = (sidebar.h.saturating_sub(reserved) / TOOL_ROWS).clamp(23, 53);
        let mut tools = row::<TOOL_COUNT>(sidebar.w, BAR_HEIGHT + MARGIN, 2, tool_height, 114);
        let last = TOOL_COUNT - 1;
        tools[last].w = 2 * tools[last].w + GAP;
        let mut controls = row::<4>(
            sidebar.w,
            tools[last].bottom() + MARGIN,
            2,
            control_height,
            114,
        );
        for r in tools.iter_mut().chain(&mut controls) {
            r.x += sidebar.x;
        }
        let top = BAR_HEIGHT + MARGIN;
        let viewport = Rect {
            x: MARGIN,
            y: top,
            w: sidebar.x.saturating_sub(2 * MARGIN),
            h: h.saturating_sub(top + 29),
        };
        let card_columns = if w >= 470 { 3 } else { 2 };
        let card_top = BAR_HEIGHT + 56;
        let card_rows = SCENE_CARDS.div_ceil(card_columns);
        let card_height = (h.saturating_sub(card_top + MARGIN + (card_rows - 1) * GAP) / card_rows)
            .clamp(28, 112);
        Self {
            tools,
            actions: controls,
            canvas: viewport.fit(12, 7),
            sidebar,
            viewport,
            footer: h.saturating_sub(10),
            cards: row(w, card_top, card_columns, card_height, 210),
            back: Rect {
                x: MARGIN,
                y: BAR_HEIGHT + 10,
                w: 78,
                h: 35,
            },
        }
    }

    pub(super) fn cell(&self, at: (usize, usize)) -> Option<(usize, usize)> {
        Self::cell_at(self.canvas, at)
    }

    fn cell_at(r: Rect, at: (usize, usize)) -> Option<(usize, usize)> {
        r.contains(at)
            .then(|| ((at.0 - r.x) * WIDTH / r.w, (at.1 - r.y) * HEIGHT / r.h))
    }
}

const GLYPHS: [[u16; 9]; TOOL_COUNT] = [
    [
        0,
        0,
        0,
        0b000010000,
        0b001010100,
        0b000111010,
        0b011111100,
        0b111111111,
        0,
    ],
    [
        0b000010000,
        0b000010000,
        0b000111000,
        0b001111100,
        0b011111110,
        0b011111110,
        0b011111110,
        0b001111100,
        0b000111000,
    ],
    [
        0,
        0b000111100,
        0b001111110,
        0b011111111,
        0b111111111,
        0b111111111,
        0b111111111,
        0b011111110,
        0,
    ],
    [
        0,
        0b001111100,
        0b011111110,
        0b111111111,
        0b111111111,
        0b011111110,
        0b111111110,
        0b001111100,
        0,
    ],
    [
        0,
        0b000001110,
        0b000011110,
        0b000111100,
        0b001111100,
        0b011111000,
        0b011110000,
        0b011100000,
        0,
    ],
    [
        0b000010000,
        0b000010000,
        0b010010100,
        0b001011000,
        0b000111000,
        0b001111100,
        0b001111100,
        0b001111100,
        0b001111100,
    ],
    [
        0b000010000,
        0b000010000,
        0b000110100,
        0b001111100,
        0b001111110,
        0b011111110,
        0b011111110,
        0b001111100,
        0b000111000,
    ],
    [
        0,
        0b000111000,
        0b001111100,
        0b001111100,
        0b011111110,
        0b011111110,
        0b011111111,
        0b111111111,
        0,
    ],
    [
        0b000111000,
        0b001101100,
        0b011010110,
        0b001101100,
        0b000111000,
        0b000010000,
        0b001010100,
        0b000111000,
        0b000010000,
    ],
    [
        0b000111000,
        0b001000100,
        0b001111100,
        0b011111110,
        0b011000110,
        0b011010110,
        0b011111110,
        0b001111100,
        0b000000000,
    ],
    [
        0b000000000,
        0b000000000,
        0b000011000,
        0b000111100,
        0b001111100,
        0b011111110,
        0b111101111,
        0b111111111,
        0b011111110,
    ],
    [16, 16, 56, 511, 254, 124, 108, 198, 130],
    [68, 238, 124, 511, 511, 254, 124, 16, 56],
];

fn water_opacity(distance: usize) -> u32 {
    [112, 216].get(distance).copied().unwrap_or(256)
}

fn blend(background: u32, color: u32, opacity: u32) -> u32 {
    let inverse = 256 - opacity;
    let red_blue = ((background & 0x00ff00ff) * inverse + (color & 0x00ff00ff) * opacity) >> 8;
    let green = ((background & 0x0000ff00) * inverse + (color & 0x0000ff00) * opacity) >> 8;
    (red_blue & 0x00ff00ff) | (green & 0x0000ff00)
}

pub(super) struct Painter<'a> {
    pub(super) pixels: &'a mut [u32],
    pub(super) size: (usize, usize),
    pub(super) font: &'a mut Font,
}

impl Painter<'_> {
    fn rect(&mut self, r: Rect, color: u32) {
        fill(self.pixels, self.size.0, (r.x, r.y, r.w, r.h), color);
    }

    fn line(&mut self, x: usize, y: usize, text: &str, px: u32, color: u32) -> crate::Result<()> {
        Surface::new(self.pixels, self.size.0, self.size.1, self.size.0)?.draw_line(
            self.font,
            px,
            (x as i64, y as i64),
            text,
            color,
        )?;
        Ok(())
    }

    fn centered(
        &mut self,
        r: Rect,
        y: usize,
        text: &str,
        px: u32,
        color: u32,
    ) -> crate::Result<()> {
        let mut measure = (self.font.measure(px, text)?.max(0) as usize).div_ceil(64);
        let px = if measure + 4 > r.w && px > 12 {
            measure = (self.font.measure(12, text)?.max(0) as usize).div_ceil(64);
            12
        } else {
            px
        };
        if measure + 2 <= r.w {
            self.line(r.x + (r.w - measure) / 2, y, text, px, color)?;
        }
        Ok(())
    }

    fn border(&mut self, r: Rect, selected: bool, hovered: bool) {
        self.rect(
            r,
            if selected {
                GOLD
            } else if hovered {
                MUTED
            } else {
                EDGE
            },
        );
        self.rect(r.inset(1), if selected { ACTIVE } else { CARD });
    }

    fn field(&mut self, r: Rect, world: &World) {
        if r.w == 0 || r.h == 0 {
            return;
        }
        let width = self.size.0;
        let columns: [usize; WIDTH] = core::array::from_fn(|x| ((x + 1) * r.w).div_ceil(WIDTH));
        let mut previous_y = usize::MAX;
        let mut colors = [0; WIDTH];
        let mut edges = [[false; 4]; WIDTH];
        let mut vertical_edges = false;
        for dy in 0..r.h {
            let y = dy * HEIGHT / r.h;
            let start = (r.y + dy) * width + r.x;
            if y == previous_y && !vertical_edges {
                self.pixels
                    .copy_within(start - width..start - width + r.w, start);
                continue;
            }
            if y != previous_y && r.w >= WIDTH {
                for x in 0..WIDTH {
                    colors[x] = world.color(x, y);
                    edges[x] = world.water_edges(x, y);
                }
                vertical_edges = edges.iter().any(|edge| edge[2] || edge[3]);
            }
            let row = &mut self.pixels[start..start + r.w];
            if r.w < WIDTH {
                for (dx, pixel) in row.iter_mut().enumerate() {
                    *pixel = world.color(dx * WIDTH / r.w, y);
                }
            } else {
                let top = (y * r.h).div_ceil(HEIGHT);
                let bottom = ((y + 1) * r.h).div_ceil(HEIGHT);
                let mut from = 0;
                for (x, to) in columns.into_iter().enumerate() {
                    let span = &mut row[from..to];
                    from = to;
                    let [left, right, upper, lower] = edges[x];
                    let color = colors[x];
                    if !left && !right && !upper && !lower {
                        span.fill(color);
                        continue;
                    }
                    let vertical = if upper { water_opacity(dy - top) } else { 256 };
                    let vertical = if lower {
                        vertical.min(water_opacity(bottom - 1 - dy))
                    } else {
                        vertical
                    };
                    let last = span.len() - 1;
                    let sky = World::sky(y);
                    for (dx, pixel) in span.iter_mut().enumerate() {
                        let horizontal = if left { water_opacity(dx) } else { 256 };
                        let horizontal = if right {
                            horizontal.min(water_opacity(last - dx))
                        } else {
                            horizontal
                        };
                        // Keep thin drips visible while rounding the open edges of the water.
                        let opacity = (horizontal * vertical / 256).max(88);
                        *pixel = blend(sky, color, opacity);
                    }
                }
            }
            previous_y = y;
        }
        for (x, y, kind, age) in world.animations() {
            effects::draw(kind, age, x, y, |x, y, color| {
                if !(0..WIDTH as isize).contains(&x) || !(0..HEIGHT as isize).contains(&y) {
                    return;
                }
                let left = (x as usize * r.w).div_ceil(WIDTH);
                let top = (y as usize * r.h).div_ceil(HEIGHT);
                let bottom = ((y as usize + 1) * r.h).div_ceil(HEIGHT);
                for row in top..bottom {
                    let start = (r.y + row) * width + r.x;
                    self.pixels[start + left..start + columns[x as usize]].fill(color);
                }
            });
        }
    }

    fn preview(&mut self, r: Rect, pixels: &[u32]) {
        for dy in 0..r.h {
            let start = (r.y + dy) * self.size.0 + r.x;
            let y = dy * PREVIEW_H / r.h;
            for (dx, pixel) in self.pixels[start..start + r.w].iter_mut().enumerate() {
                *pixel = pixels[y * PREVIEW_W + dx * PREVIEW_W / r.w];
            }
        }
    }

    fn outline(&mut self, r: Rect, color: u32) {
        self.rect(Rect { h: 1, ..r }, color);
        self.rect(
            Rect {
                y: r.bottom().saturating_sub(1),
                h: 1,
                ..r
            },
            color,
        );
        self.rect(Rect { w: 1, ..r }, color);
        self.rect(
            Rect {
                x: r.x + r.w.saturating_sub(1),
                w: 1,
                ..r
            },
            color,
        );
    }

    fn scenes(&mut self, window: &Window, layout: &Layout) -> crate::Result<()> {
        self.border(layout.back, false, window.hover(Action::Back, layout));
        self.centered(layout.back, layout.back.y + 23, "Back", 16, INK)?;
        self.line(104, layout.back.y + 23, "Starter scenes", 16, INK)?;
        for (i, &r) in layout.cards.iter().enumerate() {
            let picture = Rect { h: r.h - 24, ..r }.inset(4).fit(12, 7);
            self.border(r, false, window.hover(Action::Card(i), layout));
            self.preview(picture, &window.previews[i]);
            let label = Scene::ALL
                .get(i)
                .map_or("Blank Canvas", |scene| scene.label());
            self.centered(r, r.bottom() - 7, label, 16, INK)?;
        }
        Ok(())
    }

    pub(super) fn draw(&mut self, window: &Window) -> crate::Result<()> {
        self.pixels.fill(PANEL);
        let layout = Layout::new(self.size);
        self.content(window, &layout)?;
        window.menu.paint(
            window.menus(),
            self.pixels,
            self.size.0,
            self.size.1,
            self.font,
        )
    }

    fn content(&mut self, window: &Window, layout: &Layout) -> crate::Result<()> {
        if !window.interactive() {
            return self.centered(
                Rect {
                    w: self.size.0,
                    ..Rect::default()
                },
                self.size.1 / 2,
                "Make the window bigger",
                16,
                INK,
            );
        }
        if window.scenes_open {
            return self.scenes(window, layout);
        }
        self.rect(layout.sidebar, 0x00202c3e);
        self.rect(
            Rect {
                w: 1,
                ..layout.sidebar
            },
            EDGE,
        );
        for (i, (&r, kind)) in layout.tools.iter().zip(Kind::MATERIALS).enumerate() {
            let selected = window.material == kind && !window.eraser;
            let source = selected && window.source;
            self.border(r, selected, window.hover(Action::Material(i), layout));
            let compact = r.h < 28;
            let scale = if r.h < 38 { 1 } else { 2 };
            let icon_x = r.x + r.w.saturating_sub(9 * scale) / 2;
            for (y, mask) in GLYPHS[i].iter().enumerate() {
                for x in 0..9 {
                    if !compact && mask & (1 << (8 - x)) != 0 {
                        let color = kind.color() - if (x + y) % 3 == 0 { 0x000c0b09 } else { 0 };
                        self.rect(
                            Rect {
                                x: icon_x + x * scale,
                                y: r.y + if r.h <= 38 { 3 } else { 7 } + y * scale,
                                w: scale,
                                h: scale,
                            },
                            color,
                        );
                    }
                }
            }
            let label = if source {
                if kind == Kind::Water {
                    "Spring"
                } else {
                    "Lava Vent"
                }
            } else if kind == Kind::BackpackSeed && r.w < 80 {
                "Pack Seed"
            } else {
                kind.label()
            };
            self.centered(
                r,
                if compact {
                    r.y + (r.h + 9) / 2
                } else {
                    r.bottom() - 6
                },
                label,
                if compact { 12 } else { 15 },
                if source { GOLD } else { INK },
            )?;
        }
        for (&r, action) in layout.actions.iter().zip(Action::CONTROLS) {
            let (label, selected, enabled) = window.control(action);
            self.border(r, selected, enabled && window.hover(action, layout));
            self.centered(r, r.y + 20, label, 15, if enabled { INK } else { MUTED })?;
        }
        let canvas = layout.canvas;
        if canvas.w != 0 && canvas.h != 0 {
            self.rect(
                Rect {
                    x: canvas.x - 1,
                    y: canvas.y - 1,
                    w: canvas.w + 2,
                    h: canvas.h + 2,
                },
                EDGE,
            );
            self.draw_canvas(window, canvas);
        }
        let note = window.note.unwrap_or_else(|| window.tip());
        self.centered(layout.viewport, layout.footer, note, 14, MUTED)
    }

    pub(super) fn draw_canvas(&mut self, window: &Window, canvas: Rect) {
        self.field(canvas, &window.world);
        if let Some((x, y)) = window.pointer.and_then(|p| Layout::cell_at(canvas, p)) {
            let radius = window.radius() as usize;
            let left = (x.saturating_sub(radius) * canvas.w).div_ceil(WIDTH);
            let top = (y.saturating_sub(radius) * canvas.h).div_ceil(HEIGHT);
            let right = ((x + radius + 1).min(WIDTH) * canvas.w).div_ceil(WIDTH);
            let bottom = ((y + radius + 1).min(HEIGHT) * canvas.h).div_ceil(HEIGHT);
            self.outline(
                Rect {
                    x: canvas.x + left,
                    y: canvas.y + top,
                    w: (right - left).max(1),
                    h: (bottom - top).max(1),
                },
                GOLD,
            );
        }
    }
}
