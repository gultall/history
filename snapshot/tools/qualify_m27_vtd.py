#!/usr/bin/env python3
"""Observe the guest's restricted VT-d qualification under QEMU."""
import argparse
from pathlib import Path

import gultall
from qualify_m11c import Guest


def run(image, output, accel, xhci):
    options = ['-device', 'intel-iommu,intremap=off']
    if xhci:
        output.mkdir(exist_ok=True, parents=True)
        media = output / 'usb-storage-fixture.raw'
        with media.open('xb') as stream:
            stream.truncate(2 * 1024 * 1024)
            stream.write(b'gultall-bot')
        path = str(media.resolve()).replace(',', ',,')
        options += ['-device', 'edu,addr=0e.0',
                    '-device', 'qemu-xhci,id=xhci,addr=14.0',
                    '-drive', f'if=none,id=stick,format=raw,cache=writeback,file={path}',
                    '-device', 'usb-storage,bus=xhci.0,drive=stick']
        markers = ['M45e VT-d secondary requester fault isolated PASS',
                   'M27 xHCI enumerated a Bulk-Only Storage interface',
                   'M45e healthy xHCI I/O after secondary fault PASS',
                   'M45e VT-d invalidation timeout reaches sibling domain PASS',
                   'M27 BOT capacity, read, write and flush PASS',
                   'M27 xHCI block device qualification PASS']
    else:
        options += ['-device', 'edu,addr=0e.0', '-device', 'edu,addr=0f.0',
                    '-device', 'edu,addr=10.0']
        markers = [f'M27 VT-d {test} PASS' for test in
                   ('mapped transfer', 'second requester blocked', 'read-only permission')]
        markers += ['M29a VT-d retirement and duplicate attachment PASS',
                    'M45e VT-d rejected invalidation reaches sibling domain PASS']
    guest = Guest(1, 'xhci' if xhci else 'dma', root=output, image=image, ram=1024,
                  debug_exit=False, accel=accel, graphics=True, extra_options=options)
    try:
        for marker in markers:
            guest.wait(marker, timeout=60)
            print(f'{accel}: {marker}', flush=True)
    finally:
        guest.close()
    if xhci:
        with media.open('rb') as stream:
            stream.seek(512)
            assert stream.read(len(b'gultall-usb')) == b'gultall-usb'
            stream.seek(512 + 4096)
            assert stream.read(len(b'gultall-end')) == b'gultall-end'
        print(f'{accel}: USB fixture persisted the guest write', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'm27-vtd-tests.img')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm27-vtd')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--xhci', action='store_true')
    args = parser.parse_args()
    run(args.image, args.output, args.accel, args.xhci)
