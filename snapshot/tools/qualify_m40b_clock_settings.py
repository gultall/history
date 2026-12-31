#!/usr/bin/env python3
"""Exercise personal clock preferences and owner-only persistent RTC changes."""
import argparse
import json
from pathlib import Path
import re

from m36_launcher import launcher
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32a_power import expect_reset
from qualify_m33 import GREETER, sign_in
from qualify_m34c import origins
from qualify_m34d import boot
from qualify_m36a import ALICE, OWNER, close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import launch_terminal, read_file, wait_dialog, wait_file
from qualify_m40b_status import choose

TARGET = 1835465640  # 2028-02-29 19:34:00Z, 12:34:00 MST.
FACE = bytes.fromhex('1b2431')
INSET = bytes.fromhex('141e2c')


def settings_origin(image):
    fitted = ((min(x, image[0] - 528 - 5), min(y, image[1] - 44 - 366 - 5))
              for x, y in origins())
    return next(((x, y) for x, y in fitted
                 if pixel(image, x + 9, y + 38) == FACE
                 and pixel(image, x + 106, y + 55) == INSET
                 and pixel(image, x + 270, y + 70) == INSET), None)


def flyout_visible(image, width, top):
    # Close button and settings link lie outside the moving clock hands.
    return (pixel(image, width - 26, top - 238) == bytes.fromhex('a82e3b')
            and region(image, width - 315, top - 29, 230, 23).count(bytes.fromhex('edf1f5')) > 4)


def open_settings(screen):
    screen.click(screen.width - 50, screen.top + 20)
    open_frame = screen.see('clock-flyout', lambda im: flyout_visible(im, screen.width, screen.top))
    screen.key('right')
    screen.see('next-calendar-month', lambda im: region(im, screen.width - 355, screen.top - 202, 130, 16)
               != region(open_frame, screen.width - 355, screen.top - 202, 130, 16))
    screen.click(screen.width - 190, screen.top - 17)
    frame = screen.see('date-time-settings', lambda im: settings_origin(im) is not None)
    return settings_origin(frame)


def click(screen, origin, dx, dy):
    screen.click(origin[0] + dx, origin[1] + dy)


