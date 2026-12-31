use crate::{
    COLUMNS, TABS, Tab, Window,
    app_menu::fill,
    battery::{FRESH_NS, HISTORY_NS, SECOND, State as BatteryState},
    desktop::Result,
    icons::{Hardware, Icon, SIDE},
    model::{self, History},
    system_report::{self as report, Text},
};
use core::fmt::Write;
use gultall_text::{Font, Surface};

const BACK: u32 = 0x1b222e;
const PANEL: u32 = 0x101720;
const FACE: u32 = 0x293749;
const EDGE: u32 = 0x67788d;
const GRID: u32 = 0x283d45;
const INK: u32 = 0xeaf1f9;
const MUTED: u32 = 0xaebecb;
const BLUE: u32 = 0x2355a1;
const GREEN: u32 = 0x68e977;
const CYAN: u32 = 0x57d5ec;
pub(super) const TABLE: usize = 66;
pub(super) const ROW: usize = 24;

pub(super) fn process_rows(height: usize) -> usize {
    height.saturating_sub(TABLE + ROW + 88) / ROW
}
pub(super) fn disk_rows(height: usize) -> usize {
    height.saturating_sub(124) / 32
}
pub(super) fn disk_side(width: usize) -> usize {
    (width / 4).clamp(112, 185)
}

pub(super) fn columns(width: usize) -> impl Iterator<Item = (usize, usize)> {
    let available = width.saturating_sub(41);
    [0, 40, 51, 70, 82, 100].windows(2).map(move |pair| {
        (
            12 + available * pair[0] / 100,
            12 + available * pair[1] / 100,
        )
    })
}

#[derive(Clone, Copy)]
pub(super) struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}
impl Rect {
    const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    pub(super) fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x - self.x < self.w && y >= self.y && y - self.y < self.h
    }
}

pub(super) fn end_button((width, height): (usize, usize)) -> Rect {
    Rect::new(width - 147, height - 62, 134, 28)
}

