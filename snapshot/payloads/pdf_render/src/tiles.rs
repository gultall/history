//! Device-space tiles belong to one document. Page, scale and tile origin
//! identify reusable pixels across panning, resizing and page changes.
use crate::protocol::Layout;
use hayro::{
    RenderCache,
    hayro_interpret::util::TransformExt,
    hayro_syntax::page::Page,
    kurbo::Affine,
    render_into,
    vello_cpu::{
        Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit,
        color::palette::css::WHITE,
    },
};
use std::{collections::VecDeque, io};

const SIDE: usize = 512;
// Each render_into interprets the entire page. Coalesce adjacent columns
// for common reading widths. Keep the grid independent of pan and window
// size and cap a single raster at 2048 × 512 (4 MiB).
fn column_width(layout: Layout) -> usize {
    if layout.full.0 <= 4 * SIDE {
        layout.full.0
    } else {
        SIDE
    }
}

const BUDGET: usize = 16 * 1024 * 1024;

#[derive(PartialEq)]
struct Key {
    number: u32,
    scale: u64,
    x: usize,
    y: usize,
}
struct Tile {
    key: Key,
    pixels: Pixmap,
}

// Charge a minimum allocation even for narrow edge tiles so the
// number of entries and the cost of searching them stay bounded.
fn charge(bytes: usize) -> usize {
    (bytes + size_of::<Tile>()).next_multiple_of(4096)
}

#[derive(Default)]
pub struct Cache {
    tiles: VecDeque<Tile>,
    used: usize,
}

impl Cache {
    fn get<'a>(
        &mut self,
        key: Key,
        layout: Layout,
        page: &'a Page<'a>,
        cache: &RenderCache<'a>,
    ) -> &Tile {
        if let Some(i) = self.tiles.iter().position(|t| t.key == key) {
            let tile = self.tiles.remove(i).unwrap();
            self.tiles.push_front(tile);
        } else {
            let w = column_width(layout).min(layout.full.0 - key.x) as u16;
            let h = SIDE.min(layout.full.1 - key.y) as u16;
            let bytes = charge(w as usize * h as usize * 4);
            while self.used + bytes > BUDGET {
                let old = self.tiles.pop_back().unwrap();
                self.used -= charge(old.pixels.data_as_u8_slice().len());
            }
            let mut ctx = RenderContext::new(w, h);
            let transform = Affine::translate((-(key.x as f64), -(key.y as f64)))
                * Affine::scale(layout.scale)
                * page.initial_transform(true).to_kurbo();
            render_into(
                page,
                cache,
                &Default::default(),
                &Default::default(),
                &mut ctx,
                transform,
            );
            ctx.flush();
            let mut pixels = Pixmap::new(w, h);
            ctx.render_with(
                &mut pixels,
                &mut Resources::default(),
                RasterizerSettings {
                    target_init: TargetInit::Clear(WHITE),
                    ..Default::default()
                },
            );
            for pixel in pixels.data_as_u8_slice_mut().as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
                pixel[3] = 0;
            }
            self.used += bytes;
            self.tiles.push_front(Tile { key, pixels });
        }
        &self.tiles[0]
    }

    pub fn viewport<'a>(
        &mut self,
        page: &'a Page<'a>,
        number: u32,
        layout: Layout,
    ) -> io::Result<Vec<u8>> {
        let (w, h) = layout.visible;
        let len = w
            .checked_mul(h)
            .and_then(|n| n.checked_mul(4))
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut frame = Vec::new();
        frame
            .try_reserve_exact(len)
            .map_err(|_| io::ErrorKind::OutOfMemory)?;
        frame.resize(len, 0);
        let (left, top) = layout.origin;
        let cache = RenderCache::new();
        let column = column_width(layout);
        for y in (top / SIDE * SIDE..top + h).step_by(SIDE) {
            for x in (left / column * column..left + w).step_by(column) {
                let key = Key {
                    number,
                    scale: layout.scale.to_bits(),
                    x,
                    y,
                };
                let tile = self.get(key, layout, page, &cache);
                let stride = tile.pixels.width() as usize;
                let start = left.max(x);
                let bytes = ((left + w).min(x + stride) - start) * 4;
                for row in top.max(y)..(top + h).min(y + SIDE) {
                    let src = ((row - y) * stride + start - x) * 4;
                    let dst = ((row - top) * w + start - left) * 4;
                    frame[dst..dst + bytes]
                        .copy_from_slice(&tile.pixels.data_as_u8_slice()[src..src + bytes]);
                }
            }
        }
        Ok(frame)
    }
}

#[test]
fn eviction_preserves_recently_used_tiles() {
    let guide = include_bytes!("../../../config/pdf-guide.pdf");
    let pdf = hayro::hayro_syntax::Pdf::new(guide.to_vec()).unwrap();
    let page = &pdf.pages()[2];
    let mut cache = Cache::default();
    let capacity = BUDGET / charge(SIDE * SIDE * 4);
    let mut render = |x| {
        let view = crate::View {
            page: 3,
            percent: 2000,
            viewport: (1, 1),
            pan: (x, 0),
        };
        cache
            .viewport(page, 3, view.layout(page.render_dimensions()).unwrap())
            .unwrap();
        assert!(cache.used <= BUDGET);
    };
    for i in 0..capacity {
        render(i * SIDE);
    }
    render(0);
    render(capacity * SIDE);
    assert_eq!(cache.tiles.len(), capacity);
    assert!(cache.tiles.iter().any(|t| t.key.x == 0));
    assert!(!cache.tiles.iter().any(|t| t.key.x == SIDE));
}
