#!/usr/bin/env python3
"""Verify Editor and Terminal render a configured personal TrueType face."""
import argparse
from functools import lru_cache
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from gultall import ROOT, acl_value
from qualify_m19b import type_text
from qualify_m19c import BRIGHT_GREEN
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot, data_snapshot
from qualify_m36a import ALICE, close_welcome
from qualify_m36e import native

SAMPLE = 'AgjQ283WolMX'
TARGET = ROOT / 'vendor/dejavu-sans/DejaVuSansMono.ttf'
DEFAULT = ROOT / 'vendor/jetbrains-mono/JetBrainsMonoNL-Regular.ttf'
HEIGHT = 22


def seed(image, out, invalid):
    data = data_snapshot(image, out, 'settings-data.img')
    home = f'/home/{ALICE[0]}'
    acl = out / 'file.acl'
    native(data, f'ea_get -f {acl} {home} trusted.gultall.acl')
    owner = acl.read_bytes()[4:20]
    listing = native(data, f'ls -p {home}')
    if not any(entry.endswith(b'/etc//') for entry in listing.splitlines()):
        native(data, f'mkdir {home}/etc', write=True)
    acl.write_bytes(acl_value(False, 0o600, owner))
    regular = 'DejaVuSerif.ttf' if invalid else TARGET.name
    for app, extra in (('editor', '  "tab_width": 8\n'),
                       ('terminal', '  "bold_font": "/usr/fonts/DejaVuSansMono-Bold.ttf"\n'
                        if not invalid else '  "bold_font": "/missing.ttf"\n')):
        source = out / f'{app}.jsonc'
        source.write_text(f'{{\n  // Personal face\n  "font": "/usr/fonts/{regular}",\n{extra}}}\n')
        destination = f'{home}/etc/{app}.jsonc'
        native(data, f'write "{source}" {destination}', write=True)
        native(data, f'ea_set -f "{acl}" {destination} trusted.gultall.acl', write=True)
    replace_partition(image, layout(image).parts[-1], data)


@lru_cache
def reference(path):
    face = ImageFont.truetype(str(path), 16)
    advance = round(face.getlength('M'))
    width = len(SAMPLE) * advance
    mask = Image.new('L', (width, HEIGHT))
    draw = ImageDraw.Draw(mask)
    for column, char in enumerate(SAMPLE):
        draw.text((column * advance, 16), char, font=face, fill=255, anchor='ls')
    return width, {index for index, ink in enumerate(mask.tobytes()) if ink >= 115}


def match(image, origin, rows, expected, threshold):
    x, y = origin
    observed = region(image, x + 6, y + rows.start, len(SAMPLE) * 10, len(rows) + HEIGHT - 1)
    width = len(SAMPLE) * 10
    intensity = observed[::3]
    def score(path):
        size, wanted = reference(path)
        assert size == width
        best = 0
        for row in range(len(rows)):
            cropped = intensity[row * width:(row + HEIGHT) * width]
            present = {index for index, value in enumerate(cropped) if value >= threshold}
            best = max(best, len(wanted & present) / len(wanted | present))
        return best
    wanted, other = (expected, DEFAULT if expected == TARGET else TARGET)
    preferred = score(wanted)
    return preferred >= .64 and preferred - score(other) >= .065


def run(system, enrolled, out, accel, invalid):
    from qualify_m36g import AppearanceDesktop, TEAL

    out.mkdir(parents=True)
    disk = boot_image(system, enrolled, out, installed_mode=True)
    seed(disk, out, invalid)
    with boot(disk, out, 'desktop', accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        sign_in(guest, *ALICE, 1001, 1)
        screen = AppearanceDesktop(guest, TEAL)
        close_welcome(guest, screen, 'welcome')
        expected = DEFAULT if invalid else TARGET
        location = (93, 121)
        screen.launch('editor', *location)
        type_text(guest, SAMPLE)
        screen.move(790, screen.top - 12)
        screen.see('editor-font', lambda im: match(im, location, range(21, 32), expected, 125))
        at = (149, 177)
        screen.launch('terminal', *at)
        screen.see('terminal-prompt', lambda im: region(
            im, at[0] + 6, at[1] + 29, 300, 110).count(BRIGHT_GREEN) > 16)
        type_text(guest, 'echo ' + SAMPLE + '\n')
        screen.move(790, screen.top - 12)
        screen.see('terminal-font', lambda im: match(im, at, range(32, 145), expected, 85))
        assert 'USER_FAULT' not in guest.text()
    print(f'{accel}: both apps rendered the {"shipped fallback" if invalid else "personal DejaVu Sans Mono"} face.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--invalid', action='store_true', help='verify proportional and missing font fallback')
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel, args.invalid)
