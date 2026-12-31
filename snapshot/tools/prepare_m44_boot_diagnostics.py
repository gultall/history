#!/usr/bin/env python3
"""Add on-screen boot logs and M44 isolation entries to a copied system image."""
import boot_configuration
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

import disk_layout
import gultall


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    image = args.output.resolve()
    with tempfile.TemporaryDirectory(dir=image.parent) as scratch:
        candidate = Path(scratch) / 'system.img'
        with args.system.open('rb') as source:
            esp, _ = disk_layout.system_partitions(disk_layout.read_layout(source))
            source.seek(0)
            with candidate.open('xb') as destination:
                shutil.copyfileobj(source, destination)
        fat = f'{candidate}@@{esp.first * disk_layout.SECTOR}'
        path = Path(scratch) / 'limine.conf'
        boot_configuration.extract_text(fat, path)
        header, separator, normal = path.read_text().partition('\n/Gultall\n')
        if not separator or '\n/' in normal or 'cmdline:' not in normal:
            raise ValueError('Expected the one-entry Gultall system image')
        variants = (
            ('M44 boot details', ''),
            ('M44 boot details - panel off', ' m44-no-panel'),
            ('M44 boot details - SCI off', ' m44-no-sci'),
            ('M44 boot details - panel and SCI off', ' m44-no-panel m44-no-sci'),
        )
        menu = gultall.set_limine_timeout(header + '\n', 8)
        path.write_text(menu + ''.join(f'\n/{name}\n{normal.rstrip()} boot-details{flags}\n'
                                      for name, flags in variants))
        boot_configuration.store_text(fat, path)
        image.hardlink_to(candidate)
    print(image)


if __name__ == '__main__':
    main()
