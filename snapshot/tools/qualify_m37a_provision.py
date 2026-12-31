#!/usr/bin/env python3
"""Exercise M37a provisioning and abrupt recovery in installed QEMU."""

import argparse
import json
from pathlib import Path
import re
import shutil
import struct
from uuid import UUID

import disk_layout
from gultall import ROOT, version_label
from qualify_m12c import label_pixels
from qualify_m26 import arm_flush_error, disk_stats, once_flush_error
from qualify_m30a import layout
from qualify_m32a_accounts import debugfs, read, stat
from qualify_m32a_login import boot_image
from qualify_m32a_retained import ext4, with_crc
from qualify_m34d import boot

ACCOUNTS = '/state/accounts'
POLICY = '/state/runas.jsonc'
HOME = '/home/Administrator'
AUDIT = '/log/runas/owner'
LEGACY_BYTES = 40
HEADER_BYTES = 48
RECORD_BYTES = 132
PROVISIONED = 'init: Administrator provisioning ready'
GREETER = 'init: graphical sign-in ready'
CUTS = ('before-pending', 'after-pending', 'before-home', 'after-home',
        'before-binding', 'after-binding', 'before-policy', 'after-policy',
        'before-ready', 'after-ready')
CUT_SELECTOR = '/etc/m37a-provision-cut'
STAGING = ('/state/.m37a-accounts-staging', '/state/.m37a-policy-staging')


def copy(source, target):
    with source.open('rb') as src, target.open('wb') as dst:
        shutil.copyfileobj(src, dst)


def set_private_file(volume, path, destination, contents):
    path.write_bytes(contents)
    ext4(volume, f'rm {destination}')
    ext4(volume, f'write {path} {destination}')
    ext4(volume, f'set_inode_field {destination} mode 0100600')
    acl = path.with_suffix('.acl')
    acl.write_bytes(bytes((1, 0, 0, 0)) + bytes(16) + bytes((11, 0, 0, 0)))
    ext4(volume, f'ea_set -f {acl} {destination} trusted.gultall.acl')


def set_database(volume, path, database):
    set_private_file(volume, path, ACCOUNTS, database)


def pending(database, old_record=None):
    revision, = struct.unpack_from('<I', database, 8)
    prefix = bytearray(database[:36])
    struct.pack_into('<I', prefix, 8, 3)
    header = with_crc(prefix + struct.pack('<II', 1, 1))
    records = database[LEGACY_BYTES if revision == 2 else HEADER_BYTES:]
    if old_record is not None:
        records = old_record + records[RECORD_BYTES:]
    return header + records


def run_guest(image, output, name, accel, *, migrate, error=None):
    with boot(image, output, name, accel) as guest:
        if name == 'legacy':
            guest.wait('BOOT 1: kernel entry', timeout=60)
            version = version_label((ROOT / 'config/version.jsonc').read_bytes())
            label_pixels(guest.capture('version', display=0), version, 181)
        if migrate:
            guest.wait(PROVISIONED, timeout=60)
        if error is not None:
            guest.wait(f'init: runas provisioning unavailable errno={error}', timeout=60)
        guest.wait(GREETER, timeout=60)
        if not migrate:
            assert PROVISIONED not in guest.text()


def data(image, output):
    part = layout(image).parts[-1]
    return disk_layout.extract_partition(image, part, output)


def install_data(image, volume):
    install_partition(image, layout(image).parts[-1], volume)


def install_partition(image, part, volume):
    assert volume.stat().st_size == part.blocks * disk_layout.SECTOR
    with volume.open('rb') as src, image.open('r+b') as dst:
        dst.seek(part.first * disk_layout.SECTOR)
        shutil.copyfileobj(src, dst)


