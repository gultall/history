#!/usr/bin/env python3
"""Qualify the production GPT namespace through real Gultall shells and QEMU."""
import boot_configuration
import argparse
from contextlib import contextmanager
from pathlib import Path
import shutil
import subprocess
from uuid import uuid4

import disk_layout
import gultall
from qualify_m11c import Guest
from qualify_m12c import has_console_text, label_pixels
from qualify_m13a import type_text as console_keys
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m25a import digest, terminal
from qualify_m25b import backend
from qualify_m26 import arm_flush_error, once_flush_error, system_disk_stats
from qualify_m27_usb_root import boot as usb_guest, require_power_event
from qualify_m28a import command as console_command

ROOT_READY = 'BOOT: starting /bin/init from system root'
FLUSHED = 'power: services retired and native storage flushed'
VERSION = 'Milestone 28b'
# Expected stock inventory, independent of the image builder's payload selection.
SYSTEM_BIN = set("""
. .. ansidemo cat clear cmp compositor cp dmesg echo editor false head init
ipc_coordinator ipc_worker keyboard ln ls man mkdir now gultallsay printenv pwd rm
rmdir shell sleep stat tail terminal true wc write
""".split())
LEGACY_FILESYSTEM_PAYLOADS = ('filesystem', 'filesystem_rust')


def debug(volume, command):
    return subprocess.check_output(['debugfs', '-R', command, volume], text=True,
                                   stderr=subprocess.DEVNULL)


def names(volume, path):
    return {line.split('/')[5] for line in debug(volume, f'ls -p {path}').splitlines()
            if line.startswith('/')}


def inventory(image, data_image, directory):
    with image.open('rb') as source:
        layout = disk_layout.read_layout(source)
    esp, system = disk_layout.system_partitions(layout)
    boot_configuration.extract_text(f'{image}@@{esp.first * disk_layout.SECTOR}', directory / 'limine.conf')
    config = (directory / 'limine.conf').read_text()
    assert f'system-gpt-id={layout.identity}' in config
    assert f'system-partuuid={system.identity}' in config
    if data_image == image:
        assert len(layout.parts) == 3 and 'data-disk=same' in config
        data = layout.parts[2]
    else:
        assert len(layout.parts) == 2 and 'data-disk=00:08.0' in config
        with data_image.open('rb') as source:
            other = disk_layout.read_layout(source)
        data, = other.parts
        assert (data.kind, data.name) == (disk_layout.LINUX, 'Gultall data')
    assert f'data-partuuid={data.identity}' in config

    root = disk_layout.extract_partition(image, system, directory / 'initial-system.ext4')
    volume = disk_layout.extract_partition(data_image, data, directory / 'initial-data.ext4')
    assert names(root, '/') == {'.', '..', 'lost+found', 'bin', 'dev', 'etc',
                                'data', 'home', 'mnt', 'tmp', 'usr'}
    installed = names(root, '/bin')
    if installed != SYSTEM_BIN:
        raise ValueError(f'unexpected /bin inventory: missing={sorted(SYSTEM_BIN - installed)}, '
                         f'extra={sorted(installed - SYSTEM_BIN)}')
    assert names(root, '/usr') == {'.', '..', 'fonts', 'images', 'launcher', 'local', 'man'}
    assert names(root, '/mnt') == {'.', '..', 'host'}
    assert names(root, '/etc/init/services') == {'.', '..', 'desktop.jsonc', 'shell.jsonc'}
    assert debug(root, 'cat /etc/version.jsonc').encode() == (gultall.ROOT / 'config/version.jsonc').read_bytes()
    for path, target in (('/home', '/data/home'), ('/usr/local', '/data/local')):
        assert f'Fast link dest: "{target}"' in debug(root, f'stat {path}')
    assert names(volume, '/') == {'.', '..', 'lost+found', 'home', 'local',
                                  'etc', 'state', 'cache', 'log'}
    for path in ('/home/root/etc', '/local/bin', '/local/launcher', '/etc/init/services'):
        assert names(volume, path) == {'.', '..'}
    return system, data