struct Canvas<'a> {
    width: usize,
    height: usize,
    pixels: &'a mut [u32],
    font: &'a mut Font,
}
impl Canvas<'_> {
    fn fill(&mut self, rect: Rect, color: u32) {
        fill(
            self.pixels,
            self.width,
            (rect.x, rect.y, rect.w, rect.h),
            color,
        );
    }
    fn panel(&mut self, rect: Rect, color: u32) {
        self.fill(rect, EDGE);
        self.fill(
            Rect::new(
                rect.x + 1,
                rect.y + 1,
                rect.w.saturating_sub(2),
                rect.h.saturating_sub(2),
            ),
            color,
        );
    }
    fn bevel(&mut self, rect: Rect, top: u32, bottom: u32) {
        if rect.w < 3 || rect.h < 3 {
            return;
        }
        self.fill(rect, 0x788596);
        for y in 1..rect.h - 1 {
            let mix = |shift: u32| {
                let first = (top as usize >> shift) & 255usize;
                let last = (bottom as usize >> shift) & 255usize;
                ((first * (rect.h - y) + last * y) / rect.h) as u32
            };
            let color = mix(16) << 16 | mix(8) << 8 | mix(0);
            self.fill(Rect::new(rect.x + 1, rect.y + y, rect.w - 2, 1), color);
        }
        self.fill(
            Rect::new(rect.x + 1, rect.y + rect.h - 1, rect.w - 2, 1),
            0x090f17,
        );
    }

    fn icon(&mut self, x: usize, y: usize, image: &Icon) {
        for row in 0..SIDE.min(self.height.saturating_sub(y)) {
            for column in 0..SIDE.min(self.width.saturating_sub(x)) {
                let source = image[row * SIDE + column];
                let target = &mut self.pixels[(y + row) * self.width + x + column];
                let remain = 255 - (source >> 24);
                let channel = |shift: u32| {
                    ((source >> shift) & 255) + (((*target >> shift) & 255) * remain + 127) / 255
                };
                *target = channel(16) << 16 | channel(8) << 8 | channel(0);
            }
        }
    }

    fn hardware(&mut self, x: usize, y: usize, icon: Hardware) {
        let at = |dx, dy, w, h| Rect::new(x + dx, y + dy, w, h);
        match icon {
            Hardware::Screen => {
                self.bevel(at(0, 0, 19, 14), 0x55758f, 0x28313b);
                self.fill(at(2, 2, 15, 9), 0x1769c1);
                self.segment((x + 2, y + 10), (x + 12, y + 2), 0x58b7ff);
                self.fill(at(8, 14, 3, 2), 0xc9d2d8);
                self.fill(at(4, 16, 11, 1), 0x7e93a3);
            }
            Hardware::Memory => {
                self.bevel(at(0, 4, 22, 12), 0x4d9e35, 0x13602c);
                for i in 0..4 {
                    let dx = 3 + i * 4;
                    self.fill(at(dx, 6, 3, 6), 0x14282b);
                    self.fill(at(dx, 14, 2, 2), 0xe5bd55);
                }
            }
            Hardware::Cpu => {
                self.bevel(at(3, 2, 15, 15), 0x9eafbd, 0x293542);
                self.fill(at(6, 5, 9, 9), 0x677580);
                for i in 0..5 {
                    let d = 4 + i * 3;
                    self.fill(at(d, 0, 1, 2), 0xe9be65);
                    self.fill(at(d, 17, 1, 2), 0xe9be65);
                    self.fill(at(1, d, 2, 1), 0xe9be65);
                    self.fill(at(18, d, 2, 1), 0xe9be65);
                }
            }
            Hardware::Disk => {
                self.bevel(at(2, 3, 18, 8), 0xf0f4fa, 0x8696a7);
                self.bevel(at(0, 11, 22, 7), 0x7a8b9c, 0x414954);
                self.fill(at(15, 14, 4, 2), 0x86df6f);
                self.fill(at(3, 14, 8, 1), 0x24333b);
            }
            Hardware::Folder => {
                self.fill(at(0, 3, 8, 4), 0xf3cb5b);
                self.bevel(at(0, 6, 21, 12), 0xffd35e, 0xa9712a);
                self.fill(at(3, 8, 15, 1), 0xffeab0);
            }
        }
    }
    fn button(&mut self, rect: Rect, end: bool, enabled: bool, focused: bool) -> Result<()> {
        if rect.w < 32 {
            return Ok(());
        }
        crate::ui_font::Button {
            focused,
            disabled: !enabled,
            ..Default::default()
        }
        .draw(
            self.pixels,
            (self.width, self.height),
            self.font,
            crate::desktop::PixelRect {
                x: rect.x,
                y: rect.y,
                width: rect.w,
                height: rect.h,
            },
            if end { "End Process" } else { "Cancel" },
        )
    }
    fn text(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        px: u32,
        text: &str,
        color: u32,
    ) -> Result<()> {
        let width = width.min(self.width.saturating_sub(x));
        let mut end = 0;
        let mut advance = 0i64;
        for (offset, ch) in text.char_indices() {
            advance += i64::from(self.font.advance(px, ch)?);
            if advance > width as i64 * 64 {
                break;
            }
            end = offset + ch.len_utf8();
        }
        if end != 0 && y < self.height {
            let mut surface = Surface::new(self.pixels, self.width, self.height, self.width)?;
            surface.draw_line(self.font, px, (x as i64, y as i64), &text[..end], color)?;
        }
        Ok(())
    }
    fn segment(&mut self, begin: (usize, usize), end: (usize, usize), color: u32) {
        let (mut x, mut y) = (begin.0 as isize, begin.1 as isize);
        let (right, bottom) = (end.0 as isize, end.1 as isize);
        let dx = (right - x).abs();
        let dy = -(bottom - y).abs();
        let stepx = if x < right { 1 } else { -1 };
        let stepy = if y < bottom { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            if (x as usize) < self.width && (y as usize) < self.height {
                self.pixels[y as usize * self.width + x as usize] = color;
            }
            if x == right && y == bottom {
                break;
            }
            let twice = error * 2;
            if twice >= dy {
                error += dy;
                x += stepx;
            }
            if twice <= dx {
                error += dx;
                y += stepy;
            }
        }
    }
    fn chart_grid(&mut self, area: Rect) {
        self.fill(area, 0x0c131c);
        for i in 0..=4 {
            let y = area.y + (area.h - 1) * i / 4;
            self.fill(Rect::new(area.x, y, area.w, 1), GRID);
        }
        for i in 0..=10 {
            let x = area.x + (area.w - 1) * i / 10;
            self.fill(Rect::new(x, area.y, 1, area.h), GRID);
        }
    }

    fn chart(&mut self, area: Rect, max: u64, series: &[(&History, u32)]) {
        self.chart_grid(area);
        for (series_index, &(history, color)) in series.iter().enumerate() {
            let mut previous: Option<(usize, usize)> = None;
            for i in 0..model::HISTORY {
                let value = history.samples[(history.next + i) % model::HISTORY];
                let next = value.map(|value| {
                    (
                        area.x + (area.w - 1) * i / (model::HISTORY - 1),
                        area.y + area.h
                            - 1
                            - (u128::from(value.min(max)) * (area.h - 1) as u128
                                / u128::from(max.max(1))) as usize,
                    )
                });
                if let Some((a, b)) = previous.zip(next) {
                    // Keep the grid legible beneath a subdued fill so inactive
                    // intervals remain visually distinct from missing data.
                    let tint = (color & 0x00fc_fcfc) >> 2;
                    for x in (a.0..=b.0).filter(|_| series_index == 0) {
                        let y = if b.0 == a.0 {
                            a.1.min(b.1)
                        } else {
                            (a.1 * (b.0 - x) + b.1 * (x - a.0)) / (b.0 - a.0)
                        };
                        for row in y + 1..area.y + area.h {
                            let pixel = &mut self.pixels[row * self.width + x];
                            *pixel = ((*pixel & 0x00fe_fefe) >> 1) + tint;
                        }
                    }
                    self.segment(a, b, color);
                }
                previous = next;
            }
        }
    }
}

