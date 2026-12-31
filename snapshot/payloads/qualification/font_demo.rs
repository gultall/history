use crate::desktop::*;
use gultall_text::{Font, FontFiles, Surface};

#[cfg(m19a_test)]
const SOURCE: &[u8] = b"/usr/fonts/JetBrainsMonoNL-Regular.ttf";
const WORK_BYTES: usize = 2 * 1024 * 1024;
const CACHE_BYTES: usize = 128 * 1024;
const BACKGROUND: u32 = 0x00161d28;
const FOREGROUND: u32 = 0x00edf1f5;
const ACCENT: u32 = 0x007fcdd0;

const LEFT: usize = 8;
const RIGHT: usize = DEMO_WIDTH - 8;
const TOP: usize = 5;
const ROW: usize = 19;
const PANEL: u32 = 0x002c394a;
const HIGHLIGHT: u32 = 0x00315c8d;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Header,
    Choice(usize),
    Outside,
}

/// Input and layout stay with the client. Indices refer to the catalog
/// snapshot for the lifetime of the connection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Picker {
    count: usize,
    open: bool,
    active: usize,
    first: usize,
    pressed: Option<Hit>,
    request: (u64, usize),
}

impl Picker {
    pub fn view(self) -> Self {
        Self {
            pressed: None,
            ..self
        }
    }

    fn rows(height: usize) -> usize {
        height.min(DEMO_HEIGHT).saturating_sub(TOP + ROW) / ROW
    }

    fn hit(self, position: (i32, i32), size: (usize, usize)) -> Hit {
        let (x, y) = position;
        if x < LEFT as i32 || x >= RIGHT.min(size.0) as i32 || y < TOP as i32 {
            return Hit::Outside;
        }
        let row = (y as usize - TOP) / ROW;
        if row == 0 {
            Hit::Header
        } else if self.open && row <= Self::rows(size.1) && self.first + row - 1 < self.count {
            Hit::Choice(self.first + row - 1)
        } else {
            Hit::Outside
        }
    }

    fn show(&mut self, rows: usize) {
        if rows > 0 {
            self.first = self
                .first
                .clamp((self.active + 1).saturating_sub(rows), self.active);
        }
    }

    fn choose(&mut self, option: usize) {
        self.request = (self.request.0.wrapping_add(1), option);
        self.open = false;
    }

