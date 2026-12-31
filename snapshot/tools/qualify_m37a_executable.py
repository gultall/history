#!/usr/bin/env python3
"""Exercise the executable witness syscall in the installed account worker."""

import argparse
from pathlib import Path

from qualify_m32a_accounts import read
from qualify_m32a_login import boot_image
from qualify_m32a_retained import ext4
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import boot
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_provision import install_data


def seed_executables(disk, output, programs):
    volume = output / 'enrolled.img'
    acl = output / 'executable.acl'
    acl.write_bytes(bytes((1, 0, 0, 0)) + bytes(16) + bytes((15, 5, 0, 0)))
    for name, contents in programs:
        source = output / name
        source.write_bytes(contents)
        path = f'/etc/{name}'
        ext4(volume, f'write {source} {path}')
        ext4(volume, f'set_inode_field {path} mode 0100755')
        ext4(volume, f'ea_set -f {acl} {path} trusted.gultall.acl')
    install_data(disk, volume)


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    program = read(output / 'root.img', '/bin/true')
    script = b'#!/data/etc/m37-witness-program\n'
    seed_executables(disk, output, (
        ('m37-witness-program', program), ('m37-witness-replacement', program),
        ('m37-witness-script', script),
    ))

    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'executable', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'cd ~ && ln -s /bin/true m37-witness-link && '
                'ln -s /bin/true m37-witness-link-next && '
                'administrator status && write ~/m37-witness-complete yes')
        guest.wait('M37a executable witness and protected pathway PASS')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-witness-complete', b'yes')
        assert read(snapshot, '/etc/m37-witness-program') == program
    print(f'Installed {accel} executable binding, byte and interpreter revalidation passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='image built with GULTALL_M37A_EXECUTABLE_TESTS=1')
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
