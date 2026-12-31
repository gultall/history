//! Editor owns the source and viewport. A worker owns its immutable snapshot
//! and builds one replacement layout without borrowing Editor or its fonts.
use crate::{
    desktop::*, editor_buffer::Buffer as Document, entry, markdown_preview as render, scrollbar,
    storage::Buffer,
};
use core::sync::atomic::{AtomicBool, Ordering};
use gultall_syscall as p;
use gultall_text::Surface;

const PAD: usize = 8;
const BACKGROUND: u32 = 0x001d2634;
pub const COMPLETED: u64 = u64::MAX - 9;

pub fn markdown_path(path: &[u8]) -> bool {
    let name = path.rsplit(|&byte| byte == b'/').next().unwrap_or_default();
    name.iter()
        .rposition(|&byte| byte == b'.')
        .is_some_and(|dot| {
            dot != 0
                && [b"md".as_slice(), b"markdown"]
                    .iter()
                    .any(|suffix| name[dot + 1..].eq_ignore_ascii_case(suffix))
        })
}

#[derive(Default)]
pub struct Preview {
    pub(super) shown: bool,
    changed: bool,
    generation: u64,
    columns: usize,
    layout: Option<render::Layout>,
    error: Option<i64>,
    vertical: scrollbar::Scrollbar,
    horizontal: scrollbar::Scrollbar,
}

impl Preview {
    pub fn reset(&mut self, shown: bool) {
        *self = Self {
            shown,
            changed: shown,
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }

    pub fn toggle(&mut self) {
        self.reset(!self.shown);
    }

    pub fn source_width(&self, width: usize) -> usize {
        if self.shown && width >= 96 {
            width / 2
        } else {
            width
        }
    }

    pub fn changed(&mut self) {
        self.changed = true;
        self.error = None;
    }

    pub fn update(
        &mut self,
        active: &mut Option<Job>,
        doc: &Document,
        width: usize,
        sender: u64,
    ) -> bool {
        let columns = (width.saturating_sub(2 * PAD + scrollbar::WIDTH) / render::CELL).max(1);
        if self.columns != columns {
            self.columns = columns;
            self.changed = true;
        }
        let mut redraw = false;
        if let Some(job) = active.as_ref() {
            if job.generation != self.generation {
                job.cancel();
            }
            if job.ready() {
                let job = active.take().unwrap();
                let current = self.shown && job.generation == self.generation;
                let outcome = job.finish();
                if current {
                    match outcome {
                        Ok(layout) => {
                            self.layout = Some(layout);
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                    redraw = true;
                }
            }
        }
        if active.is_none() && self.shown && width > 0 && self.changed {
            self.changed = false;
            match Job::start(self.generation, columns, doc, sender) {
                Ok(job) => *active = Some(job),
                Err(error) => {
                    self.error = Some(error);
                    redraw = true;
                }
            }
        }
        redraw
    }

    fn body_height(&self, height: usize) -> usize {
        if self.horizontal.end() > 0 {
            height.saturating_sub(scrollbar::WIDTH)
        } else {
            height
        }
    }

    pub fn event(
        &mut self,
        op: u64,
        offset: u64,
        b: u64,
        start: usize,
        width: usize,
        height: usize,
    ) -> (bool, bool) {
        let before = (self.vertical, self.horizontal);
        if op == WINDOW_RESET {
            self.vertical.event(op, 0, 0, 0, 0);
            self.horizontal.event(op, 0, 0, 0, 0);
            return (false, before != (self.vertical, self.horizontal));
        }
        if width == 0 {
            return (false, false);
        }
        let x = (offset as u32 as i32).saturating_sub(start as i32);
        let y = (offset >> 32) as i32;
        let in_pane = (0..width as i32).contains(&x) && (0..height as i32).contains(&y);
        let body = self.body_height(height);
        let used = if in_pane && op == WINDOW_WHEEL && b as u32 == u32::from(p::REL_WHEEL) {
            self.vertical
                .step(-((b >> 32) as i32 as isize) * render::ROW as isize * 3);
            true
        } else if self.horizontal.dragging() || (in_pane && y >= body as i32) {
            let swapped = u64::from(y as u32) | (u64::from(x as u32) << 32);
            self.horizontal.event(
                op,
                swapped,
                b,
                height,
                width.saturating_sub(scrollbar::WIDTH),
            )
        } else if in_pane || self.vertical.dragging() {
            let local = u64::from(x as u32) | (u64::from(y as u32) << 32);
            self.vertical.event(op, local, b, width, body)
        } else {
            false
        };
        (used || in_pane, before != (self.vertical, self.horizontal))
    }

    pub fn take_error(&mut self) -> Option<&'static str> {
        let error = self.error.take()?;
        // Retire the failed layout before repainting after dismissal.
        self.layout = None;
        Some(if error == -27 {
            "This file is too large for Markdown Preview."
        } else {
            "Could not render the Markdown preview."
        })
    }

    pub fn paint_failed(&mut self) {
        self.error = Some(-5);
    }

    pub fn paint(
        &mut self,
        pixels: &mut [u32],
        stride: usize,
        width: usize,
        height: usize,
        fonts: &mut render::Fonts<'_>,
    ) -> Result<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        for y in 0..height {
            pixels[y * stride..y * stride + width].fill(BACKGROUND);
            pixels[y * stride] = 0x00445062;
        }
        let text_width = width.saturating_sub(2 * PAD + scrollbar::WIDTH);
        let page = (text_width / render::CELL).max(1);
        let (columns, lines) = self
            .layout
            .as_ref()
            .map_or((0, 0), |view| (view.columns, view.height + PAD));
        self.horizontal.set_extent(columns, page);
        let body = self.body_height(height);
        self.vertical.set_extent(lines, body.saturating_sub(PAD));
        self.vertical.draw_region(pixels, stride, width, body);
        if body < height {
            self.horizontal.draw_horizontal(
                &mut pixels[body * stride..],
                stride,
                width.saturating_sub(scrollbar::WIDTH),
                height - body,
            );
        }
        if body <= PAD || text_width == 0 {
            return Ok(());
        }
        let mut surface = Surface::new(
            &mut pixels[PAD * stride + PAD..],
            text_width,
            body - PAD,
            stride,
        )?;
        if self.error.is_some() {
            return Ok(());
        }
        if let Some(view) = &self.layout {
            view.paint(
                &mut surface,
                fonts,
                (text_width, body - PAD),
                (self.horizontal.top, self.vertical.top),
            )
        } else {
            Ok(())
        }
    }
}

struct Work {
    canceled: AtomicBool,
    done: AtomicBool,
    sender: u64,
    columns: usize,
    source: Buffer<u8>,
    result: Option<Result<render::Layout>>,
}

pub struct Job {
    generation: u64,
    work: Mapping,
    thread: Option<Handle>,
}

impl Job {
    fn start(generation: u64, columns: usize, doc: &Document, sender: u64) -> Result<Self> {
        if doc.len() > render::SOURCE_LIMIT {
            return Err(-27);
        }
        let mut source = Buffer::new();
        source.reserve(doc.len())?;
        for bytes in doc.range(0, doc.len()) {
            source.append(bytes)?;
        }
        let work = Mapping::new(size_of::<Work>())?;
        let ptr = work.ptr.cast::<Work>().as_ptr();
        // SAFETY: work owns an aligned, writable mapping for one Work.
        unsafe {
            ptr.write(Work {
                canceled: AtomicBool::new(false),
                done: AtomicBool::new(false),
                sender,
                columns,
                source,
                result: None,
            });
        }
        match thread_with_stack(preview_entry, ptr as u64, 64 * 1024) {
            Ok(thread) => Ok(Self {
                generation,
                work,
                thread: Some(thread),
            }),
            Err(error) => {
                // SAFETY: thread creation failed and the mapping is exclusive.
                unsafe { ptr.drop_in_place() };
                Err(error)
            }
        }
    }

