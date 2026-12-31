#![cfg_attr(not(test), no_std)]
// The host harness exercises canvas and menu logic without native entry.
#![cfg_attr(test, allow(dead_code))]

mod app_menu;
#[path = "lib/buffer.rs"]
mod buffer;
#[path = "lib/ui/window_tabs.rs"]
mod tabs;
use buffer as storage;
#[path = "paint/canvas.rs"]
mod canvas;
mod clipboard_client;
mod clipboard_wire;
mod desktop;
mod desktop_client;
#[path = "lib/fs.rs"]
#[allow(dead_code)]
mod fs;
mod graphics_trace;
#[path = "lib/image.rs"]
#[allow(dead_code)]
mod image;
#[path = "paint/label.rs"]
mod label;
#[path = "lib/png_encode.rs"]
mod png_encode;
#[path = "lib/png_save.rs"]
mod save;
#[path = "paint/toolbox.rs"]
mod toolbox;
mod ui_dialogs;
use ui_dialogs::textbox;
#[path = "lib/ui_font.rs"]
#[allow(dead_code)]
mod ui_font;

use app_menu::{Input, Item, Menu, MenuBar, Shortcut, fill};
use buffer::Buffer;
use canvas::{Canvas, Pixels, Point, WHITE};
use desktop::*;
use desktop_client::{Client, UploadError, Watchdog, WindowEvents};
use graphics_trace::{COMPARISON, ENABLED as TRACE, Trace};
use gultall_syscall as p;
use gultall_text::{Font, Surface};
use label::{Fonts, Label};
use toolbox::{Control, Tool, WIDTHS};

const TITLE: &[u8] = b"Paint";
const ICON: &[u8] = include_bytes!("../config/icons/paint.png");
const INITIAL: (usize, usize) = (640, 420);
const BLANK: (usize, usize) = (624, 330);
const CANVAS_X: usize = 8;
const TAB_Y: usize = 124;
const CANVAS_Y: usize = TAB_Y + tabs::HEIGHT;
const CANVAS_MARGIN: usize = 8;
const BAR: u32 = 0x00282f3a;
const WORKSPACE: u32 = 0x00171b24;
const INK: u32 = 0x00f2f5f9;

const PRESENTATION_RETRY: u64 = 1_000_000_000;
const ALLOCATION_FAULT: Option<&str> = option_env!("GULTALL_M36I_PAINT_ALLOC");

#[path = "lib/ui/slider.rs"]
mod slider;
fn rgb_track(channel: usize, width: usize) -> PixelRect {
    PixelRect {
        x: 406,
        y: 32 + channel * 19,
        width: width.saturating_sub(416).min(262),
        height: 16,
    }
}
const PALETTE: [u32; 12] = [
    0x000000, 0xbf2328, 0x1765c2, 0x138c46, 0xf1c731, 0xf48125, 0x7a3caa, 0x09a0a3, 0x773b29,
    0xf481aa, 0x808080, WHITE,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Exit,
    NewTab,
    CloseTab,
    CloseAt(usize),
    ZoomIn,
    ZoomOut,
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Cut,
    Copy,
    Paste,
}

