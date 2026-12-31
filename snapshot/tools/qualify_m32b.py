#!/usr/bin/env python3
"""Qualify graphical M32b sessions using disposable copies of installed disks."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

import disk_layout
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import read_ppm
from qualify_m30a import FIXTURE_ACCOUNTS, layout, observe
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_greeter import credentials, focus, logout, terminal, wait_screen
from qualify_m32a_login import SignedInDesktop
from qualify_m32a_retained import ext4


PAPER = bytes.fromhex('fffce2')
READY = 'init: desktop ready'
GREETER = 'init: graphical sign-in ready'
DELAY = 20


def content_origin(image):
    """Find the top of the app's cream tip panel regardless of cascade offset."""
    width, height, data = image
    for y in range(height):
        row = data[y * width * 3:(y + 1) * width * 3]
        x = row.find(PAPER * 32)
        if x >= 30 and x % 3 == 0:
            return x // 3 - 10, y - 45
    return None


def region(image, x, y, width, height):
    screen_width, _, rgb = image
    return b''.join(rgb[(row * screen_width + x) * 3:(row * screen_width + x + width) * 3]
                    for row in range(y, y + height))


def welcome(guest, name):
    image = observe(guest, name, lambda im: content_origin(im) is not None, timeout=15)
    x, y = content_origin(image)
    background = region(image, x + 12, y + 40, 128, 1)
    assert bytes.fromhex('1e242e') * 32 in background, 'Welcome background is not dark'
    tip = region(image, x + 21, y + 64, 380, 64)
    assert tip != PAPER * (380 * 64), 'Welcome panel has no tip text'
    return image, (x, y), tip


def no_welcome(guest, name, seconds=1):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        image = read_ppm(guest.capture(name, display=1))
        assert content_origin(image) is None, 'Welcome unexpectedly created a window'
        time.sleep(.1)


def sign_in(guest, user, count):
    index = next(i for i, account in enumerate(FIXTURE_ACCOUNTS) if account[0] == user)
    guest.wait(GREETER, count=count, timeout=60)
    wait_screen(guest, f'greeter-{count}', focus)
    credentials(guest, *FIXTURE_ACCOUNTS[index])
    guest.wait(f'init: manual login admitted account={1000 + index}')


def installed_copies(system, data, output):
    output.mkdir(parents=True)
    boot = output / 'boot.img'
    subprocess.run(['cp', '--reflink=auto', '--sparse=always', system, boot], check=True)
    if system.samefile(data):
        return boot, None
    separate = output / 'data.img'
    subprocess.run(['cp', '--reflink=auto', '--sparse=always', data, separate], check=True)
    return boot, separate


def data_snapshot(disk, name):
    part, = (part for part in layout(disk).parts if part.name == 'Gultall data')
    return part, disk_layout.extract_partition(disk, part, disk.parent / name)


def seed(disk, *, overrides):
    part, volume = data_snapshot(disk, 'before.ext4')

    def file(path, content, uid=0, mode='0100755'):
        source = disk.parent / 'action.fixture'
        source.write_text(content)
        ext4(volume, f'write {source} {path}')
        ext4(volume, f'set_inode_field {path} uid {uid}')
        ext4(volume, f'set_inode_field {path} mode {mode}')

    def directory(path, uid=0):
        ext4(volume, f'mkdir {path}')
        ext4(volume, f'set_inode_field {path} uid {uid}')

    directory('/etc/login.d')
    directory('/home/alice/login.d', 1001)
    directory('/home/root/login.d', 1000)
    if overrides:
        file('/etc/login.d/welcome', '#!/bin/shell\necho M32B machine welcome $USER\n')
        file('/home/root/login.d/welcome', '#!/bin/shell\necho M32B personal welcome $USER\n', 1000)
        file('/etc/login.d/refused', '#!/bin/shell\necho M32B lower refused ran\n')
        file('/home/root/login.d/refused', 'invalid image\n', 1000)
        # Exercise sorting after the initial page-backed action array grows.
        for index in range(48):
            file(f'/etc/login.d/z-invalid-{index:02}', 'invalid image\n')
    else:
        file('/etc/login.d/machine', '#!/bin/shell\necho M32B machine action $USER\n')
        file('/home/alice/login.d/invalid', 'invalid image\n', 1001)
        tips = Path(__file__).resolve().parents[1] / 'config/welcome-tips.txt'
        last_tip = sum(bool(line.strip()) for line in tips.read_text().splitlines()) - 1
        if b'File not found' in debugfs(volume, 'stat /home/alice/etc')[1]:
            directory('/home/alice/etc', 1001)
        file('/home/alice/etc/welcome-position.jsonc',
             json.dumps({'next_tip': last_tip}), 1001, mode='0100644')
        file('/home/alice/login.d/x-independent',
             '#!/bin/shell\necho M32B personal action $USER\npwd\n./delayed\n', 1001)
        file('/home/alice/delayed',
             f'#!/bin/shell\necho M32B descendant start\nsleep {DELAY}\n'
             'echo escaped > descendant-escaped\n'
             'echo M32B descendant escaped\n', 1001)
    with volume.open('rb') as source, disk.open('r+b') as destination:
        destination.seek(part.first * disk_layout.SECTOR)
        shutil.copyfileobj(source, destination)


def guest_for(boot, data, output, accel):
    return Guest(4, 'guest', root=output, system_image=boot, data_image=data,
                 accel=accel, graphics=True, ram=1024, debug_exit=False)