    fn cancel(&self) {
        // SAFETY: only the atomic flag is shared until the worker joins.
        unsafe { &*core::ptr::addr_of!((*self.work.ptr.cast::<Work>().as_ptr()).canceled) }
            .store(true, Ordering::Relaxed);
    }

    fn ready(&self) -> bool {
        // SAFETY: only the atomic flag is shared until the worker joins.
        unsafe { &*core::ptr::addr_of!((*self.work.ptr.cast::<Work>().as_ptr()).done) }
            .load(Ordering::Acquire)
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take()
            && join(&thread).is_err()
        {
            p::exit_status(1);
        }
    }

    fn finish(mut self) -> Result<render::Layout> {
        self.join();
        // SAFETY: the worker has joined. This Job owns the published result.
        unsafe { self.work.ptr.cast::<Work>().as_mut().result.take() }.ok_or(-5)?
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.cancel();
            self.join();
        }
        // SAFETY: Work is initialized and this is its sole remaining owner.
        unsafe { self.work.ptr.cast::<Work>().as_ptr().drop_in_place() };
    }
}

entry!(preview_entry, preview_worker);

extern "C" fn preview_worker(argument: u64) -> ! {
    let work = argument as *mut Work;
    // SAFETY: Job keeps the mapping alive until join. The worker exclusively
    // owns the snapshot and result and shares only the two atomic fields.
    let sender = unsafe {
        let source = &*core::ptr::addr_of!((*work).source);
        let canceled = &*core::ptr::addr_of!((*work).canceled);
        (*work).result = Some(render::layout(source, (*work).columns, canceled));
        let sender = (*work).sender;
        (*work).done.store(true, Ordering::Release);
        sender
    };
    // If the queue is full, its existing events wake Editor, which checks
    // worker readiness before waiting again.
    let _ = send(sender, &header(COMPLETED, 0, 0), None);
    thread_exit()
}
