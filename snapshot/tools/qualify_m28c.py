#!/usr/bin/env python3
"""Exercise live root remount and two-volume power preflight in stock Gultall."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess

import disk_layout
import gultall
from qualify_m11c import Guest
from qualify_m13a import type_text as console_keys
from qualify_m19b import PROMPT, type_text
from qualify_m25a import digest
from qualify_m26 import arm_flush_error, disk_stats, once_flush_error
from qualify_m27_usb_root import boot as usb_guest, require_power_event
from qualify_m28a import command
from qualify_m28b import FLUSHED, ROOT_READY, console_ready, graphical, inventory

VERSION = 'Milestone 28c'
REMOUNTED = 'System root is writable until reboot.'
RECOVERED = 'ext4: recovered system root before read-only mount'
ROOT_NOTE = '/etc/m28c-root'
DATA_NOTE = '/data/home/root/m28c-data'


def write_error(path):
    return f'write: {path}: error -30'


def power_off(guest):
    require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')


def shutdown(guest, *, graphical=False, count=1):
    # S5 can stop QEMU before a key-up event is accepted.
    keys = type_text if graphical else console_keys
    keys(guest, 'shutdown')
    guest.key('ret', True, display=int(graphical), delay=0)
    guest.wait(FLUSHED, count=count)
    power_off(guest)


def usb_case(output, image, root, accel):
    failure = output / 'remount-flush.conf'
    once_flush_error(failure)
    with usb_guest(output, 'usb-remount', image, accel, blkdebug=failure) as guest:
        console_ready(guest, pixels=True, version=VERSION)
        assert f'OS VERSION: {VERSION}' in guest.text()
        assert VERSION in command(guest, 'cat /etc/version.jsonc')
        assert 'USB: restricted VT-d block device ready' in guest.text()
        command(guest, f'write {ROOT_NOTE} denied', write_error(ROOT_NOTE))
        assert 'usage:' in command(guest, 'remount-root unexpected')
        arm_flush_error(guest, image)
        command(guest, 'remount-root', 'remount-root: remount failed: error -5')
        assert disk_stats(guest, 'system')['failed_flush_operations'] == 1
        command(guest, f'write {ROOT_NOTE} denied', write_error(ROOT_NOTE))
        command(guest, 'cd /etc', cwd='/etc')
        command(guest, 'remount-root', REMOUNTED, cwd='/etc')
        command(guest, 'remount-root', REMOUNTED, cwd='/etc')
        command(guest, 'write m28c-root usb-root', cwd='/etc')
        command(guest, 'write ~/m28c-data usb-data', cwd='/etc')
        command(guest, 'ln -s /etc/m28c-root /etc/m28c-link', cwd='/etc')
        command(guest, 'cat /etc/m28c-link', 'usb-root', cwd='/etc')
        command(guest, 'rmdir /tmp', 'rmdir: /tmp: error -16', cwd='/etc')
        prompts = guest.text().count(PROMPT)
        console_keys(guest, 'reboot\n')
        guest.wait(FLUSHED)
        guest.wait(ROOT_READY, count=2, timeout=65)
        guest.wait(PROMPT, count=prompts + 1, timeout=65)
        require_power_event(guest, ('RESET', 'guest-reset'), 'running')
        command(guest, f'cat {ROOT_NOTE}', 'usb-root')
        command(guest, f'cat {DATA_NOTE}', 'usb-data')
        command(guest, f'write {ROOT_NOTE} denied', write_error(ROOT_NOTE))

        # A removed working directory remains pinned until process retirement.
        # Power preflight holds the root gate through that retirement.
        command(guest, 'remount-root', REMOUNTED)
        command(guest, 'mkdir /etc/m28c-held')
        command(guest, 'cd /etc/m28c-held', cwd='/etc/m28c-held')
        command(guest, 'rmdir /etc/m28c-held', cwd='<cwd unavailable>')
        shutdown(guest, count=2)

    with image.open('rb') as disk:
        # The durable ext4 s_last_orphan proves this actually exercises boot
        # recovery, independent of the worker's scheduling before shutdown.
        disk.seek(root.first * disk_layout.SECTOR + 1024 + 0xe8)
        assert int.from_bytes(disk.read(4), 'little') != 0
    with usb_guest(output, 'usb-cold', image, accel) as guest:
        console_ready(guest)
        guest.wait(RECOVERED)
        command(guest, f'cat {ROOT_NOTE}', 'usb-root')
        command(guest, f'cat {DATA_NOTE}', 'usb-data')
        command(guest, 'cat /etc/m28c-held', 'cat: /etc/m28c-held: error -2')
        command(guest, f'write {ROOT_NOTE} denied', write_error(ROOT_NOTE))
        shutdown(guest)
    print(f'{accel}: USB remount retry, reboot, pinned orphan and cold readback PASS', flush=True)


def split_failure(output, image, root, data, accel, drive):
    failure = output / f'{drive}-flush.conf'
    once_flush_error(failure)
    debug_option = {f'{drive}_blkdebug': failure}
    with graphical(output, f'{drive}-failure', image, data, accel,
                   extra_options=('-no-shutdown',), **debug_option) as (guest, shell):
        shell('root-read-only', 'mkdir /etc/m28c-denied', 'error -30')
        shell('remount', 'remount-root', 'writable until reboot.')
        shell('write-root', f'write {ROOT_NOTE} {drive}-root')
        shell('write-data', f'write ~/m28c-data {drive}-data')
        before = {name: disk_stats(guest, name) for name in ('system', 'data')}
        arm_flush_error(guest, image if drive == 'system' else data, drive)
        shell('shutdown-error', 'shutdown', 'failed: error -5')
        assert guest.qmp('query-status')['running']
        assert FLUSHED not in guest.text()
        path = '/' if drive == 'system' else 'native data'
        guest.wait(f'power: {path} checkpoint or flush failed: Io')
        for name in before:
            stats = disk_stats(guest, name)
            assert stats['failed_flush_operations'] == int(name == drive)
            if name == 'system' and drive == 'data':
                assert stats['flush_operations'] > before[name]['flush_operations']

        shell('resume-root', f'write {ROOT_NOTE} {drive}-root-resumed')
        shell('resume-data', f'write ~/m28c-data {drive}-data-resumed')
        shell('read-root', f'cat {ROOT_NOTE}', f'{drive}-root-resumed')
        shell('read-data', f'cat ~/m28c-data', f'{drive}-data-resumed')
        shutdown(guest, graphical=True)

    # Firmware can update the ESP. Compare the ext4 root span itself.
    root_snapshot = output / f'{drive}-cold-system.ext4'
    root_hash = digest(disk_layout.extract_partition(image, root, root_snapshot))
    with graphical(output, f'{drive}-cold', image, data, accel,
                   extra_options=('-no-shutdown',)) as (guest, shell):
        shell('root-readback', f'cat {ROOT_NOTE}', f'{drive}-root-resumed')
        shell('data-readback', 'cat ~/m28c-data', f'{drive}-data-resumed')
        shell('root-read-only', f'write {ROOT_NOTE} denied', 'error -30')
        shutdown(guest, graphical=True)
    assert digest(disk_layout.extract_partition(image, root, root_snapshot)) == root_hash
    print(f'{accel}: {drive} flush error, both volumes usable, retry and cold readback PASS',
          flush=True)


def recovery_case(output, image, data, selected, accel):
    # Attach the selected data contents at the wrong PCI function.
    data_hash = digest(data)
    wrong = ('-drive', f'if=none,id=untouched,format=raw,file={data}',
             '-device', 'virtio-blk-pci,disable-legacy=on,drive=untouched,addr=10.0')
    with Guest(1, 'recovery', root=output, system_image=image, graphics=True,
               ram=1024, accel=accel, debug_exit=False,
               extra_options=('-no-shutdown', *wrong)) as guest:
        console_ready(guest)
        assert f'Recovery: /data PARTUUID {selected.identity}: device: selected function absent' in guest.text()
        assert 'desktop.jsonc: configured' not in guest.text()
        command(guest, 'write /data/m28c-denied denied', write_error('/data/m28c-denied'))
        command(guest, 'remount-root', REMOUNTED)
        command(guest, 'write /etc/m28c-recovery recovery-root')
        command(guest, 'cat /etc/m28c-recovery', 'recovery-root')
        shutdown(guest)
    assert digest(data) == data_hash
    print(f'{accel}: recovery shell remount and root-only shutdown PASS', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--usb', type=Path, default=gultall.BUILD / 'gultall-system.img')
    parser.add_argument('--split', type=Path, required=True)
    parser.add_argument('--data', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    usb, split, data = [output / name for name in ('usb.img', 'split.img', 'data.img')]
    for source, copy in zip((args.usb, args.split, args.data), (usb, split, data), strict=True):
        shutil.copyfile(source, copy)
    assert json.loads((gultall.ROOT / 'config/version.jsonc').read_text())['label'] == VERSION
    for name, image, volume in (('usb', usb, usb), ('split', split, data)):
        directory = output / name
        directory.mkdir()
        root, selected_data = inventory(image, volume, directory)
        if name == 'usb':
            usb_case(directory, image, root, args.accel)
        else:
            for drive in ('system', 'data'):
                split_failure(directory, image, root, volume, args.accel, drive)
            recovery_case(directory, image, volume, selected_data, args.accel)
        for disk, part, filename in ((image, root, 'final-system.ext4'),
                                     (volume, selected_data, 'final-data.ext4')):
            fs = disk_layout.extract_partition(disk, part, directory / filename)
            subprocess.run(['e2fsck', '-fn', fs], check=True)
    print(f'M28c live root remount and ordered two-volume durability PASS ({args.accel})')


if __name__ == '__main__':
    main()
