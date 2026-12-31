# M40b clock artwork and weekday setting

Runtime commit `deb3ecef18a19866c173bc47fafee8d5b49d827c`.

## Clock qualification

`just fmt`, `just lint`, `just build-system`, and `just test-window-policy`
passed. The installed KVM clock qualification verified that the weekday
toggle changes the upper row in both the preview and the taskbar, while
the lower time row is preserved. It also checked persisted settings,
account isolation, RTC authorization, daylight-saving gaps and folds, and
RTC readback after reboot. Physical ThinkPad RTC validation remains open.

The separate installed KVM status regression verified the Milestone 40b
splash, release `0.40.2` in `fetch` and `/sys/summary`, clock, shell input,
Lock and unlock with Editor state preserved, security-dialog cancellation,
logout across accounts, restart, and shutdown.

[Calendar flyout](clock-flyout.png) · [Date & Time](date-time-settings.png) ·
[Taskbar Clock](clock-preferences-default.png) · [Weekday hidden](taskbar-without-weekday.png)

## Boot-time comparison

Five interleaved installed KVM boots per image reached graphical sign-in on
the first attempt. Both images used byte-identical enrolled data. Accepted
M40a reached sign-in in a median of **9,336.23 ms**, compared with
**9,003.61 ms** for this M40b build, a decrease of **332.62 ms (3.56%)**.
[Timing summary](boot-summary.json) · [Individual boot records](boot-runs.tar.gz)

## Artwork

The built-in image generator produced a transparent clock face. The shipped
raster was downsampled to 112 × 112 pixels. The same raster appears in the
flyout and Date & Time. The live hands are composited separately.
[Shipped RGBA asset](../../../../payloads/compositor/art/clock-face.rgba)

Generation prompt:

> Photorealistic product asset for Ponderosa desktop UI: a single precision-made round analog wall-clock face with NO HANDS and no center pin, exactly front-facing orthographic, perfectly circular, centered at the exact image center. Refined polished brushed silver bezel with realistic metallic machining and restrained studio reflections, crisp pale cool silver-white satin dial, dark slate minute tick marks at all 60 correct positions with heavier marks for the 12 hours (aligned exactly at cardinal directions). No numbers, labels, text, hands, pin, glass glare or detached shadows. Neutral softly lit dial with ample contrast for black live hands composited later. Isolated transparent exterior, full clock circle with small padding, square product image. Aim for the metallic clock in the provided Ponderosa design direction, and a premium photographic finish.
