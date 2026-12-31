#!/usr/bin/env python3
"""Exercise permanent Delete on private files inside a disposable guest."""
import argparse
from pathlib import Path
import shutil
import time

from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m16 import pixel
from qualify_m34d import data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import SIZE, dialog_active, launch_terminal, read_file, wait_dialog
from qualify_m39b import active_application
from qualify_m40a_desktop import click


def exercise(guest, disk, out, partial):
    guest.wait('init: automatic login admitted account=1000', timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    launch_terminal(screen)
    active_application(screen, (512, 312), 'terminal')
    time.sleep(.8)
    for line in ('mkdir demo', 'cd demo', 'write a hello', 'write b keep',
                 'write c world', 'file-manager . &'):
        command(guest, line)
        time.sleep(.35)
    x, y = active_application(screen, SIZE, 'manager')
    screen.drag(x + 110, y - 15, 147, 50)
    x, y = 37, 65
    screen.see('positioned', lambda im: dialog_active(im, (x, y), SIZE))

    def files(label, expected):
        data = data_snapshot(disk, out, label + '.img', guest)
        for name in 'abcd':
            actual = read_file(data, '/home/user/demo/' + name, missing_ok=True)
            assert actual == expected.get(name), (label, name, actual)

    def request(label):
        click(screen, (x + 235, y + 119), 'right')
        time.sleep(.45)
        guest.capture(label + '-menu', display=1)
        # Twelve 24px file actions and three separators, anchored at the bottom.
        screen.click(x + 305, y + SIZE[1] - 4 - 24 - 5 - 12)
        wait_dialog(screen, (x, y), SIZE, (448, 156), label)

    def confirm():
        screen.key('left')
        screen.key('ret')
        time.sleep(.9)

    def selected(im):
        return [pixel(im, x + 320, y + 119 + row * 35) == bytes.fromhex('22549b')
                for row in range(3)] == [True, False, True]

    blue = bytes.fromhex('22549b')
    screen.see('listing', lambda im: pixel(im, x + 320, y + 189) == bytes.fromhex('141e2c'))
    screen.click(x + 235, y + 119)
    screen.see('first-selected', lambda im: pixel(im, x + 320, y + 119) == blue)
    guest.key('ctrl', True, display=1)
    screen.click(x + 235, y + 189)
    guest.key('ctrl', False, display=1)
    screen.see('multiple', selected)
    request('first')
    screen.key('esc')
    screen.see('cancelled', lambda im: dialog_active(im, (x, y), SIZE) and selected(im))
    files('unchanged', {'a': b'hello', 'b': b'keep', 'c': b'world'})
    request('second')
    if partial:
        # Change the second name from another window while confirmation is open.
        screen.click(135, 578)
        time.sleep(.6)
        command(guest, 'mv c d')
        time.sleep(.5)
        screen.chord('alt', 'tab')
        time.sleep(.6)
    confirm()
    if partial:
        wait_dialog(screen, (x, y), SIZE, (448, 112), 'failure')
        screen.key('esc')
        screen.see('refresh', lambda im: dialog_active(im, (x, y), SIZE))
        files('remaining', {'b': b'keep', 'd': b'world'})
    else:
        files('remaining', {'b': b'keep'})
        screen.click(x + 235, y + 119)
        request('single')
        confirm()
        files('empty', {})


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    args = parser.parse_args()
    for case in ('complete', 'partial'):
        root = args.output.resolve() / case
        root.mkdir(parents=True, exist_ok=False)
        image = root / 'live.img'
        shutil.copyfile(args.image, image)
        with Guest(4, 'files', root=root, system_image=image, graphics=True, ram=4096,
                   accel=args.accel, graphics_size=(800, 600), debug_exit=False) as vm:
            exercise(vm, image, root, case == 'partial')
        print(case, 'passed', flush=True)
