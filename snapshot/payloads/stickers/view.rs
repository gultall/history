use super::*;
type Rect = (usize, usize, usize, usize);
const INK: u32 = 0x25314e;
const SUN: u32 = 0xffd54a;
const WHITE: u32 = 0xffffff;
const TOOLS: [(Action, &str); 8] = [
    (New, "New"),
    (Undo, "Undo"),
    (Text, "ABC"),
    (Shrink, "Smaller"),
    (Grow, "Bigger"),
    (Flip, "Flip"),
    (Delete, "Delete"),
    (Save, "Save PNG"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub width: usize,
    pub height: usize,
}

fn inside((x, y, w, h): Rect, (u, v): (usize, usize)) -> bool {
    (x..x + w).contains(&u) && (y..y + h).contains(&v)
}
impl Layout {
    pub fn caption(self) -> PixelRect {
        let t = self.tray();
        let width = self.width.saturating_sub(t + 272);
        if width < 212 {
            dialog_paint::rect(t + 4, 90, self.width.saturating_sub(t + 8), 32)
        } else {
            dialog_paint::rect(t + 4, self.height.saturating_sub(38), width, 32)
        }
    }
    fn tray(self) -> usize {
        (self.width / 4).clamp(128, 200)
    }
    fn paper(self) -> Rect {
        let left = self.tray() + 10;
        let w = self.width.saturating_sub(left + 10);
        let h = self.height.saturating_sub(136);
        let pw = w.min(h * W / H);
        let ph = pw * H / W;
        (left + (w - pw) / 2, 90 + (h - ph) / 2, pw, ph)
    }
    pub fn page_at(self, at: (usize, usize)) -> Option<Point> {
        let r = self.paper();
        inside(r, at).then(|| {
            (
                ((at.0 - r.0) * W / r.2) as i32,
                ((at.1 - r.1) * H / r.3) as i32,
            )
        })
    }
    fn controls(self, s: &Window, mut add: impl FnMut(Rect, Action)) {
        let w = self.width / 8;
        for (i, (a, _)) in TOOLS.iter().enumerate() {
            add((i * w + 3, 28, w.saturating_sub(5), 54), *a)
        }
        let t = self.tray();
        add((5, 90, 32, 36), Prev);
        add((t - 37, 90, 32, 36), Next);
        let h = self.height.saturating_sub(179) / 3;
        for i in s.first..s.sheet_end(s.first) {
            let j = i - s.first;
            add(
                (
                    6 + j % 2 * (t / 2 - 2),
                    131 + j / 2 * h,
                    t / 2 - 8,
                    h.saturating_sub(5),
                ),
                Tile(i),
            )
        }
        let y = self.height.saturating_sub(38);
        for (i, c) in COLORS.iter().enumerate() {
            add((5 + i * (t / 6), y, t / 6 - 4, 32), Color(*c))
        }
        let step = self.width.saturating_sub(t).min(264) / 4;
        for (i, scene) in [Scene::Paper, Scene::Road, Scene::Sky, Scene::Snow]
            .iter()
            .enumerate()
        {
            add(
                (self.width - step * (4 - i), y, step.saturating_sub(5), 32),
                Action::Scene(*scene),
            )
        }
    }
    pub fn hit(self, s: &Window, at: (usize, usize)) -> Option<Action> {
        let mut result = None;
        self.controls(s, |r, a| {
            if inside(r, at) {
                result = Some(a)
            }
        });
        result
    }
}

fn inset((x, y, w, h): Rect, d: usize) -> Rect {
    (
        x + d,
        y + d,
        w.saturating_sub(2 * d),
        h.saturating_sub(2 * d),
    )
}
fn label(
    p: &mut [u32],
    stride: usize,
    font: &mut Font,
    r: Rect,
    text: &str,
    color: u32,
    size: usize,
) -> Result<()> {
    let (x, y, w, h) = r;
    if w < 4 || h < 4 || x + w > stride || y + h > p.len() / stride || text.is_empty() {
        return Ok(());
    }
    let mut px = size.min(h) as u32;
    let advance = font.measure(px, text)?.div_euclid(64).max(1) as usize;
    if advance > w - 2 {
        px = (px as usize * (w - 2) / advance) as u32
    }
    if px < 7 {
        return Ok(());
    }
    let left = (w as i64 - font.measure(px, text)? / 64) / 2;
    Surface::new(&mut p[y * stride + x..], w, h, stride)?.draw_line(
        font,
        px,
        (left, h as i64 / 2 + i64::from(px) / 3),
        text,
        color,
    )?;
    Ok(())
}

fn scene(p: &mut [u32], stride: usize, (x, y, w, h): Rect, s: Scene) {
    if w == 0 || h == 0 || x + w > stride || y + h > p.len() / stride {
        return;
    }
    if s == Scene::Paper {
        fill(p, stride, (x, y, w, h), WHITE);
        return;
    }
    let rect = |u: usize, v: usize, a: usize, b: usize| {
        (x + w * u / 960, y + h * v / 600, w * a / 960, h * b / 600)
    };
    for j in 0..h {
        let k = (120 * j / h) as u32;
        p[(y + j) * stride + x..(y + j) * stride + x + w]
            .fill(0x69cafa + k * 0x010000 + (k / 4) * 0x100);
    }
    let mut oval = |cx: i32, cy: i32, rx: i32, ry: i32, c| {
        for j in 0..h {
            let d = (600 * j / h) as i32 - cy;
            if d.abs() > ry {
                continue;
            }
            let half =
                (rx as i64 * ((ry * ry - d * d) as i64 * 10000).isqrt() / (100 * ry as i64)) as i32;
            let a = (cx - half).clamp(0, 960) as usize * w / 960;
            let b = (cx + half).clamp(0, 960) as usize * w / 960;
            p[(y + j) * stride + x + a..(y + j) * stride + x + b].fill(c);
        }
    };
    if s != Scene::Snow {
        oval(818, 98, 60, 60, SUN)
    }
    for (u, v) in [(175, 114), (570, 198)] {
        oval(u, v, 102, 32, WHITE);
        oval(u - 22, v - 28, 44, 42, WHITE);
        oval(u + 28, v - 16, 46, 37, WHITE);
    }
    if s == Scene::Sky {
        return;
    }
    let snow = s == Scene::Snow;
    oval(740, 590, 690, 300, if snow { 0xdcedff } else { 0x6cc891 });
    oval(40, 580, 810, 260, if snow { WHITE } else { 0xaadd70 });
    if snow {
        for i in 0..48 {
            oval(i * 217 % 960, i * 83 % 322, 5, 5, WHITE)
        }
    } else {
        fill(p, stride, rect(0, 416, 960, 156), 0x495469);
        for i in 0..8 {
            fill(p, stride, rect(20 + i * 120, 488, 74, 10), 0xffe989)
        }
    }
}

// Average the four quarter-pixel samples on reduction. Premultiplied
// channels can be filtered independently without a fringe on cutouts.
fn scaled(
    src: &[u32],
    (sw, sh): (usize, usize),
    (w, h): (usize, usize),
    x: usize,
    y: usize,
) -> u32 {
    let samples = |i: usize, source: usize, target: usize| {
        let start = (4 * i + 1) * source;
        (start / (4 * target), (start + 2 * source) / (4 * target))
    };
    let (x0, x1) = samples(x, sw, w);
    let (y0, y1) = samples(y, sh, h);
    let avg = |a: u32, b: u32| (a & b) + (((a ^ b) & 0xfefefefe) >> 1);
    let row = |y: usize| avg(src[y * sw + x0], src[y * sw + x1]);
    avg(row(y0), row(y1))
}

fn blend(src: u32, dst: u32) -> u32 {
    let a = src >> 24;
    let channel =
        |s: u32| (((src >> s) & 255) + (((dst >> s) & 255) * (255 - a) + 127) / 255).min(255) << s;
    channel(16) | channel(8) | channel(0)
}
fn blit(p: &mut [u32], stride: usize, (x, y, w, h): Rect, src: impl Fn(usize, usize) -> u32) {
    for v in 0..h.min((p.len() / stride).saturating_sub(y)) {
        for u in 0..w.min(stride.saturating_sub(x)) {
            let d = &mut p[(v + y) * stride + x + u];
            *d = blend(src(u, v), *d);
        }
    }
}
fn paint_piece(p: &mut [u32], pics: &[Picture], piece: Piece, font: &mut Font) -> Result<()> {
    let r = (
        piece.x as usize,
        piece.y as usize,
        piece.w as usize,
        piece.h as usize,
    );
    match piece.kind {
        Kind::Picture(i, _) => blit(p, W, r, |u, v| {
            piece.sample(&pics[i].image, u as i32, v as i32)
        }),
        Kind::Word(c, color) => label(p, W, font, r, c.text(), color, r.3 * 3 / 4)?,
    }
    Ok(())
}

// Copy only the selected piece. The scene and selection frame are never
// part of the PNG. Reuse the page scratch space until the next composition.
pub(super) fn snapshot(s: &mut Window, font: &mut Font, piece: Piece) -> Result<Buffer<u8>> {
    let (w, h) = (piece.w as usize, piece.h as usize);
    let mut out = Buffer::new();
    out.reserve(w * h * 4)?;
    let tile = pixels(&mut s.paper, w * h);
    match piece.kind {
        Kind::Picture(i, _) => {
            for (at, pixel) in tile.iter_mut().enumerate() {
                *pixel = piece.sample(&s.pictures[i].image, (at % w) as i32, (at / w) as i32);
            }
        }
        Kind::Word(c, color) => {
            // White on black gives glyph coverage, including antialiased edges.
            tile.fill(0);
            label(tile, w, font, (0, 0, w, h), c.text(), WHITE, h * 3 / 4)?;
            for pixel in tile.iter_mut() {
                let alpha = *pixel & 255;
                let channel =
                    |shift: u32| ((((color >> shift) & 255) * alpha + 127) / 255) << shift;
                *pixel = alpha << 24 | channel(16) | channel(8) | channel(0);
            }
        }
    }
    for pixel in tile {
        out.append(&pixel.to_le_bytes())?;
    }
    Ok(out)
}

pub(super) fn compose(s: &mut Window, font: &mut Font, preview: bool) -> Result<()> {
    let p = pixels(&mut s.paper, W * H);
    scene(p, W, (0, 0, W, H), s.page.scene);
    let drag = s.drag.filter(|d| preview && d.preview.is_some());
    for (i, piece) in s.page.pieces.iter().enumerate() {
        if drag.and_then(|d| d.index) != Some(i) {
            paint_piece(p, &s.pictures, *piece, font)?
        }
    }
    if let Some(piece) = drag.and_then(|d| d.preview) {
        paint_piece(p, &s.pictures, piece, font)?
    }
    Ok(())
}

pub(super) fn draw(s: &mut Window, p: &mut [u32], font: &mut Font) -> Result<()> {
    let l = s.layout;
    let w = l.width;
    p.fill(0x293752);
    fill(p, w, (0, 24, w, 62), 0x425475);
    fill(p, w, (0, 86, l.tray(), l.height), 0x364769);
    compose(s, font, true)?;
    let (x, y, pw, ph) = l.paper();
    let page = pixels(&mut s.paper, W * H);
    for j in 0..ph {
        for i in 0..pw {
            p[(y + j) * w + x + i] = scaled(page, (W, H), (pw, ph), i, j)
        }
    }
    if let Some(piece) = s
        .drag
        .and_then(|d| d.preview)
        .or_else(|| s.page.selected.map(|i| s.page.pieces[i]))
    {
        let a = x + piece.x as usize * pw / W;
        let b = y + piece.y as usize * ph / H;
        let dx = piece.w as usize * pw / W;
        let dy = piece.h as usize * ph / H;
        for r in [
            (a, b, dx, 2),
            (a, b, 2, dy),
            (a + dx, b, 2, dy),
            (a, b + dy, dx, 2),
        ] {
            fill(p, w, r, 0x1685ea)
        }
    }
    let t = l.tray();
    label(
        p,
        w,
        font,
        (38, 90, t - 76, 36),
        s.theme(s.first),
        WHITE,
        16,
    )?;
    let mut result = Ok(());
    l.controls(s, |r, a| {
        if result.is_err() {
            return;
        }
        let active = s.pressed == Some(a)
            || match a {
                Color(c) => s.color == c,
                Action::Scene(scene) => scene == s.page.scene,
                Tile(i) => s.pending.is_some_and(|piece| piece.kind == s.tile(i).kind),
                Text => s.draft.is_some(),
                _ => false,
            };
        fill(p, w, r, if active { SUN } else { 0xeaf2ff });
        let inner = inset(r, 4);
        let (u, v, b, h) = inner;
        result = match a {
            Prev | Next => label(p, w, font, r, if a == Prev { "<" } else { ">" }, INK, 26),
            Color(c) => {
                fill(p, w, inner, c);
                Ok(())
            }
            Action::Scene(bg) => {
                scene(p, w, inner, bg);
                Ok(())
            }
            Tile(i) => {
                fill(p, w, inner, WHITE);
                if let Some(pic) = s.pictures.get(i) {
                    let (iw, ih) = pic.image.size();
                    let tw = b.min((h * iw / ih).max(1));
                    let th = h.min((b * ih / iw).max(1));
                    blit(
                        p,
                        w,
                        (u + (b - tw) / 2, v + (h - th) / 2, tw, th),
                        |x, y| scaled(pic.image.pixels(), (iw, ih), (tw, th), x, y),
                    );
                    Ok(())
                } else {
                    label(p, w, font, inner, WORDS[i - s.pictures.len()], s.color, 24)
                }
            }
            _ => {
                let i = TOOLS.iter().position(|&(tool, _)| tool == a).unwrap();
                let n = b.min(28);
                blit(p, w, (u + (b - n) / 2, v, n, n), |x, y| {
                    s.tools.pixels()[y * 48 / n * 384 + i * 48 + x * 48 / n]
                });
                label(
                    p,
                    w,
                    font,
                    (u, v + 28, b, 19),
                    if a == Text && s.draft.is_some() {
                        "Done"
                    } else {
                        TOOLS[i].1
                    },
                    INK,
                    15,
                )
            }
        };
    });
    result?;
    let status = (
        t + 4,
        l.height.saturating_sub(38),
        w.saturating_sub(t + 272),
        32,
    );
    if let Some(field) = &s.draft {
        text_field::draw(
            &mut dialog_paint::Paint {
                pixels: p,
                size: (w, l.height),
                font,
            },
            field,
            l.caption(),
            true,
        )?;
    } else {
        let msg = if s.pending.is_some() {
            "Click the page to place it."
        } else if s.page.selected.is_some() && s.note == GUIDE {
            "Drag or use the arrow keys to move."
        } else {
            s.note
        };
        label(p, w, font, status, msg, WHITE, 15)?
    }
    s.menu
        .paint_with_items(MENUS, p, w, l.height, font, s.edit_availability())?;
    s.clipboard.draw(p, (w, l.height), font)
}