fn show<const N: usize>(format: impl FnOnce(&mut Text<N>) -> core::fmt::Result) -> Text<N> {
    let mut text = Text::new();
    if format(&mut text).is_err() {
        text = Text::new();
        let _ = text.write_str("Unavailable");
    }
    text
}
fn number(value: Option<u64>) -> Text<32> {
    show(|out| value.map_or_else(|| Err(core::fmt::Error), |value| write!(out, "{value}")))
}
fn bytes(value: Option<u64>) -> Text<32> {
    show(|out| report::bytes(out, value.ok_or(core::fmt::Error)?))
}
fn percent(value: Option<u64>) -> Text<32> {
    show(|out| write!(out, "{}%", value.ok_or(core::fmt::Error)?))
}
fn latest(history: &History) -> Option<u64> {
    history.samples[(history.next + model::HISTORY - 1) % model::HISTORY]
}

fn scale_label(value: u64) -> Text<32> {
    let (unit, divisor) = if value >= 1 << 30 {
        ("G", 1 << 30)
    } else if value >= 1 << 20 {
        ("M", 1 << 20)
    } else if value >= 1 << 10 {
        ("K", 1 << 10)
    } else {
        ("", 1)
    };
    show(|out| write!(out, "{}{unit}", value / divisor))
}

fn axes(canvas: &mut Canvas<'_>, panel: Rect, plot: Rect, max: u64, percent: bool) -> Result<()> {
    for i in 0..=4 {
        let value = (u128::from(max) * (4 - i) / 4) as u64;
        let label = if percent {
            show(|out| write!(out, "{value}%"))
        } else {
            scale_label(value)
        };
        let y = plot.y + (plot.h - 1) * i as usize / 4;
        canvas.text(
            panel.x + 7,
            y + 3,
            plot.x - panel.x - 9,
            10,
            label.as_str(),
            MUTED,
        )?;
    }
    Ok(())
}

fn key_value(canvas: &mut Canvas<'_>, panel: Rect, i: usize, key: &str, value: &str) -> Result<()> {
    let y = panel.y + 53 + i * 20;
    let half = panel.w / 2;
    canvas.text(panel.x + 10, y, half.saturating_sub(10), 13, key, MUTED)?;
    canvas.text(panel.x + half, y, panel.w - half - 8, 13, value, INK)
}

