#!/usr/bin/env python3
"""Qualify the in-window Bitblast review through the normal graphical launcher."""

import boot_configuration
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

import disk_layout

from m36_launcher import ModernLauncher, launch_program, launcher
from qualify_m11c import Guest
from qualify_m16 import pixel, read_ppm
from qualify_m30a import (
    ACK, DESTRUCTIVE, PRIMARY, STATUS_RULE, attach, confirmation, digest, installer, layout,
    observe, resize_root, wait_for_install,
)
from qualify_m32a_accounts import read
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34a import opaque_points
from qualify_m37a_administrator import Desktop, command, wait_file


def setup(guest, split=False, root_mib=None):
    guest.wait('init: desktop ready', timeout=75)
    desktop = launcher(guest)
    icon = opaque_points(Path('config/icons/installer.png').resolve())
    if isinstance(desktop, ModernLauncher):
        desktop.search('installer', icon)
        desktop.key('ret')
    else:
        launch_program(desktop, icon, 'installer-selected')
    welcome = observe(guest, 'welcome', lambda image: (
        pixel(image, 42, 80) == PRIMARY or pixel(image, 98, 136) == PRIMARY))
    if pixel(welcome, 42, 80) != PRIMARY:
        desktop.drag(180, 104, 124, 48)
        observe(guest, 'installer-positioned', lambda image: pixel(image, 42, 80) == PRIMARY)
    desktop.click(880, 597)
    shown = observe(guest, 'setup', lambda image: pixel(image, 773, 585) == PRIMARY)
    desktop.installer_rail = pixel(shown, 42, 122) == PRIMARY
    if split:
        shift = 132 if desktop.installer_rail else 0
        desktop.click(218, 485)
        observe(guest, 'data-disk-picker', lambda image: (
            pixel(image, 65 + shift, 154) == bytes.fromhex('124689')))
        desktop.click(195 + shift, 227)
        observe(guest, 'data-disk-selected', lambda image: pixel(image, 773, 585) == PRIMARY)
    if root_mib is not None:
        resize_root(guest, desktop, root_mib)
    return desktop


def qualify(args):
    output = args.output.resolve()
    output.mkdir()
    boot = output / 'source.img'
    shutil.copyfile(args.image.resolve(), boot)
    root, data = [output / name for name in ('target.img', 'data.img')]
    targets = (root, data)
    retain = args.retain is not None
    if retain:
        for path in targets:
            shutil.copyfile(args.retain / path.name, path)
    else:
        for path, mib in zip(targets, (512, 256)):
            with path.open('xb') as disk:
                disk.truncate(mib << 20)
    if args.case == 'replacement':
        other = output / 'replacement.img'
        with other.open('xb') as disk:
            disk.truncate(256 << 20)
        targets += (other,)
    before = tuple(map(digest, targets))
    before_partitions = tuple(layout(path).parts for path in (root, data)) if retain else None

    with Guest(4, 'live', root=output, system_image=boot, graphics=True, ram=1024,
               debug_exit=False, accel=args.accel, extra_options=attach(targets)) as guest:
        # Exercise the default size calculated from the live system archive.
        desktop = installer(guest, split=not retain, reinstall=retain, initialize=not retain,
                            setup=setup, accounts=(('root', 'fixtureinstall'),))
        confirmation(guest, desktop)
        assert tuple(map(digest, targets)) == before, 'capturing the plan changed a target'
        if args.case == 'cancel':
            desktop.key('esc')
            observe(guest, 'canceled', lambda image: pixel(image, *ACK) != PRIMARY)
            # A new capture must succeed after the first review was canceled.
            confirmation(guest, desktop)
            desktop.key('esc')
            observe(guest, 'canceled-again', lambda image: pixel(image, *ACK) != PRIMARY)
        elif args.case == 'retired':
            wait_file(guest, boot, output, '/home/user/m38c-review-id', b'1')
            desktop.click(853, 596)
            wait_file(guest, boot, output, '/home/user/m38c-review-retirement-armed',
                      b'reserved', timeout=120)
            desktop.chord('ctrl', 'alt', 'esc')
            sign_in(guest, 'user', 'password', 1000, 1)
            guest.wait('init: desktop ready', count=2)
            desktop = launcher(guest)
            icon = opaque_points(Path('config/icons/terminal.png').resolve())
            desktop.search('terminal', icon)
            desktop.key('ret')
            observe(guest, 'terminal', lambda image: pixel(image, 300, 300) == bytes(3))
            time.sleep(.5)
            command(guest, '/bin/bitblast --check-retired-review 1')
            wait_file(guest, boot, output, '/home/user/m38c-review-retired-proof', b'stale')
            command(guest, 'cp /bin/bitblast ~/bitblast-copy '
                    '&& acl set ~/bitblast-copy --owner rx --world none '
                    '&& ~/bitblast-copy --check-foreign-review 1 '
                    '&& write ~/m38c-review-copy-proof denied')
            wait_file(guest, boot, output, '/home/user/m38c-review-copy-proof', b'denied')
        else:
            desktop.click(853, 596)
            if args.case == 'approve':
                wait_for_install(guest, timeout=1200)
            else:
                observe(guest, 'refused', lambda image: pixel(image, *STATUS_RULE) == DESTRUCTIVE)

        if args.expect_stale_decision:
            wait_file(guest, boot, output, '/home/user/m38c-review-approval-proof', b'confirmed')
        serial = guest.text()
        assert 'installer: trusted review ready' not in serial

    if args.case != 'approve':
        assert tuple(map(digest, targets)) == before, 'refusal changed a target disk'
        if args.case not in ('cancel', 'retired'):
            state = disk_layout.extract_partition(boot, layout(boot).parts[2], output / 'live-state.ext4')
            proof = subprocess.run(['debugfs', '-R', 'cat /home/user/m38c-installer-proof', state],
                                   check=True, capture_output=True).stdout
            if args.case == 'close-race':
                assert proof == b'boot=Ok(0) data=Ok(0)', proof
                assert 'installer close test: detached while waiting on review gate' in serial
            else:
                assert proof == args.case.encode(), proof

    elif retain:
        assert tuple(layout(path).parts for path in (root, data)) == before_partitions
        assert digest(data) == before[1], 'reinstall changed retained data bytes'
    else:
        assert (len(layout(root).parts), len(layout(data).parts)) == (2, 1)
    print(f'{args.accel}: {args.case} on a split {"keep-data" if retain else "fresh"} plan passed')
    if args.verify_boot:
        cold_boot(output, output / 'cold-boot', retain, args.accel)
    if args.verify_boot_menu:
        verify_boot_menu(output, root, data, args.accel)


