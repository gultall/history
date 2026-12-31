//! One private renderer per open document. No desktop capabilities.
use hayro::hayro_syntax::{
    Filter, Pdf, PdfData,
    object::{Object, Stream},
};
use std::io::{self, Read, Write};
#[cfg(test)]
#[path = "../../pdf_viewer/movement.rs"]
mod movement;
#[path = "../../pdf_viewer/protocol.rs"]
mod protocol;
mod source;
mod tiles;
use protocol::View;

// Hayro stores joined page streams in per-page OnceLocks. Recycle the
// parser when those streams exceed the retention budget. This is not a
// limit on the size of a single document or the page being rendered.
const STREAM_BUDGET: usize = 8 * 1024 * 1024;

struct Parsed {
    pdf: Pdf,
    validated: Vec<bool>,
    retained: usize,
}

impl Parsed {
    fn new(data: PdfData) -> Option<Self> {
        let pdf = Pdf::new(data).ok()?;
        let mut validated = Vec::new();
        validated.try_reserve_exact(pdf.pages().len()).ok()?;
        validated.resize(pdf.pages().len(), false);
        Some(Self {
            pdf,
            validated,
            retained: 0,
        })
    }

    fn validate(&mut self, index: usize) -> Option<()> {
        if !*self.validated.get(index)? {
            validate_contents(&self.pdf, index)?;
            let bytes = self.pdf.pages()[index].page_stream().map_or(0, <[u8]>::len);
            self.retained = self.retained.saturating_add(bytes);
            self.validated[index] = true;
        }
        Some(())
    }
}

struct Renderer {
    data: PdfData,
    parsed: Option<Parsed>,
    cache: tiles::Cache,
}

impl Renderer {
    fn new(data: PdfData) -> Option<Self> {
        let bytes = data.as_ref();
        if !bytes.starts_with(b"%PDF-") || !bytes.trim_ascii_end().ends_with(b"%%EOF") {
            return None;
        }
        Some(Self {
            data,
            parsed: None,
            cache: Default::default(),
        })
    }
    fn render(&mut self, view: View) -> Option<([u32; 3], Vec<u8>)> {
        self.render_with_budget(view, STREAM_BUDGET)
    }

    fn render_with_budget(&mut self, view: View, budget: usize) -> Option<([u32; 3], Vec<u8>)> {
        let index = view.page.checked_sub(1)? as usize;
        // Taking ownership also drops partial parser state on failure.
        let mut parsed = self
            .parsed
            .take()
            .or_else(|| Parsed::new(self.data.clone()))?;
        parsed.validate(index)?;
        let pages = parsed.pdf.pages();
        let count = pages.len().try_into().ok()?;
        let page = pages.get(index)?;
        let points = page.render_dimensions();
        let layout = view.layout(points)?;
        let pixels = self.cache.viewport(page, view.page, layout).ok()?;
        if parsed.retained <= budget {
            self.parsed = Some(parsed);
        }
        Some(([count, points.0.to_bits(), points.1.to_bits()], pixels))
    }
}

// Hayro skips bad references and failed decodes when joining a Contents
// array. Check each member once per parsed page before caching it. PDF
// streams must be indirect objects. Missing or null Contents is blank.
fn validate_contents(pdf: &Pdf, index: usize) -> Option<()> {
    let page = pdf.pages().get(index)?;
    let dict = page.raw();
    if dict.contains_key(b"Contents") {
        match dict.get::<Object<'_>>(b"Contents")? {
            Object::Null(_) => {}
            Object::Stream(stream) => {
                check_filters(&stream)?;
                page.page_stream()?;
            }
            Object::Array(array) => {
                for entry in array.raw_iter() {
                    let stream = pdf.xref().get::<Stream<'_>>(entry.as_obj_ref()?.into())?;
                    check_filters(&stream)?;
                    stream.decoded_data().ok()?;
                }
            }
            _ => return None,
        }
    }
    Some(())
}

fn check_filters(stream: &Stream<'_>) -> Option<()> {
    let dict = stream.dict();
    let filters = stream.filters();
    // Hayro silently drops unrecognized filters.
    if dict.contains_key(b"Filter") {
        let count = match dict.get::<Object<'_>>(b"Filter")? {
            Object::Name(_) => 1,
            Object::Array(array) => array.raw_iter().count(),
            Object::Null(_) => 0,
            _ => return None,
        };
        if count != filters.len() {
            return None;
        }
    }
    if filters.first() == Some(&Filter::FlateDecode) {
        check_zlib(&stream.raw_data())?;
    }
    Some(())
}

