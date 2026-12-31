#!/usr/bin/env python3
"""Check Unicode output and release reports in the installed graphical Terminal."""
import argparse
import json
from pathlib import Path
import subprocess

from m36_launcher import launcher
from qualify_m12c import label_pixels
from qualify_m19b import signature
from qualify_m19c import BLACK, GRAY, RED, mask, styled
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import launch_terminal, read_file, wait_file
from qualify_m39b import active_application


def seed(disk, output):
    data = output / 'enrolled.img'
    first = output / 'unicode-first'
    second = output / 'unicode-second'
    first.write_bytes(b'\x1b[H\x1b[2J\x1b[91m\xce')
    second.write_bytes(b'\xa9\x1b[0m\xe2\x82A\xef\xbf\xbd\r\n')
    for part in (first, second):
        result = subprocess.run(
            ['debugfs', '-w', '-R', f'write "{part}" /{part.name}', data],
            check=True, capture_output=True, text=True,
        )
        assert 'Allocated inode:' in result.stdout, result
    replace_partition(disk, layout(disk).parts[2], data)


def run(system, enrolled, output, accel, paste_probe=False):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    seed(disk, output)
    with boot(disk, output, 'desktop', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 39c', 181)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        x, y = active_application(screen, (512, 288), 'terminal-active')
        origin = (x, y + 24)  # Terminal's menu bar precedes the grid.
        # Both files are written by one cat job. The multibyte scalar thus
        # crosses ordinary output writes without a foreground reset between them.
        command(guest, 'cat /data/unicode-first /data/unicode-second')

        def expected_row(image):
            if not (styled(image, origin, 0, 0, BLACK, RED)
                    and styled(image, origin, 1, 0, BLACK, GRAY)
                    and styled(image, origin, 2, 0, BLACK, GRAY)):
                return False
            omega, malformed, ascii_witness, replacement = [
                signature(image, origin, col, 0) for col in range(4)
            ]
            return (malformed == replacement
                    and ascii_witness != replacement
                    and mask(omega, BLACK) != mask(replacement, BLACK))

        screen.see('utf8-output', expected_row)
        command(guest, 'fetch > ~/m39c-fetch && cat /sys/summary > ~/m39c-summary && '
                'write ~/m39c-ready yes')
        witness = wait_file(guest, disk, output, '/home/alice/m39c-ready', b'yes')
        fetch = read_file(witness, '/home/alice/m39c-fetch')
        summary = read_file(witness, '/home/alice/m39c-summary')
        assert b'0.39.3' in fetch and json.loads(summary)['kernel_release'] == '0.39.3'
        (output / 'fetch.txt').write_bytes(fetch)
        (output / 'sys-summary.json').write_bytes(summary)
        if paste_probe:
            command(guest, '/tests/terminal_probe paste-host > ~/m39c-paste-probe')
            witness = wait_file(guest, disk, output, '/home/alice/m39c-paste-probe',
                                b'HOSTED PASTE CHECKS PASS\n')
            (output / 'paste-probe.txt').write_bytes(read_file(witness, '/home/alice/m39c-paste-probe'))
    print(f'M39c installed Terminal output and version passed ({accel})')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--paste-probe', action='store_true',
                        help='exercise the native host ABI on a GULTALL_M19B_TESTS image')
    args = parser.parse_args()
    run(args.system, args.enrolled, args.output.resolve(), args.accel, args.paste_probe)