def menu_selection(capture):
    image = read_ppm(capture)
    width, height, rgb = image
    background = bytes.fromhex('0b1422')
    highlight = bytes.fromhex('263e59')
    marker = bytes.fromhex('b5d6fd')
    assert all(pixel(image, x, y) == background
               for x in (0, width - 1) for y in (0, height - 1))
    stride = width * 3
    first = rgb.find(highlight)
    assert first >= 0 and first % 3 == 0
    y, column = divmod(first, stride)
    x = column // 3
    bottom = y
    while bottom < height and pixel(image, x, bottom) == highlight:
        bottom += 1
    assert bottom > y
    # The marker uses the accent color to the left of the selected label.
    assert any(marker in rgb[row * stride + column:row * stride + column + stride // 12]
               for row in range(y, bottom))
    return y


def verify_boot_menu(output, target, data, accel):
    esp = disk_layout.extract_partition(target, layout(target).parts[0], output / 'menu-efi.img')
    config = boot_configuration.read_text(esp)
    assert config.splitlines()[0] == 'timeout: 1', config
    options = dict(root=output, system_image=target, data_image=data, ram=1024,
                   debug_exit=False, accel=accel, ps2_only=True)
    kernel_entry = 'BOOT 1: kernel entry'
    with Guest(4, 'menu-unattended', **options) as guest:
        guest.wait(kernel_entry)
    with Guest(4, 'menu-interrupted', **options) as guest:
        guest.wait('Use Up and Down to select an entry')
        guest.tap('spc')
        guest.wait('Automatic boot paused')
        default = menu_selection(guest.capture('default-selection', display=0))
        guest.tap('down')
        guest.wait('Selected: Gultall boot details')
        details = menu_selection(guest.capture('boot-details-selection', display=0))
        assert details > default
        guest.tap('up')
        guest.wait('Selected: Gultall\n')
        assert menu_selection(guest.capture('restored-selection', display=0)) == default
        guest.tap('down')
        guest.wait('Selected: Gultall boot details', count=2)
        time.sleep(2)
        assert guest.proc.poll() is None and kernel_entry not in guest.text(), guest.text()
        guest.tap('ret')
        guest.wait(kernel_entry)
        guest.wait('BOOT 6: kernel mappings active')
        text = guest.text()
        assert text.index('SPLASH complete: textual console active') < text.index('BOOT 6:'), text
    print(f'{accel}: installed one-second menu booted unattended and selected boot details', flush=True)


def cold_boot(source, output, retain, accel):
    """Boot only the installed disks and read the retained file in the guest."""
    output.mkdir()
    system, data = (output / name for name in ('target.img', 'data.img'))
    for disk in (system, data):
        shutil.copyfile(source / disk.name, disk)
    data_part, = layout(data).parts
    with Guest(4, 'installed', root=output, system_image=system, data_image=data, graphics=True,
               graphics_size=(800, 600), ram=1024, accel=accel, debug_exit=False,
               extra_options=('-no-shutdown',)) as guest:
        guest.wait(f'ext4: mounted /data PARTUUID {data_part.identity} read-write', timeout=75)
        if retain:
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            Desktop(guest).terminal()
            command(guest, 'cat ~/m38c-retained > ~/m38c-corrected-read '
                    '&& cat /sys/summary > ~/m38c-corrected-summary && shutdown')
            guest.wait('power: services retired and native storage flushed', timeout=75)
        else:
            sign_in(guest, 'root', 'fixtureinstall', 1000, 1)
    if retain:
        partition = disk_layout.extract_partition(data, data_part, output / 'retained.ext4')
        assert read(partition, '/home/alice/m38c-corrected-read') == b'retained M38c witness\n'
        assert json.loads(read(partition, '/home/alice/m38c-corrected-summary'))['kernel_release'] == '0.38.3'
    print(f'{accel}: cold boot mounted data PARTUUID {data_part.identity} '
          f'and {"read the retained home file" if retain else "admitted the newly enrolled owner"}',
          flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--retain', type=Path, help='an earlier successful split-install output')
    parser.add_argument('--case', choices=('approve', 'cancel', 'retired',
                                          'changed-role', 'replacement', 'busy', 'close-race'),
                        default='approve')
    parser.add_argument('--expect-stale-decision', action='store_true',
                        help='require the native stale-ID and repeated-confirmation fixture witness')
    parser.add_argument('--verify-boot', action='store_true',
                        help='cold boot the completed installation after approval')
    parser.add_argument('--verify-boot-menu', action='store_true',
                        help='check the UEFI loader timeout and menu input after installation')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    if args.case not in ('approve', 'cancel', 'retired') and args.retain is None:
        parser.error('a changed-plan test requires a previously installed split system')
    if (args.verify_boot or args.verify_boot_menu) and args.case != 'approve':
        parser.error('cold boot verification requires a successful installation')
    qualify(args)