def version(guest):
    guest.wait('BOOT 1: kernel entry', timeout=60)
    label_pixels(guest.capture('version', display=0), 'Milestone 32b', 181)


def sessions(system, data, output, accel):
    boot, separate = installed_copies(system, data, output)
    seed(separate or boot, overrides=False)
    with guest_for(boot, separate, output, accel) as guest:
        version(guest)
        guest.wait('init: automatic login admitted account=1001', timeout=60)
        guest.wait(READY)
        desktop = SignedInDesktop(guest)
        guest.wait('login actions: launch invalid (-8)')
        guest.wait('M32B descendant start')
        guest.wait('/data/home/alice\n')
        _, _, last = welcome(guest, 'alice-last-tip')
        logout(desktop)
        guest.wait(GREETER)

        sign_in(guest, 'alice', 1)
        guest.wait(READY, count=2)
        desktop = SignedInDesktop(guest)
        guest.wait('M32B descendant start', count=2)
        image, (x, y), first = welcome(guest, 'alice-wrapped-tip')
        assert last != first, 'second login repeated the last tip'
        box = (x + 10, y + 172, 14, 14)
        unchecked = region(image, *box)
        desktop.click(x + 15, y + 178)
        desktop.move(x + 270, y + 177)
        observe(guest, 'alice-checked',
                lambda frame: region(frame, *box) != unchecked, timeout=15)
        desktop.key('ret')
        observe(guest, 'alice-closed', lambda frame: content_origin(frame) is None, timeout=15)
        no_welcome(guest, 'alice-dismissed')
        logout(desktop)

        sign_in(guest, 'alice', 2)
        guest.wait(READY, count=3)
        guest.wait('M32B descendant start', count=3)
        no_welcome(guest, 'alice-suppressed')
        logout(terminal(guest, 'alice'))

        sign_in(guest, 'root', 3)
        guest.wait(READY, count=4)
        guest.wait('M32B machine action root')
        _, _, owner_tip = welcome(guest, 'root-first-tip')
        assert owner_tip == first, 'tip positions were shared between accounts'
        # Any descendant surviving logout had ample time to finish its sleep.
        no_escape_until = time.monotonic() + DELAY + 1
        while time.monotonic() < no_escape_until:
            assert 'M32B descendant escaped' not in guest.text()
            time.sleep(.25)
        log = guest.text()
        for marker in ('M32B personal action alice', 'M32B machine action alice',
                       'login actions: launch invalid (-8)', 'M32B descendant start'):
            assert log.count(marker) == 3, marker
        assert log.count('M32B machine action root') == 1
        assert log.count('init: automatic login admitted account=1001') == 1
    _, volume = data_snapshot(separate or boot, 'after.ext4')
    assert json.loads(read(volume, '/home/alice/etc/welcome.jsonc')) == {'suppress': True}
    assert json.loads(read(volume, '/home/alice/etc/welcome-position.jsonc')) == {'next_tip': 1}
    assert json.loads(read(volume, '/home/root/etc/welcome-position.jsonc')) == {'next_tip': 1}
    assert b'File not found' in debugfs(volume, 'stat /home/alice/descendant-escaped')[1]
    print(f'{accel}: automatic and manual actions, failure isolation, logout, tip rotation '
          'and personal suppression passed')


def precedence(system, data, output, accel):
    boot, separate = installed_copies(system, data, output)
    seed(separate or boot, overrides=True)
    with guest_for(boot, separate, output, accel) as guest:
        guest.wait(READY, timeout=60)
        guest.wait('M32B machine welcome alice')
        no_welcome(guest, 'machine-replaced-system')
        logout(SignedInDesktop(guest))
        sign_in(guest, 'root', 1)
        guest.wait(READY, count=2)
        guest.wait('M32B personal welcome root')
        guest.wait('login actions: launch refused (-8)')
        guest.wait('login actions: launch z-invalid-47 (-8)', count=2)
        no_welcome(guest, 'personal-replaced-machine')
        log = guest.text()
        assert log.count('M32B machine welcome alice') == 1
        # Alice legitimately ran the machine entry. Root selected an invalid
        # personal entry with the same name and must not fall back.
        assert log.count('M32B lower refused ran') == 1
        assert 'M32B machine welcome root' not in log
        assert log.count('M32B personal welcome root') == 1
        assert log.count('login actions: launch z-invalid-') == 96
    print(f'{accel}: all login.d precedence layers and no fallback on launch failure passed')


def retained(system, data, output, accel):
    boot, separate = installed_copies(system, data, output)
    with guest_for(boot, separate, output, accel) as guest:
        version(guest)
        sign_in(guest, 'root', 1)
        guest.wait(READY)
        welcome(guest, 'retained-account-welcome')
    print(f'{accel}: retained account reached Welcome and rendered the M32b splash')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('phase', choices=('sessions', 'precedence', 'retained'))
    parser.add_argument('system', type=Path, help='detached Bitblast system disk')
    parser.add_argument('data', type=Path, help='Bitblast data disk, or the system disk for same-disk installs')
    parser.add_argument('output', type=Path, help='new directory for disposable copies and captures')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    {'sessions': sessions, 'precedence': precedence, 'retained': retained}[args.phase](
        args.system.resolve(), args.data.resolve(), args.output.resolve(), args.accel)


if __name__ == '__main__':
    main()
