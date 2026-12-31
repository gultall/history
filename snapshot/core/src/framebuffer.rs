//! Validated packed RGB layout and allocation-free text rendering.
use crate::Error;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    width: usize,
    height: usize,
    pitch: usize,
    bytes_per_pixel: usize,
    masks: [(u8, u8); 3], // (size, shift), RGB
    len: usize,
}
impl Layout {
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn pitch(&self) -> usize {
        self.pitch
    }
    pub fn bytes_per_pixel(&self) -> usize {
        self.bytes_per_pixel
    }
    pub fn masks(&self) -> [(u8, u8); 3] {
        self.masks
    }
    pub fn byte_len(&self) -> usize {
        self.len
    }
    pub fn new(
        width: u64,
        height: u64,
        pitch: u64,
        bpp: u16,
        masks: [(u8, u8); 3],
    ) -> Result<Self, Error> {
        if !matches!(bpp, 16 | 24 | 32) {
            return Err(Error::Unsupported);
        }
        let bytes = u64::from(bpp / 8);
        if width < 12 || height < 16 || width.checked_mul(bytes).ok_or(Error::Invalid)? > pitch {
            return Err(Error::Invalid);
        }
        let mut used = 0u64;
        for (size, shift) in masks {
            if size == 0 || size > 8 || u16::from(size) + u16::from(shift) > bpp {
                return Err(Error::Unsupported);
            }
            let bits = ((1u64 << size) - 1) << shift;
            if used & bits != 0 {
                return Err(Error::Invalid);
            }
            used |= bits;
        }
        let len = pitch
            .checked_mul(height)
            .filter(|&n| n <= isize::MAX as u64)
            .ok_or(Error::Invalid)?;
        Ok(Self {
            width: width as usize,
            height: height as usize,
            pitch: pitch as usize,
            bytes_per_pixel: bytes as usize,
            masks,
            len: len as usize,
        })
    }
    pub fn rgb(&self, rgb: [u8; 3]) -> u32 {
        self.masks
            .iter()
            .zip(rgb)
            .fold(0, |pixel, (&(size, shift), channel)| {
                pixel | ((u32::from(channel) * ((1 << size) - 1) / 255) << shift)
            })
    }
}

/// Check that the visible bytes belong to a framebuffer reservation and
/// that no other memory kind intersects its mapped page envelope. Limine
/// can describe the final partial page with a byte-sized reservation.
pub fn reserved_pages(
    physical: u64,
    bytes: u64,
    regions: impl Iterator<Item = (u64, u64, bool)>,
) -> Result<(u64, u64), Error> {
    use crate::PAGE;
    let end = physical.checked_add(bytes).ok_or(Error::Invalid)?;
    let start_page = physical & !(PAGE - 1);
    let end_page = end.checked_add(PAGE - 1).ok_or(Error::Invalid)? & !(PAGE - 1);
    if bytes == 0 || start_page < 0x100000 {
        // The kernel already direct-maps the legacy firmware area as RAM.
        return Err(Error::Invalid);
    }
    let mut covered = physical;
    for (base, len, framebuffer) in regions {
        let limit = base.checked_add(len).ok_or(Error::Invalid)?;
        if len == 0 || base >= end_page || limit <= start_page {
            continue;
        }
        if !framebuffer {
            return Err(Error::Invalid);
        }
        // The loader supplies a sorted physical inventory. An uncovered gap
        // in the actual pixel bytes breaks the contiguous coverage.
        if base <= covered {
            covered = covered.max(limit);
        }
    }
    (covered >= end)
        .then_some((start_page, end_page))
        .ok_or(Error::Invalid)
}

#[cfg(test)]
mod reservation_tests {
    use super::*;

    #[test]
    fn partial_scanout_page_requires_no_competing_reservation() {
        let base = 0x80000000;
        assert_eq!(
            reserved_pages(base, 5000, [(base, 5000, true)].into_iter()),
            Ok((base, base + 8192))
        );
        for entries in [
            [(base, 5000, true), (base + 5000, 3192, false)],
            [(base, 4096, true), (base + 4500, 500, true)],
            [(base - 16, 32, false), (base, 5000, true)],
        ] {
            assert_eq!(
                reserved_pages(base, 5000, entries.into_iter()),
                Err(Error::Invalid)
            );
        }
    }
}

/// Implementations own a validated framebuffer mapping. Offsets passed to accessors
/// are inside Layout::len; volatile access is required for device memory.
pub trait Surface {
    fn get(&mut self, offset: usize) -> u8;
    fn put(&mut self, offset: usize, byte: u8);
    /// Copy a bounded scanline span forward. Both ranges are within the mapping;
    /// destination precedes source, so forward copying preserves overlap.
    /// Devices may widen accesses when alignment and span bounds permit.
    fn copy_span(&mut self, destination: usize, source: usize, bytes: usize) {
        for i in 0..bytes {
            let value = self.get(source + i);
            self.put(destination + i, value);
        }
    }
    /// Write one little-endian packed pixel. Devices may override this to use a
    /// single aligned volatile store; the default handles arbitrary byte pitch.
    fn pixel(&mut self, offset: usize, color: u32, bytes: usize) {
        for i in 0..bytes {
            self.put(offset + i, (color >> (i * 8)) as u8);
        }
    }
}

