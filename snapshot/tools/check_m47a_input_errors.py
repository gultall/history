#!/usr/bin/env python3
"""Exercise owned input preference errors and activation after repair."""
import argparse
import json
from pathlib import Path
import time

from check_m47a_errors import TERMINAL
from m36_launcher import launcher
from qualify_m16 import mouse, pixel, rel
from qualify_m18a import TIP
from qualify_m19a import region
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import dialog_active, launch_terminal, read_file
from qualify_m39b import active_application
from qualify_m43a import config, decoded
from qualify_m43b import hold

APPLET = (562, 326)
HOME = '/home/user'
FACE = bytes.fromhex('202936')


def alert_at(image):
    width, height = image[:2]
    for y in range(25, height - 90):
        for x in range(1, width - 448):
            if dialog_active(image, (x, y), (448, 112)):
                r, g, b = pixel(image, x + 27, y + 32)
                if r > 160 and g < 110 and b < 130:
                    return x, y
    return None


def dismiss(screen, label):
    image = screen.see(label, lambda im: alert_at(im) is not None)
    child = alert_at(image)
    screen.key('esc')
    x, y = active_application(screen, APPLET, label + '-dismissed')
    assert abs(child[0] + 224 - (x + APPLET[0] // 2)) <= 4, (child, (x, y))
    return x, y


def status(image, x, y):
    return region(image, x + 16, y + 247, APPLET[0] - 32, 21)


def no_status(screen, x, y, label):
    screen.move(x + 10, y + 220)
    return screen.see(label, lambda im: dialog_active(im, (x, y), APPLET)
                      and status(im, x, y) == FACE * ((APPLET[0] - 32) * 21))


def prefs(guest, disk, out, expected):
    def matches(raw):
        try:
            return decoded(raw) == expected
        except ValueError:
            return False

    return config(guest, disk, out, 'user', 'input', matches)


def exercise(guest, screen, disk, out, reverse):
    name, sibling = ('mouse', 'keyboard') if reverse else ('keyboard', 'mouse')
    bad_field, invalid = ('repeat_delay_ms', 25) if reverse else ('speed_percent', 900)
    field = 'speed_percent' if reverse else 'repeat_delay_ms'
    value = 105 if reverse else 550

    def save_and_wait(expected):
        raw = prefs(guest, disk, out, expected)
        (out / f'{name}-preferences.json').write_bytes(raw)

    terminal = active_application(screen, TERMINAL, 'terminal')
    time.sleep(.6)
    command(guest, f"write ~/etc/input.jsonc '{json.dumps({bad_field: invalid})}'")
    prefs(guest, disk, out, {bad_field: invalid})
    command(guest, f'{name}-settings')
    x, y = dismiss(screen, name + '-load-error')
    no_status(screen, x, y, name + '-no-load-status')
    value_region = lambda im: region(im, x + 346, y + 53, 62, 23)
    initial = value_region(screen.see(name + '-initial', lambda im: True))
    for _ in range(1 if reverse else 6):
        screen.click(x + 450, y + 63)
    time.sleep(.3)
    edited = value_region(screen.see(name + '-edited', lambda im: value_region(im) != initial))
    # Exercise Apply in Keyboard and OK in Mouse. Both keep the owner open on failure.
    screen.click(x + (340 if reverse else 500), y + 302)
    assert dismiss(screen, name + '-apply-error') == (x, y)
    frame = no_status(screen, x, y, name + '-no-apply-status')
    assert value_region(frame) == edited
    save_and_wait({bad_field: invalid, field: value})
    screen.key('esc')
    screen.see(name + '-closed', lambda im: dialog_active(im, terminal, TERMINAL))
    time.sleep(.6)

    if reverse:
        mouse(guest, rel('x', -80), display=1)
        screen.x -= 80
        screen.check('old-pointer-speed-still-active', (screen.x, screen.y, TIP))
    else:
        hold(guest, screen, 'still-inactive', .46)
        command(guest, 'write ~/before-repair yes')
        snap = wait_file(guest, disk, out, f'{HOME}/before-repair', b'yes')
        inactive = read_file(snap, f'{HOME}/still-inactive').strip()
        assert len(inactive) > 1 and set(inactive) == {ord('a')}, inactive

    command(guest, f'{sibling}-settings')
    x, y = dismiss(screen, sibling + '-repair-error')
    no_status(screen, x, y, sibling + '-no-repair-status')
    screen.click(x + 500, y + 302)
    prefs(guest, disk, out, {field: value})
    screen.see(sibling + '-saved', lambda im: dialog_active(im, (x, y), APPLET)
               and status(im, x, y) != FACE * ((APPLET[0] - 32) * 21))
    screen.key('esc')
    screen.see(sibling + '-closed', lambda im: dialog_active(im, terminal, TERMINAL))
    time.sleep(.6)

    if reverse:
        # 105 percent scales 80 relative counts to 84 screen pixels.
        mouse(guest, rel('x', -80), display=1)
        screen.x -= 84
        screen.check('saved-pointer-speed-active', (screen.x, screen.y, TIP))
    else:
        hold(guest, screen, 'active-short', .46)
        hold(guest, screen, 'active-long', .72)
        command(guest, 'write ~/after-repair yes')
        snap = wait_file(guest, disk, out, f'{HOME}/after-repair', b'yes')
        short = read_file(snap, f'{HOME}/active-short').strip()
        long = read_file(snap, f'{HOME}/active-long').strip()
        assert short == b'a' and len(long) > 1 and set(long) == {ord('a')}, (short, long)
        (out / 'repeat.txt').write_text(f'460 ms before repair {inactive!r}, after repair {short!r}; 720 ms after repair {long!r}\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--reverse', action='store_true', help='edit Mouse and repair Keyboard')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, out, installed_mode=True)
    with boot(disk, out, 'guest', args.accel) as guest:
        sign_in(guest, 'user', 'password', 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        exercise(guest, screen, disk, out, args.reverse)
    print(f'{args.accel}: owned input preference errors, saved value and live repair passed')


if __name__ == '__main__':
    main()
