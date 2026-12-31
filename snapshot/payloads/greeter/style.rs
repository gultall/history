//! The greeter lays out live controls in the coordinate space of the
//! reference dialog. The scenery and icon crops are immutable artwork.

use super::{Authorization, Form, Notice, Rect};
use crate::desktop::Result;
use gultall_text::{Font, Surface};

const WHITE: u32 = 0xf4f7ff;
const MUTED: u32 = 0xb5c7dc;
const FOCUS: u32 = 0x3acbff;
const ERROR: u32 = 0xff7965;
const FOREST: &[u8; 640 * 360 * 3] = include_bytes!("art/forest.rgb");
const TITLE_ICON: &[u8; 47 * 50 * 4] = include_bytes!("art/monitor.rgba");
const GREETING: &[u8; 155 * 143 * 4] = include_bytes!("art/greeting.rgba");
const POWER: &[u8; 42 * 44 * 4] = include_bytes!("art/power.rgba");
const RESTART: &[u8; 42 * 41 * 4] = include_bytes!("art/restart.rgba");
const WARNING: &[u8; 43 * 39 * 4] = include_bytes!("art/warning.rgba");

pub(super) struct Layout {
    panel: Rect,
    scale: usize,
}

impl Layout {
    pub(super) fn new(width: usize, height: usize) -> Result<Self> {
        if width < 640 || height < 460 {
            return Err(-95);
        }
        let scale = (width * 1000 / 1672)
            .max(690)
            .min((width - 32) * 1000 / 938)
            .min((height - 28) * 1000 / 648);
        let w = 938 * scale / 1000;
        let h = 648 * scale / 1000;
        Ok(Self {
            panel: Rect {
                x: (width - w) / 2,
                y: (height - h) / 2,
                w,
                h,
            },
            scale,
        })
    }

    fn px(&self, logical: usize) -> usize {
        logical * self.scale / 1000
    }

    fn point(&self, x: usize, y: usize) -> (usize, usize) {
        (self.panel.x + self.px(x), self.panel.y + self.px(y))
    }

    fn rect(&self, x: usize, y: usize, w: usize, h: usize) -> Rect {
        let (x, y) = self.point(x, y);
        Rect {
            x,
            y,
            w: self.px(w),
            h: self.px(h),
        }
    }

    pub(super) fn controls(&self) -> [Rect; 5] {
        [
            self.rect(293, 284, 550, 61),
            self.rect(293, 366, 550, 63),
            self.rect(675, 540, 225, 71),
            self.rect(42, 543, 220, 67),
            self.rect(280, 543, 203, 67),
        ]
    }
}

fn join_text<'a>(parts: &[&str], output: &'a mut [u8]) -> Result<&'a str> {
    let mut used = 0;
    for part in parts {
        let end = used + part.len();
        output
            .get_mut(used..end)
            .ok_or(-75)?
            .copy_from_slice(part.as_bytes());
        used = end;
    }
    core::str::from_utf8(&output[..used]).map_err(|_| -74)
}

fn escape_path<'a>(path: &[u8], output: &'a mut [u8]) -> Result<&'a str> {
    let digits = b"0123456789abcdef";
    let mut used = 0;
    for &byte in path {
        if (b'!'..=b'~').contains(&byte) && byte != b'\\' {
            output[used] = byte;
            used += 1;
        } else {
            output[used..used + 4].copy_from_slice(&[
                b'\\',
                b'x',
                digits[(byte >> 4) as usize],
                digits[(byte & 15) as usize],
            ]);
            used += 4;
        }
    }
    core::str::from_utf8(&output[..used]).map_err(|_| -74)
}

fn inset(r: Rect, n: usize) -> Rect {
    Rect {
        x: r.x + n,
        y: r.y + n,
        w: r.w - n * 2,
        h: r.h - n * 2,
    }
}

fn blend(back: u32, front: u32, alpha: u32) -> u32 {
    let mix = |shift: u32| {
        let base = (back >> shift) & 255;
        let ink = (front >> shift) & 255;
        ((base * (255 - alpha) + ink * alpha + 127) / 255) << shift
    };
    mix(16) | mix(8) | mix(0)
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    stride: usize,
    size: (usize, usize),
}