/// Owned normal-RAM backing used by the console's optional shadow. Accessors
/// are bounded by the validated surface length; replacement reports byte changes.
pub trait ShadowBytes {
    fn read(&mut self, offset: usize, bytes: &mut [u8]);
    fn replace(&mut self, offset: usize, bytes: &[u8]) -> bool;
}
/// Write-through shadow of a sole-owned device aperture. All device writes must
/// normally pass through this surface after the initial snapshot. When an owner
/// changes the aperture independently, force writes during the complete refresh
/// before relying on the unchanged-pixel optimization again. No allocation here.
pub struct Buffered<S, B> {
    pub device: S,
    pub shadow: Option<B>,
    pub force_write: bool,
}
impl<S: Surface, B: ShadowBytes> Surface for Buffered<S, B> {
    fn get(&mut self, offset: usize) -> u8 {
        if let Some(b) = &mut self.shadow {
            let mut value = [0];
            b.read(offset, &mut value);
            value[0]
        } else {
            self.device.get(offset)
        }
    }
    fn put(&mut self, offset: usize, byte: u8) {
        if self
            .shadow
            .as_mut()
            .is_none_or(|b| b.replace(offset, &[byte]) || self.force_write)
        {
            self.device.put(offset, byte);
        }
    }
    fn pixel(&mut self, offset: usize, color: u32, bytes: usize) {
        let value = color.to_le_bytes();
        if self
            .shadow
            .as_mut()
            .is_none_or(|b| b.replace(offset, &value[..bytes]) || self.force_write)
        {
            self.device.pixel(offset, color, bytes);
        }
    }
    fn copy_span(&mut self, destination: usize, source: usize, bytes: usize) {
        let Some(shadow) = &mut self.shadow else {
            self.device.copy_span(destination, source, bytes);
            return;
        };
        // Forward order preserves overlap. Text requests at most 12 pixels;
        // chunks also bound stack use if another caller requests a larger span.
        let mut at = 0;
        let mut data = [0u8; 64];
        while at < bytes {
            let n = (bytes - at).min(data.len());
            shadow.read(source + at, &mut data[..n]);
            if shadow.replace(destination + at, &data[..n]) || self.force_write {
                for (i, packed) in data[..n].chunks(4).enumerate() {
                    let mut pixel = [0u8; 4];
                    pixel[..packed.len()].copy_from_slice(packed);
                    self.device.pixel(
                        destination + at + i * 4,
                        u32::from_le_bytes(pixel),
                        packed.len(),
                    );
                }
            }
            at += n;
        }
    }
}

