#!/usr/bin/env python3
"""Measure QEMU key-to-visible-echo latency in the native graphical shell."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import statistics
import time

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m18a import Desktop
from qualify_m16 import pixel
from qualify_m19b import A, CELL_H, CELL_W, INK, PAPER, PROMPT, cell_origin, signature

def cursor(image, origin, column, row, ink):
    x, y = cell_origin(origin, column, row)
    return all(pixel(image, i, y + CELL_H - 2) == ink for i in range(x, x + CELL_W))


def measure(image, cpus, maximized, output, count=14, ram=128, palette=(PAPER, INK)):
    paper, ink = palette
    blank = paper * (CELL_W * (CELL_H - 2))
    guest = Guest(cpus, output.stem, root=output.parent,
                  image=image, graphics=True, debug_exit=False, ram=ram)
    try:
        guest.wait('init: desktop ready', timeout=60)
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.height - 142)
        desktop.see('ready', lambda im: cursor(im, A, len(PROMPT), 2, ink))
        origin, row = A, 2
        if maximized:
            desktop.click(516, 50)
            origin, row = (5, 29), 1
            desktop.see('maximized', lambda im: cursor(im, origin, len(PROMPT), row, ink))
            desktop.move(1250, 720)
        else:
            desktop.move(650, 475)

        samples = []
        for i in range(count):
            # Vary the pause to sample different compositor-heartbeat phases.
            time.sleep(.22 + (i % 5) * .037)
            column = len(PROMPT) + i
            start = time.monotonic()
            guest.key('a', True, display=1, delay=0)
            guest.key('a', False, display=1, delay=0)
            while True:
                image_now = read_ppm(guest.capture('echo', display=1))
                if (cursor(image_now, origin, column + 1, row, ink)
                        and signature(image_now, origin, column, row) != blank):
                    samples.append(round((time.monotonic() - start) * 1000, 1))
                    break
                if time.monotonic() - start > 5:
                    raise ValueError(f'key {i + 1} did not echo: {guest.text()[-1000:]}')
                time.sleep(.005)
        result = dict(cpus=cpus, maximized=maximized, image_sha256=hashlib.sha256(
            image.read_bytes()).hexdigest(), samples_ms=samples,
            median_ms=round(statistics.median(samples), 1),
                      p95_ms=sorted(samples)[math.ceil(len(samples) * .95) - 1],
                      sample_count=len(samples), max_ms=max(samples), qemu=guest.command)
        output.write_text(json.dumps(result, indent=2) + '\n')
        print(f'{output.stem}: {result["median_ms"]} ms median, {result["p95_ms"]} ms p95')
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--cpus', type=int, choices=(1, 4), default=4)
    parser.add_argument('--maximize', action='store_true')
    parser.add_argument('--samples', type=int, choices=range(1, 36), default=14, metavar='1..35')
    parser.add_argument('--ram', type=int, default=128)
    args = parser.parse_args()
    measure(args.image.resolve(), args.cpus, args.maximize, args.output.resolve(), args.samples, args.ram)
