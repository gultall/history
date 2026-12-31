#!/usr/bin/env python3
"""Drive Bitblast's retained-data validation on disposable M30a fixtures.

The host edits only fixture disk images, then observes the guest and hashes
the targets after QEMU stops. No fixture credentials are used for login.
"""

import argparse
import hashlib
from pathlib import Path
import re
import shutil
import struct
import subprocess

import disk_layout
from qualify_m11c import Guest
from qualify_m30a import attach, confirmation, installer, is_setup, layout, observe, pixel, wait_for_install


def with_crc(payload):
    crc = 0xffffffff
    for byte in payload:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0x82f63b78 if crc & 1 else 0)
    return payload + struct.pack('<I', crc ^ 0xffffffff)


def ext4(image, command):
    result = subprocess.run(['debugfs', '-w', '-R', command, image], check=True,
                            text=True, capture_output=True)
    if result.stderr.count('\n') != 1:
        raise ValueError(f'{command}: {result.stderr}')
    return result.stdout


def prepare(image, part, directory, case, version):
    if case in ('missing', 'enrolled', 'm32'):
        return
    data = disk_layout.extract_partition(image, part, directory / 'data.ext4')
    if case == 'pending':
        ext4(data, 'feature needs_recovery')
    else:
        ext4(data, 'mkdir /home/alice')
        ext4(data, 'set_inode_field /state mode 040700')
        ext4(data, 'set_inode_field /home/alice mode 040700')
        ext4(data, f'set_inode_field /home/alice uid {65538 if case == "mismatch" else 65537}')
        ext4(data, 'set_inode_field /home/alice generation 87')
        inode = int(re.search(r'Inode:\s+(\d+)', ext4(data, 'stat /home/alice'))[1])
        admin = struct.pack('<IIIBB2x32s64x', 1, 0, 0, 0, 13, b'Administrator')
        alice = struct.pack('<IIIBB2x32sIIII16s32s', 65537, inode, 87, 1, 5,
                            b'alice', 1, 65536, 3, 4, b's' * 16, b'h' * 32)
        if version == 2:
            admin += bytes.fromhex('b771b48572d9400d9f74733d8fd3f3f8')
            uuid = bytes.fromhex('4c5ff2d1158040e6b6899f96ce8b7c8f')
            alice += uuid
            acl = directory / 'home.acl'
            acl.write_bytes(bytes([1, 1, 0, 0]) + uuid +
                            bytes([15, 0, 0, 0, 11, 9, 0, 0, 15, 9, 0, 0]))
            ext4(data, f'ea_set -f {acl} /home/alice trusted.gultall.acl')
        admin, alice = with_crc(admin), with_crc(alice)
        header = with_crc(struct.pack('<8sII16sI', b'PNGUACCT', 999 if case == 'version' else version,
                                    65537, part.identity.bytes_le, 2))
        database = directory / 'accounts'
        database.write_bytes(header + admin + (alice[:-1] if case == 'corrupt' else alice))
        ext4(data, f'write {database} /state/accounts')
        ext4(data, 'set_inode_field /state/accounts mode 0100600')
    with data.open('rb') as source, image.open('r+b') as target:
        target.seek(part.first * disk_layout.SECTOR)
        shutil.copyfileobj(source, target)


def partitions(image):
    with image.open('rb') as source:
        for part in layout(image).parts:
            checksum = hashlib.sha256()
            source.seek(part.first * disk_layout.SECTOR)
            remaining = part.blocks * disk_layout.SECTOR
            while remaining:
                block = source.read(min(remaining, 1024 * 1024))
                if not block:
                    raise ValueError('short partition read')
                remaining -= len(block)
                checksum.update(block)
            yield checksum.digest()


def run(image, fixture, output, case, accel, version=1):
    output.mkdir(parents=True)
    boot, other, media = (output / name for name in ('boot.img', 'other.img', 'media.img'))
    for source, target in ((fixture / boot.name, boot), (fixture / other.name, other), (image, media)):
        subprocess.run(['cp', '--reflink=auto', '--sparse=always', source, target], check=True)
    data_disk = boot if any(part.name == 'Gultall data' for part in layout(boot).parts) else other
    part = layout(data_disk).parts[-1]
    prepare(data_disk, part, output, case, version)
    before = [tuple(partitions(disk)) for disk in (boot, other)]
    with Guest(4, 'guest', root=output, system_image=media, graphics=True, ram=1024,
               debug_exit=False, accel=accel, extra_options=attach([boot, other])) as guest:
        desktop = installer(guest, reinstall=True)
        confirmation(guest, desktop)
        desktop.click(853, 596)
        if case in ('valid', 'enrolled'):
            wait_for_install(guest)
        else:
            observe(guest, 'returned-to-layout',
                    lambda screen: is_setup(screen) and pixel(screen, 400, 500) == bytes.fromhex('392e18'))
    after = [tuple(partitions(disk)) for disk in (boot, other)]
    if case in ('valid', 'enrolled'):
        index = int(data_disk == other)
        assert after[index][-1] == before[index][-1], 'retained data changed'
        assert after[0][1] != before[0][1], 'system partition was not replaced'
    else:
        assert after == before, 'refusal changed a target partition'
    print(f'{accel} {fixture.name} {case}: PASS', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, required=True)
    parser.add_argument('--fixture', type=Path, required=True, help='same or split output of qualify_m30a.py')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--account-format', type=int, choices=(1, 2), default=1)
    parser.add_argument('cases', nargs='+', choices=('enrolled', 'm32', 'valid', 'missing', 'corrupt', 'version', 'mismatch', 'pending'))
    args = parser.parse_args()
    for case in args.cases:
        run(args.image.resolve(), args.fixture, (args.output / case).resolve(), case, args.accel, args.account_format)