fn overview(canvas: &mut Canvas<'_>, window: &Window) -> Result<()> {
    let (w, h) = window.size;
    let model = &window.model;
    let chart_w = (w - 34) / 2;
    let chart_h = (h - 259).max(90).min(h - 168);
    let panels = [
        (
            Rect::new(12, 62, chart_w, chart_h),
            "CPU Utilization",
            percent(latest(&model.cpu)),
            &model.cpu,
            100,
            GREEN,
        ),
        (
            Rect::new(22 + chart_w, 62, chart_w, chart_h),
            "Memory Usage",
            show(|out| {
                report::bytes(out, model.summary.used().ok_or(core::fmt::Error)?)?;
                out.write_str(" / ")?;
                report::bytes(out, model.summary.total.ok_or(core::fmt::Error)?)
            }),
            &model.memory,
            model.summary.total.unwrap_or(1),
            CYAN,
        ),
    ];
    for (panel, title, value, history, max, color) in panels {
        canvas.panel(panel, PANEL);
        canvas.bevel(
            Rect::new(panel.x + 1, panel.y + 1, panel.w - 2, 27),
            0x34404e,
            0x18202a,
        );
        canvas.text(panel.x + 9, panel.y + 20, panel.w / 2, 15, title, INK)?;
        canvas.text(
            panel.x + panel.w / 2 + 8,
            panel.y + 20,
            panel.w / 2 - 16,
            15,
            value.as_str(),
            color,
        )?;
        let plot = Rect::new(panel.x + 38, panel.y + 34, panel.w - 51, panel.h - 53);
        canvas.chart(plot, max, &[(history, color)]);
        axes(canvas, panel, plot, max, color == GREEN)?;
        canvas.text(
            plot.x,
            panel.y + panel.h - 5,
            panel.w - 30,
            11,
            "60 seconds ago",
            MUTED,
        )?;
        canvas.text(
            panel.x + panel.w - 35,
            panel.y + panel.h - 5,
            34,
            11,
            "Now",
            MUTED,
        )?;
    }

    let top = 73 + chart_h;
    let width = (w - 44) / 3;
    let height = h - top - 36;
    if height < 116 {
        return Ok(());
    }
    let boxes =
        core::array::from_fn::<_, 3, _>(|i| Rect::new(12 + i * (width + 10), top, width, height));
    for (panel, (heading, icon)) in boxes.into_iter().zip([
        ("System", Hardware::Screen),
        ("Memory", Hardware::Memory),
        ("Processor", Hardware::Cpu),
    ]) {
        canvas.panel(panel, PANEL);
        canvas.bevel(
            Rect::new(panel.x + 1, panel.y + 1, panel.w - 2, 27),
            0x34404e,
            0x17212b,
        );
        canvas.hardware(panel.x + 9, panel.y + 4, icon);
        canvas.text(panel.x + 37, panel.y + 20, panel.w - 42, 15, heading, INK)?;
    }
    let uptime = show::<48>(|out| report::duration(out, model.uptime));
    let count = model.process_ready.then_some(model.processes.len() as u64);
    let threads = model
        .process_ready
        .then(|| {
            model
                .processes
                .iter()
                .try_fold(0u64, |sum, p| sum.checked_add(p.threads?))
        })
        .flatten();
    for (i, (key, value)) in [
        ("Uptime", uptime.as_str()),
        ("Online CPUs", number(model.summary.online).as_str()),
        ("Processes", number(count).as_str()),
        ("Threads", number(threads).as_str()),
    ]
    .into_iter()
    .enumerate()
    {
        key_value(canvas, boxes[0], i, key, value)?;
    }
    for (i, (key, value)) in [
        ("Total", model.summary.total),
        ("In use", model.summary.used()),
        ("Available", model.summary.free),
    ]
    .into_iter()
    .enumerate()
    {
        key_value(canvas, boxes[1], i, key, bytes(value).as_str())?;
    }
    if let Some((used, total)) = model.summary.used().zip(model.summary.total)
        && total != 0
        && height >= 126
    {
        let panel = boxes[1];
        let bar = Rect::new(panel.x + 10, panel.y + 110, panel.w - 20, 9);
        canvas.panel(bar, BACK);
        let length = (u128::from(used) * (bar.w - 2) as u128 / u128::from(total)) as usize;
        canvas.fill(Rect::new(bar.x + 1, bar.y + 1, length, bar.h - 2), CYAN);
    }
    let processor = boxes[2];
    canvas.text(
        processor.x + 10,
        processor.y + 50,
        processor.w - 20,
        13,
        model
            .summary
            .model
            .as_ref()
            .map_or("Unavailable", Text::as_str),
        INK,
    )?;
    key_value(
        canvas,
        processor,
        1,
        "Architecture",
        model
            .summary
            .architecture
            .as_ref()
            .map_or("Unavailable", Text::as_str),
    )?;
    key_value(
        canvas,
        processor,
        2,
        "Physical cores",
        number(model.summary.cores).as_str(),
    )?;
    key_value(
        canvas,
        processor,
        3,
        "Logical CPUs",
        number(model.summary.online).as_str(),
    )?;
    Ok(())
}

