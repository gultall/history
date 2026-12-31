#!/usr/bin/env python3
"""Exercise Calculator's launcher, input and visible results on an installed guest."""
import argparse
from pathlib import Path

from gultall import ROOT
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import opaque_points
from m36_launcher import active_origin, launch_program, launcher
from qualify_m34d import boot
from qualify_m36a import ALICE, close_welcome

BAR = bytes.fromhex('282f3a')
BLUE = bytes.fromhex('346aa7')
INK = bytes.fromhex('f2f5f9')
ERROR = bytes.fromhex('ffaaaa')
ICON = opaque_points(ROOT / 'config/icons/calculator.png')


def exercise(guest):
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    launch_program(screen, ICON, 'calculator-in-programs')
    screen.move(790, screen.top - 15)

    def current_origin(im):
        loc = active_origin(im, BAR)
        if loc is not None and pixel(im, loc[0] + 8, loc[1] + 34) == BLUE:
            return loc
        return None

    x, y = current_origin(screen.see('basic', current_origin))

    def click(col, row):
        screen.click(x + col, y + row)
        screen.move(790, screen.top - 15)

    def output(im):
        return region(im, x + 6, y + 94, 452, 29)

    def has_color(raw, color):
        return any(raw[i:i+3] == color for i in range(0, len(raw), 3))

    def expect(name, signature):
        return screen.see(name, lambda im: output(im) == signature)

    def literal(value):
        # Wait for the clear to reach scanout before testing the next result.
        screen.key('esc')
        expect('clear-for-literal', zero)
        type_text(guest, value)
        screen.key('ret')
        return output(screen.see(f'literal-{value}', lambda im: has_color(output(im), INK)
                                 and output(im) != zero))

    zero = output(screen.see('initial-zero', lambda im: has_color(output(im), INK)))
    nine = literal('9')
    half = literal('0.5')
    forty_two = literal('42')
    eighty_four = literal('84')
    assert len({zero, nine, half, forty_two, eighty_four}) == 5

    screen.key('esc')
    expect('cleared-basic', zero)
    click(60, 146)  # Pointer input: 7
    guest.key('shift', True, display=1)
    screen.key('equal')  # Keyboard input: +
    guest.key('shift', False, display=1)
    screen.key('2')
    click(284, 273)  # Pointer input: =
    expect('basic-mixed-input-9', nine)

    screen.key('esc')
    type_text(guest, '7/0')
    screen.key('ret')
    screen.see('division-by-zero', lambda im: has_color(output(im), ERROR))
    click(283, 316)
    expect('division-error-cleared-by-pointer', zero)

    screen.key('f3')
    screen.check('scientific-degrees', (x + 160, y + 34, BLUE), (x + 10, y + 132, BLUE))
    click(42, 179)  # sin(
    type_text(guest, '30')
    screen.chord('shift', '0')  # )
    screen.key('ret')
    expect('sin-30-degrees', half)
    screen.key('f5')
    screen.check('scientific-radians', (x + 239, y + 132, BLUE))

    screen.key('f4')
    screen.check('programmer-decimal', (x + 312, y + 34, BLUE), (x + 240, y + 132, BLUE))
    click(399, 141)
    screen.check('programmer-hexadecimal', (x + 352, y + 132, BLUE))
    screen.key('2')
    click(42, 175)  # A
    click(284, 141)  # Convert the unevaluated hexadecimal literal to decimal.
    expect('hex-2a-converted-to-42', forty_two)
    click(268, 262)  # <<
    screen.key('1')
    screen.key('ret')
    expect('42-shifted-left-to-84', eighty_four)

    click(15, 12)  # App
    click(25, 35)  # Exit
    screen.see('app-exit-closed-calculator', lambda im: active_origin(im, BAR) is None)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path, help='two-account enrolled fixture')
    parser.add_argument('output', type=Path, help='fresh directory for disposable disk and captures')
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    parser.add_argument('--version-label', default='Milestone 36f')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    with boot(disk, output, 'desktop', args.accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        label_pixels(guest.capture('version', display=0), args.version_label, 181)
        sign_in(guest, *ALICE, 1001, 1)
        exercise(guest)
    print(f'{args.accel}: splash, Programs launcher, three modes, mixed input, '
          'error recovery and App Exit passed.')


if __name__ == '__main__':
    main()
