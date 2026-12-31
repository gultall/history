#!/usr/bin/env python3
"""Drive two native Terminal sessions through QEMU and verify their scanout."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import PLAIN, SHIFT
from qualify_m16 import pixel
from qualify_m18a import DESKTOP, Desktop

ROOT = gultall.BUILD / 'm19b'
PAPER = bytes.fromhex('161d28')
INK = bytes.fromhex('edf1f5')
A = (37, 65)
B = (618, 121)
CELL_W, CELL_H, PAD = 10, 22, 6
GLYPHS = tuple(chr(c) for c in range(32, 127))
PROBE = '/tests/terminal_probe'
PROMPT = 'gultall:/ $ '


def type_text(guest, text, display=1):
    for ch in text:
        shift = ch.isupper() or ch in SHIFT
        if shift:
            guest.key('shift', True, display=display)
        guest.tap(SHIFT.get(ch, PLAIN.get(ch, ch.lower())), display=display, delay=.035)
        if shift:
            guest.key('shift', False, display=display)


def cell_origin(origin, column, row):
    return origin[0] + PAD + column * CELL_W, origin[1] + PAD + row * CELL_H


def signature(image, origin, column, row):
    width, _, rgb = image
    x, y = cell_origin(origin, column, row)
    return b''.join(rgb[3 * (width * line + x):3 * (width * line + x + CELL_W)]
                    for line in range(y, y + CELL_H - 2))


def cursor(image, origin, column, row):
    x, y = cell_origin(origin, column, row)
    return all(pixel(image, i, y + CELL_H - 2) == INK for i in range(x, x + CELL_W))


def train(image):
    letters = {signature(image, A, i % 32, 3 + i // 32): ch
               for i, ch in enumerate(GLYPHS)}
    return letters if len(letters) == len(GLYPHS) else None


def read_rows(image, letters, origin, columns, rows):
    return [''.join(letters.get(signature(image, origin, column, row), '\ufffd')
                    for column in range(columns)).rstrip()
            for row in range(rows)]


def run(cpus, image):
    g = Guest(cpus, f'{cpus}-terminal', root=ROOT, image=image, graphics=True, debug_exit=False)
    result = g.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        g.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(g.capture('version', display=0), 'Milestone 19b', 181)
        g.wait('init: desktop ready', timeout=60)
        d = Desktop(g)
        assert (d.width, d.height) == (1280, 800)

        def launch():
            d.menu()
            d.click(25, d.app_y(0))

        launch()
        d.see('a-initial-cursor', lambda im: cursor(im, A, len(PROMPT), 2))
        d.move(550, 560)
        type_text(g, PROBE + ' glyphs\n')
        glyphs = d.see('a-ascii-specimen', lambda im: train(im) is not None)
        letters = train(glyphs)
        assert read_rows(glyphs, letters, A, 48, 11)[2] == PROMPT + PROBE + ' glyphs'
        shades = {pixel(glyphs, x, y) for x in range(43, 363) for y in range(137, 157)}
        assert PAPER in shades and len(shades - {PAPER, INK}) >= 8

        def read_a(im):
            return read_rows(im, letters, A, 48, 11)

        def read_b(im, columns=48, rows=11):
            return read_rows(im, letters, B, columns, rows)

        type_text(g, PROBE + ' wait\n')
        d.see('a-child-blocked', lambda im: 'WAIT 48 X 11' in read_a(im))
        launch()
        d.see('b-initial-cursor', lambda im: cursor(im, (93, 121), len(PROMPT), 2))
        d.drag(149, 105, 674, 105)
        d.see('b-moved-active', lambda im: cursor(im, B, len(PROMPT), 2))
        assert 'WAIT 48 X 11' in read_a(d.see(
            'both-sessions', lambda im: 'WAIT 48 X 11' in read_a(im)))

        type_text(g, 'mkdir /m19b\n')
        d.see('b-mkdir', lambda im: 'gultall:/ $ mkdir /m19b' in read_b(im))
        type_text(g, 'cd /m19b\n')
        d.see('b-cwd', lambda im: 'gultall:/m19b $' in read_b(im))
        type_text(g, 'write note persistent\n')
        d.see('b-write', lambda im: 'gultall:/m19b $ write note persistent' in read_b(im))
        type_text(g, 'cat note\n')
        d.see('b-cat', lambda im: 'persistent' in read_b(im))
        type_text(g, PROBE + ' geometry\n')
        d.see('b-original-geometry', lambda im: 'GEOM 48 X 11' in read_b(im))

        # Keep an unfinished, wrapped command through reflow, then edit it.
        pending = 'echo ' + 'a' * 32 + 'xx'
        type_text(g, pending)
        d.see('b-wrapped-edit', lambda im: 'aaaxx' in read_b(im))
        d.drag(1133, 384, 1213, 472)
        d.see('b-resized', lambda im: (
            pixel(im, 1166, 437) == PAPER
            and f'gultall:/m19b $ {pending}' in read_b(im, 56, 15)))
        type_text(g, '\b\bb\n')
        d.see('b-edited-after-resize', lambda im: 'a' * 32 + 'b' in read_b(im, 56, 15))
        type_text(g, PROBE + ' geometry\n')
        both = d.see('independent-geometry', lambda im: (
            'GEOM 56 X 15' in read_b(im, 56, 15) and 'WAIT 48 X 11' in read_a(im)))
        assert not any(line.startswith('GOT A') for line in read_a(both))

        d.click(58, 50)
        d.move(550, 560)
        d.key('a')
        d.see('a-child-resumed', lambda im: (
            'GOT A 48 X 11' in read_a(im) and 'gultall:/ $' in read_a(im)
            and not any(line.startswith('GOT A') for line in read_b(im, 56, 15))))
        type_text(g, PROBE + ' wait\n')
        d.see('a-blocked-again', lambda im: (
            read_a(im).count('WAIT 48 X 11') >= 2))
        d.click(536, 50)
        d.check('a-closed', (48, 75, DESKTOP), (B[0] + 1, B[1] + 1, PAPER))

        type_text(g, 'clear\n')
        d.see('b-clear-homes', lambda im: (
            read_b(im, 56, 15)[:3] == ['', 'gultall:/m19b $', '']
            and cursor(im, B, len('gultall:/m19b $ '), 1)))
        type_text(g, PROBE + ' host\n')
        d.see('b-host-contracts', lambda im: 'CONSOLE CHECKS PASS' in read_b(im, 56, 15))
        type_text(g, 'ls /bin\n')
        d.see('b-scroll', lambda im: (
            'terminal' in read_b(im, 56, 15) and 'gultall:/m19b $' in read_b(im, 56, 15)
            and 'CONSOLE CHECKS PASS' not in read_b(im, 56, 15)))
        d.key('up')
        d.see('b-history-cursor', lambda im: any(
            text == 'gultall:/m19b $ ls /bin' and cursor(im, B, len(text), row)
            for row, text in enumerate(read_b(im, 56, 15))))
        d.key('esc')
        type_text(g, 'cat note\n')
        d.see('b-survivor', lambda im: 'persistent' in read_b(im, 56, 15))
        type_text(g, 'man true\n')
        d.see('b-man-plain-returned', lambda im: (
            'DESCRIPTION' in read_b(im, 56, 15)
            and any(text == 'gultall:/m19b $' and cursor(im, B, len(text) + 1, row)
                    for row, text in enumerate(read_b(im, 56, 15)))))
        type_text(g, 'exit\n')
        d.check('b-shell-exit', (B[0] + 1, B[1] + 1, DESKTOP))
        assert not any(token in g.text() for token in ('FATAL', 'USER_FAULT', 'recovery failed'))
        result.write_text(json.dumps(dict(
            passed=True, cpus=cpus, version='Milestone 19b', qemu=g.command,
            image_sha256=hashlib.sha256(image.read_bytes()).hexdigest(),
            a_geometry=[48, 11], b_original_geometry=[48, 11], b_resized_geometry=[56, 15],
            ascii_cells=len(letters), grayscale_colors=len(shades),
        ), indent=2) + '\n')
        print(f'M19b {cpus} CPU: real shell sessions, host controls and terminal scanout PASS')
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-build', type=Path, metavar='IMAGE')
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    args = parser.parse_args()
    if args.no_build:
        image = args.no_build.resolve()
    else:
        ROOT.mkdir(parents=True, exist_ok=True)
        os.environ['GULTALL_M19B_TESTS'] = '1'
        gultall.build()
        image = ROOT / 'terminal.img'
        shutil.copyfile(gultall.BUILD / 'gultall-fixture.img', image)
    for cpus in args.cpus or (1, 4):
        run(cpus, image)