fn processes(canvas: &mut Canvas<'_>, window: &Window) -> Result<()> {
    let (w, h) = window.size;
    canvas.panel(Rect::new(12, TABLE, w - 24, h - TABLE - 80), PANEL);
    canvas.bevel(Rect::new(13, TABLE + 1, w - 26, ROW), 0x475461, 0x222b36);
    for ((left, right), &(name, sort)) in columns(w).zip(COLUMNS) {
        let label = show::<32>(|out| {
            out.write_str(name)?;
            if window.sort == sort {
                out.write_str(if window.descending { " ▼" } else { " ▲" })?;
            }
            Ok(())
        });
        canvas.text(
            left + 8,
            TABLE + 17,
            right - left - 9,
            13,
            label.as_str(),
            INK,
        )?;
        if left > 12 {
            canvas.fill(Rect::new(left, TABLE + 2, 1, ROW - 3), EDGE);
        }
    }
    let count = process_rows(h);
    for (i, &index) in window.order.iter().skip(window.top).take(count).enumerate() {
        let y = TABLE + ROW * (i + 1);
        let process = &window.model.processes[index];
        let color = if window.selection == Some(process.pid) {
            BLUE
        } else if i.is_multiple_of(2) {
            PANEL
        } else {
            0x17202b
        };
        if window.selection == Some(process.pid) {
            canvas.bevel(Rect::new(13, y, w - 26, ROW), 0x2878e7, 0x093b99);
        } else {
            canvas.fill(Rect::new(13, y, w - 26, ROW - 1), color);
            canvas.fill(Rect::new(13, y + ROW - 1, w - 26, 1), 0x28333e);
        }
        let name = process.name.as_str();
        match name {
            "compositor" | "desktop-shell" => canvas.hardware(20, y + 3, Hardware::Screen),
            "file-manager" => canvas.hardware(20, y + 3, Hardware::Folder),
            _ => {
                if let Some(icon) = window.icons.process(name) {
                    canvas.icon(20, y + 3, icon);
                }
            }
        }
        let pid = number(Some(process.pid));
        let cpu = percent(process.cpu);
        let memory = bytes(process.resident);
        for (column, ((left, right), value)) in columns(w)
            .zip([
                process.name.as_str(),
                pid.as_str(),
                process.owner.label(),
                cpu.as_str(),
                memory.as_str(),
            ])
            .enumerate()
        {
            let inset = if column == 0 { 36 } else { 8 };
            canvas.text(
                left + inset,
                y + 17,
                right - left - inset - 2,
                13,
                value,
                INK,
            )?;
        }
    }
    if window.order.len() > count {
        let length = count * ROW;
        let thumb = (length * count / window.order.len()).max(12).min(length);
        let start = (length - thumb) * window.top / (window.order.len() - count);
        canvas.fill(Rect::new(w - 25, TABLE + ROW, 11, length), FACE);
        canvas.fill(Rect::new(w - 24, TABLE + ROW + start, 9, thumb), EDGE);
    }
    if window.order.is_empty() && !window.model.process_error && !window.order_error {
        let status = if !window.model.process_ready {
            "Reading processes…"
        } else {
            "No processes match this view"
        };
        canvas.text(24, TABLE + ROW + 28, w - 50, 14, status, MUTED)?;
    }
    let y = h - 57;
    canvas.panel(
        Rect::new(14, y, 16, 16),
        if window.all { BLUE } else { PANEL },
    );
    if window.all {
        canvas.text(17, y + 13, 12, 12, "✓", INK)?;
    }
    canvas.text(37, y + 13, 200, 13, "Show processes from all users", INK)?;
    canvas.button(
        end_button(window.size),
        true,
        window.selected().is_some_and(|row| row.end_dialog()),
        false,
    )?;
    let notice = if window.model.process_error && window.model.process_ready {
        "Showing the previous process list."
    } else {
        window.notice.as_str()
    };
    canvas.text(15, h - 34, w - 30, 12, notice, MUTED)?;
    Ok(())
}

