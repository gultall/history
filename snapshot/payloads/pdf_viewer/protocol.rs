//! Private little-endian pipe protocol. fd 3 is the document. Send its
//! u64 length once, then one View per request. Replies start with three
//! u32 words (page count and two f32 point sizes), followed by exactly
//! the intersecting BGRX rectangle. Zero count rejects just this request.
pub const FIT_PAGE: u32 = 0;
pub const FIT_WIDTH: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub page: u32,
    pub percent: u32, // manual percentage or FIT_PAGE / FIT_WIDTH
    pub viewport: (usize, usize),
    pub pan: (usize, usize),
}

impl View {
    pub fn layout(self, points: (f32, f32)) -> Option<Layout> {
        let (w, h) = (points.0 as f64, points.1 as f64);
        let (vw, vh) = self.viewport;
        if !(w.is_finite() && h.is_finite() && w > 0. && h > 0.) || vw == 0 || vh == 0 {
            return None;
        }
        let scale = match self.percent {
            FIT_PAGE => (vw as f64 / w).min(vh as f64 / h),
            FIT_WIDTH => vw as f64 / w,
            percent => percent as f64 / 100.,
        };
        let dim = |p: f64| {
            let n = p * scale;
            (n <= u32::MAX as f64).then(|| ((n + 0.000001) as usize).max(1))
        };
        let full = (dim(w)?, dim(h)?);
        let visible = (vw.min(full.0), vh.min(full.1));
        let origin = (
            self.pan.0.min(full.0 - visible.0),
            self.pan.1.min(full.1 - visible.1),
        );
        Some(Layout {
            full,
            visible,
            origin,
            scale,
        })
    }

    #[allow(dead_code)] // Sender only.
    pub fn encode(self) -> [u8; 24] {
        [
            self.page,
            self.percent,
            self.viewport.0 as u32,
            self.viewport.1 as u32,
            self.pan.0 as u32,
            self.pan.1 as u32,
        ]
        .map(u32::to_le_bytes)
        .as_flattened()
        .try_into()
        .unwrap()
    }
    #[allow(dead_code)] // Receiver only.
    pub fn decode(bytes: [u8; 24]) -> Self {
        let [page, percent, w, h, x, y] = bytes
            .as_chunks::<4>()
            .0
            .first_chunk::<6>()
            .unwrap()
            .map(u32::from_le_bytes);
        Self {
            page,
            percent,
            viewport: (w as usize, h as usize),
            pan: (x as usize, y as usize),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Layout {
    pub full: (usize, usize),
    pub visible: (usize, usize),
    pub origin: (usize, usize),
    pub scale: f64,
}
