#!/usr/bin/env python3
"""Verify the local recovery console's power authority with invalid ext4."""
import argparse
from pathlib import Path
from types import SimpleNamespace
from uuid import uuid4

import disk_layout
from qualify_m13a import type_text
from qualify_m19b import PROMPT
from qualify_m25a import digest
from qualify_m32a_power import Console, boot, expect_off, expect_reset


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('data', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True)

    with args.data.open('rb') as disk:
        partition, = disk_layout.read_layout(disk).parts
    invalid_fs = root / 'invalid.ext4'
    with invalid_fs.open('wb') as fs:
        fs.truncate(partition.blocks * disk_layout.SECTOR)
    invalid_disk = root / 'invalid-data.img'
    disk_layout.create_image(invalid_disk, uuid4(),
                             [(disk_layout.LINUX, partition.identity, 'Gultall data', invalid_fs)])
    expected_hash = digest(invalid_disk)
    image = SimpleNamespace(system=args.system, recovery=None, data=invalid_disk,
                            label='Milestone 44', accel=args.accel)
    with boot(root, 'unmountable', image) as guest:
        stage = 'init: starting console recovery shell'
        guest.wait(stage)
        guest.wait(PROMPT)
        log = guest.text()
        mount_failed = f'Recovery: /data PARTUUID {partition.identity}: mount failed:'
        console_active = 'SPLASH complete: textual console active'
        assert log.index(mount_failed) < log.index(console_active) < log.index(stage)
        assert f'{console_active}\n' in log[:log.index(stage)]
        shell = Console(guest)
        shell.command('/tests/power_request_probe reboot', 'error -13')
        shell.command("shell -c '/bin/shutdown'", 'error -13')
        shell.command('cat /sys/summary', '"kernel_release":"0.44.0"')
        shell.command('fetch', '0.44.0')
        assert 'OS VERSION: Milestone 44' in guest.text()
        prompts = guest.text().count(PROMPT)
        type_text(guest, '/bin/reboot\n')
        expect_reset(guest, stage, 2)
        guest.wait(PROMPT, count=prompts + 1)
        type_text(guest, 'shutdown')
        guest.key('ret', True, display=0, delay=0)
        expect_off(guest)
    assert digest(root / 'unmountable' / 'data.img') == expected_hash
    print(f'M44 recovery shutdown, reboot, authority and version PASS ({args.accel})')


if __name__ == '__main__':
    main()