def expected_state(legacy, volume):
    database = read(volume, ACCOUNTS)
    assert struct.unpack_from('<I', database, 8) == (3,)
    assert struct.unpack_from('<II', database, 36) == (1, 2)
    assert with_crc(database[:44]) == database[:HEADER_BYTES]
    assert legacy[12:36] == database[12:36]
    original = legacy[LEGACY_BYTES:LEGACY_BYTES + RECORD_BYTES]
    admin = database[HEADER_BYTES:HEADER_BYTES + RECORD_BYTES]
    assert original[:4] == admin[:4] and original[12:128] == admin[12:128]
    assert database[HEADER_BYTES + RECORD_BYTES:] == legacy[LEGACY_BYTES + RECORD_BYTES:]
    assert not admin[12] and not any(admin[48:112])
    inode, generation = stat(volume, HOME, 'directory', 1, 0o700)
    assert (inode, generation) == struct.unpack_from('<II', admin, 4)
    stat(volume, POLICY, 'regular', 0, 0o600)
    stat(volume, AUDIT, 'regular', 0, 0o600)
    assert read(volume, AUDIT) == bytes(64 * 1024)
    audit_inode, _ = debugfs(volume, f'stat {AUDIT}')
    blocks = re.search(rb'Blockcount:\s*(\d+)', audit_inode)
    assert blocks and int(blocks[1]) >= 128, audit_inode
    for staging in STAGING:
        assert b'File not found' in debugfs(volume, f'stat {staging}')[1]
    return database, read(volume, POLICY), (inode, generation)


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    legacy = read(output / 'enrolled.img', ACCOUNTS)
    assert struct.unpack_from('<I', legacy, 8) == (2,)
    original = legacy[LEGACY_BYTES:LEGACY_BYTES + RECORD_BYTES]
    run_guest(disk, output, 'legacy', accel, migrate=True)
    ready = data(disk, output / 'ready.ext4')
    database, policy, binding = expected_state(legacy, ready)
    rule, = json.loads(policy)['rules']
    assert rule['authentication'] == 'timeout' and rule['timeout_seconds'] == 300
    assert rule['require_direct_login'] and rule['action'] == '*'
    assert UUID(rule['target']).bytes == original[112:128]
    owner_id, = struct.unpack_from('<I', legacy, 12)
    owner_uuids = [
        legacy[offset + 112:offset + 128]
        for offset in range(LEGACY_BYTES, len(legacy), RECORD_BYTES)
        if struct.unpack_from('<I', legacy, offset) == (owner_id,)
    ]
    assert [UUID(rule['identity']).bytes] == owner_uuids
    print(f'{accel}: legacy migration and boot version passed', flush=True)

    for name, with_home, with_binding, with_policy in (
        ('pending-unbound', False, False, False),
        ('pending-created', True, False, False),
        ('pending-bound', True, True, False),
        ('pending-policy', True, True, True),
    ):
        volume = output / f'{name}.ext4'
        copy(ready if with_home else output / 'enrolled.img', volume)
        if with_home and not with_policy:
            ext4(volume, f'rm {POLICY}')
        pending_database = pending(database if with_binding else legacy, None if with_binding else original)
        set_database(volume, output / 'accounts.pending', pending_database)
        if name == 'pending-unbound':
            stale = output / 'stale-staging'
            stale.write_bytes(b'interrupted staging bytes')
            for staging in STAGING:
                ext4(volume, f'write {stale} {staging}')
        install_data(disk, volume)
        run_guest(disk, output, name, accel, migrate=True)
        _, recovered_policy, recovered_binding = expected_state(legacy, data(disk, volume))
        assert recovered_policy == policy
        if with_home:
            assert recovered_binding == binding
        print(f'{accel}: {name} recovered', flush=True)

    volume = output / 'conflicting-home.ext4'
    copy(ready, volume)
    ext4(volume, f'rm {POLICY}')
    ext4(volume, f'set_inode_field {HOME} uid 1000')
    conflict = pending(legacy, original)
    set_database(volume, output / 'accounts.pending', conflict)
    install_data(disk, volume)
    run_guest(disk, output, 'conflicting-home', accel, migrate=False, error=-13)
    data(disk, volume)
    assert read(volume, ACCOUNTS) == conflict
    assert stat(volume, HOME, 'directory', 1000, 0o700) == binding
    assert b'File not found' in debugfs(volume, f'stat {POLICY}')[1]
    print(f'{accel}: conflicting home preserved without publishing a policy', flush=True)

    volume = output / 'conflicting-binding.ext4'
    copy(ready, volume)
    wrong_binding = bytearray(database[HEADER_BYTES:HEADER_BYTES + RECORD_BYTES - 4])
    struct.pack_into('<I', wrong_binding, 8, binding[1] ^ 1)
    conflict = pending(database, with_crc(wrong_binding))
    set_database(volume, output / 'accounts.pending', conflict)
    install_data(disk, volume)
    run_guest(disk, output, 'conflicting-binding', accel, migrate=False, error=-116)
    data(disk, volume)
    assert read(volume, ACCOUNTS) == conflict
    assert read(volume, POLICY) == policy
    assert stat(volume, HOME, 'directory', 1, 0o700) == binding
    print(f'{accel}: mismatched bound generation preserved without repair writes', flush=True)

    volume = output / 'conflicting-policy.ext4'
    copy(ready, volume)
    wrong_policy = b'{"version":1,"rules":[]}\n'
    set_private_file(volume, output / 'different-policy', POLICY, wrong_policy)
    conflict = pending(database)
    set_database(volume, output / 'accounts.pending', conflict)
    install_data(disk, volume)
    run_guest(disk, output, 'conflicting-policy', accel, migrate=False, error=-74)
    data(disk, volume)
    assert read(volume, ACCOUNTS) == conflict
    assert read(volume, POLICY) == wrong_policy
    assert stat(volume, HOME, 'directory', 1, 0o700) == binding
    print(f'{accel}: a different pending policy was preserved without admission', flush=True)

    volume = output / 'missing-policy.ext4'
    copy(ready, volume)
    ext4(volume, f'rm {POLICY}')
    install_data(disk, volume)
    for attempt in range(2):
        run_guest(disk, output, f'missing-policy-{attempt}', accel, migrate=False, error=-2)
        data(disk, volume)
        assert read(volume, ACCOUNTS) == database
        assert b'File not found' in debugfs(volume, f'stat {POLICY}')[1]
    print(f'{accel}: ready database preserved the missing policy across two boots', flush=True)