// Hayro recovers partial Flate data even on invalid input. Require an
// intact zlib stream and checksum without retaining another decoded copy.
fn check_zlib(bytes: &[u8]) -> Option<()> {
    use zlib_rs::{Inflate, InflateFlush, Status};
    let mut decoder = Inflate::new(true, 15);
    let mut buffer = [0; 16 * 1024];
    loop {
        let input = &bytes[decoder.total_in() as usize..];
        match decoder
            .decompress(input, &mut buffer, InflateFlush::NoFlush)
            .ok()?
        {
            Status::StreamEnd => return Some(()),
            Status::BufError => return None,
            Status::Ok => {}
        }
    }
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut size = [0; 8];
    input.read_exact(&mut size)?;
    let mut renderer = Renderer::new(source::open(u64::from_le_bytes(size))?);
    let mut request = [0; 24];
    while input.read_exact(&mut request).is_ok() {
        let view = View::decode(request);
        if let Some((header, pixels)) = renderer.as_mut().and_then(|r| r.render(view)) {
            output.write_all(header.map(u32::to_le_bytes).as_flattened())?;
            output.write_all(&pixels)?;
        } else {
            output.write_all(&[0; 12])?;
        }
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const GUIDE: &[u8] = include_bytes!("../../../config/pdf-guide.pdf");
    fn view() -> View {
        View {
            page: 1,
            percent: 100,
            viewport: (640, 480),
            pan: (0, 0),
        }
    }
    fn document(contents: &str) -> PdfData {
        let mut pdf = String::from("%PDF-1.7\n");
        let mut xref = String::from("xref\n0 7\n0000000000 65535 f \n");
        for (i, body) in [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 60] /Resources << >> {contents} >>"
            ),
            "<< /Length 4 >>\nstream\nq Q\nendstream",
            "<< /Filter /FlateDecode /Length 8 >>\nstream\nbad data\nendstream",
            "[4 0 R 5 0 R]",
        ]
        .iter()
        .enumerate()
        {
            xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
            pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        format!(
            "{pdf}{xref}trailer\n<< /Root 1 0 R /Size 7 >>\nstartxref\n{}\n%%EOF\n",
            pdf.len()
        )
        .into_bytes()
        .into()
    }
    #[test]
    fn reject_incomplete_page_contents() {
        for contents in [
            "[5 0 R]",
            "[4 0 R 5 0 R]",
            "6 0 R",
            "[4 0 R 9 0 R]",
            "[4 0 R 2 0 R]",
            "[null]",
            "9 0 R",
            "5 0 R",
        ] {
            let mut r = Renderer::new(document(&format!("/Contents {contents}"))).unwrap();
            for _ in 0..2 {
                assert!(r.render(view()).is_none(), "{contents}");
            }
        }
    }
    #[test]
    fn accept_blank_pages_and_valid_streams() {
        for contents in [
            "",
            "/Contents null",
            "/Contents []",
            "/Contents 4 0 R",
            "/Contents [4 0 R 4 0 R]",
        ] {
            let mut r = Renderer::new(document(contents)).unwrap();
            assert!(r.render(view()).is_some(), "{contents}");
        }
    }
    #[test]
    fn invalid_input_and_geometry() {
        for bytes in [
            b"".as_slice(),
            b"%PDF-1.7\n%%EOF",
            &GUIDE[..GUIDE.len() / 2],
        ] {
            assert!(
                Renderer::new(bytes.to_vec().into())
                    .and_then(|mut r| r.render(view()))
                    .is_none()
            );
        }
        for points in [(f32::NAN, 1.), (1., f32::INFINITY), (0., 5.)] {
            assert!(view().layout(points).is_none())
        }
        let mut r = Renderer::new(GUIDE.to_vec().into()).unwrap();
        for page in [0, 4, u32::MAX] {
            assert!(r.render(View { page, ..view() }).is_none())
        }
    }
    #[test]
    fn parser_reuse_charges_each_stream_once_and_recycles() {
        let mut r = Renderer::new(GUIDE.to_vec().into()).unwrap();
        let first = r.render(view()).unwrap();
        let bytes = r.parsed.as_ref().unwrap().retained;
        assert!(bytes > 0);
        r.render(View { page: 2, ..view() }).unwrap();
        let total = r.parsed.as_ref().unwrap().retained;
        assert!(total > bytes);
        assert_eq!(r.render(view()).unwrap(), first);
        assert_eq!(r.parsed.as_ref().unwrap().retained, total);
        assert_eq!(r.render_with_budget(view(), total - 1).unwrap(), first);
        assert!(r.parsed.is_none());
        assert_eq!(r.render(view()).unwrap(), first);
        assert_eq!(r.parsed.as_ref().unwrap().retained, bytes);
    }
    #[test]
    fn reader_and_page_layouts() {
        let mut r = Renderer::new(GUIDE.to_vec().into()).unwrap();
        let v = View {
            viewport: (628, 388),
            percent: protocol::FIT_WIDTH,
            ..view()
        };
        let points = (480., 600.);
        assert_eq!(v.layout(points).unwrap().full, (628, 785));
        assert_eq!(r.render(v).unwrap().1.len(), 628 * 388 * 4);
        let best = View {
            percent: protocol::FIT_PAGE,
            ..v
        };
        assert_eq!(best.layout(points).unwrap().full, (310, 388));
        assert_eq!(r.render(best).unwrap().1.len(), 310 * 388 * 4);
        let wide = View {
            viewport: (800, 600),
            ..v
        };
        assert_eq!(wide.layout(points).unwrap().full, (800, 1000));
    }

    #[test]
    fn guide_pages_and_protocol() {
        let mut r = Renderer::new(GUIDE.to_vec().into()).unwrap();
        for (i, accent) in [[95, 113, 14], [156, 94, 36], [43, 64, 166]]
            .iter()
            .enumerate()
        {
            let v = View {
                page: i as u32 + 1,
                ..view()
            };
            assert_eq!(View::decode(v.encode()), v);
            let ([count, _, _], pixels) = r.render(v).unwrap();
            assert_eq!((count, pixels.len()), (3, 480 * 480 * 4));
            assert_eq!(&pixels[4..7], accent);
        }
    }
    #[test]
    fn panning_across_tiles_preserves_overlap() {
        let mut r = Renderer::new(GUIDE.to_vec().into()).unwrap();
        let v = View {
            percent: 400,
            ..view()
        };
        let (_, a) = r.render(v).unwrap();
        let (_, b) = r
            .render(View {
                pan: (255, 120),
                ..v
            })
            .unwrap();
        for y in 0..360 {
            let src = ((120 + y) * 640 + 255) * 4;
            let dst = y * 640 * 4;
            assert_eq!(&a[src..src + 385 * 4], &b[dst..dst + 385 * 4]);
        }
    }
}
