#!/usr/bin/env python3
"""M22 driver retirement and ownership checks on disposable QEMU disks."""
import os
import re
import time

import gultall
from qualify_m11c import Guest

ROOT = gultall.BUILD / 'm22-faults'
SLOTS = {'Silent': 16, 'Quarantine': 17, 'Duplicate': 18, 'Advance': 19,
         'Resize': 20, 'MapFailure': 21, 'Denied': 22, 'Activation': 23,
         'Unstable': 24, 'BadLength': 25, 'Reorder': 26, 'Wrap': 27,
         'Writable': 28}


def run(image, modes):
    name = '-'.join(modes)
    root = ROOT / name
    root.mkdir(parents=True, exist_ok=True)
    options = []
    for mode in ('Normal', *modes):
        path = root / f'{mode}.raw'
        logical = 4096 if mode in ('Writable', 'Wrap') else 512
        size = (16 if mode == 'Writable' else 64) * logical
        path.write_bytes(bytes((i // 512 + i % 251) % 256 for i in range(size)))
        drive = f'if=none,format=raw,id=d{mode},file={path}'
        if mode not in ('Activation', 'Resize', 'Writable'):
            drive += ',readonly=on'
        device = f'virtio-blk-pci,disable-legacy=on,drive=d{mode},addr={SLOTS.get(mode, 14):#x}'
        if mode in ('Silent', 'Quarantine'):
            device += ',queue-size=4'
        if mode == 'Denied':
            device += ',iommu_platform=on'
        # The GPT scanner skips 4 KiB disks. Keep its extra read out of the
        # wrap fixture's exact queue count while testing real 4 KiB requests.
        if logical == 4096:
            device += ',logical_block_size=4096,physical_block_size=4096'
        if mode == 'Writable':
            drive += ',cache=writeback'
        options.extend(['-drive', drive, '-device', device])

    guest = Guest(4, name, root=ROOT, image=image, extra_options=options,
                  ram=1024, graphics=True, debug_exit=False)
    try:
        pending = {mode for mode in modes if mode in ('Resize', 'Activation')}
        end = time.monotonic() + 60
        while pending and time.monotonic() < end:
            log = guest.text()
            if 'FATAL' in log:
                raise ValueError(log[-2000:])
            for mode in tuple(pending):
                marker = 'activation waiting' if mode == 'Activation' else 'resize outstanding'
                if f'M22 {marker}' in log:
                    guest.qmp('block_resize', {'device': 'd' + mode, 'size': 128 * 512})
                    pending.remove(mode)
            time.sleep(.005)
        assert not pending, pending
        guest.wait('init: desktop ready', timeout=60)
        guest.wait('M22 fixture PCI 007000 logical=512 lane=1 PASS')
        for mode in modes:
            if mode == 'Writable':
                guest.wait('M24 block write, flush and readback PASS')
                contents = (root / 'Writable.raw').read_bytes()
                assert contents[-8192:-4096] == bytes([0x5a]) * 4096
                assert contents[-4096:] == bytes([0xa5]) * 4096
                continue
            if mode == 'Wrap':
                guest.wait('real avail and used wrap after 65540 reads PASS', timeout=180)
                continue
            if mode in ('Denied', 'Unstable'):
                guest.wait(f'M22 {mode} omitted before DMA PASS')
                continue
            count = 1 if mode in ('Resize', 'MapFailure', 'Activation') else 2
            for lane in range(count):
                guest.wait(f'M22 {mode} reader {lane} ')
            outcomes = re.findall(rf'M22 {mode} reader [01] (\S+) PASS', guest.text())
            expected = {
                'Silent': ['Err(Cancelled)', 'Err(DeviceLost)'],
                'Quarantine': ['Err(Cancelled)', 'Err(DeviceLost)'],
                'Duplicate': ['Ok(())', 'Err(DeviceLost)'],
                'Advance': ['Err(DeviceLost)'] * 2,
                'BadLength': ['Err(DeviceLost)'] * 2,
                'Reorder': ['Ok(())'] * 2,
                'Resize': ['Err(DeviceLost)'],
                'Activation': ['Ok(())'],
                'MapFailure': ['Err(Exhausted)'],
            }[mode]
            assert sorted(outcomes) == sorted(expected), (mode, outcomes)
            if 'Err(DeviceLost)' in expected:
                ack = str(mode != 'Quarantine').lower()
                guest.wait(f'M22 {mode} reset ack={ack} ownership PASS')
        guest.wait('mapped addresses, reordered completion, wrap, free head and error statuses PASS')
        guest.wait('indirect read chain and segmented completion PASS')
        print(f'M22 {name} PASS', flush=True)
    finally:
        guest.close()


if __name__ == '__main__':
    import argparse
    from pathlib import Path
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path)
    parser.add_argument('modes', nargs='*')
    args = parser.parse_args()
    os.environ['GULTALL_M22_TESTS'] = '1'
    image = args.image or gultall.build()
    if args.modes:
        run(image, args.modes)
    else:
        for group in [('Silent', 'Quarantine'), ('Duplicate', 'Advance', 'BadLength', 'Reorder'),
                      ('MapFailure', 'Denied', 'Unstable'), ('Activation', 'Resize'), ('Wrap',)]:
            run(image, group)
