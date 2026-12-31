#!/usr/bin/env python3
"""Exercise the separately supervised Rust runasd through installed Terminals."""

import argparse
from pathlib import Path
import json
import re
import shlex
import shutil
import struct

from qualify_m12c import label_pixels
from qualify_m32a_accounts import debugfs, read, stat
from qualify_m32a_login import boot_image
from qualify_m32a_retained import ext4
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import boot
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_provision import install_data

LAUNCH_STORE = '/log/runas/launches'
LAUNCH_BYTES = 8 * 1024 * 1024
SLOT_BYTES = 512


def read_funded_launches(volume):
    metadata, _ = debugfs(volume, f'stat {LAUNCH_STORE}')
    sectors = int(re.search(rb'Blockcount:\s*(\d+)', metadata)[1])
    journal = read(volume, LAUNCH_STORE)
    assert len(journal) == LAUNCH_BYTES and sectors * SLOT_BYTES >= LAUNCH_BYTES
    return journal


def qualify_live(system, foreign_live, output, accel):
    output.mkdir(parents=True)
    disk = output / 'live.img'
    shutil.copyfile(system, disk)
    with boot(disk, output, 'live-runas', accel) as guest:
        guest.wait('init: automatic login admitted account=1000')
        Desktop(guest).terminal()
        command(guest, 'write /data/etc/live-delegated denied || write ~/live-denied yes')
        wait_file(guest, disk, output, '/home/user/live-denied', b'yes')
        command(guest, 'runas Administrator write /data/etc/live-delegated authorized '
                '2>~/live-runas-error')
        try:
            guest.wait('init: trusted runas prompt ready')
        except (AssertionError, ValueError, TimeoutError):
            guest.capture('missing-prompt', display=1)
            raise
        command(guest, 'password')
        wait_file(guest, disk, output, '/etc/live-delegated', b'authorized', timeout=90)
        command(guest, 'runas Administrator write live-cached yes')
        snapshot = wait_file(guest, disk, output, '/home/Administrator/live-cached', b'yes')
        journal = read_funded_launches(snapshot)
        assert [struct.unpack_from('<Q', journal, slot * SLOT_BYTES + 120)[0]
                for slot in (1, 4)] == [2, 3]
        command(guest, '/bin/remount-root || write ~/live-remount-denied yes')
        wait_file(guest, disk, output, '/home/user/live-remount-denied', b'yes')
        command(guest, 'runas Administrator /bin/remount-root && write ~/live-remounted yes')
        guest.wait('init: trusted runas prompt ready', count=2)
        command(guest, 'password')
        guest.wait('ext4: system root remounted read-write')
        wait_file(guest, disk, output, '/home/user/live-remounted', b'yes')

    foreign = output / 'foreign'
    foreign.mkdir()
    disk = boot_image(system, foreign_live, foreign)
    policy = read(foreign / 'enrolled.img', '/state/runas.jsonc')
    assert policy.startswith(b'{"version":1,'), 'use a separately built live image'
    with boot(disk, foreign, 'foreign-live-data', accel) as guest:
        guest.wait('init: automatic login admitted account=1000')
        Desktop(guest).terminal()
        command(guest, 'runas Administrator write /data/etc/live-delegated foreign '
                '2>~/live-foreign-error')
        snapshot = wait_file(guest, disk, foreign, '/home/user/live-foreign-error',
                             b'runas: service unavailable in this session.')
        assert b'File not found' in debugfs(snapshot, 'stat /etc/live-delegated')[1]
        assert read(snapshot, '/state/runas.jsonc') == policy
        assert b'File not found' in debugfs(snapshot, f'stat {LAUNCH_STORE}')[1]

    print(f'Live {accel} authenticated delegation, cached verification, remounted from Terminal '
          'and rejected a foreign data pairing')


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'runasd', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 37a', 181)
        for login, (name, password) in enumerate(FIXTURE_ACCOUNTS, 1):
            sign_in(guest, name, password, 999 + login, login)
            screen = Desktop(guest)
            screen.terminal()
            command(guest, 'remount-root || write ~/runasd-remount-denied yes')
            wait_file(guest, disk, output, f'/home/{name}/runasd-remount-denied', b'yes')
            command(guest, 'GULTALL_RUNAS_NATIVE=1 runas --forget >~/runasd-stdout'
                    ' && write ~/runasd-forget yes')
            snapshot = wait_file(guest, disk, output, f'/home/{name}/runasd-forget', b'yes')
            assert b'File not found' in debugfs(snapshot, 'stat /home/Administrator/m37-runasd-proof')[1]
            command(guest, '/usr/libexec/runasd || write ~/runasd-direct-denied yes')
            wait_file(guest, disk, output, f'/home/{name}/runasd-direct-denied', b'yes')
            screen.logout()
        guest.wait('init: graphical sign-in ready', count=3, timeout=60)
        assert 'runasd unavailable' not in guest.text()
        assert 'runasd retirement wait' not in guest.text()
        assert 'ext4: system root remounted read-write' not in guest.text()
    print(f'Installed {accel} separate runasd received authenticated requests and retired across two logins')


