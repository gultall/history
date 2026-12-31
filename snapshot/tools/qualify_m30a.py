#!/usr/bin/env python3
"""Install and reinstall through the real graphical guest on disposable disks."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import time
from uuid import uuid4

import disk_layout
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel, read_ppm
from qualify_m18a import DESKTOP, Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters


def layout(image):
    with image.open('rb') as disk:
        return disk_layout.read_layout(disk)


def digest(image):
    with image.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').digest()


def attach(images):
    options = []
    for index, image in enumerate(images, start=8):
        name = f'target{index}'
        path = str(image).replace(',', ',,')
        options += ['-drive', f'if=none,id={name},format=raw,cache=writeback,file={path}',
                    '-device', f'virtio-blk-pci,disable-legacy=on,drive={name},addr={index:02x}.0']
    return options


def observe(guest, name, predicate, timeout=90):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        image = read_ppm(guest.capture(name, display=1))
        if predicate(image):
            return image
        log = guest.text()
        if guest.proc.poll() is not None or 'FATAL ' in log or 'USER_FAULT' in log:
            raise AssertionError(log[-3000:])
        time.sleep(.25)
    raise AssertionError(f'No expected pixels in {guest.directory / (name + ".ppm")}')


# The managed Installer window opens at (37, 65) with a 920 by 560 client
# surface. Check visible button backgrounds before issuing each new action.
PRIMARY = bytes.fromhex('0954c6')
DESTRUCTIVE = bytes.fromhex('ecb441')
SETUP = (773, 585)
INSTALL = (781, 585)
ACK = (206, 538)
APPLY_SIZE = (821, 585)
STATUS_RULE = (197, 138)
REVIEW_STEP = (42, 202)
FIXTURE_ACCOUNTS = (('root', 'Fixture 1!'), ('alice', 'Second 2!'))


def is_setup(image):
    return pixel(image, *SETUP) == PRIMARY


def is_review(image):
    return on_review(image) and pixel(image, *ACK) == bytes.fromhex("10253e")


def on_review(image):
    return (pixel(image, *REVIEW_STEP) == PRIMARY
            or (pixel(image, 42, 162) == PRIMARY
                and pixel(image, 188, 393) != bytes.fromhex('1c3858')))


def resize_root(guest, desktop, mib):
    shift = 132 if desktop.installer_rail else 0
    desktop.click(487, 530)
    observe(guest, 'root-size-editor', lambda im: pixel(im, 80 + shift, 236) == PRIMARY)
    value = f'{mib // 1024}GiB' if mib % 1024 == 0 else f'{mib}MiB'
    type_text(guest, value)
    observe(guest, 'root-size-valid', lambda im: pixel(im, *APPLY_SIZE) == PRIMARY)
    desktop.click(874, 597)
    observe(guest, 'root-size-applied', is_setup)


def installer_setup(guest, split=False, root_mib=None):
    guest.wait('init: desktop ready', timeout=75)
    desktop = Desktop(guest)
    desktop.chord('ctrl', 'esc')
    desktop.key('down')
    session_row = 25 if 'init: automatic login admitted' in guest.text() else 0
    desktop.check('installer-selected',
                  (151, desktop.app_y(0) - 28 - session_row, bytes.fromhex('285292')))
    desktop.key('ret')

    welcome = observe(guest, 'welcome', lambda im: (
        pixel(im, 42, 80) == PRIMARY or pixel(im, 98, 136) == PRIMARY))
    if pixel(welcome, 42, 80) != PRIMARY:
        # Login Welcome can take the first compositor cascade position.
        # Move the installer to the common origin used by the rest of the checks.
        desktop.drag(180, 104, 124, 48)
        observe(guest, 'installer-positioned', lambda im: pixel(im, 42, 80) == PRIMARY)
    desktop.click(880, 597)
    layout_screen = observe(guest, 'setup', is_setup)
    desktop.installer_rail = pixel(layout_screen, 42, 122) == PRIMARY
    shift = 132 if desktop.installer_rail else 0
    if root_mib is not None:
        resize_root(guest, desktop, root_mib)
    if split:
        desktop.click(218, 485)
        observe(guest, 'data-disk-picker', lambda im: pixel(im, 65 + shift, 154) == bytes.fromhex('124689'))
        desktop.click(195 + shift, 227)
        observe(guest, 'data-disk-selected', is_setup)
    return desktop


def installer(guest, split=False, reinstall=False, root_mib=None, initialize=False, automatic=False,
              setup=installer_setup, accounts=FIXTURE_ACCOUNTS):
    desktop = setup(guest, split and not reinstall, root_mib)
    if initialize:
        desktop.key('e')
        if split:
            desktop.key('t')
    retain_x = 510 if desktop.installer_rail else 387
    desktop.click(retain_x if reinstall else 845, 597)
    if not reinstall:
        def account_page(image):
            if desktop.installer_rail:
                return pixel(image, 42, 162) == PRIMARY and pixel(image, 188, 393) == bytes.fromhex('1c3858')
            return pixel(image, 214, 158) == bytes.fromhex('124689')

        page = observe(guest, 'after-layout', lambda image: is_review(image) or account_page(image))
        if account_page(page):
            for i, (login, password) in enumerate(accounts):
                if desktop.installer_rail:
                    # Select each field directly so a compositor repaint or
                    # lost Tab transition cannot redirect password input.
                    for y, value in ((195, login), (229, password), (263, password)):
                        desktop.click(755, y)
                        type_text(guest, value)
                    desktop.click(615, 345)
                else:
                    type_text(guest, login)
                    desktop.key('tab')
                    type_text(guest, password)
                    desktop.key('tab')
                    type_text(guest, password)
                    desktop.key('ret')
                if desktop.installer_rail:
                    role = bytes.fromhex('3271a5' if i == 0 else '304761')
                    observe(guest, f'account-{login}', lambda image: (
                        account_page(image) and pixel(image, 442, 187 + i * 31) == role))
                else:
                    observe(guest, f'account-{login}', account_page)
            if desktop.installer_rail:
                desktop.click(225, 192)
                observe(guest, 'selected-owner', lambda image: (
                    account_page(image) and pixel(image, 200, 192) == PRIMARY))
            if automatic:
                if desktop.installer_rail:
                    desktop.click(215, 429)
                    desktop.click(345, 460)
                    desktop.click(246, 224)
                else:
                    desktop.click(350, 388)
                    desktop.click(350, 388)
            desktop.click(850, 597)
    def reviewed(image):
        if not is_review(image):
            return False
        if not desktop.installer_rail:
            return True
        marker = bytes.fromhex('aac0d4' if reinstall else '48bb42')
        return pixel(image, *REVIEW_STEP) == PRIMARY and pixel(image, 47 if reinstall else 52, 173) == marker

    observe(guest, 'review', reviewed)
    return desktop


def confirmation(guest, desktop):
    desktop.click(425, 546)
    observe(guest, 'confirmation', lambda im: pixel(im, *ACK) == PRIMARY
            and pixel(im, *INSTALL) == PRIMARY)


def wait_for_install(guest, timeout=300):
    def outcome(image):
        color = pixel(image, *STATUS_RULE)
        if color == DESTRUCTIVE:
            raise AssertionError(f'Installer reported a failed stage. See {guest.directory / "installed.ppm"}')
        return color == PRIMARY

    def transferring(image):
        if pixel(image, *STATUS_RULE) == DESTRUCTIVE:
            raise AssertionError(f'Installation stopped. See {guest.directory / "installing.ppm"}')
        return pixel(image, 207, 187) == bytes.fromhex('43c93c')

    observe(guest, 'installing', transferring)
    observe(guest, 'installed', outcome, timeout=timeout)


def complete(guest, desktop):
    confirmation(guest, desktop)
    desktop.click(853, 596)
    wait_for_install(guest)


def assert_installer_absent(image, output):
    root = disk_layout.extract_partition(image, layout(image).parts[1], output)
    try:
        for path in ('/bin/bitblast', '/gultall.install', '/usr/lib/bitblast'):
            result = subprocess.run(['debugfs', '-R', f'stat {path}', root],
                                    check=True, capture_output=True, text=True)
            assert 'File not found' in result.stderr, path
        result = subprocess.run(['debugfs', '-R', 'stat /bin/compositor', root],
                                check=True, capture_output=True, text=True)
        assert 'Inode:' in result.stdout
    finally:
        root.unlink()



def terminal_command(guest, desktop, letters, line, expected=None, *, origin=A):
    def at_prompt(image):
        rows = read_rows(image, letters, origin, 48, 11)
        return any(row.endswith(' $') and bar(image, origin, len(row) + 1, i, GRAY)
                   for i, row in enumerate(rows))

    type_text(guest, line)
    desktop.see('command-entered', lambda image: not at_prompt(image))
    desktop.key('ret')
    desktop.see('command-finished', lambda image: at_prompt(image) and (
        expected is None or any(expected in row for row in read_rows(image, letters, origin, 48, 11))))


def installed_desktop(output, name, root, data, external, expected, version, accel, *, initialize=False):
    with Guest(4, name, root=output, system_image=root, data_image=data,
               graphics=True, ram=1024, debug_exit=False, accel=accel,
               extra_options=attach([external]) if external else ()) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=75)
        label_pixels(guest.capture('splash', display=0), version, 181)
        guest.wait('init: desktop ready', timeout=75)
        data_part = layout(data or root).parts[0 if data else 2]
        assert f'ext4: mounted /data PARTUUID {data_part.identity} read-write' in guest.text()
        desktop = Desktop(guest)
        desktop.menu()
        desktop.check('installed-menu-without-bitblast',
                      (151, desktop.app_y(0) - 28, DESKTOP))
        desktop.click(25, desktop.app_y(0))
        desktop.see('terminal', lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        desktop.move(700, 440)
        letters = normal_letters(guest, desktop, punctuation='.:[]-/~$_')

        def command(line, expected_line=None):
            terminal_command(guest, desktop, letters, line, expected_line)

        if initialize:
            command('cd ~')
            command('pwd', '/data/home/root')
            command(f'write gultall-test {expected}')
        command('cat /data/home/root/gultall-test', expected)
        if initialize and external:
            command('disk mount /dev/vd1p1 /mnt/spare')
            command('cat /mnt/spare/spare-file', 'external-file-preserved')
            follow_log(guest, desktop, letters)


def follow_log(guest, desktop, letters):
    def contains(image, fragment):
        return any(fragment in row for row in read_rows(image, letters, A, 48, 11))

    type_text(guest, 'dmesg -w\n')
    desktop.see('follow-snapshot', lambda image: contains(image, 'BOOT: starting /bin/init'))
    desktop.menu()
    desktop.click(25, desktop.app_y(0))
    desktop.see('second-terminal', lambda image: bar(image, (93, 121), len(PROMPT), 2, GRAY))
    type_text(guest, 'remount-root\n')
    guest.wait('system root remounted read-write')
    desktop.click(68, 50)
    desktop.move(700, 440)
    desktop.see('follow-live', lambda image: contains(image, 'system root remounted read-'))
    desktop.click(536, 50)
    desktop.check('follower-closed', (43, 45, DESKTOP))
    print('Installed Terminal received a live kernel record and cancelled follow on close', flush=True)


def fresh(case, installer_image, target, other, accel, split, automatic=False):
    case.mkdir()
    source = case / 'installer.img'
    shutil.copyfile(installer_image, source)
    with target.open('xb') as disk:
        disk.truncate((1350 if not split else 384) << 20)
    if split:
        with other.open('xb') as disk:
            disk.truncate(256 << 20)
    else:
        spare = disk_layout.extract_partition(source, layout(source).parts[2], case / 'spare.ext4')
        seed = case / 'spare-file'
        seed.write_text('external-file-preserved\n')
        subprocess.run(['debugfs', '-w', '-R', f'write {seed} /spare-file', spare], check=True)
        disk_layout.create_image(other, uuid4(), [(disk_layout.LINUX, uuid4(), 'External', spare)])
    other_before = digest(other)
    with Guest(4, 'fresh', root=case, system_image=source, graphics=True,
               ram=1024, debug_exit=False, accel=accel, extra_options=attach([target, other])) as guest:
        desktop = installer(guest, split=split, root_mib=None if split else 1024,
                            initialize=True, automatic=automatic)
        complete(guest, desktop)
    parts = layout(target).parts
    assert_installer_absent(target, case / 'installed-root.ext4')
    assert [p.kind for p in parts] == [disk_layout.ESP, disk_layout.LINUX] + ([] if split else [disk_layout.LINUX])
    if not split:
        assert parts[1].blocks == (1024 << 20) // 512
        assert digest(other) == other_before
    print(f'{accel} {case.name}: graphical fresh install passed', flush=True)


def exercise(output, installer_image, replacement, release_label, replacement_label, accel, split, phase, automatic=False):
    case = output / ('split' if split else 'same')
    target, other = case / 'boot.img', case / 'other.img'
    if phase in ('all', 'fresh'):
        fresh(case, installer_image, target, other, accel, split, automatic=automatic)
    if phase == 'fresh':
        return
    data_disk, external = (other, None) if split else (None, other)
    if phase in ('all', 'boot'):
        installed_desktop(case, 'fresh-boot', target, data_disk, external, 'm30a-persistent-data',
                          release_label, accel, initialize=True)
        print(f'{accel} {case.name}: detached-media desktop, writable home and expected mounts passed', flush=True)
    if replacement is None or phase == 'boot':
        return
    if phase == 'reinstalled-boot':
        installed_desktop(case, 'replacement-boot', target, data_disk, None, 'm30a-persistent-data',
                          replacement_label, accel)
        print(f'{accel} {case.name}: detached reinstall boot and persistent user data passed', flush=True)
        return
    parts = layout(target).parts
    refreshed = case / 'replacement.img'
    shutil.copyfile(replacement, refreshed)
    data_part = layout(data_disk or target).parts[0 if split else 2]
    before = disk_layout.extract_partition(data_disk or target, data_part, case / 'before.ext4')
    with Guest(4, 'reinstall', root=case, system_image=refreshed, graphics=True,
               ram=1024, debug_exit=False, accel=accel, extra_options=attach([target, other])) as guest:
        desktop = installer(guest, reinstall=True)
        before_cancel = (digest(target), digest(other))
        confirmation(guest, desktop)
        desktop.click(232, 596)
        observe(guest, 'cancelled', is_review)
        assert (digest(target), digest(other)) == before_cancel
        complete(guest, desktop)
    assert layout(target).parts == parts
    assert_installer_absent(target, case / 'installed-root.ext4')
    assert data_part in layout(data_disk or target).parts
    after = disk_layout.extract_partition(data_disk or target, data_part, case / 'after.ext4')
    assert digest(before) == digest(after)
    print(f'{accel} {case.name}: cancelled reinstall preserved disks and confirmed reinstall preserved data bytes', flush=True)
    if phase == 'reinstall':
        return
    installed_desktop(case, 'replacement-boot', target, data_disk, None, 'm30a-persistent-data',
                      replacement_label, accel)
    print(f'{accel} {case.name}: cancelled reinstall preserved disks, confirmed reinstall preserved data bytes and booted', flush=True)


def version(image, temporary):
    root = disk_layout.extract_partition(image, layout(image).parts[1], temporary)
    try:
        config = subprocess.check_output(['debugfs', '-R', 'cat /etc/version.jsonc', root],
                                         stderr=subprocess.DEVNULL)
        return json.loads(config)['label']
    finally:
        root.unlink()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, required=True)
    parser.add_argument('--replacement', type=Path)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--layout', choices=('same', 'split'), action='append')
    parser.add_argument('--automatic', action='store_true', help='enable automatic login for the second M32a fixture account')
    parser.add_argument('--phase', choices=('all', 'fresh', 'boot', 'reinstall', 'reinstalled-boot'), default='all')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=args.phase != 'all')
    installer_image = args.image.resolve()
    replacement = args.replacement.resolve() if args.replacement else None
    if replacement is None and args.phase in ('reinstall', 'reinstalled-boot'):
        parser.error('the selected phase requires --replacement')
    release_label = version(installer_image, output / 'root.ext4')
    replacement_label = version(replacement, output / 'root.ext4') if replacement else None
    if replacement is not None and replacement_label == release_label:
        parser.error('the replacement image must display a distinguishable version')
    for case in args.layout or ['same', 'split']:
        exercise(output, installer_image, replacement, release_label, replacement_label,
                 args.accel, case == 'split', args.phase, automatic=args.automatic)


if __name__ == '__main__':
    main()