def date_fields(screen, origin, values):
    for index, value in enumerate(values):
        click(screen, origin, 41 + index % 3 * 76 + index // 3 * 248, 264)
        type_text(screen.guest, str(value))


def fold_visible(image, origin):
    x, y = origin
    # Both offset buttons interrupt the inset at the same height, with
    # inset between them and below. The password prompt has a field below.
    return (pixel(image, x + 32, y + 77) == INSET
            and pixel(image, x + 48, y + 142) != INSET
            and pixel(image, x + 268, y + 142) != INSET
            and pixel(image, x + 248, y + 142) == INSET
            and pixel(image, x + 248, y + 175) == INSET)


def dismiss_error(screen, origin, lines, label, method):
    dialog = wait_dialog(screen, origin, (528, 366), (448, 90 + lines * 22), label)
    screen.see(label + '-icon', lambda im: (lambda c: c[0] > 200 and c[1] < 120 and c[2] < 120)(
        pixel(im, dialog[0] + 36, dialog[1] + 20)))
    if method == 'pointer':
        click(screen, dialog, 224, 66 + lines * 22)
    else:
        screen.key('ret')
    return screen.see(label + '-dismissed', lambda im: settings_origin(im) == origin)


def authorize(screen, origin, password, *, expect_error=None):
    # Distinguish the password prompt from the DST fold chooser: the password
    # input at (71, 153, 386, 30) starts focused in BLUE while the fold chooser
    # leaves (75, 175) as INSET.
    screen.see('authorization', lambda im: pixel(im, origin[0] + 32, origin[1] + 77) == INSET
               and pixel(im, origin[0] + 49, origin[1] + 52) == FACE
               and pixel(im, origin[0] + 75, origin[1] + 175) == bytes.fromhex('22549b'))
    click(screen, origin, 115, 166)
    type_text(screen.guest, password + '\n')
    if expect_error is not None:
        dismiss_error(screen, origin, 3, 'clock-error-dialog', expect_error)
    screen.see('authorization-complete', lambda im: settings_origin(im) == origin)


def run(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'clock-settings', accel) as guest:
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'alice-welcome')
        origin = open_settings(screen)
        click(screen, origin, 155, 21)
        before = screen.see('clock-preferences-default', lambda im:
                            pixel(im, origin[0] + 15, origin[1] + 260) == INSET)
        preview_date = (origin[0] + 403, origin[1] + 258, 106, 19)
        preview_time = (origin[0] + 403, origin[1] + 277, 106, 19)
        bar_date = (screen.width - 106, screen.top + 7, 102, 15)
        bar_time = (screen.width - 106, screen.top + 22, 102, 15)
        status_row = (origin[0] + 20, origin[1] + 304, 450, 15)

        # R-M40b-01: narrow below the form width so the resize message is shown,
        # click where Show date and Apply were, restore width, and confirm the
        # preference, status row, and taskbar date remain intact.
        screen.drag(origin[0] + 528 + 2, origin[1] + 180, origin[0] + 528 + 2 - 80, origin[1] + 180)
        screen.see('clock-preferences-undersize', lambda im:
                   pixel(im, origin[0] + 15, origin[1] + 260) == FACE)
        click(screen, origin, 94, 65)   # Former Show date location
        click(screen, origin, 474, 337)  # Former Apply location
        screen.drag(origin[0] + 448 + 2, origin[1] + 180, origin[0] + 528 + 2, origin[1] + 180)
        restored = screen.see('clock-preferences-restored', lambda im:
                              pixel(im, origin[0] + 15, origin[1] + 260) == INSET)
        assert region(restored, *bar_date) == region(before, *bar_date)
        assert region(restored, *preview_date) == region(before, *preview_date)
        assert region(restored, *status_row) == region(before, *status_row)

        click(screen, origin, 94, 91)   # Hide day of the week
        screen.see('clock-preview-without-weekday', lambda im:
                   region(im, *preview_date) != region(before, *preview_date)
                   and region(im, *preview_time) == region(before, *preview_time))
        click(screen, origin, 474, 337)
        screen.see('taskbar-without-weekday', lambda im:
                   region(im, *bar_date) != region(before, *bar_date)
                   and region(im, *bar_time) == region(before, *bar_time))
        click(screen, origin, 60, 21)
        click(screen, origin, 155, 21)  # Clear the first Apply status
        click(screen, origin, 94, 143)  # Seconds
        click(screen, origin, 94, 208)  # 24-hour
        click(screen, origin, 94, 70)   # Hide date
        before = screen.see('clock-preferences', lambda im: pixel(im, origin[0] + 15, origin[1] + 260) == INSET)
        click(screen, origin, 474, 337)
        screen.see('clock-preference-save-result', lambda im:
                   region(im, origin[0] + 20, origin[1] + 304, 450, 15)
                   != region(before, origin[0] + 20, origin[1] + 304, 450, 15))
        screen.chord('alt', 'f4')
        launch_terminal(screen)
        command(guest, 'write ~/clock-prefs-ready ready')
        snapshot = wait_file(guest, disk, output, '/home/alice/clock-prefs-ready', b'ready')
        options = json.loads(read_file(snapshot, '/home/alice/etc/clock.jsonc'))['taskbarClock']
        assert options == dict(showDate=False, showWeekday=False, showTime=True,
                               showSeconds=True, use24Hour=True)

        origin = open_settings(screen)
        date_fields(screen, origin, (2028, 2, 29, 12, 34, 0))
        click(screen, origin, 474, 337)
        authorize(screen, origin, ALICE[1], expect_error='pointer')
        assert 'WALL_CLOCK UTC set' not in guest.text()
        screen.chord('alt', 'f4')
        choose(screen, 1)
        guest.wait(GREETER, count=2)
        sign_in(guest, *OWNER, 1000, 2)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome')
        origin = open_settings(screen)

        date_fields(screen, origin, (2026, 3, 8, 2, 30, 0))
        click(screen, origin, 474, 337)
        normal = dismiss_error(screen, origin, 2, 'dst-gap', 'pointer')
        assert not fold_visible(normal, origin)
        assert 'WALL_CLOCK UTC set' not in guest.text()
        date_fields(screen, origin, (2026, 11, 1, 1, 30, 0))
        click(screen, origin, 474, 337)
        fold = screen.see('dst-fold', lambda im: fold_visible(im, origin))
        assert region(fold, origin[0] + 39, origin[1] + 200, 450, 24) == INSET * (450 * 24)
        screen.key('esc')

        date_fields(screen, origin, (2028, 2, 29, 12, 34, 0))
        click(screen, origin, 474, 337)
        authorize(screen, origin, 'wrong password', expect_error='keyboard')
        assert 'WALL_CLOCK UTC set' not in guest.text()
        click(screen, origin, 474, 337)
        authorize(screen, origin, OWNER[1])
        guest.wait(f'WALL_CLOCK UTC set seconds={TARGET} source=CMOS')
        screen.chord('alt', 'f4')
        launch_terminal(screen)
        command(guest, 'now > ~/clock-now && write ~/clock-ready ready')
        who = OWNER[0]
        data = wait_file(guest, disk, output, f'/home/{who}/clock-ready', b'ready')
        now = read_file(data, f'/home/{who}/clock-now')
        assert now.startswith(b'2028-02-29 12:34:') and b'MST' in now, now
        assert read_file(data, f'/home/{who}/etc/clock.jsonc', missing_ok=True) is None
        (output / 'now.txt').write_bytes(now)

        choose(screen, 3)
        expect_reset(guest, GREETER, 3)
        samples = [int(value) for value in re.findall(r'WALL_CLOCK UTC seconds=(\d+) source=CMOS', guest.text())]
        assert len(samples) == 2 and TARGET <= samples[-1] < TARGET + 120, samples
        (output / 'rtc-reboot.txt').write_text(f'written: {TARGET}\nnext boot: {samples[-1]}\n')
    print(f'{accel}: flyout, per-user format, owner/password checks, DST, live now and reset persistence passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('system', 'enrolled', 'output'):
        parser.add_argument(arg, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    run(args.system, args.enrolled, args.output, args.accel)


if __name__ == '__main__':
    main()
