#!/usr/bin/env python3
"""Read the kernel log through the native graphical Terminal and verify scanout."""
import argparse
import os
from pathlib import Path

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m18a import Desktop
from qualify_m19b import A, PROBE, PROMPT, read_rows, signature, train, type_text
from qualify_m19c import GRAY, bar
from qualify_m21 import HEIGHT, WIDTH, ordered_input, thumb


def normal_letters(guest, desktop, punctuation='.:[]-', origin=A):
    # Train the scanout observer from ordinary echo in the shipping shell.
    letters = {}
    for row, text in enumerate(('0123456789', 'abcdefghijklmnopqrstuvwxyz',
                                'ABCDEFGHIJKLMNOPQRSTUVWXYZ', punctuation)):
        type_text(guest, "echo '" + text + "'\n")
        def output_row(im):
            for prompt in range(3, 11):
                if bar(im, origin, len(PROMPT), prompt, GRAY):
                    line = prompt - 2  # echo and the shell each terminate a line
                    cells = [signature(im, origin, i, line) for i in range(len(text) + 1)]
                    if len(set(cells)) == len(cells) and all(
                        cell not in letters for cell in cells[:-1]
                    ):
                        return line
            return None
        image = desktop.see(f'echo-{row}', lambda im: output_row(im) is not None)
        line = output_row(image)
        for col, char in enumerate(text + ' '):
            letters[signature(image, origin, col, line)] = char
    return letters


def run(cpus, image, disks=True, normal=False, label=None):
    options = []
    root = gultall.BUILD / 'm22'
    root.mkdir(exist_ok=True)
    sizes = (512, 4096) if disks else ()
    for size in sizes:
        fixture = root / f'disk-{size}.raw'
        fixture.write_bytes(bytes((i // 512 + i % 251) % 256 for i in range(size * 64)))
        options.extend(['-drive', f'if=none,id=d{size},readonly=on,format=raw,file={fixture}',
                        '-device', f'virtio-blk-pci,disable-legacy=on,drive=d{size},logical_block_size={size},physical_block_size={size}'])
    profile = 'normal' if normal else ('disks' if disks else 'diskless')
    guest = Guest(cpus, f'{cpus}-{profile}', root=gultall.BUILD / 'm22', image=image,
                  extra_options=options, ram=1024, graphics=True, debug_exit=False)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        if label is None:
            version = Path(os.environ.get('GULTALL_VERSION_CONFIG', gultall.ROOT / 'config/version.jsonc'))
            raw = version.read_bytes() if version.exists() else b''
            label = gultall.version_label(raw) or 'Version unknown'
        label_pixels(guest.capture('version', display=0), label, 181)
        guest.wait('init: desktop ready', timeout=60)
        for size in sizes:
            if normal:
                guest.wait(f'blocks=64 bytes={size}')
                continue
            for lane in (0, 1):
                guest.wait(f'logical={size} lane={lane} PASS')
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        desktop.see('shell', lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        if normal:
            letters = normal_letters(guest, desktop)
        else:
            type_text(guest, PROBE + ' glyphs\n')
            letters = train(desktop.see('glyphs', lambda im: train(im) is not None))
        if not disks:
            fixture_address = int(gultall.FIXTURE_PORT.split('.')[0], 16) << 11
            ports = re.findall(r'^BLOCK PCI ([0-9a-f]+)', guest.text(), re.MULTILINE)
            assert ports == [f'{fixture_address:06x}'], ports
            ordered_input(guest, desktop, lambda im: read_rows(im, letters, A, 48, 11))
            print('M22 without accessory disks: Editor, ordered save and Terminal readback PASS', flush=True)
            return
        type_text(guest, 'dmesg\n')
        expected = {'] Boot clock initialized', '] VFS devices mounted', 'virtio-blk:'}

        def observe(im):
            rows = read_rows(im, letters, A, 48, 11)
            expected.difference_update({
                message for message in expected if any(message in row for row in rows)
            })
            return not expected

        # The retained boot log spans several screens. Use the same scroll
        # track as an operator reading earlier pages in graphical Terminal.
        frame = desktop.see('kernel-log-tail', lambda im: thumb(im, A, HEIGHT)
                            and thumb(im, A, HEIGHT)[-1] == HEIGHT - 18
                            and bar(im, A, len(PROMPT), 10, GRAY)
                            and any('] ' in row for row in read_rows(im, letters, A, 48, 11)))
        x, y = A
        edge = x + WIDTH - 8
        for page in range(32):
            if observe(frame):
                break
            previous = thumb(frame, A, HEIGHT)
            assert previous[0] > 17, f'messages missing from replay: {expected}'
            desktop.click(edge, y + 17)
            frame = desktop.see(f'kernel-log-page-{page}', lambda im: thumb(im, A, HEIGHT)
                                and thumb(im, A, HEIGHT)[0] < previous[0])
        assert not expected, f'messages missing from replay: {expected}'
        if normal:
            print('M22 normal splash, desktop and native dmesg PASS', flush=True)
            return
        current = thumb(frame, A, HEIGHT)
        if current[-1] != HEIGHT - 18:
            desktop.drag(edge, y + current[len(current) // 2], edge, y + HEIGHT - 1)
        type_text(guest, '/tests/klog_probe\n')
        desktop.see('replay-wrap', lambda im: 'KLOG REPLAY PASS' in read_rows(im, letters, A, 48, 11))
        print(f'M22 splash and native dmesg, {cpus} CPU PASS', flush=True)
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=(1, 4), action='append')
    parser.add_argument('--normal', action='store_true', help='verify the production image through ordinary echo and dmesg')
    parser.add_argument('--diskless', action='store_true')
    parser.add_argument('--image', type=Path)
    parser.add_argument('--label', help='expected splash label for a saved image')
    args = parser.parse_args()
    if not args.normal:
        os.environ['GULTALL_M19B_TESTS'] = '1'
        os.environ['GULTALL_M22_TESTS'] = '1'
    image = args.image or gultall.build()
    for cpus in args.cpus or (1, 4):
        run(cpus, image, disks=not args.diskless, normal=args.normal, label=args.label)