def console_ready(guest, pixels=False, version=VERSION):
    guest.wait('BOOT 1: kernel entry', timeout=65)
    if pixels:
        label_pixels(guest.capture('version', display=0), version, 181)
    guest.wait(ROOT_READY)
    guest.wait(PROMPT)


def usb_case(output, image, accel):
    failure = output / 'once-flush-error.conf'
    once_flush_error(failure)
    with usb_guest(output, 'usb-first', image, accel, blkdebug=failure) as guest:
        console_ready(guest, pixels=True)
        assert 'USB: restricted VT-d block device ready' in guest.text()
        assert 'read-only' in guest.text() and 'read-write' in guest.text()
        shell = lambda *args, **kwargs: console_command(guest, *args, **kwargs)
        assert VERSION in shell('cat /etc/version.jsonc')
        for name in LEGACY_FILESYSTEM_PAYLOADS:
            shell(f'/bin/{name}', f'shell: /bin/{name}: error -2')
        shell('write /etc/version.jsonc bad', 'write: /etc/version.jsonc: error -30')
        shell('printenv HOME PATH', '/home/root')
        shell('cd ~', cwd='/data/home/root')
        shell('write ~/usb-note usb-persisted', cwd='/data/home/root')
        shell("echo '~' \\~ ~other", '~ ~ ~other', cwd='/data/home/root')
        shell('cd /')
        shell('ls /home', 'root/')
        shell('ls /usr/local', 'bin/')
        shell('ls /mnt/host', './')
        shell('ls /dev', 'klog')
        log = shell('cat /dev/klog').strip()
        assert 'BOOT 1: kernel entry' in log and log == shell('dmesg').strip()
        shell('write /tmp/note scratch')
        shell('cat /tmp/note', 'scratch')
        prompts = guest.text().count(PROMPT)
        console_keys(guest, 'reboot\n')
        guest.wait(FLUSHED)
        guest.wait(ROOT_READY, count=2, timeout=65)
        guest.wait(PROMPT, count=prompts + 1, timeout=65)
        console_command(guest, 'cat /data/home/root/usb-note', 'usb-persisted')
        console_command(guest, 'cat /tmp/note', 'cat: /tmp/note: error -2')
        arm_flush_error(guest, image)
        console_command(guest, 'shutdown', 'shutdown: power transition failed: error -5')
        assert guest.qmp('query-status')['running']
        assert system_disk_stats(guest)['failed_flush_operations'] == 1
        assert guest.text().count(FLUSHED) == 1
        console_command(guest, 'write ~/after-flush resumed')
        console_command(guest, 'cat ~/after-flush', 'resumed')
        console_keys(guest, 'shutdown\n')
        guest.wait(FLUSHED, count=2)
        require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')


@contextmanager
def graphical(output, name, image, data, accel, socket=None, extra_options=(), **guest_options):
    with Guest(4, name, root=output, system_image=image, data_image=data, graphics=True,
               ram=1024, accel=accel, debug_exit=False, host_share_socket=socket,
               extra_options=extra_options, **guest_options) as guest:
        guest.wait(ROOT_READY, timeout=65)
        guest.wait('init: desktop ready', timeout=65)
        screen = Desktop(guest)
        terminal(screen)
        screen.move(700, 440)
        letters = normal_letters(guest, screen, punctuation='.:[]-/~$_')

        def shell(label, line, text=None, cwd='/', new_cwd=None):
            before = len(f'gultall:{cwd} $ ')
            after = len(f'gultall:{new_cwd or cwd} $ ')
            type_text(guest, 'clear\n')
            screen.see(f'{label}-ready', lambda im: bar(im, A, before, 1, GRAY))
            type_text(guest, line + '\n')
            screen.see(label, lambda im: any(bar(im, A, after, row, GRAY) for row in range(2, 11))
                       and (text is None or any(text in row for row in read_rows(im, letters, A, 48, 11))))

        yield guest, shell