const MENUS: &[Menu<Action>] = &[
    crate::app_menu::application!(
        "Paint",
        crate::app_menu::metadata!("Draw and edit PNG images.", "../build/about-paint.rgba"),
        Action::Exit,
        Item {
            icon: crate::app_menu::MenuIcon::New,
            label: "New Tab",
            action: Some(Action::NewTab),
            shortcut: Some(Shortcut::ctrl(20, false, "Ctrl+T"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Exit,
            label: "Close Tab",
            action: Some(Action::CloseTab),
            shortcut: Some(Shortcut::ctrl(17, false, "Ctrl+W"))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Generic,
            label: "Zoom In",
            action: Some(Action::ZoomIn),
            shortcut: Some(Shortcut::ctrl(13, false, "Ctrl+="))
        },
        Item {
            icon: crate::app_menu::MenuIcon::Generic,
            label: "Zoom Out",
            action: Some(Action::ZoomOut),
            shortcut: Some(Shortcut::ctrl(12, false, "Ctrl+-"))
        },
    ),
    Menu {
        about: None,
        label: "File",
        parent: None,
        mnemonic: b'f',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::New,
                label: "New",
                action: Some(Action::New),
                shortcut: Some(Shortcut::ctrl(49, false, "Ctrl+N")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Folder,
                label: "Open…",
                action: Some(Action::Open),
                shortcut: Some(Shortcut::ctrl(24, false, "Ctrl+O")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save",
                action: Some(Action::Save),
                shortcut: Some(Shortcut::ctrl(31, false, "Ctrl+S")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Save,
                label: "Save As…",
                action: Some(Action::SaveAs),
                shortcut: Some(Shortcut::ctrl(31, true, "Ctrl+Shift+S")),
            },
        ],
    },
    Menu {
        about: None,
        label: "Edit",
        parent: None,
        mnemonic: b'e',
        items: &[
            Item {
                icon: crate::app_menu::MenuIcon::Undo,
                label: "Undo",
                action: Some(Action::Undo),
                shortcut: Some(Shortcut::ctrl(44, false, "Ctrl+Z")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Cut,
                label: "Cut",
                action: Some(Action::Cut),
                shortcut: Some(Shortcut::ctrl(45, false, "Ctrl+X")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Copy,
                label: "Copy",
                action: Some(Action::Copy),
                shortcut: Some(Shortcut::ctrl(46, false, "Ctrl+C")),
            },
            Item {
                icon: crate::app_menu::MenuIcon::Paste,
                label: "Paste",
                action: Some(Action::Paste),
                shortcut: Some(Shortcut::ctrl(47, false, "Ctrl+V")),
            },
        ],
    },
];

#[derive(Clone, Copy)]
enum Form {
    Text(Point),
}

#[derive(Clone, Copy)]
struct Drag {
    tool: Tool,
    start: Point,
    end: Point,
    color: u32,
    width: i32,
    changed: bool,
}

impl Drag {
    fn draw(self, mut plot: impl FnMut(Point)) {
        let radius = self.width / 2;
        let dab = |(x, y)| {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dy * dy <= radius * radius {
                        plot((x + dx, y + dy));
                    }
                }
            }
        };
        match self.tool {
            Tool::Circle => canvas::circle(self.start, self.end, dab),
            Tool::Rectangle => canvas::rectangle(self.start, self.end, dab),
            Tool::Brush | Tool::Eraser => canvas::line(self.start, self.end, dab),
            Tool::Text | Tool::Select | Tool::Fill => {}
        }
    }

    fn bounds(self) -> (Point, Point) {
        let ((x, y), (ex, ey)) = (self.start, self.end);
        if !self.freehand() && self.start == self.end {
            return ((x - 2, y - 2), (x + 2, y + 2));
        }
        if self.tool == Tool::Circle {
            let (dx, dy) = (i64::from(ex - x), i64::from(ey - y));
            let r = (dx * dx + dy * dy).isqrt() as i32 + self.width / 2;
            return ((x - r, y - r), (x + r, y + r));
        }
        let r = self.width / 2;
        (
            (x.min(ex) - r, y.min(ey) - r),
            (x.max(ex) + r, y.max(ey) + r),
        )
    }

    fn freehand(self) -> bool {
        matches!(self.tool, Tool::Brush | Tool::Eraser)
    }
}

struct ImageDraft {
    image: image::Image,
    origin: Point,
    grabbed: Option<Point>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ClipboardOp {
    CanvasCopy,
    CanvasPaste,
    TextCopy,
    TextCut(core::ops::Range<usize>),
    TextPaste,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipboardTarget {
    Canvas,
    Text,
}

#[derive(Clone, PartialEq, Eq)]
struct PendingClipboard {
    action: Action,
    target: ClipboardTarget,
    epoch: u64,
    text_range: core::ops::Range<usize>,
}

fn composite(pixel: u32, below: u32) -> u32 {
    let alpha = pixel >> 24;
    let component = |shift: u32| {
        let foreground = (pixel >> shift) & 255;
        let background = (below >> shift) & 255;
        (foreground + (background * (255 - alpha) + 127) / 255).min(255) << shift
    };
    component(16) | component(8) | component(0)
}

fn encode_paint(width: u32, height: u32, pixels: &[u8]) -> Result<Buffer<u8>> {
    let png = png_encode::Png::from_bgrx(width, height, pixels)?;
    let mut item = Buffer::new();
    clipboard_client::append_representation(&mut item, clipboard_wire::PNG, png.bytes())?;
    Ok(item)
}

struct TextUndo {
    inserted: core::ops::Range<usize>,
    removed: Buffer<u8>,
    anchor: usize,
    cursor: usize,
}

struct Drawing {
    canvas: Canvas,
    path: Buffer<u8>,
    text: Buffer<u8>,
    cursor: usize,
    text_anchor: usize,
    text_undo: Option<TextUndo>,
    face: usize,
    text_size: usize,
    widths: [usize; 4],
    form: Option<Form>,
    submitted: bool,
    pan: (usize, usize),
    tool: Tool,
    color: usize,
    custom: u32,
    changed: bool,
    selection: Option<(Point, Point)>,
    image_draft: Option<ImageDraft>,
    zoom: usize,
}
struct Paint {
    page: Drawing,
    pages: tabs::Pages<Drawing>,
    home: Buffer<u8>,
    text_menu: textbox::DocumentMenu,
    action: Option<Action>,
    menu: MenuBar,
    size: (usize, usize),
    drag: Option<Drag>,
    adjusting: Option<usize>,
    closed: bool,
    lock: u64,
    shift: u8,
    control: u8,
    all_dirty: bool,
    damage: Option<PixelRect>,
    note: &'static str,
    error: bool,
    preview_failed: bool,
    inputs: u64,
    canvas_copy_bytes: u64,
    trace: Trace,
    selecting: bool,
    clipboard_epoch: u64,
    pending_clipboard: Option<PendingClipboard>,
}

impl Drawing {
    fn new(size: (usize, usize)) -> Result<Self> {
        let (w, h) = Paint::canvas_space(size);
        Ok(Self {
            zoom: 1,
            canvas: Canvas::blank(w.max(BLANK.0), h.max(BLANK.1))?,
            path: Buffer::new(),
            text: Buffer::new(),
            cursor: 0,
            text_anchor: 0,
            text_undo: None,
            face: 0,
            text_size: 4,
            widths: [2, 5, 0, 0],
            form: None,
            submitted: false,
            pan: (0, 0),
            tool: Tool::Brush,
            color: 0,
            custom: 0,
            changed: false,
            selection: None,
            image_draft: None,
        })
    }
    fn modified(&self) -> bool {
        self.changed || self.image_draft.is_some() || self.form.is_some() && !self.text.is_empty()
    }
}

impl Paint {
    fn page_at(&self, i: usize) -> &Drawing {
        self.pages.other(i).unwrap_or(&self.page)
    }
    fn any_modified(&self) -> bool {
        (0..self.pages.position().1).any(|i| self.page_at(i).modified())
    }
    fn switched(&mut self) {
        self.bump_clipboard_epoch();
        self.pan(0, 0);
        self.note = "";
        self.error = false;
        self.damage = None;
        self.all_dirty = true;
    }
    fn new_tab(&mut self) -> Result<()> {
        self.pages.reserve()?;
        let page = Drawing::new(self.size)?;
        self.pages.append(core::mem::replace(&mut self.page, page));
        self.switched();
        Ok(())
    }
    fn close_tab(&mut self, i: usize) {
        if i == self.pages.active {
            if let Some(next) = self.pages.remove_active() {
                self.page = next;
                self.switched();
            } else {
                self.closed = true;
            }
        } else {
            self.pages.remove_other(i);
        }
        self.all_dirty = true;
    }

    fn new(home: Buffer<u8>) -> Result<Self> {
        Ok(Self {
            page: Drawing::new(INITIAL)?,
            pages: Default::default(),
            home,
            text_menu: Default::default(),
            action: None,
            menu: MenuBar::new(),
            size: INITIAL,
            drag: None,
            adjusting: None,
            closed: false,
            lock: 0,
            shift: 0,
            control: 0,
            all_dirty: true,
            damage: None,
            note: "",
            error: false,
            preview_failed: false,
            inputs: 0,
            canvas_copy_bytes: 0,
            trace: Trace::new(),
            selecting: false,
            clipboard_epoch: 0,
            pending_clipboard: None,
        })
    }

    fn bump_clipboard_epoch(&mut self) {
        self.clipboard_epoch = self.clipboard_epoch.wrapping_add(1);
        self.pending_clipboard = None;
    }

    fn queue_clipboard(&mut self, action: Action) {
        let target = if matches!(self.page.form, Some(Form::Text(_))) {
            ClipboardTarget::Text
        } else {
            ClipboardTarget::Canvas
        };
        let text_range = match (target, action) {
            (ClipboardTarget::Text, Action::Cut | Action::Copy) => {
                let range = self.text_selection();
                if range.is_empty() {
                    return;
                }
                range
            }
            (ClipboardTarget::Canvas, Action::Cut) => return,
            (ClipboardTarget::Canvas, Action::Copy) if !self.can_copy() => return,
            _ => 0..0,
        };
        self.clipboard_epoch = self.clipboard_epoch.wrapping_add(1);
        self.pending_clipboard = Some(PendingClipboard {
            action,
            target,
            epoch: self.clipboard_epoch,
            text_range,
        });
    }

    fn take_clipboard_command(&mut self) -> Option<(u64, ClipboardOp)> {
        let pending = self.pending_clipboard.take()?;
        if pending.epoch != self.clipboard_epoch {
            return None;
        }
        let op = match pending.target {
            ClipboardTarget::Text => {
                if !matches!(self.page.form, Some(Form::Text(_))) {
                    return None;
                }
                match pending.action {
                    Action::Cut => {
                        if pending.text_range.is_empty()
                            || self.text_selection() != pending.text_range
                        {
                            return None;
                        }
                        ClipboardOp::TextCut(pending.text_range)
                    }
                    Action::Copy => {
                        if pending.text_range.is_empty()
                            || self.text_selection() != pending.text_range
                        {
                            return None;
                        }
                        ClipboardOp::TextCopy
                    }
                    Action::Paste => ClipboardOp::TextPaste,
                    _ => return None,
                }
            }
            ClipboardTarget::Canvas => {
                if self.page.form.is_some() {
                    return None;
                }
                match pending.action {
                    Action::Copy if self.can_copy() => ClipboardOp::CanvasCopy,
                    Action::Paste => ClipboardOp::CanvasPaste,
                    _ => return None,
                }
            }
        };
        Some((pending.epoch, op))
    }

    fn text_selection(&self) -> core::ops::Range<usize> {
        self.page.cursor.min(self.page.text_anchor)..self.page.cursor.max(self.page.text_anchor)
    }

    fn text_place(&mut self, at: usize, extend: bool) {
        self.page.cursor = at;
        if !extend {
            self.page.text_anchor = at;
        }
    }

    fn text_replace_range(&mut self, range: core::ops::Range<usize>, bytes: &[u8]) -> Result<()> {
        let mut removed = Buffer::new();
        removed.append(&self.page.text[range.clone()])?;
        self.page.text.replace_bytes(range.clone(), bytes)?;
        self.page.text_undo = Some(TextUndo {
            inserted: range.start..range.start + bytes.len(),
            removed,
            anchor: self.page.text_anchor,
            cursor: self.page.cursor,
        });
        self.text_place(range.start + bytes.len(), false);
        Ok(())
    }

    fn can_cut(&self) -> bool {
        matches!(self.page.form, Some(Form::Text(_))) && !self.text_selection().is_empty()
    }

    fn can_copy(&self) -> bool {
        if matches!(self.page.form, Some(Form::Text(_))) {
            !self.text_selection().is_empty()
        } else {
            self.page.selection.is_some() && !self.selecting
        }
    }

    fn item_enabled(&self, action: Action) -> bool {
        match action {
            Action::Undo => self.page.form.is_none(),
            Action::Cut => self.can_cut(),
            Action::Copy => self.can_copy(),
            _ => true,
        }
    }

    fn copy_text_selection(&self) -> Result<(clipboard_client::Action, core::ops::Range<usize>)> {
        let range = self.text_selection();
        if range.is_empty() {
            return Err(-22);
        }
        let selected = &self.page.text[range.clone()];
        core::str::from_utf8(selected).map_err(|_| -84)?;
        let mut item = Buffer::new();
        clipboard_client::append_representation(&mut item, clipboard_wire::TEXT, selected)?;
        Ok((clipboard_client::Action::Publish(item), range))
    }

    fn finish_text_cut(&mut self, captured: u64, range: core::ops::Range<usize>) -> Result<()> {
        if captured != self.clipboard_epoch
            || !matches!(self.page.form, Some(Form::Text(_)))
            || self.text_selection() != range
        {
            return Ok(());
        }
        self.text_replace_range(range, &[])?;
        self.note = "";
        self.error = false;
        self.mark_text();
        Ok(())
    }

    fn finish_text_paste(&mut self, captured: u64, data: &[u8]) -> Result<()> {
        if captured != self.clipboard_epoch || !matches!(self.page.form, Some(Form::Text(_))) {
            return Ok(());
        }
        core::str::from_utf8(data).map_err(|_| -84)?;
        if data.is_empty() {
            return Ok(());
        }
        self.text_replace_range(self.text_selection(), data)?;
        self.note = "";
        self.error = false;
        self.mark_text();
        Ok(())
    }

    fn selection_bounds(&self) -> Option<(Point, Point)> {
        let ((x, y), (ex, ey)) = self.page.selection?;
        Some(((x.min(ex), y.min(ey)), (x.max(ex), y.max(ey))))
    }

    fn copy_selection(&self) -> Result<clipboard_client::Action> {
        let ((x, y), (ex, ey)) = self.selection_bounds().ok_or(-22)?;
        if self.selecting {
            return Err(-16);
        }
        let width = (ex - x + 1) as usize;
        let height = (ey - y + 1) as usize;
        let stride = self.page.canvas.size().0;
        let source = self.page.canvas.pixels();
        let mut pixels = Buffer::new();
        pixels.reserve(
            width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(4))
                .ok_or(-75)?,
        )?;
        for row in y as usize..=ey as usize {
            let pixels_row = &source[row * stride + x as usize..][..width];
            // SAFETY: the dense row is live and read-only across this copy.
            let bytes = unsafe {
                core::slice::from_raw_parts(pixels_row.as_ptr().cast(), size_of_val(pixels_row))
            };
            pixels.append(bytes)?;
        }
        Ok(clipboard_client::Action::Encode {
            width: width as u32,
            height: height as u32,
            pixels,
            encode: encode_paint,
        })
    }

    fn prepare_paste(
        &mut self,
        selection: clipboard_client::Selection,
        fonts: &mut Fonts,
    ) -> Result<()> {
        let (w, h) = self.page.canvas.size();
        if selection.mime == clipboard_wire::PNG {
            if !selection.data.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(-74);
            }
            let image = image::Image::first_frame(&selection.data)?;
            let (iw, ih) = image.size();
            let origin = self.selection_bounds().map_or_else(
                || {
                    (
                        (w.saturating_sub(iw) / 2) as i32,
                        (h.saturating_sub(ih) / 2) as i32,
                    )
                },
                |(start, _)| start,
            );
            self.page.form = None;
            self.page.image_draft = Some(ImageDraft {
                image,
                origin,
                grabbed: None,
            });
            self.note = "Drag to position. Enter to apply, Esc to cancel.";
        } else {
            let text = core::str::from_utf8(&selection.data).map_err(|_| -84)?;
            if text.is_empty() {
                return Ok(());
            }
            let size = label::SIZES[self.page.text_size];
            let font = fonts.select(self.page.face)?;
            let line_height =
                ((font.metrics(size)?.height + 63) / 64).max(size as i32 + 1) as usize;
            let mut width = 0;
            let mut height = 0usize;
            for line in text.split('\n') {
                width = width
                    .max(usize::try_from(font.measure(size, line)?.max(0) / 64).map_err(|_| -75)?);
                height = height.saturating_add(line_height);
            }
            let at = (
                (w.saturating_sub(width) / 2) as i32,
                (h.saturating_sub(height) / 2) as i32,
            );
            self.page.image_draft = None;
            self.page.tool = Tool::Text;
            self.begin_form(Form::Text(at));
            self.page.text = selection.data;
            self.page.cursor = self.page.text.len();
            self.page.text_anchor = self.page.cursor;
            let view = self.source_view();
            self.page.pan = (
                self.page.pan.0.clamp(
                    (at.0 as usize).saturating_sub(view.width / 2),
                    at.0 as usize,
                ),
                self.page.pan.1.clamp(
                    (at.1 as usize).saturating_sub(view.height / 2),
                    at.1 as usize,
                ),
            );
        }
        self.all_dirty = true;
        self.error = false;
        Ok(())
    }

    fn commit_image(&mut self) -> Result<()> {
        let Some(draft) = self.page.image_draft.as_ref() else {
            return Ok(());
        };
        self.page.canvas.begin()?;
        let (width, height) = draft.image.size();
        let (x, y) = draft.origin;
        let (cw, ch) = self.page.canvas.size();
        let mut changed = false;
        for row in 0..height.min(ch.saturating_sub(y as usize)) {
            for col in 0..width.min(cw.saturating_sub(x as usize)) {
                let point = (x + col as i32, y + row as i32);
                let below = self.page.canvas.pixels()[point.1 as usize * cw + point.0 as usize];
                let color = composite(draft.image.pixels()[row * width + col], below);
                changed |= self.page.canvas.plot(point, color);
            }
        }
        self.page.canvas.finish(changed);
        self.page.changed |= changed;
        self.page.image_draft = None;
        self.note = "";
        self.all_dirty = true;
        Ok(())
    }

    fn canvas_space((width, height): (usize, usize)) -> (usize, usize) {
        (
            toolbox::left(width).saturating_sub(2 * CANVAS_X),
            height.saturating_sub(CANVAS_Y + CANVAS_MARGIN),
        )
    }

    fn viewport(&self) -> PixelRect {
        let (w, h) = Self::canvas_space(self.size);
        let (dw, dh) = self.page.canvas.size();
        PixelRect {
            x: CANVAS_X,
            y: CANVAS_Y,
            width: w.min(dw * self.page.zoom),
            height: h.min(dh * self.page.zoom),
        }
    }

    fn source_view(&self) -> PixelRect {
        let rect = self.viewport();
        PixelRect {
            width: rect.width.div_ceil(self.page.zoom),
            height: rect.height.div_ceil(self.page.zoom),
            ..rect
        }
    }

    fn configure(&mut self, size: (usize, usize)) -> Result<()> {
        if self.size == size {
            return Ok(());
        }
        self.cancel_drag();
        let (old_width, old_height) = Self::canvas_space(self.size);
        let (width, height) = Self::canvas_space(size);
        self.size = size;
        let grew = self.page.canvas.grow(
            if width > old_width { width } else { 0 },
            if height > old_height { height } else { 0 },
        );
        self.pan(0, 0);
        self.all_dirty = true;
        self.page.changed |= grew?;
        Ok(())
    }

    fn position(&self, packed: u64, clamp: bool) -> Option<Point> {
        let rect = self.viewport();
        if rect.width == 0 || rect.height == 0 {
            return None;
        }
        let coord = |value: i32, offset: usize, length: usize, pan: usize| {
            let local = value.saturating_sub(offset as i32);
            (clamp || (0..length as i32).contains(&local))
                .then(|| local.clamp(0, length as i32 - 1) / self.page.zoom as i32 + pan as i32)
        };
        Some((
            coord(packed as u32 as i32, rect.x, rect.width, self.page.pan.0)?,
            coord((packed >> 32) as i32, rect.y, rect.height, self.page.pan.1)?,
        ))
    }

    fn add_damage(&mut self, rect: PixelRect) {
        self.damage = Some(self.damage.map_or(rect, |old| old.union(rect)));
    }

    fn mark_status(&mut self) {
        let (width, height) = self.size;
        if height > 80 {
            self.add_damage(PixelRect {
                x: 0,
                y: 80,
                width,
                height: height.min(CANVAS_Y) - 80,
            });
        }
    }

    fn mark(&mut self, ((x, y), (ex, ey)): (Point, Point)) {
        let rect = self.viewport();
        if self.page.zoom != 1 {
            self.all_dirty = true;
            return;
        }
        let clip = |lo: i32, hi: i32, pan: usize, length: usize| {
            let start = lo.max(pan as i32);
            let end = (hi + 1).min((pan + length) as i32);
            (start < end).then(|| ((start - pan as i32) as usize, (end - start) as usize))
        };
        if let (Some((x, width)), Some((y, height))) = (
            clip(x, ex, self.page.pan.0, rect.width),
            clip(y, ey, self.page.pan.1, rect.height),
        ) {
            self.add_damage(PixelRect {
                x: rect.x + x,
                y: rect.y + y,
                width,
                height,
            });
        }
    }

    fn track(&mut self, at: Point, timestamp: u64) {
        let Some(mut drag) = self.drag else { return };
        let old_end = drag.end;
        drag.end = at;
        if drag.freehand() {
            let segment = Drag {
                start: old_end,
                ..drag
            };
            let mut changed = false;
            segment.draw(|p| changed |= self.page.canvas.plot(p, drag.color));
            if changed {
                drag.changed = true;
                self.mark(segment.bounds());
                if TRACE && timestamp != 0 {
                    self.inputs += 1;
                    self.trace
                        .record(format_args!("paint input {} {timestamp}", self.inputs));
                }
            }
        } else {
            self.mark(self.drag.unwrap().bounds());
            self.mark(drag.bounds());
        }
        self.drag = Some(drag);
    }

    fn cancel_drag(&mut self) {
        self.adjusting = None;
        if let Some(drag) = self.drag.take() {
            self.mark(drag.bounds());
            self.page.canvas.finish(drag.changed);
            if drag.changed && !self.page.changed {
                self.mark_status();
            }
            self.page.changed |= drag.changed;
        }
        if self.selecting {
            self.selecting = false;
            self.all_dirty = true;
        }
        if let Some(draft) = &mut self.page.image_draft {
            draft.grabbed = None;
        }
    }

    fn finish_drag(&mut self) -> Result<()> {
        let Some(mut drag) = self.drag.take() else {
            return Ok(());
        };
        if !drag.freehand() {
            self.mark(drag.bounds());
            if drag.start == drag.end {
                return Ok(());
            }
            // Preview needs no copy of the document. Fund Undo before the
            // release commits the outline, or leave the document untouched.
            self.page.canvas.begin()?;
            drag.draw(|p| drag.changed |= self.page.canvas.plot(p, drag.color));
        }
        self.page.canvas.finish(drag.changed);
        if drag.changed && !self.page.changed {
            self.mark_status();
        }
        self.page.changed |= drag.changed;
        if TRACE && drag.freehand() {
            self.trace
                .record(format_args!("paint stroke end {}", self.inputs));
        }
        Ok(())
    }

    fn width(&self) -> i32 {
        WIDTHS[self
            .page
            .widths
            .get(self.page.tool as usize)
            .copied()
            .unwrap_or(0)]
    }

    fn control(&mut self, control: Control) {
        match control {
            Control::Tool(tool) => {
                if matches!(self.page.form, Some(Form::Text(_))) && tool != Tool::Text {
                    return;
                }
                self.page.tool = tool;
            }
            Control::Font => {
                self.page.face = (self.page.face + 1) % label::FACES.len();
                self.error = false;
                self.note = "";
            }
            Control::Previous | Control::Next => {
                let delta = if matches!(control, Control::Next) {
                    1
                } else {
                    -1
                };
                let (value, count) = if self.page.tool == Tool::Text {
                    (&mut self.page.text_size, label::SIZES.len())
                } else if let Some(width) = self.page.widths.get_mut(self.page.tool as usize) {
                    (width, WIDTHS.len())
                } else {
                    return;
                };
                *value = value.saturating_add_signed(delta).min(count - 1);
            }
        }
        self.all_dirty = true;
    }

    fn ink(&self) -> u32 {
        PALETTE
            .get(self.page.color)
            .copied()
            .unwrap_or(self.page.custom)
    }
    fn adjust(&mut self, i: usize, x: i32) {
        let shift = 16 - 8 * i;
        self.page.custom = (self.ink() & !(255 << shift))
            | (slider::value(rgb_track(i, self.size.0), x, 255) << shift);
        self.page.color = PALETTE.len();
        self.all_dirty = true;
    }
    fn button(&mut self, packed: u64, down: bool) -> Result<()> {
        if !down {
            self.adjusting = None;
            if let Some(draft) = &mut self.page.image_draft {
                draft.grabbed = None;
                return Ok(());
            }
            if self.selecting {
                if let Some(at) = self.position(packed, true)
                    && let Some((_, end)) = &mut self.page.selection
                {
                    *end = at;
                }
                self.selecting = false;
                self.all_dirty = true;
                return Ok(());
            }
            if let Some(at) = self.position(packed, true)
                && self.drag.is_some_and(|drag| drag.end != at)
            {
                self.track(at, 0);
            }
            return self.finish_drag();
        }
        self.cancel_drag();
        if let Some(at @ (x, y)) = app_menu::point(packed) {
            if let Some(control) = toolbox::hit(self.size.0, self.page.tool, at) {
                self.control(control);
                return Ok(());
            }
            for i in 0..3 {
                let r = rgb_track(i, self.size.0);
                if r.width >= 6
                    && (r.x..r.x + r.width).contains(&x)
                    && (r.y..r.y + r.height).contains(&y)
                {
                    self.adjusting = Some(i);
                    self.adjust(i, x as i32);
                    return Ok(());
                }
            }
            if (8..8 + (PALETTE.len() + 1) * 30).contains(&x) && (56..78).contains(&y) {
                self.page.color = (x - 8) / 30;
                self.all_dirty = true;
                return Ok(());
            }
        }
        if let Some(at) = self.position(packed, false) {
            if let Some(draft) = &mut self.page.image_draft {
                let (width, height) = draft.image.size();
                let (dx, dy) = (at.0 - draft.origin.0, at.1 - draft.origin.1);
                if (0..width as i32).contains(&dx) && (0..height as i32).contains(&dy) {
                    draft.grabbed = Some((dx, dy));
                } else {
                    draft.origin = at;
                    draft.grabbed = Some((0, 0));
                }
                self.all_dirty = true;
            } else if self.page.tool == Tool::Fill && self.page.form.is_none() {
                if self.page.canvas.flood(at, self.ink())? {
                    self.page.changed = true;
                    self.all_dirty = true;
                }
            } else if self.page.tool == Tool::Select && self.page.form.is_none() {
                self.page.selection = Some((at, at));
                self.selecting = true;
                self.all_dirty = true;
            } else if let Some(Form::Text(_)) = self.page.form {
                // Move the draft without losing its text or committing pixels.
                self.page.form = Some(Form::Text(at));
                self.mark_text();
            } else if self.page.tool == Tool::Text {
                self.begin_form(Form::Text(at));
                self.mark_text();
            } else {
                let drag = Drag {
                    tool: self.page.tool,
                    start: at,
                    end: at,
                    color: if self.page.tool == Tool::Eraser {
                        WHITE
                    } else {
                        self.ink()
                    },
                    width: self.width(),
                    changed: false,
                };
                if drag.freehand() {
                    self.page.canvas.begin()?;
                }
                self.drag = Some(drag);
                self.track(at, 0);
            }
        }
        Ok(())
    }

    fn pan(&mut self, dx: isize, dy: isize) {
        let rect = self.source_view();
        let (w, h) = self.page.canvas.size();
        let next = (
            self.page
                .pan
                .0
                .saturating_add_signed(dx)
                .min(w - rect.width),
            self.page
                .pan
                .1
                .saturating_add_signed(dy)
                .min(h - rect.height),
        );
        if self.page.pan != next {
            self.cancel_drag();
            self.page.pan = next;
            self.all_dirty = true;
        }
    }

    fn begin_form(&mut self, form: Form) {
        self.page.text.clear();
        self.page.text_undo = None;
        self.page.cursor = 0;
        self.page.text_anchor = 0;
        self.bump_clipboard_epoch();
        self.page.form = Some(form);
        self.page.submitted = false;
        self.note = "";
        self.error = false;
        self.mark_status();
    }

    fn handle_action(&mut self, action: Action) -> Result<()> {
        self.cancel_drag();
        self.page.form = None;
        self.page.image_draft = None;
        self.bump_clipboard_epoch();
        match action {
            Action::Exit => self.closed = true,
            Action::CloseAt(_)
            | Action::NewTab
            | Action::CloseTab
            | Action::ZoomIn
            | Action::ZoomOut => unreachable!(),
            Action::New => {
                let (width, height) = Self::canvas_space(self.size);
                self.page.canvas = Canvas::blank(width.max(BLANK.0), height.max(BLANK.1))?;
                self.page.selection = None;
                self.page.path.clear();
                self.page.pan = (0, 0);
                self.page.changed = false;
                self.note = "";
            }
            // File selection is handled on the window continuation.
            Action::Open | Action::SaveAs | Action::Cut | Action::Copy | Action::Paste => {
                unreachable!()
            }
            Action::Save => {
                save::save(
                    self.page.canvas.size(),
                    self.page.canvas.pixels(),
                    &self.page.path,
                    None,
                )?;
                self.page.changed = false;
                self.note = "PNG saved.";
                self.error = false;
            }
            Action::Undo => {
                self.page.changed |= self.page.canvas.undo();
                self.note = "";
            }
        }
        self.all_dirty = true;
        Ok(())
    }

    fn resolve(&self, input: &[u8]) -> Result<Buffer<u8>> {
        if input.is_empty() {
            return Err(-22);
        }
        let mut path = Buffer::new();
        if let Some(rest) = input.strip_prefix(b"~/") {
            if self.home.is_empty() {
                return Err(-2);
            }
            path.append(&self.home)?;
            path.append(b"/")?;
            path.append(rest)?;
        } else {
            path.append(input)?;
        }
        Ok(path)
    }

    fn open(&mut self, input: &[u8]) -> Result<()> {
        let path = self.resolve(input)?;
        self.page.canvas = Canvas::open(&path)?;
        self.page.selection = None;
        self.page.image_draft = None;
        self.bump_clipboard_epoch();
        self.page.path = path;
        self.page.changed = false;
        self.page.pan = (0, 0);
        self.note = "PNG opened.";
        self.error = false;
        Ok(())
    }

    fn submit(&mut self, fonts: &mut Fonts) -> Result<()> {
        let Some(form) = self.page.form else {
            return Ok(());
        };
        match form {
            Form::Text(at) => {
                let label = Label {
                    text: core::str::from_utf8(&self.page.text).map_err(|_| -22)?,
                    size: label::SIZES[self.page.text_size],
                    color: self.ink(),
                };
                self.page.changed |=
                    self.page
                        .canvas
                        .text(fonts.select(self.page.face)?, at, &label)?;
                self.note = "";
                self.page.form = None;
                self.bump_clipboard_epoch();
            }
        }
        self.all_dirty = true;
        Ok(())
    }

    fn report(&mut self, error: i64) {
        self.error = true;
        self.note = match error {
            -1 | -13 | -30 => "Permission denied or read-only destination.",
            -2 => "Path not found.",
            -12 => "Not enough memory.",
            -22 => "Enter a valid path.",
            -27 => "PNG exceeds the decoder limits.",
            -28 => "No space left on the destination.",
            -36 => "Path is too long.",
            -61 => "The clipboard is empty.",
            -74 | -95 => "The file is not a readable PNG.",
            -84 => "The clipboard text is not valid UTF-8.",
            _ => "The operation failed.",
        };
        self.all_dirty = true;
    }

    fn mark_text(&mut self) {
        self.preview_failed = false;
        let rect = self.viewport();
        if rect.fits(self.size.0, self.size.1) {
            self.add_damage(rect);
        }
    }

    fn text_key(&mut self, code: u64, value: u64) -> Result<()> {
        if self.control != 0 && self.shift == 0 {
            if value == 1 {
                match code {
                    44 => {
                        if let Some(undo) = &self.page.text_undo {
                            self.page
                                .text
                                .replace_bytes(undo.inserted.clone(), &undo.removed)?;
                            self.page.cursor = undo.cursor;
                            self.page.text_anchor = undo.anchor;
                            self.page.text_undo = None;
                            self.mark_text();
                        }
                    }
                    30 => {
                        self.page.text_anchor = 0;
                        self.page.cursor = self.page.text.len();
                        self.mark_text();
                    }
                    45 if !self.text_selection().is_empty() => {
                        self.queue_clipboard(Action::Cut);
                    }
                    46 if !self.text_selection().is_empty() => {
                        self.queue_clipboard(Action::Copy);
                    }
                    47 => {
                        self.queue_clipboard(Action::Paste);
                    }
                    _ => {}
                }
            }
            return Ok(());
        }
        let insert = match code {
            1 if value == 1 => {
                self.page.form = None;
                self.note = "";
                self.error = false;
                self.mark_status();
                None
            }
            28 | 96 if self.shift != 0 => Some(b'\n'),
            28 | 96 if value == 1 => {
                self.page.submitted = true;
                None
            }
            14 => {
                let sel = self.text_selection();
                if !sel.is_empty() {
                    self.text_replace_range(sel, &[])?;
                } else if self.page.cursor > 0 {
                    let start = self.previous_text();
                    self.text_replace_range(start..self.page.cursor, &[])?;
                }
                None
            }
            111 => {
                let sel = self.text_selection();
                if !sel.is_empty() {
                    self.text_replace_range(sel, &[])?;
                } else if self.page.cursor < self.page.text.len() {
                    let end = self.next_text();
                    self.text_replace_range(self.page.cursor..end, &[])?;
                }
                None
            }
            105 => {
                let sel = self.text_selection();
                if self.shift == 0 && !sel.is_empty() {
                    self.text_place(sel.start, false);
                } else {
                    self.text_place(self.previous_text(), self.shift != 0);
                }
                None
            }
            106 => {
                let sel = self.text_selection();
                if self.shift == 0 && !sel.is_empty() {
                    self.text_place(sel.end, false);
                } else {
                    self.text_place(self.next_text(), self.shift != 0);
                }
                None
            }
            102 => {
                let start = self.page.text[..self.page.cursor]
                    .iter()
                    .rposition(|&b| b == b'\n')
                    .map_or(0, |at| at + 1);
                self.text_place(start, self.shift != 0);
                None
            }
            107 => {
                let end = self.page.cursor
                    + self.page.text[self.page.cursor..]
                        .iter()
                        .position(|&b| b == b'\n')
                        .unwrap_or(self.page.text.len() - self.page.cursor);
                self.text_place(end, self.shift != 0);
                None
            }
            _ if self.control == 0 => printable_with_locks(code, self.shift != 0, self.lock),
            _ => None,
        };
        if let Some(byte) = insert {
            self.text_replace_range(self.text_selection(), &[byte])?;
        }
        if self.error {
            self.error = false;
            self.note = "";
            self.mark_status();
        }
        self.mark_text();
        Ok(())
    }

    fn previous_text(&self) -> usize {
        let mut cursor = self.page.cursor.saturating_sub(1);
        while cursor > 0 && self.page.text[cursor] & 0xc0 == 0x80 {
            cursor -= 1;
        }
        cursor
    }

    fn next_text(&self) -> usize {
        let mut cursor = (self.page.cursor + 1).min(self.page.text.len());
        while cursor < self.page.text.len() && self.page.text[cursor] & 0xc0 == 0x80 {
            cursor += 1;
        }
        cursor
    }

    fn key(&mut self, code: u64, value: u64) -> Result<()> {
        if let Some((bits, side)) = match code {
            42 => Some((&mut self.shift, 1)),
            54 => Some((&mut self.shift, 2)),
            29 => Some((&mut self.control, 1)),
            97 => Some((&mut self.control, 2)),
            _ => None,
        } {
            if value == 0 {
                *bits &= !side;
            } else {
                *bits |= side;
            }
            return Ok(());
        }
        if value == 0 || self.page.submitted {
            return Ok(());
        }
        self.bump_clipboard_epoch();
        if self.page.image_draft.is_some() {
            match code {
                1 if value == 1 => {
                    self.page.image_draft = None;
                    self.note = "";
                    self.all_dirty = true;
                }
                28 | 96 if value == 1 => self.commit_image()?,
                _ => {}
            }
            return Ok(());
        }
        if matches!(self.page.form, Some(Form::Text(_))) {
            return self.text_key(code, value);
        }
        match code {
            103 => self.pan(0, -32),
            108 => self.pan(0, 32),
            105 => self.pan(-32, 0),
            106 => self.pan(32, 0),
            _ => {}
        }
        Ok(())
    }
}

impl WindowEvents for Paint {
    fn closed(&self) -> bool {
        self.closed
    }

    fn event(&mut self, op: u64, a: u64, b: u64) -> Result<()> {
        if op == clipboard_client::COMPLETED {
            return Ok(());
        }
        // Dialog creation can dispatch queued parent events. Keep the page
        // targeted by a save or discard request until that action returns.
        if matches!(
            self.action,
            Some(
                Action::Exit
                    | Action::CloseAt(_)
                    | Action::CloseTab
                    | Action::Open
                    | Action::Save
                    | Action::SaveAs
                    | Action::New
            )
        ) && ((op == WINDOW_KEY && b != 0)
            || (op == WINDOW_BUTTON && b >> 32 == 1)
            || matches!(op, WINDOW_CLOSE | WINDOW_WHEEL | WINDOW_MOTION))
        {
            return Ok(());
        }
        self.pages.bar.observe(op, a, b);
        if op == WINDOW_CLICK_INTERVAL {
            return Ok(());
        }
        let was_open = self.text_menu.is_open();
        if let Some(command) = self.text_menu.event(op, a, b) {
            self.all_dirty = true;
            match command {
                Some(textbox::Command::Cut) => self.queue_clipboard(Action::Cut),
                Some(textbox::Command::Copy) => self.queue_clipboard(Action::Copy),
                Some(textbox::Command::Paste) => self.queue_clipboard(Action::Paste),
                Some(textbox::Command::SelectAll) => {
                    self.bump_clipboard_epoch();
                    self.page.text_anchor = 0;
                    self.page.cursor = self.page.text.len();
                }
                _ => {}
            }
            return Ok(());
        }
        self.all_dirty |= was_open != self.text_menu.is_open();
        let modifier = op == WINDOW_KEY && matches!(a, 29 | 42 | 54 | 97);
        if modifier {
            self.key(a, b)?;
        }
        // Forms own character input; the shared menu still sees transitions
        // so its modifier bookkeeping stays synchronized.
        let old_menu = self.menu;
        if self.page.form.is_some()
            && !modifier
            && op == WINDOW_KEY
            && !(self.menu.ctrl_only() && matches!(a, 17 | 20))
        {
            self.menu.track_suppressed_key(a, b);
        } else {
            let undo_enabled = self.page.form.is_none();
            let cut_enabled = self.can_cut();
            let copy_enabled = self.can_copy();
            let menu_input = self
                .menu
                .event_with_items(MENUS, self.size, op, a, b, |action| match action {
                    Action::Undo => undo_enabled,
                    Action::Cut => cut_enabled,
                    Action::Copy => copy_enabled,
                    _ => true,
                });
            self.all_dirty |= !old_menu.same_view(&self.menu);
            if op == WINDOW_BUTTON && b >> 32 == 1 && !matches!(menu_input, app_menu::Input::Pass) {
                self.pages.bar.cancel();
            }
            match menu_input {
                Input::Action(action) => {
                    if action == Action::Exit && !self.any_modified() && self.drag.is_none() {
                        self.bump_clipboard_epoch();
                        self.closed = true;
                    } else if matches!(action, Action::Cut | Action::Copy | Action::Paste) {
                        self.queue_clipboard(action);
                    } else {
                        self.bump_clipboard_epoch();
                        self.action = Some(action);
                    }
                    return Ok(());
                }
                Input::Consumed => {
                    self.cancel_drag();
                    return Ok(());
                }
                Input::Pass => {}
            }
        }
        if let Some(action) = self.pages.bar.event(
            (self.size.0, TAB_Y),
            self.pages.position(),
            self.menu.ctrl_only(),
            (op, a, b),
        ) {
            match action {
                tabs::Action::Select(i) if i != self.pages.active => {
                    self.cancel_drag();
                    self.pages.select(i, &mut self.page);
                    self.switched();
                }
                tabs::Action::New => self.action = Some(Action::NewTab),
                tabs::Action::Close(i) => self.action = Some(Action::CloseAt(i)),
                _ => {}
            }
            return Ok(());
        }
        if self.page.form.is_some()
            && !self.page.submitted
            && textbox::Input::context_press(op, b)
            && let Some((x, y)) = app_menu::point(a)
            && ui_dialogs::dialog_paint::contains(self.viewport(), x, y)
        {
            self.text_menu
                .open(a, self.size, !self.text_selection().is_empty());
            self.all_dirty = true;
            return Ok(());
        }
        let result = match op {
            WINDOW_CONFIGURE
                if a > 0
                    && b > 0
                    && a <= i32::MAX as u64
                    && b <= i32::MAX as u64
                    && a * b <= isize::MAX as u64 / 4 =>
            {
                self.configure((a as usize, b as usize))
            }
            WINDOW_RESET => {
                self.cancel_drag();
                self.bump_clipboard_epoch();
                self.lock = if a == 1 { b & 3 } else { 0 };
                self.shift = 0;
                self.control = 0;
                Ok(())
            }
            WINDOW_LOCK_STATE if a <= 3 && b == 0 => {
                self.lock = a;
                Ok(())
            }
            WINDOW_CLOSE => {
                self.bump_clipboard_epoch();
                if self.any_modified() || self.drag.is_some() {
                    self.action = Some(Action::Exit);
                } else {
                    self.closed = true;
                }
                Ok(())
            }
            WINDOW_KEY if !modifier => self.key(a, b),
            WINDOW_BUTTON if b as u32 == u32::from(p::BTN_LEFT) => {
                if b >> 32 == 1 {
                    self.bump_clipboard_epoch();
                }
                self.button(a, b >> 32 == 1)
            }
            WINDOW_MOTION if let Some(i) = self.adjusting => {
                self.adjust(i, a as i32);
                Ok(())
            }
            WINDOW_MOTION if self.selecting => {
                if let Some(at) = self.position(a, true)
                    && let Some((_, end)) = &mut self.page.selection
                {
                    *end = at;
                    self.all_dirty = true;
                }
                Ok(())
            }
            WINDOW_MOTION if self.page.image_draft.is_some() => {
                if let Some(at) = self.position(a, true)
                    && let Some(draft) = &mut self.page.image_draft
                    && let Some((x, y)) = draft.grabbed
                {
                    draft.origin = ((at.0 - x).max(0), (at.1 - y).max(0));
                    self.all_dirty = true;
                }
                Ok(())
            }
            WINDOW_MOTION if self.drag.is_some() => {
                if let Some(at) = self.position(a, true) {
                    self.track(at, b);
                }
                Ok(())
            }
            WINDOW_WHEEL if b as u32 == u32::from(p::REL_WHEEL) => {
                let steps = (b >> 32) as i32 as isize;
                if self.shift != 0 {
                    self.pan(-steps * 32, 0);
                } else {
                    self.pan(0, -steps * 32);
                }
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.report(error);
        }
        Ok(())
    }
}

fn draw_canvas(state: &mut Paint, pixels: &mut [u32], area: PixelRect, fonts: &mut Fonts) {
    if state.page.zoom == 1 {
        draw_source(state, pixels, area, fonts);
        return;
    }
    // Draw text, selection and drafts once at native resolution. Expanding
    // bottom-right first leaves every unconsumed source pixel intact.
    let view = state.viewport();
    draw_source(state, pixels, state.source_view(), fonts);
    let stride = state.size.0;
    for y in (0..view.height).rev() {
        for x in (0..view.width).rev() {
            pixels[(view.y + y) * stride + view.x + x] =
                pixels[(view.y + y / state.page.zoom) * stride + view.x + x / state.page.zoom];
        }
    }
}
fn draw_source(state: &mut Paint, pixels: &mut [u32], area: PixelRect, fonts: &mut Fonts) {
    let (width, _) = state.size;
    let canvas = state.viewport();
    let (dw, _) = state.page.canvas.size();
    if COMPARISON {
        state.canvas_copy_bytes += (area.width * area.height * size_of::<u32>()) as u64;
    }
    for y in area.y..area.y + area.height {
        let start = (y - canvas.y + state.page.pan.1) * dw + area.x - canvas.x + state.page.pan.0;
        let dest = y * width + area.x;
        pixels[dest..dest + area.width]
            .copy_from_slice(&state.page.canvas.pixels()[start..start + area.width]);
    }
    if let Some(draft) = &state.page.image_draft {
        let (iw, ih) = draft.image.size();
        let (x, y) = draft.origin;
        for row in area.y..area.y + area.height {
            let iy = (row - canvas.y + state.page.pan.1) as i64 - i64::from(y);
            if !(0..ih as i64).contains(&iy) {
                continue;
            }
            for col in area.x..area.x + area.width {
                let ix = (col - canvas.x + state.page.pan.0) as i64 - i64::from(x);
                if (0..iw as i64).contains(&ix) {
                    let pixel = &mut pixels[row * width + col];
                    *pixel =
                        composite(draft.image.pixels()[iy as usize * iw + ix as usize], *pixel);
                }
            }
        }
    }
    if let Some((start, end)) = state.selection_bounds() {
        canvas::rectangle(start, end, |(x, y)| {
            let sx = x - state.page.pan.0 as i32 + canvas.x as i32;
            let sy = y - state.page.pan.1 as i32 + canvas.y as i32;
            if (area.x as i32..(area.x + area.width) as i32).contains(&sx)
                && (area.y as i32..(area.y + area.height) as i32).contains(&sy)
            {
                pixels[sy as usize * width + sx as usize] =
                    if (x + y) & 1 == 0 { WHITE } else { 0 };
            }
        });
    }
    if let Some(drag) = state.drag.filter(|drag| !drag.freehand()) {
        let mut put = |(x, y): Point| {
            let x = x - state.page.pan.0 as i32 + canvas.x as i32;
            let y = y - state.page.pan.1 as i32 + canvas.y as i32;
            if (area.x as i32..(area.x + area.width) as i32).contains(&x)
                && (area.y as i32..(area.y + area.height) as i32).contains(&y)
            {
                pixels[y as usize * width + x as usize] = drag.color;
            }
        };
        if drag.start == drag.end {
            let (x, y) = drag.start;
            for d in -2..=2 {
                put((x + d, y));
                put((x, y + d));
            }
        } else {
            drag.draw(put);
        }
    }
    if let Some(Form::Text((x, y))) = state.page.form {
        let render = (|| -> Result<()> {
            let font = fonts.select(state.page.face)?;
            let label = Label {
                text: core::str::from_utf8(&state.page.text).map_err(|_| -22)?,
                size: label::SIZES[state.page.text_size],
                color: state.ink(),
            };
            let start = area.y * width + area.x;
            let origin = (
                i64::from(x) - state.page.pan.0 as i64 - (area.x - canvas.x) as i64,
                i64::from(y) - state.page.pan.1 as i64 - (area.y - canvas.y) as i64,
            );
            let selection = state.text_selection();
            if !selection.is_empty() {
                label.draw_selection(font, origin, selection.clone(), |rx, ry, rw, rh| {
                    let x0 = rx.max(0).min(area.width as i64) as usize;
                    let x1 = rx.saturating_add(rw).max(0).min(area.width as i64) as usize;
                    let y0 = ry.max(0).min(area.height as i64) as usize;
                    let y1 = ry.saturating_add(rh).max(0).min(area.height as i64) as usize;
                    for row in y0..y1 {
                        pixels[start + row * width + x0..start + row * width + x1].fill(0x00b4d5fe);
                    }
                })?;
            }
            let mut surface = Surface::new(&mut pixels[start..], area.width, area.height, width)?;
            let cursor = selection.is_empty().then_some(state.page.cursor);
            if let Some((x, y, height)) = label.draw(&mut surface, font, origin, cursor)?
                && (0..area.width as i64).contains(&x)
            {
                for row in y.max(0)..(y + height).min(area.height as i64) {
                    let pixel = &mut pixels[start + row as usize * width + x as usize];
                    *pixel ^= WHITE;
                }
            }
            Ok(())
        })();
        if render.is_err() && !state.preview_failed {
            state.note = "Could not render the text preview.";
            state.error = true;
            state.mark_status();
        }
        state.preview_failed = render.is_err();
    }
}

fn draw(state: &mut Paint, pixels: &mut [u32], font: &mut Font, fonts: &mut Fonts) -> Result<()> {
    let (w, h) = state.size;
    pixels.fill(WORKSPACE);
    for (i, track) in [0xec5555, 0x55c376, 0x528aff].into_iter().enumerate() {
        slider::draw(
            pixels,
            w,
            rgb_track(i, w),
            (state.ink() >> (16 - i * 8)) & 255,
            255,
            track,
        );
    }
    for (i, &color) in PALETTE.iter().chain([&state.page.custom]).enumerate() {
        fill(
            pixels,
            w,
            (8 + i * 30, 56, 26, 22),
            if i == state.page.color { INK } else { BAR },
        );
        fill(pixels, w, (10 + i * 30, 58, 22, 18), color);
    }
    let viewport = state.viewport();
    if viewport.width != 0 && viewport.height != 0 {
        draw_canvas(state, pixels, viewport, fonts);
    }
    toolbox::draw(state, pixels, font)?;
    let mut surface = Surface::new(pixels, w, h, w)?;
    {
        let prompt = match state.page.form {
            Some(Form::Text(_)) => "Enter to apply   Shift+Enter for a new line   Esc to cancel",
            None if state.note.is_empty() => "Arrows or wheel to scroll the canvas",
            None => "",
        };
        if !prompt.is_empty() {
            surface.draw_line(font, 13, (8, 96), prompt, INK)?;
        }
        if !state.error {
            surface.draw_line(font, 14, (8, 115), state.note, INK)?;
        }
    }
    tabs::draw(
        pixels,
        (w, h),
        TAB_Y,
        font,
        state.pages.position(),
        |index| {
            let page = state.page_at(index);
            (
                if page.path.is_empty() {
                    b"Canvas"
                } else {
                    &page.path
                },
                page.modified(),
            )
        },
    )?;
    state
        .menu
        .paint_with_items(MENUS, pixels, w, h, font, |action| {
            state.item_enabled(*action)
        })?;
    state.text_menu.draw(pixels, state.size, font)
}

// M36i diagnostics target the legacy copied protocol.
const LEGACY_RESIZE: bool = option_env!("GULTALL_M36J_LEGACY_RESIZE").is_some();
const LEGACY_QUALIFICATION: bool = option_env!("GULTALL_M36I_FAULT").is_some() || LEGACY_RESIZE;
const REJECT_CONFIGURED: bool = option_env!("GULTALL_M36J_REJECT_PROBE").is_some();

// The installed qualification selects staging so slot zero's read mapping
// retires before its ACK. Paint can then abandon and reuse that exact spare.
const SPARE_QUALIFICATION: bool = option_env!("GULTALL_M36J_SPARE_PROBE").is_some();

fn spare_probe_stroke_is_present(state: &Paint) -> bool {
    let (width, height) = state.page.canvas.size();
    width > 65 && height > 50 && state.page.canvas.pixels()[50 * width + 65] == PALETTE[0]
}

fn probe_shared_spare(client: &Client<&mut Paint>, width: usize, revision: u64) {
    let index = (CANVAS_Y + 25) * width + CANVAS_X + 25;
    assert!(matches!(
        client.publish_shared(false, |pixels, starting| {
            assert_eq!(starting, Some(revision));
            pixels[index] = 0x00ff00ff;
            Err(-125)
        }),
        Err(UploadError::Local(-125))
    ));
    // Wait-free reacquisition alone never restores the abandoned label.
    assert!(matches!(
        client.probe_rejected_shared(false, |pixels, starting| {
            assert_eq!(starting, None);
            assert_eq!(pixels[index], 0x00ff00ff);
            pixels[index] = 0x00ff00ff;
        }),
        Err(UploadError::Rejected(-22))
    ));
}

/// Damage of the latest shared publication relative to its predecessor.
#[derive(Default)]
struct SharedRepair {
    latest: Option<u64>,
    previous: Option<u64>,
    latest_damage: Option<PixelRect>,
}

impl SharedRepair {
    fn repair(&self, starting: Option<u64>, damage: Option<PixelRect>) -> Option<PixelRect> {
        let starting = starting?;
        let damage = damage?;
        if self.latest == Some(starting) {
            Some(damage)
        } else if self.previous == Some(starting) {
            Some(self.latest_damage?.union(damage))
        } else {
            None
        }
    }

    fn record(&mut self, revision: u64, damage: Option<PixelRect>) {
        self.previous = self.latest;
        self.latest = Some(revision);
        self.latest_damage = damage;
    }
}

fn perform_action(client: &Client<&mut Paint>, font: &mut Font, action: Action) -> Result<()> {
    use ui_dialogs::{Buttons, Choice, Icon, Message, Mode};
    match action {
        Action::NewTab => return client.state.borrow_mut().new_tab(),
        Action::ZoomIn | Action::ZoomOut => {
            let mut state = client.state.borrow_mut();
            state.page.zoom = if action == Action::ZoomIn {
                (state.page.zoom * 2).min(8)
            } else {
                (state.page.zoom / 2).max(1)
            };
            state.pan(0, 0);
            state.all_dirty = true;
            return Ok(());
        }
        Action::Exit | Action::CloseTab | Action::CloseAt(_) => {
            let (active, count) = client.state.borrow().pages.position();
            let target = match action {
                Action::CloseTab => Some(active),
                Action::CloseAt(i) => Some(i),
                _ => None,
            };
            if target.is_some_and(|i| i >= count) {
                return Ok(());
            }
            for i in 0..count {
                if target.is_some_and(|t| t != i) || !client.state.borrow().page_at(i).modified() {
                    continue;
                }
                let text = tabs::Caption::discard(i);
                let message = Message::new(
                    "Paint",
                    &[text.as_str()],
                    Icon::Question,
                    Buttons::DiscardCancel,
                    Choice::Cancel,
                )?;
                if ui_dialogs::message(client, font, message)? != Some(Choice::Discard) {
                    return Ok(());
                }
            }
            let mut state = client.state.borrow_mut();
            if let Some(i) = target {
                state.close_tab(i);
            } else {
                state.closed = true;
            }
            return Ok(());
        }
        _ => {}
    }
    let changed = client.state.borrow().page.modified();
    if action == Action::New || changed && action == Action::Open {
        let text = match action {
            Action::New => "Discard the current drawing and create a new canvas?",
            Action::Open => "Discard unsaved changes and open another image?",
            _ => "Discard unsaved changes and close Paint?",
        };
        let lines = [text];
        let message = Message::new(
            "Paint",
            &lines,
            Icon::Question,
            Buttons::DiscardCancel,
            Choice::Cancel,
        )?;
        if ui_dialogs::message(client, font, message)? != Some(Choice::Discard) {
            return Ok(());
        }
    }

    let mode = match action {
        Action::Open => Mode::OpenFiltered(&[gultall_ui::Filter {
            label: "PNG images (*.png)",
            extensions: &[b"png"],
        }]),
        Action::SaveAs => Mode::Save("PNG image (*.png)", "png"),
        Action::Save if client.state.borrow().page.path.is_empty() => {
            Mode::Save("PNG image (*.png)", "png")
        }
        _ => return client.state.borrow_mut().handle_action(action),
    };
    let (home, path) = {
        let state = client.state.borrow();
        let mut home = Buffer::new();
        let mut path = Buffer::new();
        home.append(&state.home)?;
        path.append(&state.page.path)?;
        (home, path)
    };
    let (directory, filename) = ui_dialogs::split(&path);
    let (title, name) = if action == Action::Open {
        ("Open PNG", &b""[..])
    } else {
        ("Save PNG", filename)
    };
    let Some(selected) = ui_dialogs::pick(client, font, title, mode, Some(&home), directory, name)?
    else {
        return Ok(());
    };
    let mut state = client.state.borrow_mut();
    if action == Action::Open {
        state.open(selected.path())?;
    } else {
        let mut path = Buffer::new();
        path.append(selected.path())?;
        save::save(
            state.page.canvas.size(),
            state.page.canvas.pixels(),
            &path,
            Some(selected.overwrite()),
        )?;
        state.page.path = path;
        state.page.changed = false;
        state.note = "PNG saved.";
        state.error = false;
    }
    state.all_dirty = true;
    Ok(())
}

fn window(
    client: &Client<&mut Paint>,
    watchdog: &Watchdog,
    font: &mut Font,
    fonts: &mut Fonts,
    replacing: &mut bool,
) -> Result<bool> {
    if LEGACY_QUALIFICATION {
        client.open_with_icon(TITLE, ICON)?;
    } else {
        let size = client.state.borrow().size;
        client.open_configured(TITLE, ICON, size)?;
    }
    if TRACE {
        let transport = if client.uses_bulk() { "bulk" } else { "copied" };
        client
            .state
            .borrow_mut()
            .trace
            .record(format_args!("paint transport {transport}"));
    }
    let mut buffer = None;
    let mut full = None;
    let mut shared_repair = SharedRepair::default();
    let mut try_shared = client.uses_shared();
    let mut next_keepalive = 0;
    let mut menu_open = false;
    let mut probed = false;
    let mut verify_repair = false;
    let mut retry = None;
    let mut replacement_refusals = if *replacing && ALLOCATION_FAULT == Some("recovery") {
        2
    } else {
        0
    };
    let mut clipboard: Option<(clipboard_client::Job, u64, ClipboardOp)> = None;
    loop {
        watchdog.check()?;
        let serial = client.configure_serial();
        let mut state = client.state.borrow_mut();
        if full.is_some() && core::mem::take(&mut state.error) {
            let detail = core::mem::take(&mut state.note);
            drop(state);
            ui_dialogs::error_message(client, font, "Paint", detail)?;
            continue;
        }
        if clipboard.as_ref().is_some_and(|(job, _, _)| job.ready()) {
            let (job, captured, op) = clipboard.take().unwrap();
            let current = captured == state.clipboard_epoch;
            let outcome = match (op, job.finish()) {
                (ClipboardOp::TextCut(range), Ok(clipboard_client::Response::Committed)) => {
                    state.finish_text_cut(captured, range)
                }
                (ClipboardOp::TextCopy | ClipboardOp::CanvasCopy, Ok(_)) => Ok(()),
                (ClipboardOp::TextPaste, Ok(clipboard_client::Response::Selected(selection))) => {
                    state.finish_text_paste(captured, &selection.data)
                }
                (ClipboardOp::TextPaste, Err(-61 | -95)) => Ok(()),
                (ClipboardOp::CanvasPaste, Ok(clipboard_client::Response::Selected(selection)))
                    if current =>
                {
                    state.prepare_paste(selection, fonts)
                }
                (_, Ok(_)) => Ok(()),
                (_, Err(error)) if current => Err(error),
                (_, Err(_)) => Ok(()),
            };
            if let Err(error) = outcome {
                state.report(error);
            }
        }
        if let Some((captured, op)) = state.take_clipboard_command() {
            let prepared = match &op {
                ClipboardOp::TextCut(_) | ClipboardOp::TextCopy => {
                    state.copy_text_selection().map(|(job, _)| job)
                }
                ClipboardOp::TextPaste => {
                    Ok(clipboard_client::Action::Fetch(&[clipboard_wire::TEXT]))
                }
                ClipboardOp::CanvasCopy => state.copy_selection(),
                ClipboardOp::CanvasPaste => Ok(clipboard_client::Action::Fetch(&[
                    clipboard_wire::PNG,
                    clipboard_wire::TEXT,
                ])),
            };
            drop(clipboard.take());
            match prepared.and_then(|action| {
                clipboard_client::Job::start(
                    client.updates.as_ref().ok_or(-5)?.0,
                    client.event_sender(),
                    action,
                )
            }) {
                Ok(job) => clipboard = Some((job, captured, op)),
                Err(error) => state.report(error),
            }
        }
        // Publish the closed File menu before opening an owned dialog.
        let repaint_before_action =
            state.action.is_some() && (menu_open || full != Some((state.size, serial)));
        if !repaint_before_action && let Some(action) = state.action {
            state.cancel_drag();
            if COMPARISON && matches!(action, Action::Open | Action::New | Action::Undo) {
                state.trace.record(format_args!(
                    "paint timing boundary {}",
                    p::monotonic_time()
                ));
            }
            drop(state);
            let result = perform_action(client, font, action);
            client.state.borrow_mut().action = None;
            if let Err(error) = result {
                client.state.borrow_mut().report(error);
            }
            // Dialog traffic can deliver a new parent configure.
            continue;
        }
        if core::mem::take(&mut state.page.submitted)
            && let Err(error) = state.submit(fonts)
        {
            state.report(error);
        }
        if state.closed {
            return Ok(false);
        }
        let now = p::monotonic_time();
        if clipboard.is_none()
            && state.pending_clipboard.is_none()
            && state
                .text_menu
                .poll(client.updates.as_ref().ok_or(-5)?.0, client.event_sender())
        {
            state.all_dirty = true;
        }
        let menu = state.menu.is_open() || state.text_menu.is_open();
        if menu != menu_open {
            drop(state);
            client.set_menu_state(menu)?;
            menu_open = menu;
            continue;
        }
        let size @ (w, h) = state.size;
        if retry.is_none_or(|(failed_size, until)| size != failed_size || now >= until)
            && (full != Some((size, serial)) || state.all_dirty || state.damage.is_some())
        {
            let mut inputs = state.inputs;
            let mut shared_revision = None;
            let result = (|| {
                if try_shared {
                    drop(state);
                    let result = client.publish_shared(
                        PAINT_SURFACE_PATH == "direct",
                        |pixels, starting_revision| {
                            let mut state = client.state.borrow_mut();
                            // ACQUIRE can deliver additional input. Choose damage
                            // from the same document state that supplies the pixels.
                            let damage = if full == Some((size, serial))
                                && shared_repair.latest.is_some()
                                && !state.all_dirty
                            {
                                state.damage
                            } else {
                                None
                            };
                            if verify_repair {
                                assert!(damage.is_some_and(|rect| rect.y > CANVAS_Y + 25));
                                assert_eq!(starting_revision, None);
                                assert_eq!(pixels[(CANVAS_Y + 25) * w + CANVAS_X + 25], 0x00ff00ff);
                            }
                            state.all_dirty = false;
                            state.damage = None;
                            match shared_repair.repair(starting_revision, damage) {
                                Some(repair) if repair.y >= CANVAS_Y => {
                                    draw_canvas(&mut state, pixels, repair, fonts);
                                }
                                _ => draw(&mut state, pixels, font, fonts)?,
                            }
                            inputs = state.inputs;
                            if TRACE {
                                state.trace.record(format_args!(
                                    "paint submit {inputs} {}",
                                    p::monotonic_time()
                                ));
                            }
                            Ok(damage)
                        },
                    );
                    match result {
                        Ok((revision, damage)) => {
                            shared_revision = Some((revision, damage));
                            return Ok(damage.unwrap_or(PixelRect {
                                x: 0,
                                y: 0,
                                width: w,
                                height: h,
                            }));
                        }
                        Err(
                            UploadError::Local(code @ (-12 | -16 | -95))
                            | UploadError::Rejected(code @ (-12 | -16 | -95)),
                        ) => {
                            if code == -95 {
                                try_shared = false;
                            }
                            full = None;
                            if client.configure_serial() != serial {
                                return Err(UploadError::Rejected(STALE_CONFIGURE));
                            }
                            state = client.state.borrow_mut();
                            state.all_dirty = true;
                        }
                        Err(error) => return Err(error),
                    }
                }
                if buffer
                    .as_ref()
                    .is_none_or(|pixels: &Pixels| pixels.words().len() != w * h)
                {
                    // The compositor owns the acknowledged image. Release old
                    // scratch storage before trying to fund the new extent.
                    buffer = None;
                    if ALLOCATION_FAULT == Some("resize") && full.is_some() && size != INITIAL {
                        return Err(UploadError::Local(-12));
                    }
                    if replacement_refusals != 0 {
                        replacement_refusals -= 1;
                        return Err(UploadError::Local(-12));
                    }
                    buffer = Some(Pixels::new(w * h).map_err(UploadError::Local)?);
                }
                let pixels = buffer.as_mut().unwrap().words_mut();
                let repaint = PixelRect {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                };
                let rect = if full != Some((size, serial)) || core::mem::take(&mut state.all_dirty)
                {
                    state.all_dirty = false;
                    state.damage = None;
                    draw(&mut state, pixels, font, fonts).map_err(UploadError::Local)?;
                    repaint
                } else {
                    let rect = state.damage.take().unwrap();
                    if rect.y >= CANVAS_Y {
                        draw_canvas(&mut state, pixels, rect, fonts);
                    } else {
                        draw(&mut state, pixels, font, fonts).map_err(UploadError::Local)?;
                    }
                    rect
                };
                if TRACE {
                    state.trace.record(format_args!(
                        "paint submit {inputs} {}",
                        p::monotonic_time()
                    ));
                }
                drop(state);
                if full != Some((size, serial)) || LEGACY_RESIZE {
                    client.publish_image(w, h, |i| pixels[i])?;
                } else {
                    client.publish_patch(rect, |i| {
                        pixels[(rect.y + i / rect.width) * w + rect.x + i % rect.width]
                    })?;
                }
                Ok(rect)
            })();
            match result {
                Ok(rect) => {
                    *replacing = false;
                    full = Some((size, serial));
                    if let Some((revision, damage)) = shared_revision {
                        shared_repair.record(revision, damage);
                        if SPARE_QUALIFICATION && verify_repair {
                            verify_repair = false;
                        } else if SPARE_QUALIFICATION
                            && !probed
                            && spare_probe_stroke_is_present(&client.state.borrow())
                        {
                            probed = true;
                            probe_shared_spare(client, w, revision);
                            verify_repair = true;
                        }
                    } else {
                        shared_repair = SharedRepair::default();
                    }
                    retry = None;
                    if REJECT_CONFIGURED && !probed && rect.width <= 256 && rect.height <= 64 {
                        probed = true;
                        if shared_revision.is_some() {
                            assert!(matches!(
                                client.probe_rejected_shared(
                                    PAINT_SURFACE_PATH == "direct",
                                    |_, _| {}
                                ),
                                Err(UploadError::Rejected(-22))
                            ));
                        } else {
                            assert_eq!(
                                client.probe_invalid_configured_rect(),
                                Err(UploadError::Rejected(-22))
                            );
                        }
                    }
                    if option_env!("GULTALL_M36I_FAULT") == Some("reject")
                        && !probed
                        && rect.width <= 256
                        && rect.height <= 64
                    {
                        probed = true;
                        assert_eq!(
                            client.probe_malformed_patch(),
                            Err(UploadError::Rejected(-22))
                        );
                        // Cause a snapshot with unchanged title/pixels after
                        // the reference frame has reached scanout.
                        sleep(FrameClock::PERIOD * 3)?;
                        client.set_title(TITLE)?;
                    }
                    if COMPARISON {
                        let (packet_copy, shared, packet) = client.transport_metrics();
                        let scratch = buffer.as_ref().map_or(0, Pixels::resident_bytes);
                        let path = if shared_revision.is_some() {
                            PAINT_SURFACE_PATH
                        } else {
                            "copied"
                        };
                        let mut state = client.state.borrow_mut();
                        let canvas_copy = state.canvas_copy_bytes;
                        state.trace.record(format_args!(
                            "paint memory {path} {canvas_copy} {packet_copy} {shared} {scratch} {packet}"
                        ));
                    }
                    if TRACE {
                        client
                            .state
                            .borrow_mut()
                            .trace
                            .record(format_args!("paint ack {inputs} {}", p::monotonic_time()));
                    }
                }
                Err(_) if client.state.borrow().closed => return Ok(false),
                Err(error @ (UploadError::Uncertain(_) | UploadError::StagingLost(_))) => {
                    if TRACE {
                        let mut state = client.state.borrow_mut();
                        state.trace.record(format_args!(
                            "paint retire {inputs} {} {error:?}",
                            p::monotonic_time()
                        ));
                        state.trace.flush();
                    }
                    return Ok(true);
                }
                Err(UploadError::Local(-12) | UploadError::Rejected(-12)) => {
                    let now = p::monotonic_time();
                    let mut state = client.state.borrow_mut();
                    state.all_dirty = true;
                    // Heartbeats wake the normal event wait. A new configure
                    // can try immediately, even while this size is backed off.
                    retry = Some((size, now.saturating_add(PRESENTATION_RETRY)));
                    if TRACE {
                        state
                            .trace
                            .record(format_args!("paint presentation refused {w} {h} {now}"));
                    }
                }
                Err(UploadError::Rejected(STALE_CONFIGURE)) => {
                    full = None;
                    if client.configure_serial() == serial {
                        client.wait_event()?;
                    }
                }
                Err(UploadError::Rejected(-22)) if client.state.borrow().size != size => {
                    full = None;
                }
                Err(UploadError::Rejected(error) | UploadError::Local(error)) => {
                    if full.is_none() {
                        return Err(error);
                    }
                    // Retain the document and wait for input before retrying.
                    client.state.borrow_mut().report(error);
                    client.wait_event()?;
                }
            }
        } else {
            if state.drag.is_none() {
                state.trace.flush();
            }
            drop(state);
            if now >= next_keepalive {
                client.keepalive(now)?;
                next_keepalive = now.saturating_add(IDLE_DEADLINE / 3);
            }
            client.wait_event()?;
        }
    }
}

fn run(startup: &p::Startup, path: Option<&[u8]>) -> Result<()> {
    let directory = application_directory(startup)?;
    let mut env = p::Environment::new();
    // SAFETY: the native entry retains the validated startup record through join.
    unsafe { env.from_startup(startup) }?;
    let mut home = Buffer::new();
    if let Some(path) = env.get(b"HOME")? {
        home.append(path)?;
    }
    let mut state = Paint::new(home)?;
    if TRACE
        && let Ok(path) = state.resolve(b"~/.gultall-m36i-paint-trace")
        && let Ok(file) = fs::open(&path, p::FS_CREATE, p::FS_WRITE, None)
        && let Ok(trace) = Trace::in_file(file)
    {
        state.trace = trace;
    }
    if let Some(path) = path
        && let Err(error) = state.open(path)
    {
        state.report(error);
    }
    let watchdog = Watchdog::start()?;
    // SAFETY: the native entry retains the validated startup environment.
    let mut font = unsafe { ui_font::from_startup(startup, 2 * 1024 * 1024, 256 * 1024) }?;
    let mut fonts = Fonts::default();
    let mut replacing = false;
    loop {
        let outcome = match if LEGACY_QUALIFICATION {
            Client::connect_with_bulk_locks(directory.0, &mut state)
        } else if matches!(PAINT_SURFACE_PATH, "staging" | "direct") {
            Client::connect_shared(directory.0, &mut state)
        } else {
            Client::connect_configured(directory.0, &mut state)
        } {
            Ok(client) => window(&client, &watchdog, &mut font, &mut fonts, &mut replacing),
            Err(error) => Err(error),
        };
        if state.closed {
            return Ok(());
        }
        match outcome {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            // Retry temporary admission, allocation and transport failures
            // until the replacement's first publication is acknowledged.
            Err(-11 | -12 | -32 | -110) if replacing => {}
            Err(error) => return Err(error),
        }
        if replacing {
            // The scoped client retires its endpoints before this wait.
            // Bound retries even when the upload loses its staging transport.
            sleep(PRESENTATION_RETRY)?;
        }
        replacing = true;
        state.cancel_drag();
        state.size = INITIAL;
        state.pan(0, 0);
        state.menu = MenuBar::new();
        state.shift = 0;
        state.control = 0;
    }
}

#[cfg(not(test))]
entry!(paint_entry, worker);

#[cfg(not(test))]
extern "C" fn worker(startup: u64) -> ! {
    // SAFETY: the entry continuation retains the immutable startup record.
    let startup = unsafe { &*(startup as *const p::Startup) };
    // SAFETY: the immutable startup mapping holds every argument through join.
    let path = unsafe {
        argument(
            startup,
            if argument(startup, 1) == Some(b"--") {
                2
            } else {
                1
            },
        )
    };
    let result = run(startup, path);
    if result.is_err() {
        log(b"Paint: could not open or update the window\n");
    }
    // SAFETY: the main continuation owns the completion handle.
    unsafe { p::thread_exit(u64::from(result.is_err())) }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: native entry retains the checked startup operands.
    let first = unsafe { argument(startup, 1) };
    let valid = match (startup.argc, first) {
        (1, None) | (2..=3, Some(b"--")) => true,
        (2, Some(path)) => !path.starts_with(b"-") || path == b"-",
        _ => false,
    };
    if !valid {
        return 2;
    }
    match thread_with_stack(paint_entry, startup as *const _ as u64, 128 * 1024) {
        // SAFETY: the startup record and thread handle remain live through join.
        Ok(thread) => unsafe { p::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    panic_log("Paint", info)
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_repair_combines_missed_damage_and_rebuilds_unknown_spares() {
        let first = PixelRect {
            x: 10,
            y: 150,
            width: 2,
            height: 3,
        };
        let second = PixelRect {
            x: 80,
            y: 190,
            width: 3,
            height: 4,
        };
        let extent = |r: PixelRect| (r.x, r.y, r.width, r.height);
        let mut history = SharedRepair::default();
        history.record(1, None);
        history.record(2, Some(first));
        assert_eq!(
            history.repair(Some(2), Some(second)).map(extent),
            Some(extent(second))
        );
        assert_eq!(
            history.repair(Some(1), Some(second)).map(extent),
            Some(extent(first.union(second)))
        );
        assert!(history.repair(None, Some(second)).is_none());
        assert!(history.repair(Some(1), None).is_none());
        history.record(3, None);
        assert!(history.repair(Some(2), Some(second)).is_none());
        assert!(history.repair(Some(1), Some(second)).is_none());
    }

    use super::*;

    #[test]
    fn dirty_background_canvas_survives_tab_switch_and_zoom() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        paint.page.zoom = 2;
        paint.pan(8, 9);
        paint.page.selection = Some(((1, 2), (3, 4)));
        paint.page.canvas.begin().unwrap();
        assert!(paint.page.canvas.plot((9, 11), 0));
        paint.page.canvas.finish(true);
        paint.page.changed = true;
        paint.new_tab().unwrap();
        assert!(paint.page.selection.is_none() && !paint.page.changed);
        assert_eq!(paint.page.zoom, 1);
        assert_eq!(paint.page.pan, (0, 0));
        paint.event(WINDOW_CLOSE, 0, 0).unwrap();
        assert!(!paint.closed && paint.action == Some(Action::Exit));
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 104, 1).unwrap();
        assert_eq!(paint.pages.active, 1);
        paint.action = None;
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 104, 1).unwrap();
        assert_eq!(paint.pages.active, 0);
        assert_eq!(paint.page.zoom, 2);
        assert_eq!(paint.page.selection, Some(((1, 2), (3, 4))));
        let at = ((CANVAS_X + 2) as u64) | (((CANVAS_Y + 4) as u64) << 32);
        assert_eq!(paint.position(at, false), Some((9, 11)));
        assert!(paint.page.canvas.undo());
        paint.close_tab(1);
        assert_eq!(paint.pages.position(), (0, 1));
    }

    #[test]
    fn first_rectangle_drag_previews_then_commits_through_a_redundant_configure() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        paint.page.tool = Tool::Rectangle;
        paint.control(Control::Next);
        let at = |x: u64, y: u64| (x + CANVAS_X as u64) | ((y + CANVAS_Y as u64) << 32);
        let left = u64::from(p::BTN_LEFT);
        paint
            .event(WINDOW_BUTTON, at(20, 20), left | 1 << 32)
            .unwrap();
        assert!(paint.drag.is_some());
        assert!(paint.damage.is_some());
        assert!(
            paint
                .page
                .canvas
                .pixels()
                .iter()
                .all(|&pixel| pixel == WHITE)
        );

        paint
            .event(WINDOW_CONFIGURE, INITIAL.0 as u64, INITIAL.1 as u64)
            .unwrap();
        paint.event(WINDOW_MOTION, at(100, 50), 0).unwrap();
        paint.event(WINDOW_BUTTON, at(100, 50), left).unwrap();
        let width = paint.page.canvas.size().0;
        assert_eq!(paint.page.canvas.pixels()[19 * width + 60], 0);
        assert_eq!(paint.page.canvas.pixels()[18 * width + 60], WHITE);
        assert_eq!(paint.page.canvas.pixels()[32 * width + 60], WHITE);
        assert!(paint.page.canvas.undo());
        assert!(
            paint
                .page
                .canvas
                .pixels()
                .iter()
                .all(|&pixel| pixel == WHITE)
        );
    }

    #[test]
    fn text_draft_supports_insertion_newlines_and_explicit_confirm_or_cancel() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        paint.begin_form(Form::Text((12, 20)));
        paint.key(30, 1).unwrap(); // a
        paint.key(48, 1).unwrap(); // b
        paint.key(105, 1).unwrap(); // Left
        paint.key(42, 1).unwrap();
        paint.key(28, 1).unwrap(); // Shift+Enter
        paint.key(42, 0).unwrap();
        assert_eq!(&*paint.page.text, b"a\nb");
        assert!(!paint.page.submitted);
        paint.key(28, 1).unwrap();
        assert!(paint.page.submitted);
        assert!(matches!(paint.page.form, Some(Form::Text(_))));
        paint.page.submitted = false;
        paint.key(1, 1).unwrap();
        assert!(paint.page.form.is_none());
        assert!(!paint.page.changed && !paint.page.canvas.undo());
    }

    #[test]
    fn undo_in_text_draft_leaves_the_canvas_alone() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        paint.begin_form(Form::Text((12, 20)));
        paint.key(30, 1).unwrap();
        paint.key(48, 1).unwrap();
        let right = u64::from(p::BTN_LEFT + 1) | 1 << 32;
        paint.event(WINDOW_BUTTON, 80 | 170 << 32, right).unwrap();
        assert!(paint.text_menu.is_open());
        paint.event(WINDOW_KEY, 1, 1).unwrap();
        assert!(!paint.text_menu.is_open());
        paint.key(29, 1).unwrap();
        paint.key(44, 1).unwrap();
        assert_eq!(&*paint.page.text, b"a");
        assert!(!paint.page.changed && !paint.page.canvas.undo());
    }

    #[test]
    fn disabled_copy_ignores_menu_keyboard_pointer_and_shortcut() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        let left = u64::from(p::BTN_LEFT);
        let pointer = |x: u64, y: u64| x | (y << 32);

        // Ctrl+C with no selection leaves action, status and canvas untouched.
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 46, 1).unwrap();
        paint.event(WINDOW_KEY, 46, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        assert!(paint.action.is_none());
        assert!(paint.take_clipboard_command().is_none());
        assert_eq!(paint.note, "");
        assert!(!paint.error);
        assert!(!paint.page.changed);

        // Alt+E opens Edit (Undo, Copy, Paste); Down skips disabled Copy to Paste.
        for (code, value) in [(56, 1), (18, 1), (18, 0), (56, 0), (108, 1), (108, 0)] {
            paint.event(WINDOW_KEY, code, value).unwrap();
        }
        paint.event(WINDOW_KEY, 28, 1).unwrap();
        paint.event(WINDOW_KEY, 28, 0).unwrap();
        assert!(matches!(
            paint.take_clipboard_command(),
            Some((_, ClipboardOp::CanvasPaste))
        ));
        assert_eq!(paint.note, "");
        assert!(!paint.error);

        // Clicking the disabled Copy row (third row of Edit menu) does not dispatch.
        for (code, value) in [(56, 1), (18, 1), (18, 0), (56, 0)] {
            paint.event(WINDOW_KEY, code, value).unwrap();
        }
        assert!(paint.menu.is_open());
        let copy_row = pointer(150, (app_menu::BAR_HEIGHT + 55) as u64);
        paint
            .event(WINDOW_BUTTON, copy_row, left | 1 << 32)
            .unwrap();
        paint.event(WINDOW_BUTTON, copy_row, left).unwrap();
        assert!(paint.action.is_none());
        assert!(paint.take_clipboard_command().is_none());
        assert!(paint.menu.is_open());
        paint.event(WINDOW_KEY, 1, 1).unwrap();
        paint.event(WINDOW_KEY, 1, 0).unwrap();

        // While actively dragging a selection, Copy remains disabled.
        paint.page.selection = Some(((4, 4), (10, 10)));
        paint.selecting = true;
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 46, 1).unwrap();
        paint.event(WINDOW_KEY, 46, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        assert!(paint.action.is_none());
        assert!(paint.take_clipboard_command().is_none());

        // Once the selection is complete, Ctrl+C and Edit -> Copy dispatch CanvasCopy.
        paint.selecting = false;
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 46, 1).unwrap();
        paint.event(WINDOW_KEY, 46, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        assert!(matches!(
            paint.take_clipboard_command(),
            Some((_, ClipboardOp::CanvasCopy))
        ));

        for (code, value) in [(56, 1), (18, 1), (18, 0), (56, 0), (108, 1), (108, 0)] {
            paint.event(WINDOW_KEY, code, value).unwrap();
        }
        paint.event(WINDOW_KEY, 28, 1).unwrap();
        paint.event(WINDOW_KEY, 28, 0).unwrap();
        assert!(matches!(
            paint.take_clipboard_command(),
            Some((_, ClipboardOp::CanvasCopy))
        ));
    }

    #[test]
    fn selection_drag_stops_on_input_reset() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        let at = |x: u64, y: u64| (x + CANVAS_X as u64) | ((y + CANVAS_Y as u64) << 32);
        let left = u64::from(p::BTN_LEFT);

        // Record a prior undoable stroke so we can confirm reset preserves document and Undo.
        paint.page.canvas.begin().unwrap();
        assert!(paint.page.canvas.plot((5, 5), 0x00ff_0000));
        paint.page.canvas.finish(true);
        paint.page.changed = true;
        let width = paint.page.canvas.size().0;

        paint.page.tool = Tool::Select;
        paint
            .event(WINDOW_BUTTON, at(20, 20), left | 1 << 32)
            .unwrap();
        paint.event(WINDOW_MOTION, at(45, 48), 0).unwrap();
        assert!(paint.selecting);
        assert_eq!(paint.page.selection, Some(((20, 20), (45, 48))));

        // Focus loss delivers WINDOW_RESET while the button is still logically held.
        paint.event(WINDOW_RESET, 0, 0).unwrap();
        assert!(!paint.selecting);

        // Unpressed pointer motion after returning to Paint must leave the selection stationary.
        paint.event(WINDOW_MOTION, at(105, 90), 0).unwrap();
        assert_eq!(paint.page.selection, Some(((20, 20), (45, 48))));
        assert!(paint.can_copy());
        assert_eq!(paint.page.canvas.pixels()[5 * width + 5], 0x00ff_0000);
        assert!(paint.page.canvas.undo());
        assert_eq!(paint.page.canvas.pixels()[5 * width + 5], WHITE);
    }

    #[test]
    fn image_draft_drag_stops_on_input_reset() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        let at = |x: u64, y: u64| (x + CANVAS_X as u64) | ((y + CANVAS_Y as u64) << 32);
        let left = u64::from(p::BTN_LEFT);
        let red = 0x00ff_0000u32;

        // Establish a prior undoable edit on the canvas.
        paint.page.canvas.begin().unwrap();
        assert!(paint.page.canvas.plot((5, 5), 0x0000_00ff));
        paint.page.canvas.finish(true);
        paint.page.changed = true;

        // Decode a 4x4 red PNG and place it as an active image paste draft.
        const RED_4X4_PNG: [u8; 73] = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4,
            8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241, 208, 95, 35, 158, 0, 0, 0, 0, 73, 69,
            78, 68, 174, 66, 96, 130,
        ];
        let image = image::Image::first_frame(&RED_4X4_PNG).unwrap();
        paint.page.image_draft = Some(ImageDraft {
            image,
            origin: (10, 10),
            grabbed: None,
        });

        // Grab the draft at its top-left corner and drag it to (45, 48).
        paint
            .event(WINDOW_BUTTON, at(10, 10), left | 1 << 32)
            .unwrap();
        paint.event(WINDOW_MOTION, at(45, 48), 0).unwrap();
        assert_eq!(paint.page.image_draft.as_ref().unwrap().origin, (45, 48));
        assert!(paint.page.image_draft.as_ref().unwrap().grabbed.is_some());

        // Focus loss resets pointer ownership without discarding or committing the draft.
        paint.event(WINDOW_RESET, 0, 0).unwrap();
        assert!(paint.page.image_draft.as_ref().unwrap().grabbed.is_none());

        // Unpressed motion after refocusing must leave the draft at (45, 48).
        paint.event(WINDOW_MOTION, at(105, 90), 0).unwrap();
        assert_eq!(paint.page.image_draft.as_ref().unwrap().origin, (45, 48));

        // Enter commits the paste at (45, 48) and leaves (105, 90) untouched; Undo restores prior canvas.
        paint.event(WINDOW_KEY, 28, 1).unwrap();
        assert!(paint.page.image_draft.is_none());
        let width = paint.page.canvas.size().0;
        assert_eq!(paint.page.canvas.pixels()[48 * width + 45], red);
        assert_eq!(paint.page.canvas.pixels()[90 * width + 105], WHITE);
        assert_eq!(paint.page.canvas.pixels()[5 * width + 5], 0x0000_00ff);
        assert!(paint.page.canvas.undo());
        assert_eq!(paint.page.canvas.pixels()[48 * width + 45], WHITE);
        assert_eq!(paint.page.canvas.pixels()[5 * width + 5], 0x0000_00ff);
    }

    #[test]
    fn text_draft_selection_cut_copy_paste_and_stale_cancellation() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        let width = paint.page.canvas.size().0;

        // Establish a prior undoable edit on the canvas.
        paint.page.canvas.begin().unwrap();
        assert!(paint.page.canvas.plot((7, 7), 0x0000_ff00));
        paint.page.canvas.finish(true);
        paint.page.changed = true;

        // Start a text draft and type "ab" with a multibyte paste in between.
        paint.begin_form(Form::Text((12, 20)));
        paint.event(WINDOW_KEY, 30, 1).unwrap(); // a
        paint.event(WINDOW_KEY, 48, 1).unwrap(); // b
        assert_eq!(&*paint.page.text, b"ab");

        // Ctrl+X / Ctrl+C with empty selection are no-ops.
        assert!(!paint.can_cut());
        assert!(!paint.can_copy());
        for code in [45, 46] {
            paint.event(WINDOW_KEY, 29, 1).unwrap();
            paint.event(WINDOW_KEY, code, 1).unwrap();
            paint.event(WINDOW_KEY, code, 0).unwrap();
            paint.event(WINDOW_KEY, 29, 0).unwrap();
            assert!(paint.take_clipboard_command().is_none());
        }

        // Ctrl+V requests Paste; confirmed paste inserts multiline UTF-8 at caret.
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 47, 1).unwrap();
        paint.event(WINDOW_KEY, 47, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        let (epoch, op) = paint.take_clipboard_command().unwrap();
        assert_eq!(op, ClipboardOp::TextPaste);
        let sample = "Ω\n🌲Z".as_bytes();
        paint.finish_text_paste(epoch, sample).unwrap();
        assert_eq!(&*paint.page.text, "abΩ\n🌲Z".as_bytes());
        assert!(paint.text_selection().is_empty());

        // Shift+Left moves across whole UTF-8 scalars ('Z', then '🌲').
        paint.event(WINDOW_KEY, 42, 1).unwrap();
        paint.event(WINDOW_KEY, 105, 1).unwrap();
        paint.event(WINDOW_KEY, 105, 1).unwrap();
        paint.event(WINDOW_KEY, 42, 0).unwrap();
        assert_eq!(&paint.page.text[paint.text_selection()], "🌲Z".as_bytes());
        assert!(paint.can_cut());
        assert!(paint.can_copy());

        // Cut prepares exact UTF-8 and only removes the selection after confirmation.
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 45, 1).unwrap();
        paint.event(WINDOW_KEY, 45, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        let (cut_epoch, op) = paint.take_clipboard_command().unwrap();
        let ClipboardOp::TextCut(range) = op else {
            panic!("expected TextCut");
        };
        let (_, copied_range) = paint.copy_text_selection().unwrap();
        assert_eq!(copied_range, range);
        // Before confirmation, draft text is still intact.
        assert_eq!(&*paint.page.text, "abΩ\n🌲Z".as_bytes());
        // Stale epoch must not mutate the draft.
        paint
            .finish_text_cut(cut_epoch.wrapping_sub(1), range.clone())
            .unwrap();
        assert_eq!(&*paint.page.text, "abΩ\n🌲Z".as_bytes());
        // Confirmed Cut removes the selected UTF-8.
        paint.finish_text_cut(cut_epoch, range).unwrap();
        assert_eq!(&*paint.page.text, "abΩ\n".as_bytes());
        assert!(paint.text_selection().is_empty());

        // Ctrl+A selects the whole multiline draft; Paste replaces the selection.
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 30, 1).unwrap();
        paint.event(WINDOW_KEY, 30, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        assert_eq!(&paint.page.text[paint.text_selection()], "abΩ\n".as_bytes());
        let paste_epoch = paint.clipboard_epoch;
        // Invalid UTF-8 paste fails cleanly without mutating the draft.
        assert_eq!(paint.finish_text_paste(paste_epoch, b"\xff"), Err(-84));
        assert_eq!(&*paint.page.text, "abΩ\n".as_bytes());
        paint
            .finish_text_paste(paste_epoch, "ok".as_bytes())
            .unwrap();
        assert_eq!(&*paint.page.text, b"ok");

        // Delayed paste after Escape cancellation must not affect Paint, canvas, or Undo.
        let stale_epoch = paint.clipboard_epoch;
        paint.event(WINDOW_KEY, 1, 1).unwrap(); // Escape cancels draft
        assert!(paint.page.form.is_none());
        paint.finish_text_paste(stale_epoch, b"late").unwrap();
        assert!(paint.page.form.is_none());
        assert_eq!(paint.page.canvas.pixels()[7 * width + 7], 0x0000_ff00);
        assert!(paint.page.canvas.undo());
        assert_eq!(paint.page.canvas.pixels()[7 * width + 7], WHITE);

        // Delayed paste after replacing the draft with a new draft must not mutate the new draft.
        paint.begin_form(Form::Text((12, 20)));
        let first_epoch = paint.clipboard_epoch;
        paint.begin_form(Form::Text((40, 40)));
        paint.event(WINDOW_KEY, 30, 1).unwrap(); // a
        paint.finish_text_paste(first_epoch, b"stale").unwrap();
        assert_eq!(&*paint.page.text, b"a");
    }

    #[test]
    fn queued_clipboard_commands_retire_on_cancel_replace_or_edit_before_dispatch() {
        let mut paint = Paint::new(Buffer::new()).unwrap();
        let at = |x: u64, y: u64| (x + CANVAS_X as u64) | ((y + CANVAS_Y as u64) << 32);
        let left = u64::from(p::BTN_LEFT);

        // 1. Queued text Paste followed by Escape before dispatch must NOT become CanvasPaste.
        paint.page.tool = Tool::Text;
        paint.begin_form(Form::Text((12, 20)));
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 47, 1).unwrap(); // Ctrl+V
        paint.event(WINDOW_KEY, 47, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        paint.event(WINDOW_KEY, 1, 1).unwrap(); // Escape cancels draft before dispatch
        paint.event(WINDOW_KEY, 1, 0).unwrap();
        assert!(paint.page.form.is_none());
        assert!(paint.take_clipboard_command().is_none());

        // 2. Queued text Paste followed by Escape + new draft before dispatch must NOT target replacement draft.
        paint.begin_form(Form::Text((12, 20)));
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 47, 1).unwrap(); // Ctrl+V
        paint.event(WINDOW_KEY, 47, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        paint.event(WINDOW_KEY, 1, 1).unwrap(); // Escape
        paint.event(WINDOW_KEY, 1, 0).unwrap();
        paint
            .event(WINDOW_BUTTON, at(40, 40), left | 1 << 32)
            .unwrap(); // Click canvas to open replacement draft
        paint.event(WINDOW_BUTTON, at(40, 40), left).unwrap();
        paint.event(WINDOW_KEY, 30, 1).unwrap(); // 'a' in replacement draft
        paint.event(WINDOW_KEY, 30, 0).unwrap();
        assert!(matches!(paint.page.form, Some(Form::Text(_))));
        assert!(paint.take_clipboard_command().is_none());
        assert_eq!(&*paint.page.text, b"a");

        // 3. Queued text Cut and Copy retire on cancel, replacement, or intervening edit before dispatch.
        for code in [45u64, 46u64] {
            // Intervening edit invalidates queued Cut/Copy.
            paint.begin_form(Form::Text((12, 20)));
            paint.event(WINDOW_KEY, 30, 1).unwrap(); // a
            paint.event(WINDOW_KEY, 48, 1).unwrap(); // b
            paint.event(WINDOW_KEY, 29, 1).unwrap();
            paint.event(WINDOW_KEY, 30, 1).unwrap(); // Ctrl+A
            paint.event(WINDOW_KEY, 30, 0).unwrap();
            paint.event(WINDOW_KEY, code, 1).unwrap(); // Ctrl+X or Ctrl+C
            paint.event(WINDOW_KEY, code, 0).unwrap();
            paint.event(WINDOW_KEY, 29, 0).unwrap();
            paint.event(WINDOW_KEY, 46, 1).unwrap(); // type 'c' before dispatch
            paint.event(WINDOW_KEY, 46, 0).unwrap();
            assert!(paint.take_clipboard_command().is_none());

            // Cancel + replacement invalidates queued Cut/Copy (and never falls back to CanvasCopy).
            paint.page.selection = Some(((4, 4), (10, 10)));
            paint.selecting = false;
            paint.begin_form(Form::Text((12, 20)));
            paint.event(WINDOW_KEY, 30, 1).unwrap(); // a
            paint.event(WINDOW_KEY, 29, 1).unwrap();
            paint.event(WINDOW_KEY, 30, 1).unwrap(); // Ctrl+A
            paint.event(WINDOW_KEY, 30, 0).unwrap();
            paint.event(WINDOW_KEY, code, 1).unwrap(); // Ctrl+X or Ctrl+C
            paint.event(WINDOW_KEY, code, 0).unwrap();
            paint.event(WINDOW_KEY, 29, 0).unwrap();
            paint.event(WINDOW_KEY, 1, 1).unwrap(); // Escape
            paint.event(WINDOW_KEY, 1, 0).unwrap();
            assert!(paint.take_clipboard_command().is_none());
        }

        // 4. Queued canvas Paste retires if a text draft is opened before dispatch.
        paint.page.form = None;
        paint.page.tool = Tool::Text;
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 47, 1).unwrap(); // Canvas Ctrl+V
        paint.event(WINDOW_KEY, 47, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        paint
            .event(WINDOW_BUTTON, at(20, 20), left | 1 << 32)
            .unwrap(); // Opens text draft before dispatch
        paint.event(WINDOW_BUTTON, at(20, 20), left).unwrap();
        assert!(matches!(paint.page.form, Some(Form::Text(_))));
        assert!(paint.take_clipboard_command().is_none());

        // 5. Benign WINDOW_CONFIGURE between Ctrl+V and dispatch preserves the pending text Paste.
        paint.begin_form(Form::Text((12, 20)));
        paint.event(WINDOW_KEY, 29, 1).unwrap();
        paint.event(WINDOW_KEY, 47, 1).unwrap(); // Ctrl+V
        paint.event(WINDOW_KEY, 47, 0).unwrap();
        paint.event(WINDOW_KEY, 29, 0).unwrap();
        paint.event(WINDOW_CONFIGURE, 900, 650).unwrap();
        let (epoch, op) = paint.take_clipboard_command().unwrap();
        assert_eq!(op, ClipboardOp::TextPaste);
        paint.finish_text_paste(epoch, b"ok").unwrap();
        assert_eq!(&*paint.page.text, b"ok");
    }
}

#[test]
fn custom_fill_is_connected_and_undoable() {
    let mut c = canvas::Canvas::blank(5, 4).unwrap();
    for y in 0..4 {
        c.plot((2, y), 0);
    }
    assert!(c.flood((0, 0), 0x114477).unwrap());
    for row in c.pixels().chunks(5) {
        assert_eq!(row, &[0x114477, 0x114477, 0, WHITE, WHITE]);
    }
    assert!(!c.flood((1, 2), 0x114477).unwrap());
    assert!(c.undo());
    for row in c.pixels().chunks(5) {
        assert_eq!(row, &[WHITE, WHITE, 0, WHITE, WHITE]);
    }
}
