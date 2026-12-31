#!/usr/bin/env python3
"""Exercise File Manager ownership transfer in an installed guest."""

import argparse
import json
from pathlib import Path
import time

from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import boot
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m39a import INSET, PROPS_SIZE, SIZE, capture_png, dialog_active, read_file, wait_dialog
from qualify_m40a_desktop import active_application, restore_first, wait_trash_records


ITEM = '/data/shared/m42a-transfer'
FOLDER = '/data/shared/m42a-folder'
PROMPT = 'init: trusted runas prompt ready'
ERROR_DIALOG_SIZE = (448, 134)


def format_uuid(owner_line):
    prefix, hex_uuid = owner_line.decode().split()
    assert prefix == 'owner' and len(hex_uuid) == 32
    return f'{hex_uuid[:8]}-{hex_uuid[8:12]}-{hex_uuid[12:16]}-{hex_uuid[16:20]}-{hex_uuid[20:]}'


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (recipient, recipient_password), (owner, owner_password) = FIXTURE_ACCOUNTS
    owner_home = f'/home/{owner}'
    recipient_home = f'/home/{recipient}'
    with boot(disk, output, 'ownership', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 42a', 181)
        sign_in(guest, owner, owner_password, 1001, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, f'write {ITEM} transferred && acl set {ITEM} --owner rwm --world m'
                       f' && acl get {ITEM} > ~/m42a-original && write ~/m42a-ready yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-ready', b'yes')
        original = read_file(snapshot, owner_home + '/m42a-original').splitlines()
        owner_uuid = format_uuid(original[0])
        trash_root = f'/data/.trash/{owner_uuid}'

        def open_properties(path=ITEM):
            command(guest, f'file-manager --properties {path} &')
            return wait_dialog(screen, (48, 80), SIZE, PROPS_SIZE, 'properties')

        def edit(position, name, cancel=False):
            x, y = position
            screen.click(x + 545, y + 337)
            screen.see('owner-entry', lambda image: pixel(image, x + 148, y + 368) == INSET)
            type_text(guest, name)
            screen.click(x + (540 if cancel else 426), y + 375)

        def expect_error(label):
            wait_dialog(screen, (48, 220), SIZE, ERROR_DIALOG_SIZE, label)
            capture_png(guest, output, label)
            screen.key('ret')
            returned = wait_dialog(screen, (48, 80), SIZE, PROPS_SIZE, f'{label}-returned')
            screen.see(f'{label}-entry', lambda image: pixel(
                image, returned[0] + 148, returned[1] + 368) == INSET)
            return returned

        def wait_terminal():
            screen.see('terminal-refocused', lambda image: pixel(image, 330, 100) == bytes((32, 74, 145)))

        def focus_terminal():
            screen.click(190, 575)
            wait_terminal()

        def close(position):
            x, y = position
            screen.click(x + 626, y + 428)
            screen.see('properties-closed', lambda image: not dialog_active(image, position, PROPS_SIZE))
            screen.chord('alt', 'f4')
            wait_terminal()

        position = open_properties()
        edit(position, recipient, cancel=True)
        close(position)
        command(guest, f'acl get {ITEM} > ~/m42a-cancelled && write ~/m42a-cancel-ok yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-cancel-ok', b'yes')
        assert read_file(snapshot, owner_home + '/m42a-cancelled').splitlines() == original

        position = open_properties()
        edit(position, recipient)
        screen.see('transfer-confirmed', lambda image: pixel(
            image, position[0] + 148, position[1] + 368) != INSET)
        capture_png(guest, output, 'transferred-owner')
        close(position)
        command(guest, f'acl get {ITEM} > ~/m42a-transferred')
        command(guest, f'cat {ITEM} || write ~/m42a-lost-owner-access yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-lost-owner-access', b'yes')
        transferred = read_file(snapshot, owner_home + '/m42a-transferred').splitlines()
        assert transferred[0] != original[0] and transferred[1:] == original[1:]

        position = open_properties()
        edit(position, owner)
        position = expect_error('unauthorized-transfer')
        close(position)
        command(guest, f'acl get {ITEM} > ~/m42a-denied && write ~/m42a-denial-ok yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-denial-ok', b'yes')
        assert read_file(snapshot, owner_home + '/m42a-denied').splitlines() == transferred

        command(guest, f'mkdir {FOLDER} && acl set {FOLDER} --owner rwxm --world rxm'
                       f' && acl default-file {FOLDER} --owner rwm --world m'
                       f' && write {FOLDER}/child original')
        command(guest, f'acl get {FOLDER} > ~/m42a-folder-before'
                       f' && acl get {FOLDER}/child > ~/m42a-child-before'
                       ' && write ~/m42a-folder-ready yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-folder-ready', b'yes')
        before = read_file(snapshot, owner_home + '/m42a-folder-before').splitlines()
        child = read_file(snapshot, owner_home + '/m42a-child-before')
        position = open_properties(FOLDER)
        edit(position, recipient)
        screen.see('directory-transfer-confirmed', lambda image: pixel(
            image, position[0] + 148, position[1] + 368) != INSET)
        close(position)
        command(guest, f'acl get {FOLDER} > ~/m42a-folder-after'
                       f' && acl get {FOLDER}/child > ~/m42a-child-after'
                       ' && write ~/m42a-folder-done yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-folder-done', b'yes')
        after = read_file(snapshot, owner_home + '/m42a-folder-after').splitlines()
        assert before[0] != after[0] and before[1:] == after[1:]
        assert read_file(snapshot, owner_home + '/m42a-child-after') == child

        command(guest, 'mkdir m42a-route && write m42a-route/child original'
                       ' && acl get m42a-route/child > m42a-route-before'
                       ' && write m42a-route-ready yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-route-ready', b'yes')
        expected = read_file(snapshot, owner_home + '/m42a-route-before')
        position = open_properties(f'/data/home/{owner}/m42a-route/child')
        focus_terminal()
        command(guest, 'mv m42a-route m42a-renamed && write m42a-route-renamed yes')
        wait_file(guest, disk, output, owner_home + '/m42a-route-renamed', b'yes')
        screen.chord('alt', 'tab')
        screen.see('stale-properties', lambda image: dialog_active(image, position, PROPS_SIZE))
        edit(position, recipient)
        position = expect_error('stale-transfer-denied')
        close(position)
        command(guest, 'acl get m42a-renamed/child > m42a-route-after'
                       ' && write m42a-route-verified yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-route-verified', b'yes')
        assert read_file(snapshot, owner_home + '/m42a-route-after') == expected

        command(guest, f'write ~/m42a-trash-keep keep-in-trash'
                       f' && file-manager --desktop-trash /data/home/{owner}/m42a-trash-keep'
                       ' && write ~/m42a-trashed yes')
        wait_file(guest, disk, output, owner_home + '/m42a-trashed', b'yes')
        wait_trash_records(screen, disk, output, 1)
        wait_terminal()
        command(guest, f'acl get {trash_root} > ~/m42a-trash-before')
        command(guest, 'write ~/m42a-trash-ready yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-trash-ready', b'yes')
        trash_before = read_file(snapshot, owner_home + '/m42a-trash-before')
        position = open_properties(trash_root)
        edit(position, recipient)
        position = expect_error('trash-transfer-denied')
        close(position)
        command(guest, f'acl get {trash_root} > ~/m42a-trash-after')
        command(guest, 'write ~/m42a-trash-checked yes')
        snapshot = wait_file(guest, disk, output, owner_home + '/m42a-trash-checked', b'yes')
        assert read_file(snapshot, owner_home + '/m42a-trash-after') == trash_before
        command(guest, 'file-manager --trash &')
        trash_origin = active_application(screen, SIZE, 'trash-view')
        screen.see('trash-menu-bar', lambda im: pixel(
            im, trash_origin[0] + 100, trash_origin[1] + 23) == bytes.fromhex('545d6c'))
        time.sleep(.3)
        capture_png(guest, output, 'trash-listed')
        restore_first(screen, trash_origin)
        wait_trash_records(screen, disk, output, 0)
        wait_file(guest, disk, output, owner_home + '/m42a-trash-keep', b'keep-in-trash')
        screen.chord('alt', 'f4')
        wait_terminal()

        screen.logout()
        sign_in(guest, recipient, recipient_password, 1000, 2)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, f'cat {ITEM} > ~/m42a-contents && write {ITEM} recipient'
                       ' && cat /sys/summary > ~/m42a-summary && fetch > ~/m42a-fetch'
                       ' && write ~/m42a-owner-access yes')
        snapshot = wait_file(guest, disk, output, recipient_home + '/m42a-owner-access', b'yes')
        assert read_file(snapshot, recipient_home + '/m42a-contents').strip() == b'transferred'
        assert read_file(snapshot, '/shared/m42a-transfer').strip() == b'recipient'
        assert json.loads(read_file(snapshot, recipient_home + '/m42a-summary'))['kernel_release'] == '0.42.1'
        assert b'0.42.1' in read_file(snapshot, recipient_home + '/m42a-fetch')

        count = guest.text().count(PROMPT)
        command(guest, 'runas Administrator whoami > /data/shared/m42a-admin-whoami')
        guest.wait(PROMPT, count=count + 1, timeout=50)
        type_text(guest, recipient_password + '\n')
        wait_file(guest, disk, output, '/shared/m42a-admin-whoami', b'Administrator')
        command(guest, f'runas Administrator file-manager --properties {trash_root} &')
        position = wait_dialog(screen, (48, 80), SIZE, PROPS_SIZE, 'admin-properties')
        edit(position, recipient)
        position = expect_error('admin-trash-transfer-denied')
        close(position)
        command(guest, f'runas Administrator acl get {trash_root} > /data/shared/m42a-admin-trash-after')
        command(guest, 'write /data/shared/m42a-admin-trash-checked yes')
        snapshot = wait_file(guest, disk, output, '/shared/m42a-admin-trash-checked', b'yes')
        assert read_file(snapshot, '/shared/m42a-admin-trash-after') == trash_before
    print(f'Installed {accel}: file and folder transfer, denial, cancellation, stale selection, '
          'protected per-account Trash (owner and Administrator), Trash restore, '
          'ACL and defaults preservation, effective access and release passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