def split_case(output, image, data, selected, unrelated, replacement, accel, virtiofsd):
    marker = 'selected-data-persisted'
    wrong = ('-drive', f'if=none,id=wrong,format=raw,file={unrelated}',
             '-device', 'virtio-blk-pci,disable-legacy=on,drive=wrong,addr=10.0')
    unrelated_hash = digest(unrelated)
    with graphical(output, 'split-first', image, data, accel, extra_options=wrong) as (guest, shell):
        assert 'virtio-fs: mounted' not in guest.text()
        shell('home-environment', 'printenv HOME', '/home/root')
        shell('path-environment', 'printenv PATH', '/bin:/usr/local/bin')
        for name in LEGACY_FILESYSTEM_PAYLOADS:
            shell(f'{name}-absent', name, f'shell: {name}: error -2')
        shell('system-file', 'cat /etc/version.jsonc', VERSION)
        shell('root-write', 'mkdir /forbidden', 'error -30')
        shell('home-list', 'ls /home', 'root/')
        shell('home-cd', 'cd ~', '/data/home/root', new_cwd='/data/home/root')
        shell('home-write', f'write ~/note {marker}', cwd='/data/home/root')
        shell('home-backing', 'cat /data/home/root/note', marker, cwd='/data/home/root')
        shell('home-leave', 'cd /', cwd='/data/home/root', new_cwd='/')
        shell('local-list', 'ls /usr/local', 'launcher/')
        shell('local-cd', 'cd /usr/local', '/data/local', new_cwd='/data/local')
        shell('local-mkdir', 'mkdir example', cwd='/data/local')
        shell('package-install', 'cp /bin/echo example/run', cwd='/data/local')
        shell('link-install', 'ln -s ../example/run bin/demo', cwd='/data/local')
        shell('path-run', 'demo through-path', 'through-path', cwd='/data/local')
        shell('backing-run', '/data/local/example/run same-file', 'same-file', cwd='/data/local')
        shell('link-remove', 'rm bin/demo', cwd='/data/local')
        shell('path-removed', 'demo gone', 'error -2', cwd='/data/local')
        shell('target-runs', '/usr/local/example/run kept', 'kept', cwd='/data/local')
        type_text(guest, 'reboot')
        guest.key('ret', True, display=1, delay=0)
        guest.wait(FLUSHED)
        assert guest.proc.wait(timeout=30) == 0

    # Reboot with the configured function missing and an unrelated disk present.
    with Guest(4, 'recovery-absent', root=output, system_image=image, graphics=True,
               ram=1024, accel=accel, debug_exit=False, extra_options=wrong) as guest:
        console_ready(guest)
        diagnostic = f'Recovery: /data PARTUUID {selected.identity}: device: selected function absent'
        assert diagnostic in guest.text()
        assert 'init: desktop ready' not in guest.text()
        assert 'desktop.jsonc: configured' not in guest.text()
        assert has_console_text(guest.capture('recovery-console', display=0), diagnostic)
        console_command(guest, 'ls /bin', 'shell')
        assert VERSION in console_command(guest, 'cat /etc/version.jsonc')
        console_command(guest, 'write /data/no-volume fail', 'write: /data/no-volume: error -30')

    # A different valid GPT at the configured function must also be left alone.
    with Guest(1, 'recovery-wrong', root=output, system_image=image, data_image=unrelated,
               graphics=True, ram=1024, accel=accel, debug_exit=False) as guest:
        console_ready(guest)
        assert f'Recovery: /data PARTUUID {selected.identity}: partition absent' in guest.text()
        assert 'init: desktop ready' not in guest.text()
    assert digest(unrelated) == unrelated_hash

    # The right UUID with invalid ext4 also recovers without data writes.
    broken = output / 'broken-data.img'
    broken_fs = output / 'broken-data.ext4'
    with broken_fs.open('wb') as stream:
        stream.truncate(selected.blocks * disk_layout.SECTOR)
    disk_layout.create_image(broken, uuid4(),
                             [(disk_layout.LINUX, selected.identity, 'Gultall data', broken_fs)])
    broken_hash = digest(broken)
    with Guest(1, 'recovery-unmountable', root=output, system_image=image, data_image=broken,
               graphics=True, ram=1024, accel=accel, debug_exit=False) as guest:
        console_ready(guest)
        assert f'Recovery: /data PARTUUID {selected.identity}: mount failed:' in guest.text()
        assert 'init: desktop ready' not in guest.text()
    assert digest(broken) == broken_hash

    # Replace the system image without rewriting either the selected data disk
    # or the installed GPT/boot identities. Then restore the data and boot.
    data_hash = digest(data)
    gultall.replace_system(image, replacement)
    assert digest(data) == data_hash
    export = output / 'export'
    export.mkdir()
    (export / 'note').write_text('host share reached\n')
    with backend(virtiofsd, export, output / 'virtiofsd.log') as (_, socket):
        with graphical(output, 'split-restored', image, data, accel, socket, wrong) as (guest, shell):
            guest.wait('virtio-fs: mounted /mnt/host')
            shell('home-after-reboot', 'cat ~/note', marker)
            shell('package-after-reboot', '/usr/local/example/run kept', 'kept')
            shell('host-read', 'cat /mnt/host/note', 'host share reached')
            shell('root-still-read-only', 'mkdir /mnt/forbidden', 'error -30')
            type_text(guest, 'shutdown')
            guest.key('ret', True, display=1, delay=0)
            guest.wait(FLUSHED)
            assert guest.proc.wait(timeout=30) == 0
    assert digest(unrelated) == unrelated_hash


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--usb', type=Path, default=gultall.BUILD / 'gultall-system.img')
    parser.add_argument('--split', type=Path, required=True)
    parser.add_argument('--data', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--virtiofsd', default=shutil.which('virtiofsd') or '/usr/libexec/virtiofsd')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    usb, split, data = [output / name for name in ('usb.img', 'split.img', 'data.img')]
    for source, copy in zip((args.usb, args.split, args.data), (usb, split, data), strict=True):
        shutil.copyfile(source, copy)
    unrelated = output / 'unrelated.img'
    unrelated_fs = output / 'unrelated.ext4'
    with args.data.open('rb') as source:
        other, = disk_layout.read_layout(source).parts
    disk_layout.extract_partition(args.data, other, unrelated_fs)
    disk_layout.create_image(unrelated, uuid4(), [(disk_layout.LINUX, uuid4(), 'Other data', unrelated_fs)])
    for name, image, volume in (('usb', usb, usb), ('split', split, data)):
        directory = output / name
        directory.mkdir()
        system, selected = inventory(image, volume, directory)
        if name == 'usb':
            usb_case(output, image, args.accel)
        else:
            split_case(output, image, volume, selected, unrelated, args.usb, args.accel, args.virtiofsd)
        root = disk_layout.extract_partition(image, system, directory / 'final-system.ext4')
        if name == 'usb':
            assert digest(root) == digest(directory / 'initial-system.ext4')
        data_fs = disk_layout.extract_partition(volume, selected, directory / 'final-data.ext4')
        if name == 'usb':
            updated = output / 'usb-updated.img'
            shutil.copyfile(image, updated)
            gultall.replace_system(updated, args.split)
            with updated.open('rb') as source:
                assert disk_layout.read_layout(source).parts[2] == selected
            assert digest(disk_layout.extract_partition(updated, selected, directory / 'updated-data.ext4')) == digest(data_fs)
        for fs in (root, data_fs):
            subprocess.run(['e2fsck', '-fn', fs], check=True)
    print(f'M28b namespace, USB and split persistence, console recovery and host share PASS ({args.accel})')


if __name__ == '__main__':
    main()
