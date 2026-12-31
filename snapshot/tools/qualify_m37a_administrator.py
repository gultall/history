#!/usr/bin/env python3
"""Exercise the installed Administrator and protected policy commands."""

import argparse
import json
from pathlib import Path
import shlex
import struct
import time

from m36_launcher import CASCADE_LEFT, MENU_SPACING, ROW
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_greeter import credentials, focus, rejected, wait_screen
from qualify_m32a_login import boot_image
from qualify_m32a_retained import with_crc
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34a import ICONS, Launcher, artwork
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome

POLICY = '/state/runas.jsonc'
MACHINE_FILE = '/data/etc/m37-machine'
MENU_SELECTED = bytes.fromhex('1e4d99')
LAUNCHER = {'name': 'A M37 Proof', 'executable': '/bin/editor'}


class Desktop(Launcher):
    def __init__(self, guest):
        self.guest = guest
        self.display = 1
        self.width, self.height = 800, 600
        self.x, self.y = 400, 300
        self.top = self.height - 30

    def menu(self):
        self.click(55, 578)
        self.see('menu-open', lambda im: pixel(im, 63, 584) == MENU_SELECTED)

    def terminal(self, *, welcome=True):
        if welcome:
            close_welcome(self.guest, self, 'welcome')
        self.menu()
        type_text(self.guest, 'terminal')
        time.sleep(.25)
        self.key('ret')
        point = (120, 260) if welcome else (230, 420)
        self.see('terminal', lambda im: pixel(im, *point) == bytes(3))
        time.sleep(.5)

    def logout(self):
        self.menu()
        self.click(60, 474)


def command(guest, line, *passwords):
    type_text(guest, line + '\n')
    for password in passwords:
        time.sleep(.6)
        type_text(guest, password + '\n')


