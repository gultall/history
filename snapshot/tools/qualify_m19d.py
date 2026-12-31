#!/usr/bin/env python3
"""Measure graphical echo and inspect M19d frame-stage records in QEMU."""
import argparse
import json
import math
from pathlib import Path
import re
import statistics
import time

import gultall
from measure_m19b_echo import measure
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m18a import KEY_MARK, TEAL, Desktop
from qualify_m19b import A, CELL_H, CELL_W, PROMPT, signature
from qualify_m19c import BLACK, GRAY, bar

BLANK = BLACK * (CELL_W * (CELL_H - 2))


def cursor(image, origin, column, row):
    return bar(image, origin, column, row, GRAY)


def distribution(values):
    assert values, 'no samples'
    return dict(samples=len(values), median=statistics.median(values),
                p95=sorted(values)[math.ceil(len(values) * .95) - 1])


def trace_since(guest, offset):
    records = []
    for line in guest.text()[offset:].splitlines():
        match = re.fullmatch(r'M19d (receipt|delivery|commit|clone|frame) (.+)', line)
        if match:
            kind, fields = match.groups()
            records.append((kind, fields.split()))
    return records


def frames(records):
    return [list(map(int, fields)) for kind, fields in records if kind == 'frame']


def launch(desktop, index):
    desktop.menu()
    desktop.click(25, desktop.app_y(index))


def availability(desktop, column):
    return desktop.see('terminal-echo', lambda image: (
        cursor(image, A, column + 1, 2) and signature(image, A, column, 2) != BLANK))


