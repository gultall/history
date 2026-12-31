#!/usr/bin/env python3
"""Exercise native ANSI output through two graphical shell sessions in QEMU."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m18a import DESKTOP, Desktop
from qualify_m19b import A, B, CELL_H, CELL_W, PROBE, PROMPT, cell_origin
from qualify_m19b import read_rows, signature, train, type_text

ROOT = gultall.BUILD / 'm19c'
VERSION = 'Milestone 19c'
BLACK = bytes.fromhex('000000')
GRAY = bytes.fromhex('aaaaaa')
RED = bytes.fromhex('ff5555')
DARK_RED = bytes.fromhex('aa0000')
BLUE = bytes.fromhex('0000aa')
GREEN = bytes.fromhex('00aa00')
BRIGHT_GREEN = bytes.fromhex('55ff55')
YELLOW = bytes.fromhex('ffff55')
MAGENTA = bytes.fromhex('aa00aa')


def bar(image, origin, column, row, color):
    x, y = cell_origin(origin, column, row)
    return all(pixel(image, i, y + dy) == color
               for i in range(x, x + CELL_W) for dy in (CELL_H - 2, CELL_H - 1))


def styled(image, origin, column, row, background, foreground):
    glyph = signature(image, origin, column, row)
    colors = {glyph[i:i + 3] for i in range(0, len(glyph), 3)}
    return background in colors and foreground in colors and len(colors) > 2


def mask(glyph, background):
    return [glyph[i:i + 3] != background for i in range(0, len(glyph), 3)]


def run(cpus, image, version=VERSION, root=ROOT):
    g = Guest(cpus, f'{cpus}-ansi', root=root, image=image, graphics=True, debug_exit=False, ram=1024)
    result = g.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        g.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(g.capture('version', display=0), version, 181)
        g.wait('init: desktop ready', timeout=60)
        d = Desktop(g)
        assert (d.width, d.height) == (1280, 800)

        def launch():
            d.menu()
            d.click(25, d.app_y(0))

        def command(text):
            type_text(g, text + '\n')

        launch()
        initial = d.see('a-prompt', lambda im: (
            bar(im, A, len(PROMPT), 2, GRAY)
            and styled(im, A, 0, 2, BLACK, BRIGHT_GREEN)))
        d.move(550, 560)
        command(PROBE + ' glyphs')
        glyphs = d.see('regular-glyphs', lambda im: train(im) is not None)
        letters = train(glyphs)
        regular_s = next(glyph for glyph, ch in letters.items() if ch == 'S')
        letters.update({signature(initial, A, i, 2): ch for i, ch in enumerate('gultall')})
        assert read_rows(glyphs, letters, A, 48, 11)[2] == PROMPT + PROBE + ' glyphs'

        def rows_a(im, columns=48):
            return read_rows(im, letters, A, columns, 11)

        def rows_b(im):
            return read_rows(im, letters, B, 48, 11)

        command('ansidemo controls')
        controls = d.see('cursor-controls-and-erase', lambda im: (
            rows_a(im)[0] == ' ' * 9 + 'Z' and rows_a(im)[1] == ' ' * 5 + 'BCXY  !'
            and rows_a(im)[3] == 'ANSI controls complete' and rows_a(im)[5] == 'gultall:/ $'))
        assert 'discard' not in ''.join(rows_a(controls))

        command('ansidemo cursor')
        hidden = d.see('cursor-hidden', lambda im: (
            rows_a(im)[0] == 'hidden cursor' and bar(im, A, 1, 1, BLACK)))
        shown = d.see('cursor-restored', lambda im: bar(im, A, 1, 1, GRAY))
        assert signature(hidden, A, 1, 1) == signature(shown, A, 1, 1)
        d.see('cursor-demo-returned', lambda im: 'ANSI cursor complete' in rows_a(im)
              and 'gultall:/ $' in rows_a(im))

        command(PROBE + ' ansi-screen')
        d.see('styled-wrap-and-partial-csi', lambda im: (
            styled(im, A, 47, 0, BLUE, RED) and styled(im, A, 3, 1, BLUE, RED)
            and bar(im, A, 2, 3, BRIGHT_GREEN)))
        # The original 48-column wrap becomes 40 + 12. The erased background,
        # hidden cursor and pending parser fragment also survive the resize.
        d.drag(552, 328, 472, 328)
        resized = d.see('styled-cells-after-narrowing', lambda im: (
            styled(im, A, 39, 0, BLUE, RED) and styled(im, A, 11, 1, BLUE, RED)
            and bar(im, A, 12, 1, BLACK) and bar(im, A, 2, 3, BRIGHT_GREEN)))
        assert signature(resized, A, 0, 3) == BRIGHT_GREEN * (CELL_W * (CELL_H - 2))

        launch()
        d.see('b-default-prompt', lambda im: bar(im, (93, 121), len(PROMPT), 2, GRAY))
        d.drag(149, 105, 674, 105)
        d.move(550, 560)
        command('ansidemo split')
        split = d.see('split-sgr-and-malformed-recovery', lambda im: (
            styled(im, B, 0, 0, BLUE, RED) and rows_b(im)[0][5:] == ' normal'
            and rows_b(im)[1] == 'ANSI recovery complete'))
        assert mask(signature(split, B, 0, 0), BLUE) != mask(regular_s, BLACK)
        assert signature(split, A, 0, 0) == signature(resized, A, 0, 0)

        d.click(58, 50)
        d.move(550, 560)
        d.key('a')
        d.see('a-csi-finished-and-shell-recovered', lambda im: (
            styled(im, A, 0, 5, BLACK, GREEN)
            and any(row == 'gultall:/ $' and bar(im, A, len(PROMPT), i, GRAY)
                    for i, row in enumerate(rows_a(im, 40)))
            and signature(im, B, 0, 0) == signature(split, B, 0, 0)))

        command('ansidemo scroll')
        d.see('scrolled-attributes', lambda im: (
            any(row.startswith('ANSI scroll complete') for row in rows_a(im, 40))
            and any(styled(im, A, 0, i, BLUE, YELLOW) for i in range(11))
            and any(styled(im, A, 0, i, MAGENTA, GREEN) for i in range(11))))
        command(PROBE + ' geometry')
        d.see('a-resized-geometry', lambda im: 'GEOM 40 X 11' in rows_a(im, 40))

        command('mkdir /ansi')
        command('cd /ansi')
        command('write note persistent')
        command('cat notx\be')
        d.see('filesystem-and-destructive-edit', lambda im: (
            'persistent' in rows_a(im, 40) and 'gultall:/ansi $ cat note' in rows_a(im, 40)))
        d.key('up')
        d.see('history-recall', lambda im: rows_a(im, 40).count('gultall:/ansi $ cat note') == 2)
        d.key('esc')

        command('man terminal')
        pager = d.see('rich-pager', lambda im: bar(im, A, 0, 10, BLUE))
        assert BLUE in {pixel(pager, *cell_origin(A, i, 10)) for i in range(40)}
        d.key('q')
        d.see('rich-pager-returned', lambda im: any(
            row == 'gultall:/ansi $' and bar(im, A, len('gultall:/ansi $ '), i, GRAY)
            for i, row in enumerate(rows_a(im, 40))))

        d.click(676, 108)
        d.move(550, 560)
        command(PROBE + ' geometry')
        d.see('b-unchanged-geometry', lambda im: 'GEOM 48 X 11' in rows_b(im))
        command(PROBE + ' host')
        d.see('plain-host-regression', lambda im: 'CONSOLE CHECKS PASS' in rows_b(im))
        command(PROBE + ' ansi-host')
        d.see('ansi-host-fifo-contract', lambda im: 'ANSI HOST CHECKS PASS' in rows_b(im))
        command(PROBE + ' ansi-clear')
        d.see('native-clear-preserves-parser-and-style', lambda im: (
            styled(im, B, 0, 0, BLUE, DARK_RED) and bar(im, B, 5, 0, BLACK)))
        command('clear')
        d.see('native-clear', lambda im: (
            rows_b(im)[:3] == ['', 'gultall:/ $', ''] and bar(im, B, len(PROMPT), 1, GRAY)))
        command('exit')
        d.check('b-shell-exit', (B[0] + 1, B[1] + 1, DESKTOP))
        d.click(456, 50)
        d.check('a-window-close', (A[0] + 1, A[1] + 1, DESKTOP))
        assert not any(token in g.text() for token in ('FATAL', 'USER_FAULT', 'recovery failed'))

        result.write_text(json.dumps(dict(
            passed=True, cpus=cpus, version=version, qemu=g.command,
            image_sha256=hashlib.sha256(image.read_bytes()).hexdigest(),
            a_geometry=[40, 11], b_geometry=[48, 11],
            ascii_cells=len(set(letters.values())),
        ), indent=2) + '\n')
        print(f'{version}, {cpus} CPU: ANSI scanout, reflow, isolated sessions and shell recovery PASS')
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-build', type=Path, metavar='IMAGE')
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    parser.add_argument('--version', default=VERSION)
    parser.add_argument('--root', type=Path, default=ROOT)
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
        run(cpus, image, args.version, args.root)
