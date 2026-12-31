#!/usr/bin/env python3
"""Check the two Editor scanout sequences described in M47a-IMPLEMENTATION.md."""
import argparse
from pathlib import Path
import shutil
import time

from qualify_m16 import pixel, read_ppm
from qualify_m39a import editor_origin


def check(keyboard, pointer):
    ink = bytes.fromhex('edf1f5')
    menu = bytes.fromhex('1c293b')
    syntax = bytes.fromhex('c7b2ff')
    active = bytes.fromhex('305fa6')

    def load(folder, name):
        return read_ppm(folder / (name + '.ppm'))

    def marks(folder, name, automatic, preview):
        im = load(folder, name)
        x, y = editor_origin(im)
        assert (pixel(im, x + 50, y + 61) == ink) == automatic, name
        assert (pixel(im, x + 50, y + 86) == ink) != automatic, name
        assert (pixel(im, x + 197, y + 36) == ink) == preview, name

    def source(folder, name, expected):
        im = load(folder, name)
        x, y = editor_origin(im)
        assert pixel(im, x + 50, y + 61) == expected, name

    source(keyboard, 'c', syntax)
    marks(keyboard, 'auto', True, False)
    source(keyboard, 'plain', ink)
    marks(keyboard, 'override', False, False)
    parent = load(keyboard, 'parent')
    x, y = editor_origin(parent)
    assert pixel(parent, x + 50, y + 61) == ink
    assert pixel(parent, x + 280, y + 42) == menu
    focus = load(keyboard, 'focus')
    assert pixel(focus, x + 280, y + 42) != menu
    marks(keyboard, 'checked', False, True)
    source(keyboard, 'restored', syntax)
    marks(keyboard, 'detected', True, True)
    marks(pointer, 'hover', True, False)
    source(pointer, 'selected', ink)
    marks(pointer, 'plain', False, False)
    source(pointer, 'auto', syntax)

    # At the 104 x 64 outer minimum the two 5 px borders and 24 px
    # title leave a 94 x 30 client. Check both sides of the lower border.
    x, y = editor_origin(load(pointer, 'before'))
    for name, w, h in [('before', 512, 284), ('larger', 576, 332),
                       ('smaller', 512, 284), ('right', 554, 284),
                       ('bottom', 554, 316), ('minimum', 94, 30)]:
        im = load(pointer, name)
        span = [i for i in range(im[0]) if pixel(im, i, y - 24) == active]
        assert (min(span), max(span)) == (x, x + w - 1), name
        assert pixel(im, x + 1, y + h - 1) == bytes.fromhex('262930'), name
        assert pixel(im, x + 1, y + h + 2) == bytes.fromhex('0b111d'), name


def capture(system, out, keyboard, accel):
    from qualify_m47a import (Guest, launcher, close_welcome, launch_terminal,
                             active_application, command)
    out.mkdir(parents=True, exist_ok=False)
    disk = out / 'test.img'
    shutil.copyfile(system, disk)
    with Guest(4, 'ux', root=out, system_image=disk, graphics=True, ram=4096,
               accel=accel, graphics_size=(800, 600), debug_exit=False) as guest:
        guest.wait('init: automatic login admitted account=1000', timeout=120)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        active_application(screen, (512, 312), 'terminal')
        time.sleep(.7)
        command(guest, 'editor /usr/share/examples/form.c')
        x, y = editor_origin(screen.see('ed', lambda im: editor_origin(im) is not None))

        def snap(name):
            time.sleep(.45)
            guest.capture(name, display=1)

        def enter():
            if keyboard:
                screen.chord('alt', 'v')
                screen.key('down')
                screen.key('right')
            else:
                screen.click(x + 204, y + 10)
                screen.move(x + 270, y + 60)
                time.sleep(.6)

        time.sleep(1)
        snap('c')
        enter()
        if keyboard:
            snap('auto')
            screen.key('down')
            screen.key('ret')
            snap('plain')
            enter()
            snap('override')
            screen.key('esc')
            snap('parent')
            screen.key('esc')
            snap('focus')
            screen.chord('alt', 'v')
            screen.key('ret')
            time.sleep(1)
            enter()
            snap('checked')
            screen.key('ret')
            snap('restored')
            enter()
            snap('detected')
            return

        snap('hover')
        screen.move(x + 191, y + 61)
        screen.move(x + 154, y + 61)
        screen.click(x + 92, y + 86)
        snap('selected')
        enter()
        snap('plain')
        screen.click(x + 89, y + 61)
        snap('auto')
        screen.move(760, 513)
        snap('before')
        for name, a, b, c, d in [('larger', 514, 286, 578, 334),
                                  ('smaller', 578, 334, 514, 286),
                                  ('right', 514, 105, 556, 127),
                                  ('bottom', 115, 286, 146, 318),
                                  ('minimum', 556, 318, 46, 27)]:
            screen.drag(x + a, y + b, x + c, y + d)
            time.sleep(.6)
            screen.move(760, 513)
            snap(name)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('keyboard', type=Path)
    parser.add_argument('pointer', type=Path)
    parser.add_argument('--capture', type=Path, help='system image to exercise in two fresh directories')
    parser.add_argument('--accel', choices=['tcg', 'kvm'], default='kvm')
    args = parser.parse_args()
    if args.capture:
        for keyboard, folder in [(True, args.keyboard), (False, args.pointer)]:
            capture(args.capture.resolve(), folder.resolve(), keyboard, args.accel)
        check(args.keyboard / 'ux', args.pointer / 'ux')
    else:
        check(args.keyboard, args.pointer)
