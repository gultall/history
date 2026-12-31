#!/usr/bin/env python3
"""Check the ordinary shell's cat command against the kernel log stream."""
import argparse
from pathlib import Path
import re

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text


def run(image, output, accel):
    guest = Guest(4, 'klog', root=output, image=image, ram=1024,
                  debug_exit=False, accel=accel)
    try:
        guest.wait('BOOT 1: kernel entry')
        label_pixels(guest.capture('version'), 'Milestone 27', 181)
        guest.wait('gultall:/ $ ')
        assert 'OS VERSION: Milestone 27' in guest.text()

        def command(line):
            before = guest.text()
            type_text(guest, line + '\n')
            guest.wait('gultall:/ $ ', count=before.count('gultall:/ $ ') + 1)
            return guest.text()[len(before):].replace('\x18\x1b[0m\x1b[?25h', '')

        reference = command('dmesg')
        assert '\n0\n' in command('echo $?')
        records = r'^\[ *\d+\.\d{6}\] .+$'
        expected = re.findall(records, reference, re.MULTILINE)
        assert len(expected) > 1 and any('Boot clock initialized' in row for row in expected)
        assert 'error' not in command('write /cat-note regular-file')
        output = command('cat /dev/klog /cat-note')
        assert re.findall(records, output, re.MULTILINE) == expected, output
        assert '\nregular-file' in output and 'cat: ' not in output, output
        assert '\n0\n' in command('echo $?')
        assert 'error -2' in command('cat /cat-missing')
        assert '\n1\n' in command('echo $?')
        print(f'{accel}: Milestone 27 splash, {len(expected)} ordered kernel records, '
              'cat EOF/status, regular file, and missing file PASS', flush=True)
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'gultall-fixture.img')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm27-klog')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    run(args.image, args.output, args.accel)
