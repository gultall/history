#!/usr/bin/env python3
"""Exercise window and Menu policy using real QEMU input and guest scanout."""
import argparse
import hashlib
import json
import os
from pathlib import Path

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m16 import button, capture_when, mouse, pixel, rel

ROOT = gultall.BUILD / 'm18a'
TIP = bytes.fromhex('0c1520')
DESKTOP = bytes.fromhex('007273')
ACTIVE = bytes.fromhex('2f609f')
INACTIVE = bytes.fromhex('444953')
MENU_BACKGROUND = bytes.fromhex('262930')
MENU_HIGHLIGHT = bytes.fromhex('285292')
MARK_OFF = bytes.fromhex('262d36')
KEY_MARK = bytes.fromhex('eef67b')
BUTTON_MARK = bytes.fromhex('ed78df')
MOTION_MARK = bytes.fromhex('eff5ff')
TEAL = {bytes.fromhex('32b1a5'), bytes.fromhex('2872a7')}
AMBER = {bytes.fromhex('edab40'), bytes.fromhex('a84b22')}
PROMPT = 'gultall:/ $ '


def matches(image, checks):
    return all(pixel(image, x, y) in color if isinstance(color, set)
               else pixel(image, x, y) == color for x, y, color in checks)


class Desktop:
    def __init__(self, guest, display=1):
        self.guest = guest
        self.display = display
        image = self.see('initial', lambda im: (
            pixel(im, im[0]//2, im[1]//2) == TIP
            and pixel(im, 25, im[1]-50) == DESKTOP))
        self.width, self.height = image[:2]
        self.x, self.y = self.width//2, self.height//2

    def see(self, name, predicate):
        return capture_when(self.guest, name, predicate, self.display)

    def check(self, name, *checks):
        return self.see(name, lambda im: matches(im, checks))

    def move(self, x, y):
        mouse(self.guest, rel('x', x-self.x), rel('y', y-self.y), display=self.display)
        self.x, self.y = x, y
        self.check('pointer', (x, y, TIP))

    def click(self, x, y):
        self.move(x, y)
        mouse(self.guest, button(True), display=self.display)
        mouse(self.guest, button(False), display=self.display)

    def drag(self, x, y, to_x, to_y):
        self.move(x, y)
        mouse(self.guest, button(True), display=self.display)
        self.move(to_x, to_y)
        mouse(self.guest, button(False), display=self.display)

    def key(self, code):
        self.guest.tap(code, display=self.display)

    def chord(self, *keys):
        for key in keys:
            self.guest.key(key, True, display=self.display)
        for key in reversed(keys):
            self.guest.key(key, False, display=self.display)

    def app_y(self, index):
        """Center of one of the five application rows in the desktop menu."""
        return self.height - 30 - 2 * 25 - 5 - (5 - index) * 25 + 13

    def menu(self):
        self.click(20, self.height - 15)
        self.check('menu', *((151, self.app_y(i) - 6, MENU_BACKGROUND) for i in range(5)))



def run(cpus, label, root):
    g = Guest(cpus, f'{cpus}-desktop', root=root, graphics=True, debug_exit=False, ram=1024)
    result = g.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        g.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(g.capture('version', display=0), label, 181)
        g.wait('init: desktop ready', timeout=60)
        d = Desktop(g)
        d.check('empty-desktop', (43, 45, DESKTOP), (99, 101, DESKTOP))

        d.menu()
        d.move(25, d.app_y(3))
        d.check('pointer-selection', (151, d.app_y(3) - 12, MENU_HIGHLIGHT))
        d.click(25, d.app_y(3))
        d.check('teal-launched', (43, 45, ACTIVE), (55, 91, TEAL))
        d.see('teal-animating', lambda im: pixel(im, 55, 91) == bytes.fromhex('2872a7'))

        # Keyboard toggle, selection and dismissal are exclusive to Menu.
        d.chord('ctrl', 'esc')
        d.check('keyboard-menu', (151, d.height - 79, MENU_BACKGROUND))
        d.key('up')
        d.check('selection', (151, d.height - 54, MENU_HIGHLIGHT))
        d.key('ret')
        d.check('two-windows', (43, 45, INACTIVE), (99, 101, ACTIVE),
                (55, 91, TEAL), (115, 147, AMBER))
        d.click(124, 156)
        d.key('a')
        d.check('amber-input', (101, 124, KEY_MARK), (126, 124, BUTTON_MARK))
        d.move(130, 172)
        d.check('amber-motion', (128, 170, MOTION_MARK))

        d.click(65, 95)
        d.key('b')
        d.check('teal-focus-and-input', (43, 45, ACTIVE), (41, 68, KEY_MARK),
                (70, 68, BUTTON_MARK), (101, 124, TEAL))

        # A release outside a pressed Close button leaves the window open.
        d.drag(271, 51, 315, 60)
        d.check('cancel-close', (43, 45, ACTIVE), (55, 91, TEAL))

        d.drag(103, 49, 401, 63)
        d.check('teal-moved', (43, 45, DESKTOP), (341, 59, ACTIVE),
                (351, 100, TEAL), (99, 101, INACTIVE), (115, 147, AMBER))
        d.drag(586, 230, 632, 265)
        d.check('teal-resized-client', (614, 250, TEAL), (341, 59, ACTIVE))

        d.drag(141, 105, 148, 298)
        d.check('amber-moved', (99, 101, DESKTOP), (106, 294, ACTIVE),
                (121, 340, AMBER), (341, 59, INACTIVE))
        d.drag(97, 287, 72, 268)
        d.check('amber-resized-client', (81, 330, AMBER), (106, 274, ACTIVE))

        # Clip at the work area and deliver new geometry/pixels above it.
        d.drag(106, 279, 30, 279)
        d.check('partially-offscreen', (12, 274, ACTIVE), (10, 330, AMBER))
        d.drag(30, 279, 106, 279)
        d.check('restored-position', (81, 330, AMBER))

        d.click(608, 64)
        d.check('close-and-refocus', (341, 59, DESKTOP), (106, 274, ACTIVE),
                (83, 296, KEY_MARK), (108, 296, BUTTON_MARK))
        d.key('c')
        d.check('survivor-accepts-key', (83, 296, MARK_OFF))

        # A fresh instance of the same app owns its own input and lifetime.
        d.menu()
        d.click(25, d.app_y(4))
        d.check('second-amber', (155, 157, ACTIVE), (171, 200, AMBER),
                (106, 274, INACTIVE), (81, 330, AMBER))
        # Deliver Q immediately before Ctrl+Escape in one hardware-input batch.
        # Menu must open and Amber must still receive the earlier exit key.
        g.qmp('input-send-event', {'device': 'display1', 'events': [
            dict(type='key', data=dict(down=down, key=dict(type='qcode', data=code)))
            for code, down in (('q', True), ('q', False), ('ctrl', True),
                               ('esc', True), ('esc', False), ('ctrl', False))
        ]})
        d.check('self-exit-with-menu', (151, d.height - 79, MENU_BACKGROUND),
                (155, 157, DESKTOP), (106, 274, ACTIVE), (81, 330, AMBER))
        d.key('esc')
        d.check('dismiss-menu-after-exit', (151, d.height - 79, DESKTOP))

        d.chord('ctrl', 'alt', 'esc')
        g.wait('init: desktop ready', count=2)
        d = Desktop(g)
        d.check('replacement', (43, 45, ACTIVE), (55, 91, AMBER))
        d.key('d')
        d.check('replacement-input', (41, 68, KEY_MARK))

        d.chord('ctrl', 'alt', 'esc')
        g.wait('init: desktop text routing restored')
        g.wait(PROMPT)
        type_text(g, 'echo m18a shell recovered\n')
        g.wait('m18a shell recovered\n', count=2)
        g.wait(PROMPT, count=2)

        result.write_text(json.dumps(dict(
            passed=True, cpus=cpus, qemu=g.command,
            sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest(),
        ), indent=2) + '\n')
        print(f'M18a desktop {cpus} CPU PASS', flush=True)
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    parser.add_argument('--label', help='expected splash label (default: packaged version)')
    parser.add_argument('--output', type=Path, default=ROOT)
    parser.add_argument('--no-build', action='store_true')
    args = parser.parse_args()
    if not args.no_build:
        os.environ["GULTALL_LEGACY_DESKTOP_PROBES"] = "1"
        gultall.build()
    label = args.label
    if label is None:
        label = gultall.version_label((gultall.BUILD / 'version.jsonc').read_bytes())
        if label is None:
            parser.error('invalid packaged version')
    for cpus in args.cpus or (1, 4):
        run(cpus, label, args.output)
