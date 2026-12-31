#!/usr/bin/env python3
"""Observe TrueType rendering and version pixels from a real desktop client."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import time

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m18a import DESKTOP, Desktop

ROOT = gultall.BUILD / 'm19a'
BG = bytes.fromhex('161d28')
ACCENT = bytes.fromhex('7fcdd0')
FG = bytes.fromhex('edf1f5')
CLIENT_X, CLIENT_Y = 37, 65


def scan_line(image, start, end, color, left=0, right=248):
    allowed = {
        bytes((fg * a + bg * (255 - a) + 127) // 255 for fg, bg in zip(color, BG))
        for a in range(256)
    }
    points = []
    colors = set()
    for y in range(start, end):
        for x in range(left, right):
            value = pixel(image, CLIENT_X + x, CLIENT_Y + y)
            assert value in allowed, f'unexpected text pixel at {x},{y}: {value.hex()}'
            if value != BG:
                points.append((x, y))
                colors.add(value)
    assert len(points) >= 20 and len(colors - {color}) >= 8
    return dict(pixels=len(points), shades=len(colors),
                bounds=[min(x for x, _ in points), min(y for _, y in points),
                        max(x for x, _ in points), max(y for _, y in points)])


def region(image, x, y, width, height):
    image_width, _, rgb = image
    return b"".join(rgb[(row * image_width + x) * 3:(row * image_width + x + width) * 3]
                    for row in range(y, y + height))


def specimen(image):
    return region(image, CLIENT_X, CLIENT_Y + 29, 248, 104)


def run(cpus, image, profile):
    probe = profile == 'errors'
    guest = Guest(cpus, f'{profile}-{cpus}', root=ROOT, image=image,
                  graphics=True, debug_exit=False)
    result = guest.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 19a', 181)
        guest.wait('init: desktop ready', timeout=60)
        if profile == 'fallback':
            guest.wait('compositor: chrome font fallback -2')
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(2))
        scanout = desktop.check('font-demo-default', (CLIENT_X, CLIENT_Y, BG))
        if probe:
            # Stay idle past the compositor's five-second lease before using
            # the same window and picker coordinates.
            time.sleep(6)
            desktop.check('font-demo-after-idle', (CLIENT_X, CLIENT_Y, BG))
        panel = bytes.fromhex('2c394a')
        first_y = CLIENT_Y + 24
        desktop.click(CLIENT_X + 100, CLIENT_Y + 14)
        desktop.check('font-picker-open', (CLIENT_X + 9, first_y + 24, panel),
                      (CLIENT_X + 9, first_y + 43, panel))
        desktop.click(CLIENT_X + 100, first_y + 26)
        desktop.move(310, 240)
        mono = desktop.see('font-demo-mono', lambda im: (
            pixel(im, CLIENT_X + 8, first_y + 4) == BG and specimen(im) != specimen(scanout)))
        lines = [
            scan_line(mono, 29, 48, ACCENT), scan_line(mono, 49, 74, FG),
            scan_line(mono, 76, 111, FG), scan_line(mono, 112, 133, ACCENT),
        ]
        for line, baseline in zip(lines[1:3], (69, 104)):
            assert line['bounds'][1] < baseline < line['bounds'][3]
        assert lines[2]['bounds'][3] - lines[2]['bounds'][1] > lines[1]['bounds'][3] - lines[1]['bounds'][1]
        missing = scan_line(mono, 112, 133, ACCENT, left=87, right=98)
        if probe:
            checks = scan_line(mono, 133, 148, FG, left=146)
            desktop.click(CLIENT_X + 100, CLIENT_Y + 14)
            desktop.click(CLIENT_X + 100, first_y + 64)
            desktop.move(310, 240)
            error_tint = bytes.fromhex('f69c9c')
            error_shades = {
                bytes((fg * a + bg * (255 - a) + 127) // 255 for fg, bg in zip(error_tint, BG))
                for a in range(64, 256)
            }
            failed = desktop.see('font-picker-invalid-kept-current', lambda im: (
                pixel(im, CLIENT_X + 8, first_y + 4) == BG
                and any(pixel(im, CLIENT_X + x, CLIENT_Y + y) in error_shades
                        for x in range(12, 140) for y in range(134, 148))))
            assert specimen(failed) == specimen(mono)
        else:
            checks = None
        desktop.click(CLIENT_X + 100, CLIENT_Y + 14)
        desktop.click(CLIENT_X + 100, first_y + 44)
        desktop.move(310, 240)
        named_sans = desktop.see('font-demo-sans-by-name', lambda im: (
            specimen(im) == specimen(scanout)
            and region(im, CLIENT_X + 8, CLIENT_Y + 5, 224, 19)
            != region(scanout, CLIENT_X + 8, CLIENT_Y + 5, 224, 19)))
        desktop.click(CLIENT_X + 100, CLIENT_Y + 14)
        desktop.click(CLIENT_X + 100, first_y + 9)
        desktop.move(310, 240)
        desktop.see('font-demo-default-restored', lambda im: (
            specimen(im) == specimen(named_sans)
            and region(im, CLIENT_X + 8, CLIENT_Y + 5, 224, 19)
            == region(scanout, CLIENT_X + 8, CLIENT_Y + 5, 224, 19)))
        desktop.click(274, 49)
        desktop.check('font-demo-closed', (CLIENT_X, CLIENT_Y, DESKTOP))
        assert not any(token in guest.text() for token in ('USER_FAULT', 'FATAL'))
        observed = dict(
            cpus=cpus, passed=True, profile=profile, qemu=guest.command,
            image_sha256=hashlib.sha256(image.read_bytes()).hexdigest(),
            default_specimen=hashlib.sha256(specimen(scanout)).hexdigest(),
            window_title=hashlib.sha256(region(scanout, 43, 46, 150, 14)).hexdigest(),
            lines=lines, missing=missing, guest_check_marker=checks,
        )
        result.write_text(json.dumps(observed, indent=2) + '\n')
        print(f'M19a {profile}, {cpus} CPU: splash, font selection and scanout PASS')
        return observed
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-build', type=Path, metavar='IMAGE')
    parser.add_argument('--probe', action='store_true', help='expect the guest error checks')
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    args = parser.parse_args()
    if args.no_build:
        for cpus in args.cpus or (1, 4):
            run(cpus, args.no_build.resolve(), 'errors' if args.probe else 'normal')
    else:
        ROOT.mkdir(parents=True, exist_ok=True)
        observations = {}
        for profile, override in (
            ('errors', None), ('override', '/usr/fonts/JetBrainsMonoNL-Regular.ttf'),
            ('fallback', '/usr/fonts/missing.ttf'), ('normal', None),
        ):
            env = {**os.environ, "GULTALL_LEGACY_DESKTOP_PROBES": "1", "GULTALL_M19A_TESTS": str(int(profile == 'errors'))}
            if override:
                config = ROOT / f'{profile}.jsonc'
                config.write_text(json.dumps(dict(version=1, font=override)))
                env['GULTALL_COMPOSITOR_CONFIG'] = str(config)
            gultall.call(["python3", gultall.ROOT / "tools/gultall.py", "build"], env=env)
            image = ROOT / f'{profile}.img'
            shutil.copyfile(gultall.BUILD / 'gultall-fixture.img', image)
            cpus_to_run = args.cpus or ((1, 4) if profile == 'normal' else (4,))
            for cpus in cpus_to_run:
                observations[profile] = run(cpus, image, profile)
        assert len({item['window_title'] for item in observations.values()}) == 3
        assert len({item['default_specimen'] for item in observations.values()}) == 1
        print('M19a compositor override and bitmap fallback preserve the application default')
