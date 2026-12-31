#!/usr/bin/env python3
"""Exercise the native Editor and both scrollbars on QEMU."""
import argparse
import os
import time
from pathlib import Path

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m18a import ACTIVE, DESKTOP, Desktop
from qualify_m19b import A, PROBE, PROMPT, read_rows, train, type_text
from qualify_m19c import GRAY, bar

ROOT = gultall.BUILD / 'm21'
WIDTH = 512
HEIGHT = 260
EDITOR = (93, 121)
THUMB = bytes.fromhex('39404c')
DRAG = bytes.fromhex('285292')


def thumb(image, origin, height):
    x, y = origin
    return tuple(i for i in range(16, height - 16)
                 if pixel(image, x + WIDTH - 3, y + i) in (THUMB, DRAG))


def scroll(desktop, origin, height):
    x, y = origin
    edge = x + WIDTH - 8
    desktop.move(x + 25, y + 10)
    prior = thumb(desktop.see('thumb-present', lambda im: thumb(im, origin, height)),
                  origin, height)
    assert prior
    at_end = prior[-1] == height - 18
    direction = -1 if at_end else 1

    def changed(im, before, direction):
        now = thumb(im, origin, height)
        return now and (now[0] - before[0]) * direction > 0

    # Arrow, track and drag can each move independently of the keyboard.
    desktop.click(edge, y + (7 if at_end else height - 7))
    arrow = thumb(desktop.see('arrow', lambda im: changed(im, prior, direction)), origin, height)
    desktop.click(edge, y + (17 if at_end else height - 18))
    page = thumb(desktop.see('track', lambda im: changed(im, arrow, direction)), origin, height)
    hand = y + page[len(page) // 2]
    desktop.drag(edge, hand, edge, y + (1 if at_end else height - 1))
    desktop.move(x + 25, y + 10)

    def at_endpoint(im):
        now = thumb(im, origin, height)
        return now and (now[0] == 17 if at_end else now[-1] == height - 18)

    endpoint_view = desktop.see('drag-to-end', at_endpoint)
    endpoint = thumb(endpoint_view, origin, height)
    desktop.click(edge, y + (height - 7 if at_end else 7))
    arrow_back = thumb(desktop.see('reverse-arrow',
                                  lambda im: changed(im, endpoint, -direction)), origin, height)
    desktop.click(edge, y + (height - 18 if at_end else 17))
    back = thumb(desktop.see('reverse-track',
                            lambda im: changed(im, arrow_back, -direction)), origin, height)
    desktop.drag(edge, y + back[len(back) // 2], edge,
                 y + (height - 1 if at_end else 1))
    desktop.move(x + 25, y + 10)
    desktop.see('drag-to-start', lambda im: thumb(im, origin, height) == prior)
    # QMP sends an ordinary wheel event through the virtio input device.
    desktop.move(x + 25, y + 10)
    wheel = 'wheel-up' if at_end else 'wheel-down'
    mouse(desktop.guest, button(True, wheel), button(False, wheel))
    wheel_view = desktop.see('wheel', lambda im: changed(im, prior, direction))
    assert thumb(wheel_view, origin, height)
    return endpoint_view


def editor_pixels(image, y, height):
    """Exclude cursor/pointer overlays and the right scrollbar."""
    stride, _, rgb = image
    x, top = EDITOR
    return b''.join(rgb[3 * (stride * line + x):3 * (stride * line + x + 450)]
                    for line in range(top + y, top + y + height))


def ordered_input(guest, desktop, rows):
    def batch(*keys):
        guest.qmp('input-send-event', {
            'device': 'display1',
            'events': [{'type': 'key', 'data': {
                'down': down, 'key': {'type': 'qcode', 'data': key}}}
                for key, down in keys],
        })

    def save_as(path, shift=False):
        keys = ('ctrl', 'shift', 's') if shift else ('ctrl', 's')
        desktop.chord(*keys)
        desktop.see('path-open', lambda im: editor_pixels(im, 216, 22) != help_pixels)
        type_text(guest, path + '\n')
        desktop.see('path-closed', lambda im: editor_pixels(im, 216, 22) == help_pixels)

    desktop.menu()
    desktop.click(25, desktop.app_y(1))
    ready = desktop.see('ordered-editor', lambda im: thumb(im, EDITOR, 216))
    help_pixels = editor_pixels(ready, 216, 22)
    type_text(guest, 'begin')
    save_as('/order.txt')
    for _ in range(8):
        batch(('a', True), ('a', False), ('ctrl', True), ('s', True),
              ('s', False), ('ctrl', False), ('b', True), ('b', False))
        time.sleep(.35)
    save_as('/order-final.txt', shift=True)

    # The Enter and first edit arrive while the open is settling.
    desktop.chord('ctrl', 'o')
    desktop.see('ordered-open-path', lambda im: editor_pixels(im, 216, 22) != help_pixels)
    type_text(guest, '/order.txt')
    batch(('ret', True), ('ret', False), ('x', True), ('x', False))
    desktop.see('ordered-open-closed', lambda im: editor_pixels(im, 216, 22) == help_pixels)
    save_as('/order-open.txt', shift=True)

    desktop.click(68, 52)
    desktop.check('ordered-terminal-refocused', (43, 45, ACTIVE))
    prefix = 'begin' + 'ab' * 7 + 'a'
    for path, expected in (('/order.txt', prefix),
                           ('/order-final.txt', prefix + 'b'),
                           ('/order-open.txt', 'x' + prefix)):
        type_text(guest, 'cat ' + path + '\n')
        desktop.see('ordered-readback-' + path[1:], lambda im: expected in rows(im))


def run(cpus, image, natural_scroll, ordered_only=False):
    guest = Guest(cpus, f'{cpus}-editor', root=ROOT, image=image, graphics=True,
                  ram=1024, debug_exit=False)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 21', 181)
        guest.wait('init: desktop ready', timeout=60)
        assert ('compositor: natural trackpad scrolling enabled' in guest.text()) == natural_scroll
        d = Desktop(guest)
        d.menu()
        d.click(25, d.app_y(0))
        d.see('terminal-ready', lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        type_text(guest, PROBE + ' glyphs\n')
        letters = train(d.see('terminal-glyphs', lambda im: train(im) is not None))

        def rows(im):
            return read_rows(im, letters, A, 48, 11)

        if ordered_only:
            ordered_input(guest, d, rows)
            print(f'M21 ordered Editor input across Save and Open, {cpus} CPU PASS', flush=True)
            return

        type_text(guest, PROBE + ' editor-file\n')
        d.see('native-fixture-ready', lambda im: 'EDITOR FIXTURE READY' in rows(im))
        type_text(guest, PROBE + ' scrollback\n')
        d.see('live-terminal', lambda im: 'TERMINAL ROW 59' in rows(im))
        history = scroll(d, A, HEIGHT)
        assert 'TERMINAL ROW 59' not in rows(history)
        assert any('glyphs' in row for row in rows(history))
        d.key('shift')
        d.see('terminal-live-again', lambda im: 'TERMINAL ROW 59' in rows(im))

        d.menu()
        d.click(25, d.app_y(1))
        d.check('editor-title', (99, 101, ACTIVE))
        ready = d.see('editor-ready', lambda im: thumb(im, EDITOR, 216))
        help_pixels = editor_pixels(ready, 216, 22)
        type_text(guest, 'm21 saved in editor\n')
        d.chord('ctrl', 's')
        type_text(guest, '/m21-note.txt\n')
        saved = d.see('editor-saved', lambda im: editor_pixels(im, 216, 22) == help_pixels)
        document = editor_pixels(saved, 0, 18)
        status = editor_pixels(saved, 238, 22)
        d.chord('ctrl', 'o')
        d.see('open-path-request', lambda im: editor_pixels(im, 216, 22) != help_pixels)
        type_text(guest, '/m21-too-large.txt\n')
        d.see('open-out-of-memory-keeps-document', lambda im: (
            editor_pixels(im, 216, 22) == help_pixels
            and editor_pixels(im, 0, 18) == document
            and editor_pixels(im, 238, 22) != status))
        d.chord('ctrl', 'o')
        type_text(guest, '/m21-scroll.txt\n')
        d.see('scroll-file-open', lambda im: 16 < len(thumb(im, EDITOR, 216)) < 100)
        scroll(d, EDITOR, 216)
        d.chord('ctrl', 'o')
        type_text(guest, '/m21-long.txt\n')
        d.see('large-file-open', lambda im: 0 < len(thumb(im, EDITOR, 216)) < 20)
        d.chord('ctrl', 'home')
        type_text(guest, 'Z')
        d.chord('ctrl', 's')
        # Switch to the actual shell to verify both saves through independent opens.
        d.click(68, 52)
        d.check('terminal-refocused', (43, 45, ACTIVE))
        d.move(700, 440)
        type_text(guest, 'cat /m21-note.txt\n')
        d.see('terminal-reads-editor-save', lambda im: 'm21 saved in editor' in rows(im))
        type_text(guest, PROBE + ' editor-verify\n')
        d.see('terminal-verifies-large-save', lambda im: 'EDITOR LARGE FILE OK' in rows(im))
        d.click(EDITOR[0] + 499, EDITOR[1] - 15)
        d.check('editor-closed', (EDITOR[0] + 480, EDITOR[1] + 25, DESKTOP))
        assert not any(marker in guest.text() for marker in ('USER_FAULT', 'FATAL', 'INPUT failed'))
        print(f'M21 Editor, Terminal and VFS, {cpus} CPU PASS', flush=True)
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=(1, 4), action='append')
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--image', type=Path)
    parser.add_argument('--natural-scroll', action='store_true', help='expect the image to enable natural scrolling')
    parser.add_argument('--ordered-input-only', action='store_true', help='exercise file actions amid rapid typing')
    args = parser.parse_args()
    os.environ['GULTALL_M19B_TESTS'] = '1'
    image = args.image or (gultall.BUILD / 'gultall-fixture.img' if args.no_build else gultall.build())
    for cores in args.cpus or (1, 4):
        run(cores, image, args.natural_scroll, args.ordered_input_only)