fn disks(canvas: &mut Canvas<'_>, window: &Window) -> Result<()> {
    let (w, h) = window.size;
    let side = disk_side(w);
    canvas.panel(Rect::new(12, 62, side - 12, h - 98), PANEL);
    canvas.bevel(Rect::new(13, 63, side - 14, 26), 0x384450, 0x19222c);
    canvas.text(23, 83, side - 28, 16, "Disks", INK)?;
    for (i, disk) in window
        .model
        .disks
        .iter()
        .skip(window.disk_top)
        .take(disk_rows(h))
        .enumerate()
    {
        let y = 92 + i * 32;
        if window.disk_top + i == window.disk {
            canvas.bevel(Rect::new(14, y, side - 16, 30), 0x2878e7, 0x093b99);
        }
        canvas.hardware(20, y + 4, Hardware::Disk);
        canvas.text(48, y + 13, side - 54, 13, disk.label.as_str(), INK)?;
        canvas.text(
            48,
            y + 27,
            side - 54,
            11,
            bytes(disk.capacity()).as_str(),
            MUTED,
        )?;
    }
    let left = side + 10;
    let width = w - left - 12;
    let Some(disk) = window.model.disks.get(window.disk) else {
        if window.model.disk_error {
            return Ok(());
        }
        let label = "No disks reported";
        return canvas.text(left + 12, 84, width - 24, 15, label, MUTED);
    };
    let chart_height = (h - 240).max(96);
    let panel = Rect::new(left, 62, width, chart_height);
    canvas.panel(panel, PANEL);
    canvas.bevel(Rect::new(left + 1, 63, width - 2, 26), 0x384450, 0x19222c);
    let title = show::<64>(|out| write!(out, "{} — Read / Write Activity", disk.label.as_str()));
    canvas.text(left + 11, 82, width - 145, 15, title.as_str(), INK)?;
    canvas.fill(Rect::new(w - 141, 74, 13, 7), GREEN);
    canvas.text(w - 124, 83, 45, 13, "Read", GREEN)?;
    canvas.fill(Rect::new(w - 93, 74, 13, 7), CYAN);
    canvas.text(w - 76, 83, 48, 13, "Write", CYAN)?;
    let plot = Rect::new(left + 38, 98, width - 51, chart_height - 62);
    let max = disk
        .read
        .samples
        .iter()
        .chain(&disk.write.samples)
        .flatten()
        .copied()
        .max()
        .unwrap_or(0)
        .max(1024)
        .checked_next_power_of_two()
        .unwrap_or(u64::MAX);
    canvas.chart(plot, max, &[(&disk.read, GREEN), (&disk.write, CYAN)]);
    axes(canvas, panel, plot, max, false)?;
    canvas.text(
        plot.x,
        panel.y + panel.h - 5,
        width - 60,
        11,
        "60 seconds ago",
        MUTED,
    )?;
    canvas.text(w - 44, panel.y + panel.h - 5, 34, 11, "Now", MUTED)?;
    let top = panel.y + panel.h + 8;
    let compact = width < 360;
    let columns = if compact { 2 } else { 3 };
    let tile = (width - (columns - 1) * 8) / columns;
    for (i, heading) in ["Read rate", "Write rate"].into_iter().enumerate() {
        let x = left + i * (tile + 8);
        let color = if i == 0 { GREEN } else { CYAN };
        canvas.panel(Rect::new(x, top, tile, 68), PANEL);
        canvas.fill(Rect::new(x + 9, top + 9, 11, 8), color);
        canvas.text(x + 25, top + 17, tile - 30, 13, heading, INK)?;
        let rate = show::<48>(|out| {
            report::bytes(out, disk.rates[i].ok_or(core::fmt::Error)?)?;
            out.write_str("/s")
        });
        canvas.text(x + 9, top + 38, tile - 15, 18, rate.as_str(), color)?;
        canvas.fill(Rect::new(x + 8, top + 43, tile - 16, 1), EDGE);
        let line = show::<90>(|out| {
            if compact {
                write!(out, "{} ops/s   ", number(disk.iops[i]).as_str())?;
            }
            write!(out, "Total {}", bytes(disk.totals()[i]).as_str(),)
        });
        canvas.text(x + 9, top + 57, tile - 15, 11, line.as_str(), MUTED)?;
    }
    let y = top + 86;
    let capacity =
        show::<96>(|out| write!(out, "Disk capacity  {}", bytes(disk.capacity()).as_str()));
    if compact {
        canvas.text(left + 8, y, width - 16, 12, capacity.as_str(), INK)?;
    } else {
        let x = left + 2 * (tile + 8);
        canvas.panel(Rect::new(x, top, tile, 68), PANEL);
        canvas.hardware(x + 8, top + 4, Hardware::Disk);
        canvas.text(x + 37, top + 19, tile - 44, 13, "Capacity", INK)?;
        canvas.text(
            x + 9,
            top + 40,
            tile - 18,
            18,
            bytes(disk.capacity()).as_str(),
            INK,
        )?;
        let rates = show::<64>(|out| {
            write!(
                out,
                "R {} / W {} ops/s",
                number(disk.iops[0]).as_str(),
                number(disk.iops[1]).as_str()
            )
        });
        canvas.text(x + 9, top + 57, tile - 18, 11, rates.as_str(), MUTED)?;
    }
    for (i, filesystem) in window
        .model
        .volumes
        .iter()
        .flatten()
        .filter(|fs| fs.matches(disk))
        .enumerate()
    {
        let line = show::<96>(|out| {
            write!(
                out,
                "{}    {} used    {} free",
                filesystem.mount,
                bytes(Some(filesystem.total - filesystem.free)).as_str(),
                bytes(Some(filesystem.free)).as_str()
            )
        });
        canvas.text(
            left + 8,
            y + 17 * (i + usize::from(compact)),
            width - 16,
            12,
            line.as_str(),
            MUTED,
        )?;
    }
    Ok(())
}

