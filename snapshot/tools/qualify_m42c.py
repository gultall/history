#!/usr/bin/env python3
"""Verify User Manager and named-user ACLs on a disposable installed system."""

import argparse
from pathlib import Path
import struct
import time

from m36_launcher import ModernLauncher, active_origin, launch_program, launcher
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_greeter import credentials, focus, rejected, wait_screen
from qualify_m32a_login import boot_image
from qualify_m33 import FIXTURE_ACCOUNTS, GREETER, READY, sign_in
from qualify_m34a import artwork, opaque_points
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m39a import PROPS_SIZE, SIZE, capture_png, dialog_active, dialog_origin, read_file, wait_dialog

BAR = bytes.fromhex('282f3a')
SELECTED = bytes.fromhex('22549b')
INSET = bytes.fromhex('141e2c')
MANAGER = (698, 428)
USER = 'm42c-user'
ORIGINAL = 'ORIGinal 7!'
TEMPORARY = 'TEMPorary 8!'
REPLACEMENT = 'Permanent 9!'
TAG = 'm42c-team'
NAMED = '/data/shared/m42c-named'
GROUP = '/data/shared/m42c-group'
CONFLICT = '/data/shared/m42c-conflict'
INHERITED = '/data/shared/m42c-inherited'
GZIP_DIR = '/data/shared/m42c-gzip'
FOREIGN_DIR = '/data/shared/m42c-foreign'