/// Text scrolls upward at the bottom of the display, without allocation.
/// Scrolling and clearing are split into bounded steps. ASCII is supported;
/// other bytes display '?'. CR/LF and destructive Backspace have console semantics.
/// `byte` preserves the diagnostic font; `terminal_byte` parses the shared ANSI
/// stream and uses generated Regular/Bold masks. Both share cursor/pixel ownership.
pub struct Text<S> {
    pub surface: S,
    layout: Layout,
    x: usize,
    y: usize,
    first_line: usize,
    white: u32,
    clear_x: Option<usize>,
    scroll: Option<(usize, usize)>,
    clear_screen: Option<(usize, usize)>,
    terminal: crate::terminal::Parser,
    background: u32,
    erase: Option<(usize, usize, u32)>,
    cursor_visible: bool,
    terminal_active: bool,
    diagnostic_terminal_font: bool,
    tabs: u8,
    cursor: Option<(usize, usize, [u8; 48])>,
}
impl<S: Surface> Text<S> {
    pub fn new(surface: S, layout: Layout) -> Self {
        Self {
            surface,
            layout,
            x: 0,
            y: 0,
            first_line: 0,
            white: layout.rgb([255; 3]),
            clear_x: Some(0),
            scroll: None,
            clear_screen: None,
            terminal: crate::terminal::Parser::default(),
            background: 0,
            erase: None,
            cursor_visible: false,
            terminal_active: false,
            diagnostic_terminal_font: false,
            tabs: 0,
            cursor: None,
        }
    }
    /// Visible cell grid; usable rows exclude the current splash reservation.
    pub fn geometry(&self) -> (usize, usize) {
        (
            self.layout.width / 12,
            self.layout.height / 16 - self.first_line,
        )
    }
    /// Recover the shared terminal after a foreground change. The caller must
    /// drain pending pixel work first, under the same serialization as writers.
    /// Keep text and cursor position; abandon parser fragments and attributes.
    pub fn recover_terminal(&mut self) {
        assert!(self.tabs == 0 && self.erase.is_none() && self.scroll.is_none());
        assert!(self.clear_screen.is_none() && self.clear_x.is_none());
        self.hide_cursor();
        self.terminal = crate::terminal::Parser::default();
        self.background = 0;
        self.terminal_active = true;
        self.cursor_visible = true;
        self.show_cursor();
    }
    fn pixel(&mut self, x: usize, y: usize, color: u32) {
        let offset = y * self.layout.pitch + x * self.layout.bytes_per_pixel;
        self.surface
            .pixel(offset, color, self.layout.bytes_per_pixel);
    }
    pub fn request_clear(&mut self) {
        self.hide_cursor();
        self.erase = None;
        self.tabs = 0;
        self.background = 0;
        self.first_line = 0;
        self.x = 0;
        self.y = 0;
        self.scroll = None;
        self.clear_x = None;
        self.clear_screen = Some((0, 0));
    }
    pub fn clear(&mut self) {
        self.hide_cursor();
        self.erase = None;
        self.tabs = 0;
        self.background = 0;
        self.clear_screen = None;
        for y in self.first_line * 16..self.layout.height {
            for x in 0..self.layout.width {
                self.pixel(x, y, 0);
            }
        }
        self.x = 0;
        self.y = self.first_line;
        self.clear_x = None;
        self.scroll = None;
    }
    /// Reserve complete rows above a fresh console for kernel-owned artwork.
    /// Releasing the reservation preserves the cursor and all diagnostics.
    pub fn reserve_top(&mut self, lines: usize) {
        assert!(lines < self.layout.height / 16);
        self.first_line = lines;
        self.y = self.y.max(lines);
    }
    fn newline(&mut self) {
        self.x = 0;
        if self.y + 1 == self.layout.height / 16 {
            if self.y != 0 {
                self.scroll = Some((self.first_line * 16, 0));
            }
        } else {
            self.y += 1;
        }
        self.clear_x = Some(0);
    }
    /// Copy at most one cell's worth of pixels, or clear one cell-width strip.
    /// Callers may release their device lock between steps; all writers share
    /// pending scroll/clear state with the cursor. Copy top-down for overlap.
    pub fn clear_line_step(&mut self) -> bool {
        self.hide_cursor();
        if self.tabs != 0 {
            // Temporarily remove the tab task so render_byte can drain other
            // pending work without reentering it. At most one cell is drawn.
            let pending = self.tabs;
            self.tabs = 0;
            let consumed = self.render_byte(b' ', true);
            self.tabs = pending - u8::from(consumed);
            return true;
        }
        if let Some((cell, end, color)) = self.erase {
            let columns = self.layout.width / 12;
            for y in cell / columns * 16..cell / columns * 16 + 16 {
                for x in cell % columns * 12..cell % columns * 12 + 12 {
                    self.pixel(x, y, color);
                }
            }
            self.erase = if cell + 1 < end {
                Some((cell + 1, end, color))
            } else {
                None
            };
            return true;
        }
        if let Some((x, y)) = self.clear_screen {
            let end = (x + 12).min(self.layout.width);
            for col in x..end {
                self.pixel(col, y, self.background);
            }
            self.clear_screen = if end < self.layout.width {
                Some((end, y))
            } else if y + 1 < self.layout.height {
                Some((0, y + 1))
            } else {
                None
            };
            return true;
        }
        if let Some((row, x)) = self.scroll {
            let end = (x + 12).min(self.layout.width);
            for y in row..row + 16 {
                let byte = x * self.layout.bytes_per_pixel;
                self.surface.copy_span(
                    y * self.layout.pitch + byte,
                    (y + 16) * self.layout.pitch + byte,
                    (end - x) * self.layout.bytes_per_pixel,
                );
            }
            self.scroll = if end < self.layout.width {
                Some((row, end))
            } else if row + 16 < self.y * 16 {
                Some((row + 16, 0))
            } else {
                None
            };
            return true;
        }
        let Some(x) = self.clear_x else {
            return false;
        };
        let end = (x + 12).min(self.layout.width);
        for y in self.y * 16..self.y * 16 + 16 {
            for col in x..end {
                self.pixel(col, y, self.background);
            }
        }
        self.clear_x = if end == self.layout.width {
            None
        } else {
            Some(end)
        };
        true
    }
    /// Use the regular text-console glyphs for plain diagnostic output.
    /// This leaves the terminal parser and its styling state untouched.
    pub fn set_diagnostic_terminal_font(&mut self, enabled: bool) {
        self.diagnostic_terminal_font = enabled;
    }

