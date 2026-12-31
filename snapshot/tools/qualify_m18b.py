#!/usr/bin/env python3
"""Exercise window states and task buttons using QEMU input and guest scanout."""
import argparse
import hashlib
import json
import os
from pathlib import Path
from itertools import groupby

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m18a import ACTIVE, AMBER, DESKTOP, INACTIVE, KEY_MARK, MENU_HIGHLIGHT, TEAL, Desktop

ROOT = gultall.BUILD / 'm18b'
TASKBAR = bytes.fromhex('262930')
MINIMIZED = bytes.fromhex('12161b')
GLYPH = bytes.fromhex('ffffff')
CLOSE_RED = bytes.fromhex('a82e3b')
TITLE_BLUE = MENU_HIGHLIGHT
BEVEL = bytes.fromhex('565d68')
MENU_WIDTH = 76
CROWDED_TASKS = 24


def double_click(desktop, x, y):
    desktop.move(x, y)
    for down in (True, False, True, False):
        mouse(desktop.guest, button(down))


def task_centers(image):
    width, height, _ = image
    row = range(MENU_WIDTH, width)
    centers = []
    for on_bevel, columns in groupby(row, lambda x: pixel(image, x, height - 27) == BEVEL):
        if on_bevel:
            run = list(columns)
            centers.append((run[0] + run[-1]) // 2)
    return centers


def task_pixels(image):
    width, height, rgb = image
    return b''.join(rgb[(y * width + MENU_WIDTH) * 3:(y + 1) * width * 3]
                    for y in range(height - 30, height))


def crowded():
    # Keep individual task buttons visible on the small mode as admission grows.
    g = Guest(4, 'crowded', root=ROOT, graphics=True, debug_exit=False,
              graphics_size=(320, 240), ram=256)
    result = g.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        g.wait('init: desktop ready', timeout=60)
        d = Desktop(g)
        assert (d.width, d.height) == (320, 240)
        w, h = d.width, d.height
        for count in range(1, CROWDED_TASKS + 1):
            d.menu()
            d.click(25, d.app_y(3))
            before = d.see(f'windows-{count}', lambda im: len(task_centers(im)) == count)

        centers = task_centers(before)
        for index, x in enumerate(centers):
            d.click(x, h - 15)
            d.check(f'activate-task-{index + 1}', *(
                (center, h - 25, MENU_HIGHLIGHT if i == index else TASKBAR)
                for i, center in enumerate(centers)))

        d.click(centers[-1], h - 15)
        d.check('minimize-crowded-task', (centers[-1], h - 25, MINIMIZED))
        d.click(centers[-1], h - 15)
        d.check('restore-crowded-task', (centers[-1], h - 25, MENU_HIGHLIGHT))
        d.key('q')
        d.see('task-removed', lambda im: len(task_centers(im)) == CROWDED_TASKS - 1)
        d.menu()
        d.click(25, d.app_y(3))
        after = d.see('task-replaced', lambda im: len(task_centers(im)) == CROWDED_TASKS)
        assert 'compositor: launch failed' not in g.text()

        result.write_text(json.dumps(dict(
            passed=True, cpus=4, qemu=g.command, desktop_size=[w, h],
            tasks_activated=len(centers), relaunch_passed=True,
            task_strip_sha256=hashlib.sha256(task_pixels(after)).hexdigest(),
            sha256=hashlib.sha256((gultall.BUILD / 'gultall-fixture.img').read_bytes()).hexdigest(),
        ), indent=2) + '\n')
        print('M18b crowded desktop 4 CPU PASS', flush=True)
    finally:
        g.close()


def run(cpus, label="Milestone 18b", *, image=None, ram=128):
    g = Guest(cpus, f'{cpus}-desktop', root=ROOT, graphics=True, debug_exit=False,
              image=image, ram=ram)
    result = g.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        g.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(g.capture('version', display=0), label, 181)
        g.wait('init: desktop ready', timeout=60)
        d = Desktop(g)
        w, h = d.width, d.height
        task_y = h - 15
        first, second = 88, 238

        d.menu()
        d.click(25, d.app_y(3))
        d.check('teal-task', (43, 45, ACTIVE), (55, 91, TEAL),
                (first, h - 25, MENU_HIGHLIGHT))
        d.check('title-control-colors', (40, 58, TITLE_BLUE),
                (224, 45, TITLE_BLUE), (226, 56, GLYPH),
                (245, 45, TITLE_BLUE), (247, 47, GLYPH),
                (266, 45, CLOSE_RED), (268, 46, GLYPH))
        d.menu()
        d.click(25, d.app_y(4))
        d.check('two-tasks', (99, 101, ACTIVE), (115, 147, AMBER),
                (first, h - 25, TASKBAR), (second, h - 25, MENU_HIGHLIGHT))
        d.click(first, task_y)
        d.check('switch-to-teal', (43, 45, ACTIVE), (101, 124, TEAL),
                (first, h - 25, MENU_HIGHLIGHT), (second, h - 25, TASKBAR))
        d.click(second, task_y)
        d.check('amber-task-focused', (99, 101, ACTIVE))
        d.key('a')
        d.check('switch-to-amber', (99, 101, ACTIVE), (101, 124, KEY_MARK),
                (second, h - 25, MENU_HIGHLIGHT))
        d.click(first, task_y)
        d.check('switch-back', (43, 45, ACTIVE))

        d.drag(85, 49, 388, 65)
        d.check('moved', (43, 45, DESKTOP), (341, 61, ACTIVE), (355, 100, TEAL))
        d.drag(590, 231, 626, 261)
        d.check('resized', (613, 249, TEAL), (630, 249, DESKTOP),
                (613, 264, DESKTOP))

        d.click(589, 65)
        d.check('maximized', (6, 8, ACTIVE), (w - 17, h - 40, TEAL),
                (w - 43, 11, TITLE_BLUE), (w - 40, 11, GLYPH),
                (first, h - 25, MENU_HIGHLIGHT))
        d.menu()
        d.click(20, task_y)
        d.check('menu-usable-while-maximized', (151, d.app_y(3) - 12, TEAL))

        d.click(w - 60, 16)
        d.check('title-minimized', (6, 8, DESKTOP), (99, 101, ACTIVE),
                (first, h - 25, MINIMIZED), (second, h - 25, MENU_HIGHLIGHT))
        d.click(first, task_y)
        d.check('task-restores-maximized', (6, 8, ACTIVE), (w - 17, h - 40, TEAL),
                (w - 43, 11, TITLE_BLUE), (w - 40, 11, GLYPH))
        d.click(w - 40, 16)
        d.check('restore-normal-geometry', (6, 8, DESKTOP),
                (341, 61, ACTIVE), (355, 100, TEAL), (613, 249, TEAL),
                (630, 249, DESKTOP), (613, 264, DESKTOP),
                (586, 63, GLYPH))

        double_click(d, 371, 64)
        d.check('title-double-click-maximizes', (6, 8, ACTIVE), (w - 17, h - 40, TEAL))
        double_click(d, 100, 14)
        d.check('title-double-click-restores', (6, 8, DESKTOP), (341, 61, ACTIVE),
                (613, 249, TEAL), (630, 249, DESKTOP), (613, 264, DESKTOP))

        d.click(first, task_y)
        d.check('active-task-minimizes', (341, 61, DESKTOP), (99, 101, ACTIVE),
                (first, h - 25, MINIMIZED))
        d.click(330, 105)
        d.check('close-removes-task', (99, 101, DESKTOP),
                (226, h - 27, TASKBAR), (first, h - 25, MINIMIZED))
        d.click(first, task_y)
        d.check('surviving-task-focused', (341, 61, ACTIVE))
        d.key('b')
        d.check('surviving-task-activates-correct-window', (341, 61, ACTIVE),
                (345, 90, KEY_MARK), (613, 249, TEAL), (first, h - 25, MENU_HIGHLIGHT))

        d.menu()
        d.click(25, d.app_y(4))
        d.check('second-amber', (155, 157, ACTIVE), (171, 200, AMBER))
        d.click(second, task_y)
        d.check('amber-minimized', (155, 157, DESKTOP), (341, 61, ACTIVE),
                (second, h - 25, MINIMIZED))
        d.move(second, task_y)
        mouse(g, button(True, 'middle'))
        d.move(first, task_y)
        mouse(g, button(False, 'middle'))
        d.check('middle-release-outside-cancels-close', (second, h - 25, MINIMIZED))
        d.move(second, task_y)
        mouse(g, button(True, 'middle'))
        mouse(g, button(False, 'middle'))
        d.check('middle-click-removes-minimized-task', (226, h - 27, TASKBAR),
                (341, 61, ACTIVE), (first, h - 25, MENU_HIGHLIGHT))

        d.key('q')
        d.check('client-exit-removes-final-task', (341, 61, DESKTOP),
                (78, h - 27, TASKBAR))

        result.write_text(json.dumps(dict(
            passed=True, cpus=cpus, qemu=g.command,
            desktop_size=[w, h],
            sha256=hashlib.sha256((image or gultall.BUILD / 'gultall-fixture.img').read_bytes()).hexdigest(),
        ), indent=2) + '\n')
        print(f'M18b desktop {cpus} CPU PASS', flush=True)
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--label', help='expected splash label (default: packaged version)')
    parser.add_argument('--crowded-only', action='store_true')
    parser.add_argument('--image', type=Path)
    parser.add_argument('--ram', type=int, default=128)
    args = parser.parse_args()
    if not args.no_build:
        os.environ["GULTALL_LEGACY_DESKTOP_PROBES"] = "1"
        gultall.build()
    if not args.crowded_only:
        label = args.label or gultall.version_label((gultall.BUILD / 'version.jsonc').read_bytes())
        for cpus in args.cpus or (1, 4):
            run(cpus, label, image=args.image.resolve() if args.image else None, ram=args.ram)
    if args.crowded_only or not args.cpus:
        crowded()
