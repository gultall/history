#!/usr/bin/env python3
"""Verify stock and customized prompts on the native framebuffer shell."""
import argparse
from pathlib import Path
from time import monotonic, sleep

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m13a import type_text
from terminal_pixels import cell, glyph

ROOT = gultall.BUILD / 'shell-prompt'


def prompt(guest, name, prefix, suffix, color=7, bold=False):
    expected = [glyph(ord(c), bold, color) for c in prefix]
    expected.extend(glyph(ord(c)) for c in suffix)
    end = monotonic() + 10
    while monotonic() < end:
        width, height, pixels = read_ppm(guest.capture(name))
        if any(all(cell(width, pixels, col, row) == character
                   for col, character in enumerate(expected))
               for row in range(height // 16)):
            return
        sleep(.03)
    raise AssertionError(f'Expected prompt {prefix + suffix!r} in {name}')


def run(image):
    guest = Guest(4, 'framebuffer', keyboards=0, ps2=True, hpet=False, root=ROOT,
                  image=image, debug_exit=False, ram=1024)
    try:
        guest.wait('gultall:/ $ ', timeout=60)
        prompt(guest, 'stock', 'gultall', ':/ $ ', color=10)
        assert '\x1b[0;92mgultall\x1b[0m:/ $ ' in guest.text(raw=True)
        count = guest.text().count('gultall:/ $ ')
        type_text(guest, 'mkdir /src\n')
        guest.wait('gultall:/ $ ', count=count+1)
        type_text(guest, 'cd /src\n')
        guest.wait('gultall:/src $ ')
        prompt(guest, 'cwd', 'gultall', ':/src $ ', color=10)

        config = ('{"version":1,"prompt":[{"text":"work {{box}}","foreground":"bright-cyan",'
                  '"bold":true},{"text":":{cwd} $ "}]}')
        count = guest.text().count('gultall:/src $ ')
        type_text(guest, f"write /etc/shell.jsonc '{config}'\n")
        guest.wait('gultall:/src $ ', count=count+1)
        prompt(guest, 'running-shell-keeps-snapshot', 'gultall', ':/src $ ', color=10)

        type_text(guest, 'exit\n')
        guest.wait('work {box}\x1b[0m:/ $ ')
        prompt(guest, 'custom', 'work {box}', ':/ $ ', color=14, bold=True)
        count = guest.text().count('work {box}\x1b[0m:/ $ ')
        type_text(guest, 'echo draft\n')
        guest.wait('work {box}\x1b[0m:/ $ ', count=count+1)
        guest.tap('up')
        prompt(guest, 'custom-history', 'work {box}', ':/ $ echo draft', color=14, bold=True)
        guest.tap('esc')

        count = guest.text().count('work {box}\x1b[0m:/ $ ')
        type_text(guest, 'write /etc/shell.jsonc invalid\n')
        guest.wait('work {box}\x1b[0m:/ $ ', count=count+1)
        type_text(guest, 'exit\n')
        guest.wait('shell: shell.jsonc (using built-in prompt): error -74')
        prompt(guest, 'invalid-fallback', 'gultall', ':/ $ ')
        assert guest.text().count('shell: shell.jsonc (using built-in prompt)') == 1
        print('Shell prompt: framebuffer colors, cwd, startup snapshot, history and fallback PASS')
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-build', type=Path, metavar='IMAGE')
    args = parser.parse_args()
    if args.no_build:
        image = args.no_build.resolve()
    else:
        gultall.build()
        image = gultall.BUILD / 'gultall-fixture.img'
    run(image)