    /// Perform at most one glyph or clearing step. False means retry this byte
    /// after allowing other writers/interrupts to run; true means it was consumed.
    /// Drain clear_line_step after a final newline to finish clearing an empty row.
    pub fn byte(&mut self, byte: u8) -> bool {
        self.render_byte(byte, false)
    }
    fn render_byte(&mut self, byte: u8, interactive: bool) -> bool {
        if self.clear_line_step() {
            return false;
        }
        self.background = if interactive {
            self.layout
                .rgb(crate::terminal::PALETTE[self.terminal.style().background as usize])
        } else {
            0
        };
        match byte {
            8 => {
                // Lazy wrapping may leave x exactly one past the last cell.
                // Erase only a visible predecessor, never scroll downward.
                if self.x > 0 {
                    self.x -= 1;
                } else if self.y > self.first_line {
                    self.y -= 1;
                    self.x = self.layout.width / 12 - 1;
                } else {
                    return true;
                }
                for y in self.y * 16..self.y * 16 + 16 {
                    for x in self.x * 12..self.x * 12 + 12 {
                        self.pixel(x, y, self.background);
                    }
                }
                return true;
            }
            b'\n' => {
                self.newline();
                return true;
            }
            b'\r' => {
                self.x = 0;
                return true;
            }
            _ => {}
        }
        if self.x == self.layout.width / 12 {
            self.newline();
            return false;
        }
        if interactive || self.diagnostic_terminal_font {
            let style = if interactive {
                self.terminal.style()
            } else {
                crate::terminal::Style::default()
            };
            let fg = crate::terminal::PALETTE[style.foreground as usize];
            let bg = crate::terminal::PALETTE[style.background as usize];
            for (at, &coverage) in crate::terminal_font::glyph(byte, style.bold)
                .iter()
                .enumerate()
            {
                let mut rgb = [0; 3];
                for c in 0..3 {
                    rgb[c] = ((u32::from(fg[c]) * u32::from(coverage)
                        + u32::from(bg[c]) * (255 - u32::from(coverage))
                        + 127)
                        / 255) as u8;
                }
                self.pixel(
                    self.x * 12 + at % 12,
                    self.y * 16 + at / 12,
                    self.layout.rgb(rgb),
                );
            }
            self.x += 1;
            return true;
        }
        let glyph = crate::font::glyph(byte);
        for (row, bits) in glyph.iter().enumerate() {
            for dy in 0..2 {
                for col in 0..12 {
                    let color = if col < 10 && bits & (1 << (4 - col / 2)) != 0 {
                        self.white
                    } else {
                        0
                    };
                    self.pixel(self.x * 12 + col, self.y * 16 + row * 2 + dy, color);
                }
            }
        }
        // Last two scanlines are interline spacing, including after CR overwrite.
        for y in 14..16 {
            for col in 0..12 {
                self.pixel(self.x * 12 + col, self.y * 16 + y, 0);
            }
        }
        self.x += 1;
        true
    }
    /// Consume one terminal-stream byte, retrying only while bounded pending
    /// pixel work drains. Parser state survives arbitrary write fragmentation.
    pub fn terminal_byte(&mut self, byte: u8) -> bool {
        use crate::terminal::Action;
        if !self.terminal_active {
            self.terminal_active = true;
            self.cursor_visible = true;
        }
        if self.clear_line_step() {
            return false;
        }
        let Some(action) = self.terminal.feed(byte) else {
            return true;
        };
        let columns = self.layout.width / 12;
        let rows = self.layout.height / 16;
        let x = self.x.min(columns - 1);
        match action {
            Action::Print(byte) => {
                if byte == 9 {
                    self.tabs = 4;
                    return true;
                }
                return self.render_byte(byte, true);
            }
            Action::Position(row, col) => {
                self.x = col.min(columns - 1);
                self.y = row.max(self.first_line).min(rows - 1);
            }
            Action::Column(col) => self.x = col.min(columns - 1),
            Action::Move(dy, dx) => {
                self.x = x.saturating_add_signed(dx as isize).min(columns - 1);
                self.y = self
                    .y
                    .saturating_add_signed(dy as isize)
                    .clamp(self.first_line, rows - 1);
            }
            Action::EraseDisplay(mode) => {
                let cursor = self.y * columns + x;
                let (start, end) = match mode {
                    0 => (cursor, rows * columns),
                    1 => (self.first_line * columns, cursor + 1),
                    _ => (self.first_line * columns, rows * columns),
                };
                self.erase_cells(start, end);
            }
            Action::EraseLine(mode) => {
                let row = self.y * columns;
                let (start, end) = match mode {
                    0 => (row + x, row + columns),
                    1 => (row, row + x + 1),
                    _ => (row, row + columns),
                };
                self.erase_cells(start, end);
            }
            Action::Visibility(visible) => self.cursor_visible = visible,
            Action::Reset => {
                self.request_clear();
                self.background = 0;
                self.cursor_visible = true;
            }
        }
        true
    }
    fn erase_cells(&mut self, start: usize, end: usize) {
        let color = self
            .layout
            .rgb(crate::terminal::PALETTE[self.terminal.style().background as usize]);
        self.erase = Some((start, end, color));
    }
    /// Remove a saved underline before changing any pixels, including scrolls.
    /// Only one scanline is saved; no cell backing allocation is required.
    fn hide_cursor(&mut self) {
        if let Some((x, y, pixels)) = self.cursor.take() {
            let offset = (y * 16 + 15) * self.layout.pitch + x * 12 * self.layout.bytes_per_pixel;
            for (i, byte) in pixels[..12 * self.layout.bytes_per_pixel]
                .iter()
                .enumerate()
            {
                self.surface.put(offset + i, *byte);
            }
        }
    }
    /// Show the terminal's nonblinking underline after all pending work drains.
    /// Call under the same device lock as byte/clear_line_step. Diagnostic-only
    /// output never enables it. A saved cursor is restored before every mutation.
    pub fn show_cursor(&mut self) {
        if !self.cursor_visible
            || self.cursor.is_some()
            || self.erase.is_some()
            || self.scroll.is_some()
            || self.clear_x.is_some()
            || self.clear_screen.is_some()
        {
            return;
        }
        let x = self.x.min(self.layout.width / 12 - 1);
        let mut saved = [0; 48];
        let offset = (self.y * 16 + 15) * self.layout.pitch + x * 12 * self.layout.bytes_per_pixel;
        for (i, byte) in saved[..12 * self.layout.bytes_per_pixel]
            .iter_mut()
            .enumerate()
        {
            *byte = self.surface.get(offset + i);
        }
        let bytes = self.layout.bytes_per_pixel;
        let invert = self.layout.rgb([255; 3]);
        for col in 0..12 {
            let mut pixel = [0; 4];
            pixel[..bytes].copy_from_slice(&saved[col * bytes..(col + 1) * bytes]);
            self.pixel(
                x * 12 + col,
                self.y * 16 + 15,
                u32::from_le_bytes(pixel) ^ invert,
            );
        }
        self.cursor = Some((x, self.y, saved));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    struct Buffer(std::vec::Vec<u8>, usize);
    impl Surface for Buffer {
        fn get(&mut self, offset: usize) -> u8 {
            self.0[offset]
        }
        fn put(&mut self, offset: usize, byte: u8) {
            self.0[offset] = byte;
            self.1 += 1;
        }
    }
    struct Shadow(std::vec::Vec<u8>);
    impl ShadowBytes for Shadow {
        fn read(&mut self, offset: usize, bytes: &mut [u8]) {
            bytes.copy_from_slice(&self.0[offset..offset + bytes.len()]);
        }
        fn replace(&mut self, offset: usize, bytes: &[u8]) -> bool {
            let dst = &mut self.0[offset..offset + bytes.len()];
            let changed = dst != bytes;
            dst.copy_from_slice(bytes);
            changed
        }
    }
    struct WriteOnly(Buffer);
    impl Surface for WriteOnly {
        fn get(&mut self, _: usize) -> u8 {
            panic!("scroll must not read device memory");
        }
        fn put(&mut self, offset: usize, byte: u8) {
            self.0.put(offset, byte);
        }
    }
    fn terminal_feed(t: &mut Text<Buffer>, bytes: &[u8]) {
        for &b in bytes {
            let mut steps = 0;
            while !t.terminal_byte(b) {
                steps += 1;
                assert!(steps < 10000, "render made no progress");
            }
        }
        while t.clear_line_step() {}
    }
    fn cell(t: &Text<Buffer>, x: usize, y: usize) -> std::vec::Vec<u8> {
        let mut result = std::vec::Vec::new();
        for row in y * 16..y * 16 + 16 {
            let start = row * t.layout.pitch + x * 12 * t.layout.bytes_per_pixel;
            result.extend_from_slice(&t.surface.0[start..start + 12 * t.layout.bytes_per_pixel]);
        }
        result
    }
    #[test]
    fn diagnostic_font_matches_terminal_without_consuming_ansi() {
        let layout = Layout::new(48, 32, 192, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut diag = Text::new(Buffer(std::vec![0; layout.byte_len()], 0), layout);
        let mut terminal = Text::new(Buffer(std::vec![0; layout.byte_len()], 0), layout);
        diag.set_diagnostic_terminal_font(true);

        terminal_feed(&mut terminal, b"A");
        terminal_feed(&mut diag, b"\x1b[1;");
        while !diag.byte(b'A') {}
        assert_eq!(cell(&diag, 0, 0), cell(&terminal, 0, 0));
        terminal_feed(&mut diag, b"31mB");
        assert!(diag.terminal.style().bold);
        assert_eq!(diag.terminal.style().foreground, 1);
    }

    #[test]
    fn geometry_excludes_reserved_rows_without_mutation() {
        let l = Layout::new(97, 81, 388, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![0; l.byte_len()], 0), l);
        assert_eq!(t.geometry(), (8, 5));
        t.reserve_top(2);
        assert_eq!(t.geometry(), (8, 3));
        assert_eq!(t.surface.1, 0);
        t.reserve_top(0);
        assert_eq!(t.geometry(), (8, 5));
    }
    #[test]
    fn terminal_erasure_modes_are_inclusive_bounded_and_style_preserving() {
        let l = Layout::new(48, 48, 192, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        for mode in 0..=2 {
            for display in [false, true] {
                let mut t = Text::new(Buffer(std::vec![0;l.byte_len()], 0), l);
                terminal_feed(&mut t, b"\x1b[41m\x1b[2J\x1b[2;2H\x1b[1;32;44m");
                let sequence = std::format!("\x1b[{mode}{}", if display { 'J' } else { 'K' });
                terminal_feed(&mut t, sequence.as_bytes());
                assert_eq!((t.x, t.y), (1, 1));
                assert_eq!(
                    t.terminal.style(),
                    crate::terminal::Style {
                        foreground: 2,
                        background: 4,
                        bold: true
                    }
                );
                for at in 0..12 {
                    let in_region = display || at / 4 == 1;
                    let erased = in_region
                        && match mode {
                            0 => at >= 5,
                            1 => at <= 5,
                            _ => true,
                        };
                    let expected = l
                        .rgb(crate::terminal::PALETTE[if erased { 4 } else { 1 }])
                        .to_le_bytes();
                    assert!(cell(&t, at % 4, at / 4).chunks(4).all(|p| p == expected));
                }
            }
        }
        let mut t = Text::new(Buffer(std::vec![0;l.byte_len()], 0), l);
        terminal_feed(&mut t, b"\x1b[41m\x1b[3");
        t.request_clear();
        while t.clear_line_step() {}
        assert!(t.surface.0.iter().all(|b| *b == 0));
        terminal_feed(&mut t, b"2mX"); // native clear preserves the partial CSI and SGR
        assert_eq!(t.terminal.style().foreground, 2);
        assert_eq!(t.terminal.style().background, 1);
    }
    #[test]
    fn terminal_attributes_scroll_erasure_cursor_and_padding() {
        for (bpp, masks) in [
            (16, [(5, 11), (6, 5), (5, 0)]),
            (24, [(8, 0), (8, 8), (8, 16)]),
            (32, [(8, 16), (8, 8), (8, 0)]),
        ] {
            let layout = Layout::new(49, 50, 49 * (bpp / 8) as u64 + 7, bpp, masks).unwrap();
            let mut t = Text::new(Buffer(std::vec![0xa5;layout.byte_len()+8], 0), layout);
            t.clear();
            terminal_feed(&mut t, b"\x1b[31;44mA\x1b[1mA\x1b[22;91mA");
            let regular = cell(&t, 0, 0);
            let bold = cell(&t, 1, 0);
            let bright = cell(&t, 2, 0);
            assert_ne!(regular, bold);
            assert_ne!(regular, bright);
            assert_ne!(bold, bright);
            terminal_feed(&mut t, b"\x1b[3;1H\n");
            // Original row scrolled off. Render distinctive row then scroll it.
            terminal_feed(
                &mut t,
                b"\x1b[2;1H\x1b[31;44mA\x1b[1mA\x1b[22;91mA\x1b[3;1H\n",
            );
            assert_eq!(cell(&t, 0, 0), regular);
            assert_eq!(cell(&t, 1, 0), bold);
            assert_eq!(cell(&t, 2, 0), bright);
            terminal_feed(&mut t, b"\x1b[1;2H\x1b[42m\x1b[0K");
            assert_eq!(cell(&t, 0, 0), regular);
            assert_eq!(cell(&t, 1, 0), cell(&t, 2, 0));
            assert_ne!(cell(&t, 1, 0), bold);
            let before = t.surface.0.clone();
            t.show_cursor();
            assert_ne!(before, t.surface.0);
            terminal_feed(&mut t, b"\x1b[?25l");
            assert_eq!(before, t.surface.0); // overlay restored exactly
            t.show_cursor();
            assert_eq!(before, t.surface.0);
            terminal_feed(&mut t, b"\x1b[107m\x1b[2K\x1b[?25h");
            let white_background = t.surface.0.clone();
            t.show_cursor();
            assert_ne!(white_background, t.surface.0);
            terminal_feed(&mut t, b"\x1b[?25l");
            assert_eq!(white_background, t.surface.0);
            terminal_feed(&mut t, b"\x1b[999;999H");
            assert_eq!((t.x, t.y), (3, 2));
            terminal_feed(&mut t, b"\x1b[999A\x1b[999D");
            assert_eq!((t.x, t.y), (0, 0));
            terminal_feed(&mut t, b"\x1b[2J");
            for y in 0..3 {
                for x in 0..4 {
                    assert_eq!(cell(&t, x, y), cell(&t, 0, 0));
                }
            }
            assert_eq!(&t.surface.0[layout.byte_len()..], &[0xa5; 8]);
            for row in 0..layout.height {
                assert!(
                    t.surface.0[row * layout.pitch + 49 * layout.bytes_per_pixel
                        ..(row + 1) * layout.pitch]
                        .iter()
                        .all(|b| *b == 0xa5)
                );
            }
        }
    }
    #[test]
    fn terminal_fragmentation_diagnostics_tabs_and_wrap() {
        let l = Layout::new(48, 48, 192, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![0;l.byte_len()], 0), l);
        terminal_feed(&mut t, b"\x1b[1;3");
        while !t.byte(b'D') {} // diagnostic cannot become a CSI parameter
        terminal_feed(&mut t, b"1mR");
        assert!(t.terminal.style().bold);
        assert_eq!(t.terminal.style().foreground, 1);
        assert_eq!((t.x, t.y), (2, 0));
        terminal_feed(&mut t, b"\t");
        assert_eq!((t.x, t.y), (2, 1));
        terminal_feed(&mut t, b"AB");
        assert_eq!((t.x, t.y), (4, 1)); // lazy wrap
        terminal_feed(&mut t, b"\rC");
        assert_eq!((t.x, t.y), (1, 1));
        terminal_feed(&mut t, b"\x1bc");
        assert_eq!((t.x, t.y), (0, 0));
        assert_eq!(t.terminal.style(), crate::terminal::Style::default());
    }
    #[test]
    fn shadow_scroll_matches_pixels_and_skips_unchanged_writes() {
        for (bpp, masks) in [
            (16, [(5, 11), (6, 5), (5, 0)]),
            (24, [(8, 16), (8, 8), (8, 0)]),
            (32, [(8, 16), (8, 8), (8, 0)]),
        ] {
            let l = Layout::new(49, 65, 49 * (bpp / 8) as u64 + 7, bpp, masks).unwrap();
            let initial = std::vec![0xa5;l.len];
            let mut direct = Text::new(Buffer(initial.clone(), 0), l);
            let mut buffered = Text::new(
                Buffered {
                    force_write: false,
                    device: WriteOnly(Buffer(initial.clone(), 0)),
                    shadow: Some(Shadow(initial)),
                },
                l,
            );
            for byte in b"one\ntwo\nthree\nfour\nfive\n\n\rX\x08!\n" {
                send(&mut direct, *byte);
                while !buffered.byte(*byte) {}
                while buffered.clear_line_step() {}
                assert_eq!(buffered.surface.device.0.0, direct.surface.0);
                assert_eq!(
                    buffered.surface.shadow.as_ref().unwrap().0,
                    direct.surface.0
                );
            }
            buffered.request_clear();
            while buffered.clear_line_step() {}
            let writes = buffered.surface.device.0.1;
            // A scroll of an empty screen is entirely RAM work, with zero MMIO.
            for _ in 0..8 {
                while !buffered.byte(b'\n') {}
                while buffered.clear_line_step() {}
            }
            assert_eq!(buffered.surface.device.0.1, writes);
            let mut fallback = Buffered::<_, Shadow> {
                force_write: false,
                device: Buffer(std::vec![0;16], 0),
                shadow: None,
            };
            fallback.pixel(1, 0x1234, 2);
            fallback.copy_span(0, 1, 2);
            assert_eq!(&fallback.device.0[..2], &[0x34, 0x12]);
        }
    }
    #[test]
    fn shadow_preserves_native_3840_by_2400_scroll_boundary() {
        let l = Layout::new(3840, 2400, 15360, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(
            Buffered {
                force_write: false,
                device: WriteOnly(Buffer(std::vec![0;l.len], 0)),
                shadow: Some(Shadow(std::vec![0;l.len])),
            },
            l,
        );
        t.y = 149;
        t.clear_x = None;
        assert!(t.byte(b'X'));
        let last = t.surface.device.0.0[149 * 16 * l.pitch..].to_vec();
        assert!(t.byte(b'\n'));
        while t.clear_line_step() {}
        assert_eq!(
            &t.surface.device.0.0[148 * 16 * l.pitch..149 * 16 * l.pitch],
            &last
        );
        assert!(
            t.surface.device.0.0[149 * 16 * l.pitch..]
                .iter()
                .all(|b| *b == 0)
        );
        assert_eq!(t.surface.device.0.0, t.surface.shadow.as_ref().unwrap().0);
    }
    fn send(t: &mut Text<Buffer>, byte: u8) {
        let mut retries = 0;
        while !t.byte(byte) {
            retries += 1;
            assert!(retries <= t.layout.width.div_ceil(12) * (t.layout.height / 16) + 1);
        }
        while t.clear_line_step() {}
    }
    #[test]
    fn destructive_backspace_erases_and_crosses_wrapped_rows() {
        let layout = Layout::new(24, 48, 96, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![0; layout.byte_len()], 0), layout);
        send(&mut t, b'A');
        send(&mut t, b'B');
        send(&mut t, b'C');
        assert_eq!((t.x, t.y), (1, 1));
        send(&mut t, 8);
        assert_eq!((t.x, t.y), (0, 1));
        send(&mut t, 8);
        assert_eq!((t.x, t.y), (1, 0));
        send(&mut t, 8);
        send(&mut t, 8);
        assert_eq!((t.x, t.y), (0, 0));
        assert!(t.surface.0.iter().all(|b| *b == 0));
    }
    #[test]
    fn recovery_preserves_text_and_position_and_cancels_fragments() {
        let layout = Layout::new(120, 48, 480, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        for fragment in [
            b"\x1b[31;1m\x1b[?25lAB\x1b[".as_slice(),
            b"AB\x1b]title",
            b"AB\x1b",
        ] {
            let mut t = Text::new(Buffer(std::vec![0; layout.byte_len()], 0), layout);
            terminal_feed(&mut t, fragment);
            t.hide_cursor();
            let text = t.surface.0.clone();
            let position = (t.x, t.y);
            t.recover_terminal();
            assert_eq!((t.x, t.y), position);
            assert_eq!(t.terminal.style(), crate::terminal::Style::default());
            assert!(t.cursor_visible && t.cursor.is_some());
            t.hide_cursor();
            assert_eq!(t.surface.0, text);
            terminal_feed(&mut t, b"X");
            assert_eq!((t.x, t.y), (position.0 + 1, position.1));
        }
    }
    #[test]
    fn native_clear_is_bounded_and_homes_cursor() {
        let layout = Layout::new(120, 64, 480, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![255; layout.byte_len()], 0), layout);
        t.reserve_top(2);
        send(&mut t, b'X');
        t.request_clear();
        let mut steps = 0;
        while t.clear_line_step() {
            steps += 1;
        }
        assert_eq!(steps, 10 * 64);
        assert_eq!((t.x, t.y, t.first_line), (0, 0, 0));
        assert!(t.surface.0.iter().all(|b| *b == 0));
        send(&mut t, b'A');
        assert_eq!((t.x, t.y), (1, 0));
    }
    #[test]
    fn reserved_artwork_survives_scrolling_then_console_expands() {
        let layout = Layout::new(320, 320, 1287, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![0xa5; layout.byte_len()], 0), layout);
        t.reserve_top(15);
        for _ in 0..20 {
            send(&mut t, b'X');
            send(&mut t, b'\n');
        }
        assert!(
            t.surface.0[..240 * layout.pitch()]
                .iter()
                .all(|b| *b == 0xa5)
        );
        t.reserve_top(0);
        for _ in 0..20 {
            send(&mut t, b'Y');
            send(&mut t, b'\n');
        }
        assert!(
            t.surface.0[..240 * layout.pitch()]
                .iter()
                .any(|b| *b != 0xa5)
        );
        for y in 0..320 {
            assert!(
                t.surface.0[y * layout.pitch() + 1280..(y + 1) * layout.pitch()]
                    .iter()
                    .all(|b| *b == 0xa5)
            );
        }
    }
    #[test]
    fn validates_layout_and_formats() {
        let rgb = [(8, 16), (8, 8), (8, 0)];
        for bpp in [0, 8, 15, 64] {
            assert!(Layout::new(640, 480, 2560, bpp, rgb).is_err());
        }
        for (w, h, p) in [
            (0, 480, 2560),
            (640, 0, 2560),
            (640, 480, 2559),
            (u64::MAX, 480, 2560),
            (640, u64::MAX, 2560),
        ] {
            assert!(Layout::new(w, h, p, 32, rgb).is_err());
        }
        assert!(Layout::new(640, 480, 2560, 32, [(8, 0), (8, 0), (8, 16)]).is_err());
        assert!(Layout::new(640, 480, 2560, 32, [(8, 25), (8, 8), (8, 0)]).is_err());
        assert_eq!(
            Layout::new(640, 480, 1280, 16, [(5, 11), (6, 5), (5, 0)])
                .unwrap()
                .rgb([255, 128, 0]),
            0xfbe0
        );
        assert_eq!(
            Layout::new(640, 480, 1920, 24, [(8, 0), (8, 8), (8, 16)])
                .unwrap()
                .rgb([1, 2, 3]),
            0x030201
        );
    }
    #[test]
    fn first_output_does_not_clear_the_full_screen() {
        let l = Layout::new(3840, 2400, 15360, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![0xa5; l.len], 0), l);
        assert_eq!(t.surface.1, 0);
        send(&mut t, b'A');
        assert_eq!(t.surface.1, (3840 * 16 + 12 * 16) * 4);
        assert!(t.surface.0[l.pitch * 16..].iter().all(|&b| b == 0xa5));
    }
    #[test]
    fn line_clearing_is_bounded_and_shared_by_interleaved_writers() {
        let l = Layout::new(1200, 16, 4800, 32, [(8, 16), (8, 8), (8, 0)]).unwrap();
        let mut t = Text::new(Buffer(std::vec![0xff; l.len], 0), l);
        while t.clear_line_step() {} // Finish the initial row before testing reuse.
        t.surface.0.fill(0xff);
        assert!(t.byte(b'\n'));
        for i in 0..100 {
            t.surface.1 = 0;
            // Different callers retry different bytes; neither may render until
            // the shared clear finishes, and each lock scope touches one cell.
            assert!(!t.byte(if i % 2 == 0 { b'A' } else { b'B' }));
            assert_eq!(t.surface.1, 12 * 16 * 4);
        }
        assert!(t.surface.0.iter().all(|&b| b == 0));
        assert!(t.byte(b'B'));
        assert!(t.byte(b'A'));
        assert_eq!((t.x, t.y), (2, 0));
        assert!(!t.clear_line_step());
        assert!(t.surface.0.iter().any(|&b| b != 0));
    }
    #[test]
    fn scrolling_preserves_row_order_and_bounds_each_step() {
        for (bpp, masks) in [
            (16, [(5, 11), (6, 5), (5, 0)]),
            (24, [(8, 16), (8, 8), (8, 0)]),
            (32, [(8, 16), (8, 8), (8, 0)]),
        ] {
            for (width, height) in [(12, 16), (25, 33), (25, 65)] {
                let visible = width as usize * (bpp / 8) as usize;
                let l = Layout::new(width, height, visible as u64 + 7, bpp, masks).unwrap();
                let mut t = Text::new(Buffer(std::vec![0xa5; l.len], 0), l);
                t.clear();
                for _ in 0..height / 16 {
                    send(&mut t, b'A');
                    send(&mut t, b'\n');
                }
                for _ in 0..3 {
                    let before = t.surface.0.clone();
                    assert!(t.byte(b'\n'));
                    loop {
                        t.surface.1 = 0;
                        if !t.clear_line_step() {
                            break;
                        }
                        assert!(t.surface.1 <= 12 * 16 * l.bytes_per_pixel);
                    }
                    let bottom = (l.height / 16 - 1) * 16;
                    for y in 0..bottom {
                        assert_eq!(
                            &t.surface.0[y * l.pitch..y * l.pitch + visible],
                            &before[(y + 16) * l.pitch..(y + 16) * l.pitch + visible]
                        );
                    }
                    for y in bottom..bottom + 16 {
                        assert!(
                            t.surface.0[y * l.pitch..y * l.pitch + visible]
                                .iter()
                                .all(|&b| b == 0)
                        );
                    }
                    for y in 0..l.height {
                        assert!(
                            t.surface.0[y * l.pitch + visible..(y + 1) * l.pitch]
                                .iter()
                                .all(|&b| b == 0xa5)
                        );
                    }
                    assert_eq!((t.x, t.y), (0, l.height / 16 - 1));
                    assert_eq!(
                        &t.surface.0[(bottom + 16) * l.pitch..],
                        &before[(bottom + 16) * l.pitch..]
                    );
                    send(&mut t, b'B');
                }
            }
        }
    }
    #[test]
    fn rendering_respects_padding_wrap_and_clears_reused_lines() {
        for (bpp, masks) in [
            (16, [(5, 11), (6, 5), (5, 0)]),
            (24, [(8, 0), (8, 8), (8, 16)]),
            (32, [(8, 16), (8, 8), (8, 0)]),
        ] {
            let pitch = 24 * (bpp / 8) + 7;
            let l = Layout::new(24, 33, pitch.into(), bpp, masks).unwrap();
            let mut t = Text::new(Buffer(std::vec![0xa5; l.len + 8], 0), l);
            t.clear();
            send(&mut t, b'A');
            send(&mut t, b'B');
            send(&mut t, b'C'); // wraps to row 1
            assert_eq!((t.x, t.y), (1, 1));
            let previous_bottom = t.surface.0[16 * l.pitch..32 * l.pitch].to_vec();
            send(&mut t, b'\n'); // moves row 1 up and clears the bottom row
            assert_eq!((t.x, t.y), (0, 1));
            assert_eq!(&t.surface.0[..16 * l.pitch], &previous_bottom);
            assert!((16..32).all(|y| {
                t.surface.0[y * l.pitch..y * l.pitch + 24 * l.bytes_per_pixel]
                    .iter()
                    .all(|&b| b == 0)
            }));
            send(&mut t, 255);
            send(&mut t, b'\r');
            send(&mut t, b' ');
            for y in 0..33 {
                assert!(
                    t.surface.0[y * l.pitch + 24 * l.bytes_per_pixel..(y + 1) * l.pitch]
                        .iter()
                        .all(|&b| b == 0xa5)
                );
            }
            assert!(t.surface.0[l.len..].iter().all(|&b| b == 0xa5));
        }
    }
}