impl Canvas<'_> {
    fn gradient(&mut self, r: Rect, radius: usize, top: u32, bottom: u32) {
        let radius = radius.min(r.w / 2).min(r.h / 2);
        for row in 0..r.h {
            let edge = row.min(r.h - 1 - row);
            let mut cut = 0;
            if edge < radius {
                let dy = radius - 1 - edge;
                while (radius - cut) * (radius - cut) + dy * dy > radius * radius {
                    cut += 1;
                }
            }
            let start = (r.y + row) * self.stride + r.x;
            self.pixels[start + cut..start + r.w - cut].fill(blend(
                top,
                bottom,
                (row * 255 / r.h) as u32,
            ));
        }
    }

    fn fill(&mut self, r: Rect, radius: usize, color: u32) {
        self.gradient(r, radius, color, color);
    }

    fn wallpaper(&mut self, r: Rect, layout: &Layout) {
        let (width, height) = self.size;
        let shadow = layout.px(21).max(1);
        let panel = layout.panel;
        for y in r.y..r.y + r.h {
            let source_row = y * 360 / height * 640 * 3;
            let dy = panel
                .y
                .saturating_sub(y)
                .max(y.saturating_sub(panel.y + panel.h + 3));
            for x in r.x..r.x + r.w {
                let i = source_row + x * 640 / width * 3;
                let dx = panel
                    .x
                    .saturating_sub(x)
                    .max(x.saturating_sub(panel.x + panel.w));
                let shade = shadow.saturating_sub(dx.max(dy));
                let rgb = u32::from_be_bytes([0, FOREST[i], FOREST[i + 1], FOREST[i + 2]]);
                let alpha = (shade * shade * 160 / (shadow * shadow)) as u32;
                self.pixels[y * self.stride + x] = blend(rgb, 0x000c15, alpha);
            }
        }
    }

    fn icon(&mut self, rect: Rect, width: usize, art: &[u8]) {
        let height = art.len() / (width * 4);
        for y in 0..rect.h {
            let row = y * height / rect.h * width;
            for x in 0..rect.w {
                let at = (row + x * width / rect.w) * 4;
                let [r, g, b, alpha] = art[at..at + 4].try_into().unwrap();
                let pixel = &mut self.pixels[(rect.y + y) * self.stride + rect.x + x];
                *pixel = blend(*pixel, u32::from_be_bytes([0, r, g, b]), u32::from(alpha));
            }
        }
    }

    fn text(
        &mut self,
        font: &mut Font,
        clip: Rect,
        anchor: (usize, usize),
        size: usize,
        label: &str,
        color: u32,
    ) -> Result<usize> {
        let start = clip.y * self.stride + clip.x;
        let mut target = Surface::new(&mut self.pixels[start..], clip.w, clip.h, self.stride)
            .map_err(i64::from)?;
        let x = anchor.0 as i64 - clip.x as i64;
        let y = anchor.1 as i64 - clip.y as i64;
        let (advance, _) = target
            .draw_line(font, size as u32, (x, y), label, color)
            .map_err(i64::from)?;
        Ok((advance / 64).max(0) as usize)
    }

    fn dialog(&mut self, form: &Form<'_>, font: &mut Font) -> Result<()> {
        let l = &form.layout;
        let panel = l.panel;
        let bevel = l.px(4).max(2);
        self.gradient(panel, l.px(17), 0xa7bcdf, 0x657990);
        self.gradient(inset(panel, bevel), l.px(13), 0x152738, 0x112331);
        self.gradient(l.rect(5, 5, 928, 59), l.px(13), 0x0b3d9f, 0x073183);
        // Square off the lower corners of the title bar at its blue rule.
        self.gradient(l.rect(5, 42, 928, 21), 0, 0x0b3690, 0x073183);
        self.fill(l.rect(5, 62, 928, 2), 0, 0x1f5ebc);
        self.icon(l.rect(30, 7, 47, 50), 47, TITLE_ICON);
        if form.authorization.is_none() {
            self.icon(l.rect(101, 88, 155, 143), 155, GREETING);
            self.fill(l.rect(281, 97, 2, 127), 0, 0x7a8fa9);
            self.fill(l.rect(42, 256, 856, 2), 0, 0x95a8bc);
        }
        self.fill(l.rect(42, 510, 856, 2), 0, 0x95a8bc);

        let [name, password, submit, shutdown, restart] = l.controls();
        let edge = l.px(3).max(1);
        for (index, rect) in [name, password, submit, shutdown, restart]
            .into_iter()
            .enumerate()
        {
            if (form.locked && !matches!(index, 1 | 2)) || (form.changing_password && index > 2) {
                continue;
            }
            let field = index < 2;
            let radius = l.px(if field { 7 } else { 10 });
            let selected = index == usize::from(form.focus);
            if !field {
                self.fill(
                    Rect {
                        y: rect.y + l.px(3),
                        ..rect
                    },
                    radius,
                    0x09131c,
                );
            }
            let (top, bottom) = if selected {
                (FOCUS, FOCUS)
            } else if field {
                (0x75889e, 0x75889e)
            } else {
                (0x899bb4, 0x495b70)
            };
            self.gradient(rect, radius, top, bottom);
            let (top, bottom) = match index {
                0 | 1 => (0x0c1824, 0x101f2c),
                2 => (0x0c4cbd, 0x062d82),
                _ => (0x293e54, 0x1b2d3e),
            };
            self.gradient(inset(rect, edge), radius.saturating_sub(edge), top, bottom);
        }

        let labels = [
            (99, 44, 31, "Login", WHITE, true),
            (312, 149, 42, "Welcome to your computer", WHITE, true),
            (
                312,
                196,
                27,
                "Enter your username and password to continue.",
                MUTED,
                false,
            ),
            (110, 324, 28, "Username:", WHITE, false),
            (110, 406, 28, "Password:", WHITE, false),
            (116, 586, 27, "Shut down", WHITE, false),
            (362, 586, 27, "Restart", WHITE, false),
            (741, 586, 31, "Sign in", WHITE, true),
        ];
        let locked_labels = [
            (99, 44, 31, "Session locked", WHITE, true),
            (312, 149, 42, "Session locked", WHITE, true),
            (
                312,
                196,
                27,
                "Enter the session owner's password.",
                MUTED,
                false,
            ),
            labels[4],
            (741, 586, 31, "Unlock", WHITE, true),
        ];
        let authorization_title = if form.authorization.as_ref().is_some_and(|info| info.action) {
            "Authorize administration"
        } else {
            "Authorize program"
        };
        let authorization_labels = [
            (99, 44, 31, authorization_title, WHITE, true),
            (54, 584, 24, "Esc cancels", MUTED, false),
            (719, 586, 31, "Authorize", WHITE, true),
        ];
        let replacement_labels = [
            (99, 44, 31, "Change Password", WHITE, true),
            (312, 149, 38, "Choose a new password", WHITE, true),
            (
                312,
                196,
                26,
                "Your temporary password must be replaced.",
                MUTED,
                false,
            ),
            (55, 324, 25, "New password:", WHITE, false),
            (55, 406, 25, "Confirm password:", WHITE, false),
            (54, 584, 24, "Esc cancels", MUTED, false),
            (708, 586, 28, "Change", WHITE, true),
        ];
        let labels = if form.authorization.is_some() {
            authorization_labels.as_slice()
        } else if form.changing_password {
            replacement_labels.as_slice()
        } else if form.locked {
            locked_labels.as_slice()
        } else {
            labels.as_slice()
        };
        for &(x, y, px, label, color, strong) in labels {
            let (x, y) = l.point(x, y);
            self.text(font, panel, (x, y), l.px(px), label, color)?;
            if strong {
                self.text(font, panel, (x + 1, y), l.px(px), label, color)?;
            }
        }
        if let Some(info) = &form.authorization {
            self.authorization(font, l, info, form.path_page)?;
        }
        let (login, count) = form.credentials.visible();
        if !form.locked && !form.changing_password {
            self.icon(l.rect(63, 554, 42, 44), 42, POWER);
            self.icon(l.rect(304, 556, 42, 41), 42, RESTART);
            let login = core::str::from_utf8(login).map_err(|_| -74)?;
            let clip = inset(name, edge);
            let anchor = l.point(317, 324);
            let advance = self.text(font, clip, anchor, l.px(29), login, WHITE)?;
            if form.focus == 0 {
                self.caret(clip, anchor.0 + advance, anchor.1, l);
            }
        }
        let mut masked = |field: Rect, y, count: usize, focused| {
            let dot = l.px(14).max(1);
            let step = l.px(21).max(dot + 1);
            let (x, y) = l.point(317, y);
            let visible = count.min((field.w - l.px(54)) / step);
            for index in 0..visible {
                self.fill(
                    Rect {
                        x: x + index * step,
                        y,
                        w: dot,
                        h: dot,
                    },
                    dot / 2,
                    WHITE,
                );
            }
            if focused {
                self.caret(inset(field, edge), x + visible * step, y + l.px(17), l);
            }
        };
        if form.changing_password {
            masked(name, 307, form.new_password.visible().1, form.focus == 0);
            masked(
                password,
                389,
                form.repeated_password.visible().1,
                form.focus == 1,
            );
        } else {
            masked(password, 389, count, form.focus == 1);
        }

        let (label, warning) = match form.notice {
            Notice::None => return Ok(()),
            Notice::SigningIn if form.authorization.is_some() => ("Verifying...", false),
            Notice::SigningIn if form.locked => ("Unlocking...", false),
            Notice::Rejected if form.locked => ("Incorrect password.", true),
            Notice::SigningIn => ("Signing in...", false),
            Notice::Rejected => ("Invalid username or password.", true),
            Notice::PowerPending => ("Preparing power transition...", false),
            Notice::PowerFailed => ("Power request failed.", true),
            Notice::ReplacementMismatch => ("Enter two matching passwords.", true),
            Notice::ReplacementReused => ("Choose a different password.", true),
        };
        if warning {
            self.icon(l.rect(290, 445, 43, 39), 43, WARNING);
        }
        self.text(
            font,
            panel,
            l.point(if warning { 348 } else { 317 }, 477),
            l.px(27),
            label,
            if warning { ERROR } else { MUTED },
        )?;
        Ok(())
    }

    fn authorization(
        &mut self,
        font: &mut Font,
        l: &Layout,
        info: &Authorization<'_>,
        start: usize,
    ) -> Result<()> {
        let end = info.path.len().min(start + super::PATH_PAGE);
        let path = &info.path[start..end];
        let px = l.px(29);
        let area = l.rect(54, 80, 830, 248);
        if info.action {
            let mut line = [0; 164];
            let action = core::str::from_utf8(info.path).map_err(|_| -74)?;
            self.text(font, area, l.point(54, 135), px, action, WHITE)?;
            let account = join_text(&["Enter the password for ", info.caller, "."], &mut line)?;
            self.text(font, area, l.point(54, 178), px, account, WHITE)?;
            return Ok(());
        }
        let width = area.w as i64 * 64; // Font advances use 26.6 pixels.
        let mut escaped = [0; 4 * super::PATH_PAGE];
        let mut sentence = [0; 4 * super::PATH_PAGE + 100];
        let path_text = escape_path(path, &mut escaped)?;
        let question = join_text(
            &[
                "Authorize ",
                info.caller,
                " to run ",
                path_text,
                " as ",
                info.target,
                "?",
            ],
            &mut sentence,
        )?;
        let paginated = info.path.len() > super::PATH_PAGE;
        if !paginated && font.measure(px as u32, question).map_err(i64::from)? <= width {
            self.text(font, area, l.point(54, 135), px, question, WHITE)?;
        } else {
            let opening = join_text(&["Authorize ", info.caller, " to run"], &mut sentence)?;
            self.text(font, area, l.point(54, 118), px, opening, WHITE)?;
            let mut remaining = path;
            let mut baseline = 155;
            while !remaining.is_empty() {
                // Measure whole escaped bytes so a line break cannot split an escape.
                let mut count = remaining.len();
                while count > 1 {
                    let text = escape_path(&remaining[..count], &mut escaped)?;
                    if font.measure(px as u32, text).map_err(i64::from)? <= width {
                        break;
                    }
                    count -= 1;
                }
                let text = escape_path(&remaining[..count], &mut escaped)?;
                self.text(font, area, l.point(54, baseline), px, text, WHITE)?;
                baseline += 35;
                remaining = &remaining[count..];
            }
            let ending = join_text(&["as ", info.target, "?"], &mut sentence)?;
            self.text(font, area, l.point(54, baseline), px, ending, WHITE)?;
        }
        let label = join_text(&["Password for ", info.caller], &mut sentence)?;
        self.text(font, l.panel, l.point(293, 350), l.px(25), label, WHITE)?;
        if paginated {
            self.text(
                font,
                l.panel,
                l.point(54, 548),
                l.px(23),
                "Page Up / Page Down shows the path",
                MUTED,
            )?;
        }
        Ok(())
    }

    fn caret(&mut self, field: Rect, x: usize, baseline: usize, layout: &Layout) {
        let x = x.min(field.x + field.w - 2);
        self.fill(
            Rect {
                x,
                y: baseline - layout.px(28),
                w: layout.px(2).max(1),
                h: layout.px(35),
            },
            0,
            WHITE,
        );
    }
}

pub(super) fn paint(
    pixels: &mut [u32],
    stride: usize,
    size: (usize, usize),
    font: &mut Font,
    form: &Form<'_>,
    previous: Option<(usize, usize)>,
) -> Result<()> {
    let bounds = Rect {
        x: 0,
        y: 0,
        w: size.0,
        h: size.1,
    };
    let mut canvas = Canvas {
        pixels,
        stride,
        size,
    };
    let cursor = |(x, y)| Rect {
        x,
        y,
        w: (size.0 - x).min(7),
        h: (size.1 - y).min(12),
    };
    canvas.wallpaper(previous.map_or(bounds, cursor), &form.layout);
    canvas.dialog(form, font)?;
    let r = cursor(form.pointer);
    for dy in 0..r.h {
        for dx in 0..(dy / 2 + 1).min(r.w) {
            canvas.pixels[(r.y + dy) * stride + r.x + dx] = if dx == 0 || dx == dy / 2 {
                0x080e19
            } else {
                WHITE
            };
        }
    }
    Ok(())
}
