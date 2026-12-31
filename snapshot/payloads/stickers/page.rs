//! Coordinates stay in output pixels across window resizes. Drag previews
//! never enter the document. One completed gesture records one inverse edit.
use super::*;
pub(super) const W: usize = 960;
pub(super) const H: usize = 600;
pub(super) type Point = (i32, i32);
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Caption {
    bytes: [u8; 32],
    len: usize,
}
impl Caption {
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
    pub fn push(&mut self, c: u8) {
        if c.is_ascii() && self.len < self.bytes.len() {
            self.bytes[self.len] = c;
            self.len += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Picture(usize, bool),
    Word(Caption, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Piece {
    pub kind: Kind,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Piece {
    pub fn new(kind: Kind, width: usize, height: usize) -> Self {
        let (numerator, denominator) = if matches!(kind, Kind::Word(..)) {
            (width.min(W - 12), width)
        } else {
            (180, width.max(height))
        };
        Self {
            kind,
            x: 0,
            y: 0,
            w: (width * numerator / denominator).max(1) as i32,
            h: (height * numerator / denominator).max(1) as i32,
        }
    }
    pub fn at(mut self, (x, y): Point) -> Self {
        self.x = x.clamp(0, W as i32 - self.w);
        self.y = y.clamp(0, H as i32 - self.h);
        self
    }
    pub fn centered(self, (x, y): Point) -> Self {
        self.at((x - self.w / 2, y - self.h / 2))
    }
    pub fn resize(self, grow: bool) -> Self {
        let factor = if grow { (5, 4) } else { (4, 5) };
        let scale = |n: i32| ((n * factor.0 + factor.1 / 2) / factor.1).max(1);
        let (w, h) = (scale(self.w), scale(self.h));
        if w > W as i32
            || h > H as i32
            || w.max(h) < 42
            || matches!(self.kind, Kind::Word(..)) && h < 28
        {
            return self;
        }
        Self { w, h, ..self }.centered((self.x + self.w / 2, self.y + self.h / 2))
    }
    pub fn sample(self, image: &image::Image, x: i32, y: i32) -> u32 {
        let (w, h) = image.size();
        let dx = if matches!(self.kind, Kind::Picture(_, true)) {
            self.w - 1 - x
        } else {
            x
        };
        let sx = dx as usize * w / self.w as usize;
        image.pixels()[y as usize * h / self.h as usize * w + sx]
    }
    pub fn hit(self, (x, y): Point, pics: &[Picture]) -> bool {
        let (u, v) = (x - self.x, y - self.y);
        (0..self.w).contains(&u)
            && (0..self.h).contains(&v)
            && match self.kind {
                Kind::Picture(i, _) => self.sample(&pics[i].image, u, v) >> 24 > 16,
                Kind::Word(..) => true,
            }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Scene {
    #[default]
    Paper,
    Road,
    Sky,
    Snow,
}

enum Undo {
    Added,
    Removed(usize, Piece),
    Changed(usize, Piece),
    Background(Scene),
}
pub(super) struct Page {
    pub pieces: Buffer<Piece>,
    pub selected: Option<usize>,
    pub scene: Scene,
    history: Buffer<Undo>,
    saved: Option<usize>,
}

impl Page {
    pub fn new() -> Self {
        Self {
            saved: Some(0),
            history: Buffer::new(),
            pieces: Buffer::new(),
            selected: None,
            scene: Scene::Paper,
        }
    }
    pub fn changed(&self) -> bool {
        self.saved != Some(self.history.len())
    }
    pub fn saved(&mut self) {
        self.saved = Some(self.history.len())
    }
    pub fn record(&mut self, index: Option<usize>, piece: Piece) -> Result<()> {
        if let Some(i) = index
            && i + 1 == self.pieces.len()
            && self.pieces[i] == piece
        {
            self.selected = index;
            return Ok(());
        }
        self.history.reserve_additional(1)?;
        if let Some(i) = index {
            self.history.push(Undo::Changed(i, self.pieces[i]));
            self.pieces[i..].rotate_left(1);
            *self.pieces.last_mut().unwrap() = piece;
        } else {
            self.pieces.reserve_additional(1)?;
            self.history.push(Undo::Added);
            self.pieces.push(piece);
        }
        self.selected = Some(self.pieces.len() - 1);
        Ok(())
    }
    pub fn delete(&mut self) -> Result<()> {
        if let Some(i) = self.selected {
            self.history.reserve_additional(1)?;
            self.history.push(Undo::Removed(i, self.pieces[i]));
            self.pieces[i..].rotate_left(1);
            self.pieces.pop();
            self.selected = None;
        }
        Ok(())
    }
    pub fn background(&mut self, s: Scene) -> Result<()> {
        if self.scene != s {
            self.history.reserve_additional(1)?;
            self.history.push(Undo::Background(self.scene));
            self.scene = s;
        }
        Ok(())
    }
    pub fn undo(&mut self) {
        let Some(edit) = self.history.pop() else {
            return;
        };
        if self.saved.is_some_and(|n| n > self.history.len()) {
            self.saved = None
        }
        self.selected = match edit {
            Undo::Added => {
                self.pieces.pop();
                None
            }
            Undo::Removed(i, p) => {
                self.pieces.push(p);
                self.pieces[i..].rotate_right(1);
                Some(i)
            }
            Undo::Changed(i, p) => {
                *self.pieces.last_mut().unwrap() = p;
                self.pieces[i..].rotate_right(1);
                Some(i)
            }
            Undo::Background(s) => {
                self.scene = s;
                self.selected
            }
        }
    }
}