def qualify_remount(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), (other, other_password) = FIXTURE_ACCOUNTS
    with boot(disk, output, 'owner-remount', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, '/bin/remount-root || write ~/direct-remount-denied yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/direct-remount-denied', b'yes')
        policy = json.loads(read(snapshot, '/state/runas.jsonc'))
        rule, = policy['rules']
        rule.update(identity='*', authentication='never')
        del rule['timeout_seconds']
        encoded = json.dumps(policy, separators=(',', ':'))
        command(guest, f'write ~/remount-policy {shlex.quote(encoded)}')
        wait_file(guest, disk, output, f'/home/{owner}/remount-policy', encoded.encode())
        command(guest, 'administrator set-policy ~/remount-policy', password)
        wait_file(guest, disk, output, '/state/runas.jsonc', encoded.encode())
        command(guest, 'runas Administrator /bin/write /etc/m37-system-proof before '
                '|| write ~/before-remount-denied yes')
        wait_file(guest, disk, output, f'/home/{owner}/before-remount-denied', b'yes')
        command(guest, 'runas Administrator /bin/remount-root && write ~/owner-remounted yes')
        guest.wait('init: trusted runas prompt ready')
        assert 'ext4: system root remounted read-write' not in guest.text()
        command(guest, password)
        guest.wait('ext4: system root remounted read-write')
        wait_file(guest, disk, output, f'/home/{owner}/owner-remounted', b'yes')
        command(guest, 'write /etc/m37-system-proof ordinary || write ~/ordinary-system-denied yes')
        wait_file(guest, disk, output, f'/home/{owner}/ordinary-system-denied', b'yes')
        command(guest, 'runas Administrator /bin/write /etc/m37-system-proof changed '
                '&& runas Administrator /bin/acl edit /etc/m37-system-proof --world rm '
                '&& cat /etc/m37-system-proof >~/system-proof')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/system-proof', b'changed')
        journal = read_funded_launches(snapshot)
        assert struct.unpack_from('<Q', journal, 4 * SLOT_BYTES + 120)[0] == 2
        assert journal[6 * SLOT_BYTES:6 * SLOT_BYTES + 17] == b'/bin/remount-root'
        screen.logout()
        sign_in(guest, other, other_password, 1001, 2)
        Desktop(guest).terminal()
        command(guest, 'runas Administrator /bin/remount-root || write ~/other-remount-denied yes')
        wait_file(guest, disk, output, f'/home/{other}/other-remount-denied', b'yes')
        assert guest.text().count('init: trusted runas prompt ready') == 1

    with boot(disk, output, 'owner-remount-reboot', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'cat /etc/m37-system-proof >~/system-proof-after-reboot')
        wait_file(guest, disk, output, f'/home/{owner}/system-proof-after-reboot', b'changed')
        command(guest, 'runas Administrator /bin/write /etc/m37-system-proof after '
                '|| write ~/after-remount-denied yes')
        wait_file(guest, disk, output, f'/home/{owner}/after-remount-denied', b'yes')
        assert 'ext4: system root remounted read-write' not in guest.text()
    print(f'Installed {accel} verified fresh owner-only remount, system ACL edits, and read-only reboot')