def burst(cpus, image, root):
    guest = Guest(cpus, f'{cpus}-burst', root=root, image=image, graphics=True,
                  debug_exit=False, ram=1024)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 19d', 181)
        guest.wait('init: desktop ready', timeout=60)
        desktop = Desktop(guest)
        launch(desktop, 0)
        first = len(PROMPT)
        desktop.see('prompt', lambda im: cursor(im, A, first, 2))
        desktop.move(650, 475)
        for key in 'ab' * 5:
            guest.key(key, True, display=1, delay=0)
            guest.key(key, False, display=1, delay=0)

        def echoed(image):
            cells = [signature(image, A, column, 2) for column in range(first, first + 10)]
            return (cursor(image, A, first + 10, 2)
                    and cells == cells[:2] * 5 and cells[0] != cells[1] and BLANK not in cells)

        desktop.see('burst-complete', echoed)
        desktop.drag(120, 50, 5, 50)
        clipped = (A[0] - 115, A[1])
        desktop.see('clipped-window', lambda im: cursor(im, clipped, first + 10, 2))
        desktop.key('a')
        desktop.see('clipped-window-echo', lambda im: cursor(im, clipped, first + 11, 2)
                    and signature(im, clipped, first + 10, 2) != BLANK)
        result = dict(passed=True, cpus=cpus, qemu=guest.command, keys='ab' * 5,
                      clipped_origin=clipped)
        (guest.directory / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print(f'{cpus} CPU: burst input and echo in a clipped window reached scanout')
    finally:
        guest.close()


def animation(cpus, image, root):
    guest = Guest(cpus, f'{cpus}-animation', root=root, image=image, graphics=True,
                  debug_exit=False, ram=1024)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 19d', 181)
        guest.wait('init: desktop ready', timeout=60)
        desktop = Desktop(guest)
        launch(desktop, 0)
        first = len(PROMPT)
        desktop.see('prompt', lambda im: cursor(im, A, first, 2))
        desktop.move(700, 475)

        def sample(column):
            time.sleep(.18)
            start = time.monotonic()
            guest.key('a', True, display=1, delay=0)
            guest.key('a', False, display=1, delay=0)
            visible = availability(desktop, column)
            return round((time.monotonic() - start) * 1000, 2), visible

        idle = [sample(column)[0] for column in range(first, first + 12)]
        launch(desktop, 3)
        desktop.check('teal', (115, 147, TEAL))
        desktop.drag(134, 107, 805, 107)
        desktop.check('separate-demo', (770, 147, TEAL))
        desktop.click(60, 50)
        desktop.move(700, 475)
        desktop.see('terminal-focused', lambda im: cursor(im, A, first + 12, 2))

        active = []
        colors = set()
        for column in range(first + 12, first + 24):
            latency, visible = sample(column)
            active.append(latency)
            colors.add(pixel(visible, 770, 147))
        assert colors == TEAL, 'animated window did not show both phases during input'
        result = dict(passed=True, cpus=cpus, qemu=guest.command, version='Milestone 19d',
                      without_animation=distribution(idle),
                      with_animation=distribution(active), without_animation_ms=idle,
                      with_animation_ms=active)
        (guest.directory / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print(f'{cpus} CPU: host-observed echo with visibly animating separate window PASS')
    finally:
        guest.close()


def traced(cpus, image, root, partial):
    guest = Guest(cpus, f'{cpus}-trace-{"m19d" if partial else "m19c"}', root=root, image=image, graphics=True,
                  debug_exit=False, ram=1024)
    try:
        guest.wait('init: desktop ready', timeout=60)
        desktop = Desktop(guest)
        guest.wait('M19d frame')
        start = len(guest.text())
        time.sleep(1.25)
        idle = trace_since(guest, start)
        assert not frames(idle), 'idle scene presented pixels'

        launch(desktop, 0)
        desktop.see('prompt', lambda im: cursor(im, A, len(PROMPT), 2))
        desktop.move(650, 475)
        time.sleep(.3)
        start = len(guest.text())
        for column in range(len(PROMPT), len(PROMPT) + 8):
            desktop.key('a')
            availability(desktop, column)
            time.sleep(.18)
        terminal = trace_since(guest, start)
        typed = frames(terminal)
        if partial:
            assert len(typed) == 8 and all(0 < frame[-1] < 4096 for frame in typed), typed
        else:
            assert len(typed) >= 8 and all(frame[-1] == 1280 * 800 * 4 for frame in typed), typed
        assert len([1 for kind, _ in terminal if kind == 'receipt']) == 8
        assert len([1 for kind, _ in terminal if kind == 'delivery']) == 8

        # The second window animates while the shell owns keyboard focus.
        launch(desktop, 3)
        desktop.check('teal', (115, 147, TEAL))
        desktop.move(700, 475)
        time.sleep(.3)
        start = len(guest.text())
        desktop.key('b')
        desktop.check('teal-key-marker', (100, 124, KEY_MARK))
        time.sleep(.35)
        demo = trace_since(guest, start)
        if partial:
            marker = [int(fields[1]) for kind, fields in demo if kind == 'commit'
                      and fields[0] == '1' and fields[2:] == ['1040', 'patch']]
            assert marker and any(f[0] >= marker[0] and f[-1] == 1040
                                  for f in frames(demo)), demo
        else:
            assert frames(demo) and all(f[-1] == 1280 * 800 * 4 for f in frames(demo)), demo

        desktop.click(60, 50)
        desktop.move(700, 475)
        desktop.see('focused-terminal', lambda im: cursor(im, A, len(PROMPT) + 8, 2))
        start = len(guest.text())
        active_latency = []
        for column in range(len(PROMPT) + 8, len(PROMPT) + 13):
            beginning = time.monotonic()
            desktop.key('a')
            availability(desktop, column)
            active_latency.append(round((time.monotonic() - beginning) * 1000, 2))
            time.sleep(.24)
        active = trace_since(guest, start)
        assert any(kind == 'commit' and fields[0] == '1' for kind, fields in active), active
        assert len([1 for kind, fields in active if kind == 'commit' and fields[0] == '0']) >= 5

        def stages(records):
            read = [list(map(int, fields)) for kind, fields in records if kind == 'receipt']
            delivery = [list(map(int, fields)) for kind, fields in records if kind == 'delivery']
            commits = [int(fields[1]) for kind, fields in records if kind == 'commit']
            presented = frames(records)
            clones = [list(map(int, fields)) for kind, fields in records if kind == 'clone']
            return dict(
                receipt_ms=distribution([(r[2] - r[1]) / 1e6 for r in read]),
                delivery_from_receipt_ms=distribution([(d[2] - r[2]) / 1e6
                                                       for r, d in zip(read, delivery)]),
                commit_from_delivery_ms=distribution([(c - d[2]) / 1e6
                                                      for d, c in zip(delivery, commits)]),
                compose_ms=distribution([(f[1] - f[0]) / 1e6 for f in presented]),
                submit_to_completion_ms=distribution([(f[3] - f[2]) / 1e6 for f in presented]),
                clone_ms=distribution([(c[3] - c[2]) / 1e6 for c in clones]),
                total_snapshot_clone_bytes=sum(c[1] for c in clones),
                total_composited_pixels=sum(f[-2] for f in presented),
                total_transferred_bytes=sum(f[-1] for f in presented),
            )

        result = dict(cpus=cpus, partial=partial, qemu=guest.command, idle_frames=len(frames(idle)),
                      typing_frames=len(typed), typing=stages(terminal),
                      demo_frames=len(frames(demo)), animated_frames=len(frames(active)),
                      animated_host_latency_ms=distribution(active_latency),
                      records=dict(typing=terminal, demo=demo, animated=active))
        (guest.directory / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print(f'{guest.directory.name}: idle, typing, Demo marker, and animated coexistence PASS')
    finally:
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', type=Path)
    parser.add_argument('--candidate', type=Path)
    parser.add_argument('--trace-image', type=Path)
    parser.add_argument('--baseline-trace-image', type=Path)
    parser.add_argument('--verify-image', type=Path)
    parser.add_argument('--animated-image', type=Path)
    parser.add_argument('--root', type=Path, default=gultall.BUILD / 'm19d' / 'measurement')
    parser.add_argument('--cpus', type=int, choices=(1, 4), action='append')
    parser.add_argument('--rounds', type=int, default=2)
    parser.add_argument('--samples', type=int, choices=range(1, 36), default=24,
                        metavar='1..35')
    args = parser.parse_args()
    selected = (args.baseline or args.trace_image or args.baseline_trace_image
                or args.verify_image or args.animated_image)
    if bool(args.baseline) != bool(args.candidate) or not selected:
        parser.error('supply a matching pair of comparison images or a diagnostic image')
    if args.rounds < 1:
        parser.error('rounds must be positive')
    root = args.root.resolve()
    root.mkdir(parents=True, exist_ok=True)
    for cpus in args.cpus or (1, 4):
        if args.baseline:
            comparisons = [('m19c', args.baseline.resolve()),
                           ('m19d', args.candidate.resolve())]
            for trial in range(args.rounds):
                for maximized in (False, True):
                    view = 'maximized' if maximized else 'windowed'
                    # Reverse ordering in alternate rounds to counter drift.
                    for label, image in comparisons[::(-1 if trial % 2 else 1)]:
                        measure(image, cpus, maximized,
                                root / f'{cpus}-{view}-{trial + 1}-{label}.json',
                                args.samples, 1024, (BLACK, GRAY))
        if args.animated_image:
            animation(cpus, args.animated_image.resolve(), root)
        if args.verify_image:
            burst(cpus, args.verify_image.resolve(), root)
        if args.baseline_trace_image:
            traced(cpus, args.baseline_trace_image.resolve(), root, partial=False)
        if args.trace_image:
            traced(cpus, args.trace_image.resolve(), root, partial=True)


if __name__ == '__main__':
    main()