def account_record(snapshot, name):
    database = read_file(snapshot, '/state/accounts')
    header = 48 if struct.unpack_from('<I', database, 8)[0] == 3 else 40
    for at in range(header, len(database), 132):
        record = database[at:at + 132]
        if record[16:16 + record[13]] == name.encode():
            return record
    raise AssertionError(f'missing account {name}')


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, owner_password), (peer, peer_password) = FIXTURE_ACCOUNTS
    icon = opaque_points(Path(__file__).resolve().parents[1] / 'config/icons/user-manager.png')

    with boot(disk, output, 'user-manager', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 42c', 181)
        sign_in(guest, owner, owner_password, 1000, 1)
        menu = launcher(guest)
        close_welcome(guest, menu, 'welcome')
        launch_program(menu, icon, 'user-manager-in-programs')

        screen = Desktop(guest)
        screen.x, screen.y = menu.x, menu.y

        def manager(label):
            frame = screen.see(label, lambda im: active_origin(im, BAR) is not None)
            return active_origin(frame, BAR)

        def click(origin, x, y):
            screen.click(origin[0] + x, origin[1] + y)

        def dialog(parent, height, label):
            size = (490, height)
            x, y = dialog_origin(parent, MANAGER, size)
            candidates = [(x + dx, y + dy) for dx in range(-2, 3) for dy in range(-2, 3)]
            def location(image):
                return next((pos for pos in candidates if dialog_active(image, pos, size)), None)
            return location(screen.see(label, lambda im: location(im) is not None))

        def has_assigned_tag(image, pos):
            x, y = pos
            return any(pixel(image, x + dx, y + dy) != INSET
                       for dx in range(32, 48) for dy in range(248, 261))

        pos = manager('manager-open')
        capture_png(guest, output, '01-user-manager')
        # Enable Caps Lock before opening New User to verify WINDOW_RESET lock state
        # and mid-entry WINDOW_LOCK_STATE toggles without clearing masked secrets.
        screen.key('caps_lock')
        click(pos, 66, 50)
        new = dialog(pos, 382, 'new-user')
        capture_png(guest, output, '03-new-user')
        click(new, 220, 130)
        type_text(guest, 'orig')
        screen.key('caps_lock')
        type_text(guest, 'inal 7!')
        screen.key('tab')
        type_text(guest, ORIGINAL)
        click(new, 220, 102)
        type_text(guest, USER)
        click(new, 393, 233)
        type_text(guest, TAG)
        click(new, 408, 218)
        screen.see('new-tag-registered', lambda im: pixel(im, new[0] + 303, new[1] + 94) == SELECTED)
        click(new, 408, 98)
        screen.see('initial-tag-assigned', lambda im: has_assigned_tag(im, new))
        click(new, 408, 177)
        screen.see('new-user-form-returned', lambda im: pixel(im, new[0] + 222, new[1] + 105) != INSET)
        click(new, 310, 358)
        pos = manager('user-created')

        click(pos, 559, 50)
        properties = dialog(pos, 344, 'account-properties')
        type_text(guest, 'Milestone User')
        capture_png(guest, output, '02-properties')
        click(properties, 171, 26)
        capture_png(guest, output, '02-identity')
        click(properties, 283, 26)
        click(properties, 395, 102)
        tags = dialog(pos, 353, 'edit-tags')
        capture_png(guest, output, '04-add-tags')
        click(tags, 80, 253)
        click(tags, 405, 139)
        screen.see('tag-removed', lambda im: dialog_active(im, tags, (490, 353)) and not has_assigned_tag(im, tags))
        click(tags, 80, 98)
        click(tags, 405, 98)
        screen.see('tag-reassigned', lambda im: dialog_active(im, tags, (490, 353)) and has_assigned_tag(im, tags))
        click(tags, 405, 177)
        properties = dialog(pos, 344, 'properties-returned')
        click(properties, 257, 320)
        pos = manager('tags-updated')

        click(pos, 384, 50)
        password = dialog(pos, 334, 'change-password')
        capture_png(guest, output, '05-change-password')
        type_text(guest, owner_password)
        screen.key('tab')
        screen.key('caps_lock')
        type_text(guest, 'temp')
        screen.key('caps_lock')
        type_text(guest, 'orary 8!')
        screen.key('tab')
        type_text(guest, TEMPORARY)
        click(password, 35, 219)
        click(password, 303, 312)
        manager('temporary-password-saved')
        screen.chord('alt', 'f4')
        screen.see('manager-closed', lambda im: active_origin(im, BAR) is None)

        menu.x, menu.y = screen.x, screen.y
        menu.search('user manager', icon, 'user-manager-in-search')
        if isinstance(menu, ModernLauncher):
            menu.key('down')
            menu.chord('ctrl', 'ret')
            menu.see('user-manager-in-quick-launch', lambda im: any(
                artwork(im, x, y, icon) for x in range(111, 190)
                for y in range(menu.top + 4, menu.top + 18)))
        screen.x, screen.y = menu.x, menu.y
        screen.key('esc')
        screen.terminal(welcome=False)
        home = f'/home/{owner}'
        command(guest, 'fetch > ~/m42c-fetch && cat /sys/summary > ~/m42c-summary && write ~/m42c-ready yes')
        snapshot = wait_file(guest, disk, output, home + '/m42c-ready', b'yes')
        assert b'0.42.3' in read_file(snapshot, home + '/m42c-fetch')
        assert b'"kernel_release":"0.42.3"' in read_file(snapshot, home + '/m42c-summary')
        user = account_record(snapshot, USER)
        ordinal = struct.unpack_from('<I', user)[0]
        assert user[12] == 1 and user[14] == 1
        name_leaf = '/state/full-name-' + user[112:128].hex()
        assert read_file(snapshot, name_leaf) == b'Milestone User'
        print('User Manager enrollment, properties, tags and temporary password persisted', flush=True)

        command(guest, f'tag assign {TAG} {peer}')
        command(guest, f'write {GROUP} group && acl set {GROUP} --owner rwm --world m')
        command(guest, f'write {NAMED} named && acl set {NAMED} --owner rwm --world m')
        command(guest, f'file-manager --properties {GROUP} &')
        fm = wait_dialog(screen, (48, 80), SIZE, PROPS_SIZE, 'group-properties')
        click(fm, 156, 23)
        click(fm, 461, 198)
        time.sleep(0.2)
        type_text(guest, TAG)
        screen.key('ret')
        time.sleep(0.2)
        click(fm, 377, 250)
        capture_png(guest, output, 'file-manager-tag-rule')
        click(fm, 451, 428)
        screen.chord('alt', 'f4')

        command(guest, f'file-manager --properties {NAMED} &')
        fm = wait_dialog(screen, (48, 80), SIZE, PROPS_SIZE, 'named-properties')
        click(fm, 156, 23)
        click(fm, 580, 198)
        time.sleep(0.2)
        type_text(guest, USER)
        screen.key('ret')
        time.sleep(0.2)
        click(fm, 377, 250)
        capture_png(guest, output, 'file-manager-user-rule')
        click(fm, 451, 428)
        screen.chord('alt', 'f4')
        command(guest, f'acl get {NAMED} > ~/m42c-named')
        command(guest, f'acl get {GROUP} > ~/m42c-group')
        command(guest, f'write {CONFLICT} conflict && acl set {CONFLICT} --owner rwm --world m --tag $(tag show {TAG}) r:none --user {USER} none:r')
        command(guest, f'mkdir {INHERITED} && acl edit {INHERITED} --user {USER} x:none')
        command(guest, f'acl default-file {INHERITED} --owner rwm --world m --user {USER} r:none')
        command(guest, f'acl default-directory {INHERITED} --owner rwxm --world m --user {USER} x:none')
        command(guest, f'mkdir {INHERITED}/nested && write {INHERITED}/nested/note inherited')
        command(guest, '/tests/mlibc_posix_probe typed-acl-legacy /data/shared/m42c-legacy > ~/m42c-legacy-probe 2> ~/m42c-legacy-err')
        command(guest, f'mkdir {GZIP_DIR} && acl default-file {GZIP_DIR} --owner rwm --world rm')
        command(guest, f'write {GZIP_DIR}/secret cedar && acl set {GZIP_DIR}/secret --owner rwm --world rm --user {peer} none:r')
        command(guest, f'gzip -k {GZIP_DIR}/secret && acl get {GZIP_DIR}/secret.gz > ~/m42c-gzip-acl')
        command(guest, f'mv {GZIP_DIR}/secret {GZIP_DIR}/secret.orig && gunzip -k {GZIP_DIR}/secret.gz && acl get {GZIP_DIR}/secret > ~/m42c-gunzip-acl && cat {GZIP_DIR}/secret > ~/m42c-gunzip-body')
        command(guest, f'mkdir {FOREIGN_DIR} && acl set {FOREIGN_DIR} --owner rwxm --world rwxm && write {FOREIGN_DIR}/owned oak && acl set {FOREIGN_DIR}/owned --owner rwm --world rm && write ~/m42c-acl yes')
        snapshot = wait_file(guest, disk, output, home + '/m42c-acl', b'yes')
        assert b'M42C TYPED ACL LEGACY PASS' in read_file(snapshot, home + '/m42c-legacy-probe')
        assert b'user ' + USER.encode() in read_file(snapshot, home + '/m42c-named')
        assert b'allow=r deny=none' in read_file(snapshot, home + '/m42c-group')
        assert b'user ' + peer.encode() in read_file(snapshot, home + '/m42c-gzip-acl')
        assert b'allow=none deny=r' in read_file(snapshot, home + '/m42c-gzip-acl')
        assert b'user ' + peer.encode() in read_file(snapshot, home + '/m42c-gunzip-acl')
        assert b'allow=none deny=r' in read_file(snapshot, home + '/m42c-gunzip-acl')
        assert read_file(snapshot, home + '/m42c-gunzip-body').strip() == b'cedar'

        screen.logout()
        guest.wait(GREETER, count=2, timeout=60)
        wait_screen(guest, 'greeter', focus)
        credentials(guest, USER, ORIGINAL)
        wait_screen(guest, 'original-rejected', rejected)
        type_text(guest, 'temporary 8!')
        screen.key('ret')
        wait_screen(guest, 'lowercase-rejected', rejected)
        type_text(guest, TEMPORARY)
        screen.key('ret')
        wait_screen(guest, 'new-password-focused', focus)
        capture_png(guest, output, 'greeter-password-replacement')
        assert f'init: manual login admitted account={ordinal}' not in guest.text()
        type_text(guest, TEMPORARY)
        screen.key('tab')
        type_text(guest, TEMPORARY)
        screen.key('ret')
        wait_screen(guest, 'temporary-cannot-be-reused', rejected)
        type_text(guest, REPLACEMENT)
        screen.key('tab')
        type_text(guest, REPLACEMENT)
        screen.key('ret')
        guest.wait(f'init: manual login admitted account={ordinal}', timeout=60)
        guest.wait(READY, count=2, timeout=60)

        screen = Desktop(guest)
        screen.terminal()
        command(guest, f'cat {GROUP} > ~/group && cat {NAMED} > ~/named && cat {INHERITED}/nested/note > ~/inherited && write ~/allowed yes')
        command(guest, f'cat {CONFLICT} || write ~/conflict-denied yes')
        snapshot = wait_file(guest, disk, output, f'/home/{USER}/allowed', b'yes')
        wait_file(guest, disk, output, f'/home/{USER}/conflict-denied', b'yes')
        assert account_record(snapshot, USER)[14] == 0
        assert read_file(snapshot, f'/home/{USER}/named').strip() == b'named'
        assert read_file(snapshot, f'/home/{USER}/inherited').strip() == b'inherited'
        print('Forced greeter replacement, tag grant, user grant, named deny and inheritance passed', flush=True)

        screen.logout()
        sign_in(guest, peer, peer_password, 1001, 3)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, f'cat {GROUP} > ~/group && cat {CONFLICT} > ~/conflict && write ~/allowed yes')
        command(guest, f'cat {NAMED} || write ~/named-denied yes')
        command(guest, f'cat {GZIP_DIR}/secret || write ~/gzip-plain-denied yes')
        command(guest, f'gunzip -c {GZIP_DIR}/secret.gz || write ~/gzip-compressed-denied yes')
        command(guest, f'gzip -k {FOREIGN_DIR}/owned || write ~/gzip-foreign-denied yes')
        command(guest, f'stat {FOREIGN_DIR}/owned.gz || write ~/gzip-foreign-absent yes')
        wait_file(guest, disk, output, f'/home/{peer}/allowed', b'yes')
        wait_file(guest, disk, output, f'/home/{peer}/named-denied', b'yes')
        wait_file(guest, disk, output, f'/home/{peer}/gzip-plain-denied', b'yes')
        wait_file(guest, disk, output, f'/home/{peer}/gzip-compressed-denied', b'yes')
        wait_file(guest, disk, output, f'/home/{peer}/gzip-foreign-denied', b'yes')
        wait_file(guest, disk, output, f'/home/{peer}/gzip-foreign-absent', b'yes')
        print('Peer with the same tag retained its tag rights, did not acquire named-user access, and respected preserved gzip/gunzip ACLs', flush=True)

        screen.logout()
        sign_in(guest, owner, owner_password, 1000, 4)
        menu = launcher(guest)
        close_welcome(guest, menu, 'owner-welcome')
        launch_program(menu, icon, 'manager-return')
        screen = Desktop(guest)
        screen.x, screen.y = menu.x, menu.y
        pos = manager('manager-retirement')
        # Administrator and Alice sort before the new account, and root sorts after it.
        click(pos, 90, 112 + 2 * 29 + 11)
        click(pos, 227, 50)
        retire = dialog(pos, 205, 'retire-user')
        capture_png(guest, output, '06-retire-user')
        click(retire, 305, 183)
        manager('user-retired')
        screen.chord('alt', 'f4')
        screen.logout()
        guest.wait(GREETER, count=5, timeout=60)
        wait_screen(guest, 'greeter-retirement', focus)
        credentials(guest, USER, REPLACEMENT)
        wait_screen(guest, 'retired-account-rejected', rejected)
        assert guest.text().count(f'init: manual login admitted account={ordinal}') == 1

    print(f'{accel}: installed M42c User Manager and named-user ACL demonstration passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