fn battery(canvas: &mut Canvas<'_>, window: &Window) -> Result<()> {
    let now = window.model.uptime;
    let battery = &window.model.battery;
    let sample = battery.current;
    let width = canvas.width - 40;
    let state = match sample.state {
        Some(BatteryState::Charging) => "Charging",
        Some(BatteryState::Discharging) => "Discharging",
        Some(BatteryState::Idle) => "Idle",
        None => "State unavailable",
    };
    let charge = show::<80>(|out| {
        if let Some(value) = sample.percent {
            write!(out, "{value}%    {state}")
        } else {
            write!(out, "Charge unavailable    {state}")
        }
    });
    canvas.text(20, 83, width, 22, charge.as_str(), INK)?;
    let power_source = match sample.ac {
        Some(true) => "AC connected",
        Some(false) => "AC disconnected",
        None => "AC status unavailable",
    };
    canvas.text(20, 108, width, 14, power_source, MUTED)?;
    let power = show::<64>(|out| {
        if let Some(value) = sample.milliwatts(now) {
            write!(
                out,
                "Battery power  {}.{:02} W",
                value / 1_000,
                value % 1_000 / 10
            )
        } else {
            out.write_str("Battery power unavailable")
        }
    });
    canvas.text(20, 132, width, 14, power.as_str(), INK)?;
    if matches!(
        sample.state,
        Some(BatteryState::Charging | BatteryState::Discharging)
    ) {
        let estimate = show::<80>(|out| {
            let label = if sample.state == Some(BatteryState::Charging) {
                "Estimated time to full"
            } else {
                "Estimated time to empty"
            };
            write!(out, "{label}  ")?;
            match sample
                .estimate_seconds(now)
                .and_then(|seconds| seconds.checked_mul(SECOND))
            {
                Some(ns) => report::duration(out, ns),
                None => out.write_str("unavailable"),
            }
        });
        canvas.text(20, 155, width, 14, estimate.as_str(), INK)?;
    }

    let area = Rect::new(62, 175, canvas.width - 82, canvas.height - 225);
    canvas.chart_grid(area);
    let mut previous = None;
    for (stamp, value) in battery.points() {
        let point = value.and_then(|value| {
            let age = now.checked_sub(stamp).filter(|&age| age <= HISTORY_NS)?;
            let x = area.x + ((HISTORY_NS - age) * (area.w - 1) as u64 / HISTORY_NS) as usize;
            let y = area.y + (area.h - 1) * (100 - value) as usize / 100;
            Some((x, y))
        });
        if let Some(point) = point {
            if let Some((old, _)) = previous
                .filter(|&(_, last)| stamp.checked_sub(last).is_some_and(|gap| gap <= FRESH_NS))
            {
                canvas.segment(old, point, GREEN);
            } else {
                canvas.segment(point, point, GREEN);
            }
        }
        previous = point.map(|point| (point, stamp));
    }
    canvas.text(20, area.y + 11, 38, 11, "100%", MUTED)?;
    canvas.text(20, area.y + area.h, 38, 11, "0%", MUTED)?;
    canvas.text(area.x, area.y + area.h + 15, 100, 11, "60 s ago", MUTED)?;
    canvas.text(
        canvas.width - 44,
        area.y + area.h + 15,
        25,
        11,
        "Now",
        MUTED,
    )
}