def qualify_audit(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    for count, (name, password) in enumerate(FIXTURE_ACCOUNTS, 1):
        with boot(disk, output, f'audit-{count}', accel) as guest:
            sign_in(guest, name, password, 999 + count, 1)
            screen = Desktop(guest)
            screen.terminal()
            command(guest, 'runas --forget && write ~/runasd-audit yes')
            snapshot = wait_file(guest, disk, output, f'/home/{name}/runasd-audit', b'yes',
                                 timeout=90)
            record = read_funded_launches(snapshot)[:SLOT_BYTES]
            if count == 1:
                command(guest, 'tag add m37-target && cp /bin/write /data/shared/m37-tagged-runas'
                        ' && acl set /data/shared/m37-tagged-runas --owner rwxm --world none'
                        ' --tag $(tag show m37-target) rx:none && write ~/runasd-tagged-executable yes')
                wait_file(guest, disk, output, f'/home/{name}/runasd-tagged-executable', b'yes')
                command(guest, 'runas --forget || write ~/runasd-target-execute-denied yes')
                wait_file(guest, disk, output, f'/home/{name}/runasd-target-execute-denied', b'yes')
                command(guest, 'tag assign m37-target alice && write ~/runasd-tag yes')
                wait_file(guest, disk, output, f'/home/{name}/runasd-tag', b'yes')
                empty = '{"version":1,"rules":[]}'
                command(guest, f'write ~/runasd-empty {shlex.quote(empty)}')
                wait_file(guest, disk, output, f'/home/{name}/runasd-empty', empty.encode())
                command(guest, 'administrator set-policy ~/runasd-empty', password)
                wait_file(guest, disk, output, '/state/runas.jsonc', empty.encode())
                command(guest, 'runas --forget && write ~/runasd-new-policy yes')
                updated = wait_file(guest, disk, output, f'/home/{name}/runasd-new-policy', b'yes')
                after = read(updated, '/log/runas/launches')
                assert struct.unpack_from('<3Q', record, 16)[0] == 1
                _, original_mount, original_entry, original_epoch = struct.unpack_from('<4Q', record, 16)
                _, current_mount, current_entry, current_epoch = struct.unpack_from('<4Q', after, 16)
                assert current_mount == original_mount and current_entry != original_entry
                assert current_epoch > original_epoch
            command(guest, 'write /data/log/runas/launches denied || write ~/runasd-audit-denied yes')
            snapshot = wait_file(guest, disk, output, f'/home/{name}/runasd-audit-denied', b'yes')
            record = read(snapshot, LAUNCH_STORE)[:SLOT_BYTES]
            assert record[:16] == b'M37A-AUDIT-TEST\0' and record[48:] == bytes(464)
            counter, mount, entry, epoch = struct.unpack_from('<4Q', record, 16)
            assert counter == count + 1 and mount and entry and epoch
            command(guest, 'write /data/log/runas/denials denied || write ~/runasd-denial-denied yes')
            snapshot = wait_file(guest, disk, output, f'/home/{name}/runasd-denial-denied', b'yes')
            denial = read(snapshot, '/log/runas/denials')
            assert denial[:16] == b'M37A-DENIAL-TEST' and denial[24:] == bytes(488)
            assert struct.unpack_from('<Q', denial, 16)[0] == counter
            # Guest.close kills QEMU. The next boot must recover the update.
        assert guest.proc.returncode == -9

    # A blocked staging path fails before the published policy can change.
    staging = output / 'policy-staging-conflict.ext4'
    shutil.copyfile(snapshot, staging)
    policy = read(staging, '/state/runas.jsonc')
    ext4(staging, 'mkdir /state/.m37a-policy-staging')
    install_data(disk, staging)
    name, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'policy-staging-conflict', accel) as guest:
        sign_in(guest, name, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/runasd-valid ' + shlex.quote(' {"version":1,"rules":[]}'))
        wait_file(guest, disk, output, f'/home/{name}/runasd-valid', b' {"version":1,"rules":[]}')
        command(guest, 'administrator set-policy ~/runasd-valid || write ~/runasd-error yes', password)
        wait_file(guest, disk, output, f'/home/{name}/runasd-error', b'yes')
        command(guest, 'runas --forget && write ~/runasd-policy-still-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{name}/runasd-policy-still-ready', b'yes')
        assert read(snapshot, '/state/runas.jsonc') == policy
        assert struct.unpack_from('<Q', read(snapshot, '/log/runas/launches'), 16)[0] == 4
        assert struct.unpack_from('<Q', read(snapshot, '/log/runas/denials'), 16)[0] == 4

    # Simulate a malformed retained volume. The daemon's slot authority must
    # never turn an audit pathname into authority to write account state.
    # Start offline mutations from the paused guest's durable witness.
    # The live disk can contain an unrelated in-flight write after QEMU exits.
    conflict = output / 'audit-conflict.ext4'
    shutil.copyfile(snapshot, conflict)
    policy = read(conflict, '/state/runas.jsonc')
    ext4(conflict, 'rm /log/runas/launches')
    ext4(conflict, 'symlink /log/runas/launches /data/state/runas.jsonc')
    install_data(disk, conflict)
    name, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'audit-conflict', accel) as guest:
        sign_in(guest, name, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'runas --forget || write ~/runasd-audit-conflict yes')
        snapshot = wait_file(guest, disk, output, f'/home/{name}/runasd-audit-conflict', b'yes')
        assert read(snapshot, '/state/runas.jsonc') == policy
    qualify_stale_target(disk, output, accel, snapshot)
    print(f'Installed {accel} runasd audit slot survived an abrupt restart and rejected foreign writes')


def qualify_stale_target(disk, output, accel, snapshot):
    # Keep the database binding and change only the target's native home inode.
    # The direct owner can still authenticate, so this reaches broker admission.
    volume = output / 'stale-target.ext4'
    shutil.copyfile(snapshot, volume)
    _, generation = stat(volume, '/home/alice', 'directory', 1001, 0o700)
    ext4(volume, f'set_inode_field /home/alice generation {(generation + 1) % (1 << 32)}')
    install_data(disk, volume)
    name, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'stale-target', accel) as guest:
        sign_in(guest, name, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'runas --forget 2>~/runasd-stale-target')
        wait_file(guest, disk, output, f'/home/{name}/runasd-stale-target',
                  b'runas: could not forget verification: error -116')
    print(f'Installed {accel} runasd rejected a replaced target home generation')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--audit', action='store_true',
                        help='exercise the audit slot on a GULTALL_M37A_RUNAS_AUDIT_TESTS image')
    mode.add_argument('--live', action='store_true',
                      help='exercise live delegation and remount using ENROLLED as a foreign live image')
    mode.add_argument('--remount', action='store_true',
                      help='exercise the installed owner-authorized remount and system ACL changes')
    args = parser.parse_args()
    check = qualify_live if args.live else qualify_remount if args.remount else qualify_audit if args.audit else qualify
    check(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
