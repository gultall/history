#!/usr/bin/env python3
"""Exercise native graphics lifetimes, deadlines and a split real mouse report."""
import argparse
import hashlib
import json
import os
import re

import gultall
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m16 import (PANEL, CLICKED, PROMPT, TIP, WHITE, button, capture_when,
                         mouse, pixel, rel)


def device(guest, qdev):
    for bus in guest.qmp('query-pci'):
        for dev in bus['devices']:
            if dev['qdev_id'] == qdev:
                location = bus['bus'] << 16 | dev['slot'] << 11 | dev['function'] << 8
                return f'/dev/graphics-{location:06x}'
    raise ValueError(f'QEMU adapter missing: {qdev}')


def split(guest):
    type_text(guest, '/tests/graphics_probe arm\n')
    guest.wait(PROMPT, count=2)
    mouse(guest, rel('x', 22), button(True))
    guest.wait('M16 diagnostic paused stage=1')
    guest.type('pointerdemo\n')
    guest.wait('pointerdemo: move or click')
    guest.wait('M16 split report resynchronized with held button')
    initial = capture_when(guest, 'split-report', lambda image:
        pixel(image, image[0]//2, image[1]//2) == TIP and
        pixel(image, image[0]//4+8, image[1]//4+8) == PANEL)
    width, height, _ = initial
    mouse(guest, button(False), rel('x', -18))
    capture_when(guest, 'fresh-motion', lambda image:
        pixel(image, width//2-18+2, height//2+10) == WHITE and
        pixel(image, width//4+8, height//4+8) == PANEL)
    mouse(guest, button(True))
    capture_when(guest, 'fresh-click', lambda image:
        pixel(image, width//4+8, height//4+8) == CLICKED)
    mouse(guest, button(False))
    guest.tap('esc', display=1)
    guest.wait(PROMPT, count=3)


def funding_results(serial):
    rows = []
    for line in serial.splitlines():
        _, marker, record = line.partition('GRAPHICS funding budget=')
        if marker:
            fields = re.fullmatch(
                r'(\d+) errno=(-?\d+) free-frames=(\d+)->(\d+) live-slots=(\d+)->(\d+)',
                record)
            assert fields, line
            budget, errno, frames_before, frames_after, slots_before, slots_after = map(int, fields.groups())
            assert (budget, errno) == (len(rows), -12), line
            assert (frames_before, slots_before) == (frames_after, slots_after), line
            rows.append(dict(budget=budget, errno=errno, free_frame_delta=frames_after-frames_before,
                             live_slot_delta=slots_after-slots_before))
    successes = re.findall(r'^GRAPHICS funding sweep PASS failure-sites=(\d+)$',
                           serial, re.MULTILINE)
    assert rows and successes == [str(len(rows))], (rows, successes)
    return rows


def leases(guest):
    split(guest)
    a, b = device(guest, 'display1'), device(guest, 'display2')
    type_text(guest, f'/tests/graphics_probe_rust {a}\n')
    guest.wait('GRAPHICS Rust PASS')
    guest.wait(PROMPT, count=4)
    type_text(guest, f'/tests/graphics_probe leases {a} {b}\n')
    for marker, name, color in [
        ('new lease frame ready', 'new-lease', '199344'),
        ('stale open retired', 'stale-close', '199344'),
        ('second new lease frame ready', 'new-lease-second', '4389c1'),
    ]:
        guest.wait(f'GRAPHICS {marker}')
        capture_when(guest, name, lambda image: pixel(image, 0, 0) == bytes.fromhex(color))
        guest.tap('spc')
    guest.wait('GRAPHICS C PASS release-at-zero-free=1')
    guest.wait(PROMPT, count=5)
    for marker in [
        'GRAPHICS descriptors/shared-open PASS',
        'GRAPHICS same-open order/independent adapter PASS',
        'GRAPHICS VM guard released before device wait PASS',
        'GRAPHICS cancelled present and last-close recovery PASS',
    ]:
        assert marker in guest.text(), marker
    assert 'USER_FAULT' not in guest.text()
    type_text(guest, f'/tests/graphics_probe crash {a}\n')
    guest.wait('GRAPHICS intentional foreground fault', expected_fault=True)
    guest.wait(PROMPT, count=6, expected_fault=True)
    assert guest.text().count('USER_FAULT') == 1
    guest.type('pointerdemo\n')
    guest.wait('pointerdemo: move or click', count=2, expected_fault=True)
    mouse(guest, rel('x', 5))
    guest.wait('pointerdemo: pointer source=', count=2, expected_fault=True)
    guest.tap('esc', display=1)
    guest.wait(PROMPT, count=7, expected_fault=True)


def refresh(guest):
    path = device(guest, 'display1')
    type_text(guest, f'/tests/graphics_probe refresh {path}\n')
    guest.wait(PROMPT, count=2)
    guest.type('pointerdemo\n')
    guest.wait('pointerdemo: move or click')
    initial = capture_when(guest, 'before-refresh', lambda image:
        pixel(image, image[0]//2, image[1]//2) == TIP)
    assert 'pointerdemo: display refreshed' not in guest.text()
    x, y = initial[0]//2, initial[1]//2
    card = (initial[0]//4+8, initial[1]//4+8)
    # Invalidate the lease during the real transfer caused by this report.
    mouse(guest, rel('x', 22), button(True))
    guest.wait('pointerdemo: display refreshed')
    assert guest.text().index('pointerdemo: pointer source=') < guest.text().index('pointerdemo: display refreshed')
    capture_when(guest, 'refreshed', lambda image:
        pixel(image, x+22, y) == TIP and pixel(image, *card) == CLICKED)
    mouse(guest, button(False), rel('x', -9))
    capture_when(guest, 'refresh-motion', lambda image:
        pixel(image, x+13, y) == TIP and pixel(image, *card) == CLICKED)
    mouse(guest, button(True))
    capture_when(guest, 'refresh-click', lambda image: pixel(image, *card) == PANEL)
    mouse(guest, button(False))
    guest.tap('esc', display=1)
    guest.wait(PROMPT, count=3)
    assert 'pointerdemo: presentation or input: error' not in guest.text()


def faults(guest, variant):
    type_text(guest, f'/tests/graphics_probe {variant} {device(guest, "display1")}\n')
    guest.wait(f'GRAPHICS {variant} ABI PASS')
    guest.wait(PROMPT, count=2)
    expected = ('offline reason=-5 quiesced=true DMA-retained-bytes=0'
                if variant == 'malformed' else 'offline reason=-110 quiesced=false DMA-retained-bytes=')
    guest.wait(expected)
    if variant == 'timeout':
        line = next(line for line in guest.text().splitlines() if expected in line)
        assert int(line.rsplit('=', 1)[-1]) > 4 * 4096
    guest.type('echo restored\n')
    guest.wait('hrestored\n')
    guest.wait(PROMPT, count=3)


def run(cpus, variant):
    extra = ('virtio-gpu-pci,id=display2,xres=160,yres=120,rombar=0',) if variant == 'leases' else ()
    guest = Guest(cpus, f'{cpus}-{variant}', root=gultall.BUILD/'m16',
                  graphics=True, debug_exit=False, graphics_size=(160,120), extra_devices=extra, ram=256)
    result = guest.directory/'result.json'
    result.unlink(missing_ok=True)
    try:
        guest.wait(PROMPT, timeout=60)
        if variant == 'leases':
            leases(guest)
        elif variant == 'refresh':
            refresh(guest)
        else:
            faults(guest, variant)
        serial = guest.text()
        assert all(s not in serial for s in ('GRAPHICS C FAIL', 'GRAPHICS Rust FAIL', 'FATAL'))
        assert serial.count('USER_FAULT') == int(variant == 'leases')
        result.write_text(json.dumps(dict(cpus=cpus, variant=variant, command=guest.command,
                                          image_sha256=hashlib.sha256((gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest(),
                                          funding=funding_results(serial) if variant == 'leases' else None,
                                          success=True), indent=2)+'\n')
        print(f'{cpus} CPU {variant}: PASS')
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--cpus', type=int, choices=[1,4], action='append')
    cases = ('leases', 'refresh', 'malformed', 'timeout')
    parser.add_argument('--case', choices=cases, action='append')
    args = parser.parse_args()
    if not args.no_build:
        os.environ['GULTALL_M16_TESTS'] = '1'
        gultall.build()
    for cpus in args.cpus or (1,4):
        for variant in args.case or cases:
            run(cpus, variant)