    pub fn event(&mut self, op: u64, a: u64, b: u64, size: (usize, usize)) {
        let rows = Self::rows(size.1);
        match op {
            WINDOW_RESET => {
                self.pressed = None;
                self.open = false;
            }
            WINDOW_CONFIGURE => self.show(rows),
            WINDOW_BUTTON if b as u32 == u32::from(gultall_syscall::BTN_LEFT) => {
                let target = self.hit((a as u32 as i32, (a >> 32) as u32 as i32), size);
                if b >> 32 == 1 {
                    self.pressed = Some(target);
                } else if self.pressed.take() == Some(target) {
                    match target {
                        Hit::Header => self.open = !self.open && rows > 0,
                        Hit::Choice(index) if self.open => {
                            self.active = index;
                            self.choose(index);
                        }
                        _ => self.open = false,
                    }
                }
            }
            WINDOW_KEY if b == 1 => match a {
                1 => self.open = false,                        // Escape
                28 | 57 if !self.open => self.open = rows > 0, // Enter or Space
                28 | 57 => self.choose(self.active),
                103 | 108 if self.open => {
                    self.active = if a == 103 {
                        self.active.saturating_sub(1)
                    } else {
                        (self.active + 1).min(self.count - 1)
                    };
                    self.show(rows);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

pub struct FontDemo {
    files: FontFiles,
    count: usize,
    ui: Font,
    sample: Mapping,
    scratch: Mapping,
    frame: Mapping,
    chosen: usize,
    attempted: u64,
    error: bool,
}

type Pixels = [u32; DEMO_WIDTH * DEMO_HEIGHT];

fn storage() -> Result<Mapping> {
    Mapping::new(size_of::<Pixels>())
}

fn pixels(mapping: &Mapping) -> &Pixels {
    // SAFETY: storage creates a committed mapping of precisely this layout.
    unsafe { &*mapping.ptr.as_ptr().cast() }
}

fn pixels_mut(mapping: &mut Mapping) -> &mut Pixels {
    // SAFETY: exclusive owner of an aligned, committed pixel mapping.
    unsafe { &mut *mapping.ptr.as_ptr().cast() }
}

fn draw_sample(font: &mut Font, image: &mut Pixels) -> gultall_text::Result<()> {
    image.fill(BACKGROUND);
    let mut surface = Surface::new(image, DEMO_WIDTH, DEMO_HEIGHT, DEMO_WIDTH)?;
    for (px, baseline, text, color) in [
        (14, 43, "TrueType specimen / 14 px", ACCENT),
        (18, 69, "18 px  0O 1Il {} []", FOREGROUND),
        (28, 104, "28 px  Agjp", FOREGROUND),
        (14, 129, "Missing: \u{10ffff}", ACCENT),
    ] {
        let measured = font.measure(px, text)?;
        let (drawn, _) = surface.draw_line(font, px, (12, baseline), text, color)?;
        if drawn != measured {
            return Err(-5);
        }
    }
    #[cfg(m19a_test)]
    surface.draw_line(font, 12, (147, 145), "Checks passed", FOREGROUND)?;
    Ok(())
}

fn option_label(path: Option<&[u8]>) -> &str {
    let Some(path) = path else {
        return "System default";
    };
    match path.rsplit(|&b| b == b'/').next().unwrap_or(path) {
        b"JetBrainsMonoNL-Regular.ttf" => "JetBrains Mono NL",
        b"LiberationSans-Regular.ttf" => "Liberation Sans",
        name => {
            let name = name.strip_suffix(b".ttf").unwrap_or(name);
            let label = core::str::from_utf8(name).unwrap_or("Font file");
            &label[..label.char_indices().nth(32).map_or(label.len(), |(i, _)| i)]
        }
    }
}

fn row(
    image: &mut Pixels,
    font: &mut Font,
    y: usize,
    label: &str,
    color: u32,
) -> gultall_text::Result<()> {
    for line in &mut image.as_chunks_mut::<DEMO_WIDTH>().0[y..y + ROW] {
        line[LEFT..RIGHT].fill(color);
    }
    let start = y * DEMO_WIDTH + LEFT;
    let mut clip = Surface::new(&mut image[start..], RIGHT - LEFT - 16, ROW, DEMO_WIDTH)?;
    clip.draw_line(font, 13, (6, 14), label, FOREGROUND)?;
    Ok(())
}

impl FontDemo {
    pub fn new(ui: Font) -> Result<Self> {
        #[cfg(m19a_test)]
        qualify().map_err(i64::from)?;

        let files = FontFiles::read().map_err(i64::from)?;
        let count = 1 + files.paths().count();
        let mut sample = storage()?;
        let (mut specimen, chosen) = match Font::open_default(WORK_BYTES, CACHE_BYTES) {
            Ok(font) => (font, 0),
            Err(error) => files
                .paths()
                .enumerate()
                .find_map(|(index, path)| {
                    Font::open(path, WORK_BYTES, CACHE_BYTES)
                        .ok()
                        .map(|font| (font, index + 1))
                })
                .ok_or(i64::from(error))?,
        };
        draw_sample(&mut specimen, pixels_mut(&mut sample)).map_err(i64::from)?;
        Ok(Self {
            files,
            count,
            ui,
            sample,
            scratch: storage()?,
            frame: storage()?,
            chosen,
            attempted: 0,
            error: chosen != 0,
        })
    }

    pub fn picker(&mut self) -> Picker {
        self.attempted = 0;
        Picker {
            count: self.count,
            open: false,
            active: self.chosen,
            first: 0,
            pressed: None,
            request: (0, self.chosen),
        }
    }

    pub fn update(&mut self, picker: Picker, height: usize) -> Result<()> {
        let (request, index) = picker.request;
        if request != self.attempted {
            self.attempted = request;
            let opened = if index == 0 {
                Font::open_default(WORK_BYTES, CACHE_BYTES)
            } else {
                self.files
                    .paths()
                    .nth(index - 1)
                    .ok_or(-2)
                    .and_then(|path| Font::open(path, WORK_BYTES, CACHE_BYTES))
            };
            self.error = match opened
                .and_then(|mut font| draw_sample(&mut font, pixels_mut(&mut self.scratch)))
            {
                Ok(()) => {
                    core::mem::swap(&mut self.sample, &mut self.scratch);
                    self.chosen = index;
                    false
                }
                Err(_) => true,
            };
        }
        let image = pixels_mut(&mut self.frame);
        image.copy_from_slice(pixels(&self.sample));
        let path = self
            .chosen
            .checked_sub(1)
            .and_then(|i| self.files.paths().nth(i));
        row(image, &mut self.ui, TOP, option_label(path), PANEL).map_err(i64::from)?;
        // Downward chevron, separate from the clipped label.
        for dy in 0..4 {
            for dx in dy..=6 - dy {
                image[(TOP + 8 + dy) * DEMO_WIDTH + RIGHT - 12 + dx] = FOREGROUND;
            }
        }
        if picker.open {
            let options = core::iter::once(None).chain(self.files.paths().map(Some));
            for (index, path) in options
                .enumerate()
                .skip(picker.first)
                .take(Picker::rows(height))
            {
                let color = if index == picker.active {
                    HIGHLIGHT
                } else {
                    PANEL
                };
                let y = TOP + (index - picker.first + 1) * ROW;
                row(image, &mut self.ui, y, option_label(path), color).map_err(i64::from)?;
            }
        } else if self.error {
            let mut surface =
                Surface::new(image, DEMO_WIDTH, DEMO_HEIGHT, DEMO_WIDTH).map_err(i64::from)?;
            surface
                .draw_line(
                    &mut self.ui,
                    12,
                    (12, 146),
                    "Could not load font",
                    0x00f69c9c,
                )
                .map_err(i64::from)?;
        }
        Ok(())
    }

    pub fn pixel(&self, x: usize, y: usize) -> u32 {
        if x >= DEMO_WIDTH || y >= DEMO_HEIGHT {
            return BACKGROUND;
        }
        pixels(&self.frame)[y * DEMO_WIDTH + x]
    }
}

#[cfg(m19a_test)]
fn qualify() -> gultall_text::Result<()> {
    let fonts = FontFiles::read()?;
    assert!(fonts.paths().any(|path| path == SOURCE));
    assert!(!Font::open_default(WORK_BYTES, 0)?.metrics(18)?.monospace());
    assert!(matches!(
        Font::open(b"/tests/m19a-missing.ttf", WORK_BYTES, 0),
        Err(-2)
    ));
    assert!(matches!(
        Font::open(b"/tests/m19a-malformed.ttf", WORK_BYTES, 0),
        Err(-74)
    ));
    // The first budget fails before setup. The second admits the font object
    // and its file copy, but runs out while building FreeType state.
    for work in [0, 212 * 1024] {
        assert!(matches!(Font::open(SOURCE, work, 0), Err(-12)));
    }
    qualify_commitment()?;
    let mut font = Font::open(SOURCE, WORK_BYTES, 4096)?;
    assert!(matches!(font.metrics(0), Err(-22)));
    assert!(matches!(font.metrics(65536), Err(-22)));
    let small = font.metrics(14)?;
    let large = font.metrics(28)?;
    assert!(small.monospace() && large.monospace());
    assert!(small.ascender > 0 && small.descender < 0 && small.height > 0);
    assert!(large.ascender > small.ascender && large.descender < small.descender);
    assert!(large.max_advance > small.max_advance && large.height > small.height);
    let advance = font.advance(18, 'i')?;
    assert!(advance > 0 && advance == font.advance(18, 'W')?);
    assert_eq!(font.measure(18, "iWiW")?, 4 * i64::from(advance));
    for (px, scalar, missing) in [(18, 'W', false), (28, 'é', false), (14, '\u{10ffff}', true)] {
        assert_eq!(font.glyph(px, scalar)?.missing(), missing);
        assert_eq!(font.cache_bytes(), 4096);
    }
    font.clear_cache();
    assert_eq!(font.cache_bytes(), 0);
    let mut pixels = [0; 24 * 24];
    let mut surface = Surface::new(&mut pixels, 16, 24, 24)?;
    let (_, missing) = surface.draw_line(&mut font, 18, (-3, 13), "Ag", FOREGROUND)?;
    assert_eq!(missing, 0);
    assert!(pixels.iter().any(|&p| p != 0 && p != FOREGROUND));
    assert!(
        pixels
            .as_chunks::<24>()
            .0
            .iter()
            .all(|row| row[16..] == [0; 8])
    );
    // The unusually large size must fail its raster allocation in the working
    // budget and leave this font usable for the next ordinary glyph.
    assert!(matches!(font.glyph(8192, 'W'), Err(-12)));
    assert!(!font.glyph(14, 'W')?.missing());
    Ok(())
}

#[cfg(m19a_test)]
fn qualify_commitment() -> gultall_text::Result<()> {
    use crate::desktop::Handle;
    use gultall_syscall as p;

    // The probe runs in a 128 MiB guest. Sparse VFS growth succeeds without
    // consuming file pages, but the renderer cannot commit a 256 MiB copy.
    const BYTES: usize = 256 * 1024 * 1024;
    let path = b"/tests/m19a-pressure.ttf";
    let request = p::FsOpenDesc {
        size: size_of::<p::FsOpenDesc>() as u64,
        version: 1,
        flags: p::FS_CREATE,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights: p::FS_TRUNCATE,
    };
    // SAFETY: the initialized descriptor and counted path are resident.
    let handle = Handle::new(unsafe { p::fs_open(&request as *const _ as u64) })
        .map_err(|error| error as i32)?;
    let truncate = p::FsTruncateDesc {
        size: size_of::<p::FsTruncateDesc>() as u64,
        version: 1,
        flags: 0,
        handle: handle.0,
        bytes: BYTES as u64,
    };
    // SAFETY: live handle and initialized resident descriptor.
    let resized = unsafe { p::fs_truncate(&truncate as *const _ as u64) };
    drop(handle);
    let opened = (resized == 0).then(|| Font::open(path, BYTES + 65536, 0));
    let remove = p::FsPathDesc {
        size: size_of::<p::FsPathDesc>() as u64,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
    };
    // SAFETY: the initialized descriptor and counted path are resident.
    assert_eq!(unsafe { p::fs_remove(&remove as *const _ as u64) }, 0);
    assert!(matches!(opened, Some(Err(-12))));
    Ok(())
}
