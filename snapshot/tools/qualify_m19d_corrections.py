#!/usr/bin/env python3
"""Observe mailbox draining and Demo animation before the first heartbeat."""
import argparse
import hashlib
import json
from pathlib import Path
import time

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m16 import mouse, pixel, rel
from qualify_m18a import ACTIVE, TEAL, Desktop
from qualify_m19b import A, PROMPT, signature
from qualify_m19d import BLANK, cursor, launch


def until(guest, name, predicate, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        image = read_ppm(guest.capture(name, display=1))
        if predicate(image):
            return image
        time.sleep(.01)
    raise AssertionError(f'{name} missed its {seconds:g}s deadline')


def dispatch(guest, desktop):
    launch(desktop, 142)
    first = len(PROMPT)
    desktop.check('terminal-window', (43, 45, ACTIVE))
    # The reviewed client's startup output can itself need another event.
    # Settle both images before the single-report portion of the test.
    desktop.move(100, 130)
    time.sleep(.15)
    desktop.move(110, 130)
    desktop.see('prompt', lambda im: cursor(im, A, first, 2))
    desktop.move(650, 475)
    time.sleep(.12)
    keys = 'ab' * 6
    started = time.monotonic()
    guest.qmp('input-send-event', {'device': 'display1', 'events': [
        {'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': key}}}
        for key in keys for down in (True, False)]})

    def echoed(image):
        cells = [signature(image, A, column, 2) for column in range(first, first + len(keys))]
        return (cursor(image, A, first + len(keys), 2)
                and all(cell == cells[index % 2] for index, cell in enumerate(cells))
                and cells[0] != cells[1] and BLANK not in cells)

    guest.wait(f'compositor: deadline-test keyboard report records {len(keys) * 2}', timeout=1.2)
    until(guest, 'single-report-echo', echoed, 1.2)
    return dict(keys=keys, records=len(keys) * 2, elapsed_ms=round((time.monotonic() - started) * 1000, 1))


def animation(guest, desktop):
    launch(desktop, 67)
    initial = desktop.see('animation-start', lambda im: pixel(im, 60, 112) in TEAL)
    background = pixel(initial, 60, 112)
    started = time.monotonic()
    until(guest, 'animation-without-input', lambda im: pixel(im, 60, 112) in TEAL - {background}, .9)
    quiet_ms = round((time.monotonic() - started) * 1000, 1)

    # Stay in the content area and alternate positions while observing a
    # separate solid area that changes only with the animation phase.
    desktop.move(96, 136)
    end = time.monotonic() + 1.1
    palettes, markers = set(), set()
    reports = 0
    while time.monotonic() < end:
        for _ in range(4):
            reports += 1
            mouse(guest, rel('x', 14 if reports % 2 else -14))
        frame = read_ppm(guest.capture('animation-during-input', display=1))
        palettes.add(pixel(frame, 60, 112))
        for x in (96, 110):
            if pixel(frame, x - 2, 134) == bytes.fromhex('eff5ff'):
                markers.add(x)
        # Take the next snapshot after the other pointer position.
        reports += 1
        mouse(guest, rel('x', 14 if reports % 2 else -14))
        frame = read_ppm(guest.capture('animation-during-input', display=1))
        palettes.add(pixel(frame, 60, 112))
        for x in (96, 110):
            if pixel(frame, x - 2, 134) == bytes.fromhex('eff5ff'):
                markers.add(x)

    assert palettes == TEAL, palettes
    assert markers == {96, 110}, markers
    return dict(quiet_phase_ms=quiet_ms, motion_reports=reports, palette_phases=len(palettes),
                observed_marker_positions=sorted(markers))


def run(cpus, case, image, root):
    guest = Guest(cpus, f'{cpus}-{case}', root=root, image=image, graphics=True,
                  debug_exit=False, ram=1024)
    try:
        guest.wait('compositor: maintenance delayed for deadline checks', timeout=60)
        guest.wait('init: desktop ready', timeout=60)
        start = time.monotonic()
        result = {'dispatch': dispatch, 'animation': animation}[case](guest, Desktop(guest))
        assert time.monotonic() - start < 8, 'scenario crossed the maintenance deadline'
        result.update(passed=True, cpus=cpus, case=case, qemu=guest.command,
                      image_sha256=hashlib.sha256(image.read_bytes()).hexdigest())
        (guest.directory / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print(f'{cpus} CPU {case}: PASS', flush=True)
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('--case', choices=('dispatch', 'animation'), action='append')
    parser.add_argument('--cpus', type=int, choices=(1, 4), action='append')
    parser.add_argument('--root', type=Path, default=gultall.BUILD / 'm19d' / 'corrections')
    args = parser.parse_args()
    for cpus in args.cpus or (1, 4):
        for case in args.case or ('dispatch', 'animation'):
            run(cpus, case, args.image.resolve(), args.root.resolve())