def qualify_interruptions(system, enrolled, output, accel, *, flush_faults, checkpoint=None):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    legacy_volume = output / 'enrolled.img'
    legacy = read(legacy_volume, ACCOUNTS)
    assert struct.unpack_from('<I', legacy, 8) == (2,)
    root = layout(disk).parts[1]
    recovery_root = output / 'root.img'
    cut_root = output / 'cut-root.img'
    selector = output / 'selector'
    expected_policy = None
    config = output / 'flush.conf' if flush_faults else None
    if config is not None:
        once_flush_error(config)

    for stage, label in enumerate(CUTS, start=1):
        if (checkpoint is not None and label != checkpoint) or (flush_faults and stage % 2 == 0):
            continue
        install_data(disk, legacy_volume)
        copy(recovery_root, cut_root)
        selector.write_bytes(bytes((stage | 0x80 if flush_faults else stage,)))
        ext4(cut_root, f'write {selector} {CUT_SELECTOR}')
        install_partition(disk, root, cut_root)
        with boot(disk, output, f'interrupt-{label}', accel, system_blkdebug=config) as guest:
            if flush_faults:
                guest.wait(f'M37a provisioning arm flush fault {stage}\n', timeout=60)
                guest.qmp('stop')
                arm_flush_error(guest, disk)
                guest.qmp('cont')
                guest.wait('init: runas provisioning unavailable errno=-5', timeout=30)
                assert disk_stats(guest, 'system')['failed_flush_operations'] == 1
                assert PROVISIONED not in guest.text()
            else:
                guest.wait(f'M37a provisioning checkpoint {stage}\n', timeout=60)
                assert GREETER not in guest.text()
                if label == 'before-home':
                    assert 'M37a reserved provisioning record substitution denied' in guest.text()
            # Guest.__exit__ sends SIGKILL without requesting a guest shutdown.
        assert guest.proc.returncode == -9, guest.proc.returncode

        interrupted = data(disk, output / f'{label}-interrupted.ext4')
        binding = stat(interrupted, HOME, 'directory', 1, 0o700) if stage >= 4 else None
        durable_policy = read(interrupted, POLICY) if stage >= 8 else None
        if not flush_faults:
            database = read(interrupted, ACCOUNTS)
            if stage == 1:
                assert database == legacy
            else:
                assert struct.unpack_from('<II', database, 36) == (1, 2 if stage == 10 else 1)
                assert with_crc(database[:44]) == database[:HEADER_BYTES]
                admin = database[HEADER_BYTES:HEADER_BYTES + RECORD_BYTES]
                assert with_crc(admin[:-4]) == admin
                assert struct.unpack_from('<II', admin, 4) == (binding if stage >= 6 else (0, 0))
                assert database[HEADER_BYTES + RECORD_BYTES:] == legacy[LEGACY_BYTES + RECORD_BYTES:]
            if binding is None:
                assert b'File not found' in debugfs(interrupted, f'stat {HOME}')[1]
            if durable_policy is None:
                assert b'File not found' in debugfs(interrupted, f'stat {POLICY}')[1]

        # Boot the same data bytes with the unmodified installed system root.
        install_partition(disk, root, recovery_root)
        with boot(disk, output, f'recover-{label}', accel) as guest:
            guest.wait(GREETER, timeout=60)
            assert 'runas provisioning unavailable' not in guest.text()
            if not flush_faults and stage < len(CUTS):
                assert PROVISIONED in guest.text()
        _, policy, recovered_binding = expected_state(
            legacy, data(disk, output / f'{label}-recovered.ext4'))
        if expected_policy is None:
            expected_policy = policy
        assert policy == expected_policy
        if durable_policy is not None:
            assert policy == durable_policy
        if binding is not None:
            assert recovered_binding == binding
        interruption = 'block flush failure' if flush_faults else 'abrupt cut'
        print(f'{accel}: recovered from {interruption} {label}', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path, help='installed revision 2 fixture with no automatic login')
    parser.add_argument('output', type=Path, help='new directory for disposable disks and captures')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument('--cuts', action='store_true',
                       help='cut power at each checkpoint (requires GULTALL_M37A_PROVISION_CUTS=1)')
    modes.add_argument('--flush-faults', action='store_true',
                       help='fail a native block flush per operation (requires the same opt-in image)')
    parser.add_argument('--checkpoint', choices=CUTS,
                        help='run one selected interruption checkpoint')
    args = parser.parse_args()
    if args.checkpoint and not (args.cuts or args.flush_faults):
        parser.error('--checkpoint requires --cuts or --flush-faults')
    if args.checkpoint and args.flush_faults and not args.checkpoint.startswith('before-'):
        parser.error('--flush-faults selects before-operation checkpoints only')
    inputs = (args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
    if args.cuts or args.flush_faults:
        qualify_interruptions(*inputs, flush_faults=args.flush_faults, checkpoint=args.checkpoint)
    else:
        qualify(*inputs)