def wait_file(guest, disk, output, path, expected, *, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        snapshot = data_snapshot(disk, output, 'witness.img', guest)
        actual, diagnostic = debugfs(snapshot, f'cat {path}')
        errors = diagnostic.splitlines()[1:]
        if not errors and actual in (expected, expected + b'\n'):
            return snapshot
        # A host read can catch a journal checkpoint in progress even
        # while guest vCPUs are paused. Retry until the durable witness.
        time.sleep(.5)
    guest.capture('last-witness-timeout', display=1)
    raise AssertionError((path, actual, errors))


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), (alice, alice_password) = FIXTURE_ACCOUNTS
    administrator, administrator_password = 'Administrator', 'm37admin88'

    def witness(guest, path, expected=b'yes'):
        return wait_file(guest, disk, output, path, expected)

    with boot(disk, output, 'direct', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 37a', 181)
        guest.wait('init: Administrator provisioning ready', timeout=60)
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        empty = '{"version":1,"rules":[]}'
        command(guest, 'write ~/m37-policy ' + shlex.quote(empty))
        witness(guest, f'/home/{owner}/m37-policy', empty.encode())
        command(guest, 'administrator set-policy ~/m37-policy && write ~/m37-policy-set yes', password)
        snapshot = witness(guest, f'/home/{owner}/m37-policy-set')
        assert json.loads(read(snapshot, POLICY)) == json.loads(empty)
        print('Owner installed an empty policy', flush=True)
        command(guest, "write ~/m37-invalid '{}'")
        command(guest, 'administrator set-policy ~/m37-invalid || write ~/m37-policy-rejected yes', password)
        snapshot = witness(guest, f'/home/{owner}/m37-policy-rejected')
        assert json.loads(read(snapshot, POLICY)) == json.loads(empty)
        command(
            guest, 'administrator enable-sign-in && write ~/m37-enabled yes',
            password, administrator_password, administrator_password,
        )
        snapshot = witness(guest, f'/home/{owner}/m37-enabled')
        assert read(snapshot, '/state/accounts')[60] == 1
        print('Owner enabled direct Administrator sign-in', flush=True)

        screen.logout()
        sign_in(guest, administrator, administrator_password, 1, 2)
        screen = Desktop(guest)
        screen.terminal()
        launcher = json.dumps(LAUNCHER, separators=(',', ':'))
        command(guest, f'write {MACHINE_FILE} admin-data')
        command(guest, f'write /usr/local/launcher/m37-proof.jsonc {shlex.quote(launcher)}')
        witness(guest, '/etc/m37-machine', b'admin-data')
        witness(guest, '/local/launcher/m37-proof.jsonc', launcher.encode())
        service = json.dumps({
            'version': 1,
            'path': '/bin/true',
            'args': ['true'],
            'wait': 'once',
            'grants': [],
        }, separators=(',', ':'))
        command(guest, f'write /data/etc/init/services/m37-service.jsonc {shlex.quote(service)}')
        witness(guest, '/etc/init/services/m37-service.jsonc', service.encode())

        screen.logout()
        sign_in(guest, alice, alice_password, 1001, 3)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'write ~/m37-home own')
        witness(guest, f'/home/{alice}/m37-home', b'own')
        command(guest, f'write {MACHINE_FILE} denied || write ~/m37-no-overwrite yes')
        witness(guest, f'/home/{alice}/m37-no-overwrite')
        command(guest, f'mv {MACHINE_FILE} /data/etc/m37-renamed || write ~/m37-no-rename yes')
        snapshot = witness(guest, f'/home/{alice}/m37-no-rename')
        assert read(snapshot, '/etc/m37-machine') == b'admin-data'
        command(guest, 'administrator status || write ~/m37-admin-denied yes')
        witness(guest, f'/home/{alice}/m37-admin-denied')
        print('Direct Administrator grant and ordinary-user denials passed', flush=True)

        screen.menu()
        menu_top = screen.height - 44 - 7 * ROW - 4 * MENU_SPACING
        screen.move(175, menu_top + 2 * MENU_SPACING + ROW + ROW // 2)
        first_icon_y = menu_top + 2 * MENU_SPACING + ROW + 8
        screen.see('administrator-launcher-in-programs', lambda im:
                   artwork(im, CASCADE_LEFT + 11, first_icon_y, ICONS['editor']))
        screen.click(55, 578)
        screen.menu()
        type_text(guest, 'm37 proof')
        time.sleep(.25)
        guest.capture('launcher-search', display=1)
        screen.key('ret')
        time.sleep(.7)
        type_text(guest, 'M37 launcher ran as the signed-in user')
        screen.chord('ctrl', 's')
        time.sleep(.3)
        type_text(guest, f'/home/{alice}/m37-launcher\n')
        launched = f'/home/{alice}/m37-launcher'
        snapshot = witness(guest, launched, b'M37 launcher ran as the signed-in user')
        acl = output / 'launcher-output.acl'
        _, diagnostic = debugfs(snapshot, f'ea_get -f {acl} {launched} trusted.gultall.acl')
        assert len(diagnostic.splitlines()) == 1, diagnostic
        home_acl = output / 'launcher-home.acl'
        _, diagnostic = debugfs(snapshot, f'ea_get -f {home_acl} /home/{alice} trusted.gultall.acl')
        assert len(diagnostic.splitlines()) == 1, diagnostic
        assert acl.read_bytes()[4:20] == home_acl.read_bytes()[4:20]
        print('Administrator-installed launcher opened Editor for the ordinary user', flush=True)

        screen.logout()
        sign_in(guest, owner, password, 1000, 4)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'administrator disable-sign-in && write ~/m37-disabled yes', password)
        snapshot = witness(guest, f'/home/{owner}/m37-disabled')
        database = read(snapshot, '/state/accounts')
        assert not database[60] and not any(database[96:160])
        audit = read(snapshot, '/log/runas/owner')
        assert len(audit) == 64 * 1024 and not any(audit[3 * 512:])
        for index, event in enumerate((3, 1, 2)):
            cell = audit[index * 512:(index + 1) * 512]
            assert cell[:8] == b'PNGUAST2' and with_crc(cell[:-4]) == cell
            assert struct.unpack_from('<Qq', cell, 8) == (event, 0)
            assert struct.unpack_from('<Q', cell, 88) == (index + 1,)
        screen.logout()
        guest.wait('init: graphical sign-in ready', count=5, timeout=60)
        wait_screen(guest, 'disabled-admin-greeter', focus)
        credentials(guest, administrator, administrator_password)
        wait_screen(guest, 'disabled-admin-rejected', rejected)

    with boot(disk, output, 'reboot', accel) as guest:
        guest.wait('init: graphical sign-in ready', timeout=60)
        guest.wait('init service=m37-service file=/data/etc/init/services/m37-service.jsonc: exited kind=1 status=0')
        snapshot = data_snapshot(disk, output, 'reboot-state.img', guest)
        assert json.loads(read(snapshot, POLICY)) == json.loads(empty)
        assert read(snapshot, '/state/accounts') == database
        assert read(snapshot, '/log/runas/owner') == audit
    print(f'{accel}: disable, empty policy and audit persisted after reboot', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path, help='unmodified fixture with the two M30a accounts')
    parser.add_argument('output', type=Path, help='new directory for disposable disks and captures')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
