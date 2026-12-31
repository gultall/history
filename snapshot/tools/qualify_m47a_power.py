#!/usr/bin/env python3
"""Replay POWER-004 in a disposable installed image with the standard user fixture."""
import argparse
import json
from pathlib import Path
import time

from m36_launcher import launcher
from qualify_m16 import button, mouse, pixel, rel
from qualify_m32a_login import boot_image
from qualify_m33 import GREETER, sign_in
from qualify_m34d import boot, click_action, data_snapshot, expect_reset, open_actions
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import launch_terminal, read_file, wait_dialog

SIZE = (398, 222)
KEYS = ('show_battery_percentage', 'lock_on_lid_close')


def run(system, enrolled, out, accel):
    out.mkdir(parents=True, exist_ok=False)
    disk = boot_image(system, enrolled, out, installed_mode=True)
    with boot(disk, out, 'power', accel) as guest:
        def start(count):
            sign_in(guest, 'user', 'password', 1000, count)
            screen = launcher(guest)
            close_welcome(guest, screen, 'welcome')
            launch_terminal(screen)
            time.sleep(.7)
            command(guest, 'power-settings')
            origin = wait_dialog(screen, (100, 155), SIZE, SIZE, f'power-{count}')
            return screen, origin

        def check(name, expected):
            def checked(im, row):
                return any(min(pixel(im, x+dx, y+dy+27*row)) > 165
                           for dx in range(20, 33) for dy in range(17, 29))

            screen.see(name, lambda im: tuple(checked(im, i) for i in range(2)) == expected)
            for _ in range(10):
                snap = data_snapshot(disk, out, 'witness.img', guest)
                raw = read_file(snap, '/home/user/etc/power.jsonc', missing_ok=True)
                values = json.loads(raw) if raw else {}
                if tuple(values.get(key, True) for key in KEYS) == expected:
                    print(name, expected, flush=True)
                    return
                time.sleep(.3)
            raise AssertionError((name, raw, expected))

        def burst(*rows):
            screen.move(x+57, y+24+27*rows[0])
            for row in rows:
                target = y + 24 + 27*row
                if target != screen.y:
                    mouse(guest, rel('y', target-screen.y))
                    screen.y = target
                mouse(guest, button(True))
                mouse(guest, button(False))

        screen, (x, y) = start(1)
        check('defaults', (True, True))
        burst(0, 1)
        check('forward', (False, False))
        burst(1, 0)
        check('reverse', (True, True))
        burst(1, 1, 1)
        check('repeat', (True, False))
        burst(0)
        check('saved', (False, False))
        open_actions(screen)
        click_action(screen, 1)
        screen, (x, y) = start(2)
        check('signed-in-again', (False, False))
        open_actions(screen)
        click_action(screen, 3)
        expect_reset(guest, GREETER, 3)
        screen, (x, y) = start(3)
        check('rebooted', (False, False))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('system', 'enrolled', 'out'):
        parser.add_argument(arg, type=Path)
    parser.add_argument('--accel', choices=['tcg', 'kvm'], default='kvm')
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.out.resolve(), args.accel)