pub(super) fn draw(window: &Window, pixels: &mut [u32], font: &mut Font) -> Result<()> {
    let (width, height) = window.size;
    pixels.fill(BACK);
    let mut canvas = Canvas {
        width,
        height,
        pixels,
        font,
    };
    let count = window.tab_count();
    crate::tabs::draw(
        canvas.pixels,
        window.size,
        (12, 27, count * 100),
        canvas.font,
        count,
        window.tab as usize,
        |i| TABS[i],
    )?;
    if width >= 405 && height >= 300 {
        match window.tab {
            Tab::Overview => overview(&mut canvas, window)?,
            Tab::Processes => processes(&mut canvas, window)?,
            Tab::Disk => disks(&mut canvas, window)?,
            Tab::Battery => battery(&mut canvas, window)?,
        }
        canvas.panel(Rect::new(0, height - 27, width, 27), FACE);
        let process_count = show::<40>(|out| {
            write!(
                out,
                "Processes  {}",
                number(
                    window
                        .model
                        .process_ready
                        .then_some(window.model.processes.len() as u64)
                )
                .as_str()
            )
        });
        let cpu =
            show::<40>(|out| write!(out, "CPU  {}", percent(latest(&window.model.cpu)).as_str()));
        let memory = show::<80>(|out| {
            write!(
                out,
                "Memory  {} / {}",
                bytes(window.model.summary.used()).as_str(),
                bytes(window.model.summary.total).as_str()
            )
        });
        let uptime = show::<50>(|out| {
            out.write_str("Uptime  ")?;
            report::duration(out, window.model.uptime)
        });
        let disk_count = show::<40>(|out| write!(out, "Disks  {}", window.model.disks.len()));
        let status = [
            (disk_count.as_str(), 12),
            (process_count.as_str(), 18),
            (cpu.as_str(), 15),
            (memory.as_str(), 32),
            (uptime.as_str(), 23),
        ];
        let mut left = 1;
        let remaining = width - 2;
        let first = usize::from(window.tab != Tab::Disk || width < 540);
        let weights = if first == 0 { 100 } else { 88 };
        for (label, weight) in status.into_iter().skip(first) {
            let span = remaining * weight / weights;
            if left > 1 {
                canvas.fill(Rect::new(left, height - 22, 1, 16), 0x657b91);
            }
            canvas.text(left + 9, height - 9, span - 14, 11, label, INK)?;
            left += span;
        }
    } else {
        canvas.text(
            12,
            77,
            width.saturating_sub(24),
            13,
            "Enlarge the window to view metrics",
            MUTED,
        )?;
    }
    window
        .menu
        .paint(window.menus(), canvas.pixels, width, height, canvas.font)
}
