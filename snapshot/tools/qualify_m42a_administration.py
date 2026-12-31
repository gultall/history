#!/usr/bin/env python3
"""Verify installed machine-owner operations as owner and Administrator."""

import argparse
import json
from pathlib import Path
import time

from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32a_power import expect_reset
from qualify_m33 import FIXTURE_ACCOUNTS, GREETER, sign_in
from qualify_m34d import boot, click_action, open_actions
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m39a import capture_png, read_file


PROMPT = 'init: trusted runas prompt ready'
ADMIN_PASSWORD = 'M42Admin 7!'
TEMP_PASSWORD = 'M42Temp 8!'


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), (ordinary, ordinary_password) = FIXTURE_ACCOUNTS
    policy = f'/data/home/{owner}/m42a-policy.jsonc'
    with boot(disk, output, 'administration', accel) as guest:
        guest.wait('init: Administrator provisioning ready', timeout=60)
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()

        def witness(label, text=b'yes'):
            return wait_file(guest, disk, output, f'/shared/m42a-{label}', text)

        def remembered(line, label, *secrets):
            command(guest, f'{line} && write /data/shared/m42a-{label} yes', *secrets)
            return witness(label)

        def prompted(line, secret, label, *, cancel=False, inputs=()):
            count = guest.text().count(PROMPT)
            operator = '||' if cancel else '&&'
            command(guest, f'{line} {operator} write /data/shared/m42a-{label} yes', *inputs)
            try:
                guest.wait(PROMPT, count=count + 1, timeout=50)
            except ValueError:
                capture_png(guest, output, f'{label}-prompt-missing')
                raise
            capture_png(guest, output, f'{label}-prompt')
            if cancel:
                screen.key('esc')
            else:
                type_text(guest, secret + '\n')
            return witness(label)

        remembered(f'administrator sign-in status && administrator runas policy get {policy}',
                   'owner-status')
        remembered('useradd m42-owner-user', 'owner-enrollment', TEMP_PASSWORD, TEMP_PASSWORD)
        remembered('tag add m42-owner && tag assign m42-owner m42-owner-user'
                   ' && tag unassign m42-owner m42-owner-user && tag remove m42-owner'
                   ' && userdel m42-owner-user', 'owner-account-operations')
        remembered(f'automatic-login set {ordinary} && automatic-login off', 'owner-automatic-login')
        remembered(f'administrator runas policy set {policy}', 'owner-policy', password)
        remembered('administrator runas recover-audit && administrator runas audit'
                   ' >/data/shared/m42a-owner-audit-report', 'owner-audit', password)
        remembered('administrator sign-in enable', 'owner-enable',
                   password, ADMIN_PASSWORD, ADMIN_PASSWORD)
        remembered('administrator sign-in disable', 'owner-disable', password)

        prompted('runas Administrator tag add foo', password, 'delegated-tag')
        command(guest, 'runas Administrator shell')
        time.sleep(1)
        command(guest, 'whoami > /data/shared/m42a-delegated-identity')
        witness('delegated-identity', b'Administrator')
        remembered('useradd m42-delegated-user', 'delegated-enrollment', TEMP_PASSWORD, TEMP_PASSWORD)
        remembered('tag assign foo m42-delegated-user'
                   ' && tag unassign foo m42-delegated-user'
                   ' && tag remove foo && userdel m42-delegated-user',
                   'delegated-account-operations')
        remembered(f'automatic-login set {ordinary} && automatic-login off',
                   'delegated-automatic-login')
        command(guest, 'administrator sign-in status > /data/shared/m42a-delegated-status')
        witness('delegated-status', b'Administrator sign-in disabled.')
        remembered('administrator runas status && administrator runas audit'
                   ' > /data/shared/m42a-delegated-audit-report'
                   ' && administrator audit launches 0 > /data/shared/m42a-delegated-slot',
                   'delegated-audit')
        remembered(f'cp {policy} {policy}.new && echo | tee -a {policy}.new', 'policy-candidate')
        snapshot = prompted(f'administrator runas policy set {policy}.new', password,
                            'delegated-policy-cancelled', cancel=True)
        original = read_file(snapshot, policy.removeprefix('/data'))
        candidate = read_file(snapshot, policy.removeprefix('/data') + '.new')
        assert candidate != original and json.loads(candidate) == json.loads(original)
        assert read_file(snapshot, '/state/runas.jsonc') == original
        snapshot = prompted(f'administrator runas policy set {policy}.new', password, 'delegated-policy')
        assert read_file(snapshot, '/state/runas.jsonc') == candidate
        prompted('administrator runas recover-audit', password, 'delegated-funding')
        prompted('administrator sign-in enable', password, 'delegated-sign-in',
                 inputs=(ADMIN_PASSWORD, ADMIN_PASSWORD))
        prompted('runas Administrator /bin/remount-root', password, 'delegated-remount')
        command(guest, 'exit')
        time.sleep(.5)
        open_actions(screen)
        click_action(screen, 3)
        expect_reset(guest, GREETER, 2)

        sign_in(guest, 'Administrator', ADMIN_PASSWORD, 1, 2)
        screen = Desktop(guest)
        screen.terminal()
        remembered('useradd m42-direct-user', 'direct-enrollment', TEMP_PASSWORD, TEMP_PASSWORD)
        remembered('tag add m42-direct && tag assign m42-direct m42-direct-user'
                   ' && tag unassign m42-direct m42-direct-user && tag remove m42-direct'
                   ' && userdel m42-direct-user', 'direct-account-operations')
        remembered(f'automatic-login set {ordinary} && automatic-login off', 'direct-automatic-login')
        remembered('administrator sign-in status && administrator runas status'
                   ' && administrator runas audit > /data/shared/m42a-direct-audit-report'
                   ' && administrator audit denials 0 > /data/shared/m42a-direct-slot',
                   'direct-audit')
        prompted(f'administrator runas policy set {policy}', ADMIN_PASSWORD, 'direct-policy')
        prompted('administrator runas recover-audit', ADMIN_PASSWORD, 'direct-funding')
        prompted('runas Administrator /bin/remount-root', ADMIN_PASSWORD, 'direct-remount')
        count = guest.text().count(PROMPT)
        command(guest, 'administrator sign-in disable')
        guest.wait(PROMPT, count=count + 1, timeout=50)
        type_text(guest, ADMIN_PASSWORD + '\n')

        sign_in(guest, ordinary, ordinary_password, 1001, 3)
        screen = Desktop(guest)
        screen.terminal()
        for operation, label in (
            ('tag add m42-unauthorized', 'tag'),
            ('automatic-login off', 'automatic-login'),
            ('administrator sign-in status', 'sign-in'),
            ('administrator runas status', 'policy'),
            ('userdel m42-owner-user', 'retirement'),
        ):
            command(guest, f'{operation} || write /data/shared/m42a-denied-{label} yes')
            snapshot = witness(f'denied-{label}')
        history = read_file(snapshot, '/log/runas/owner')
        policy_edits = [
            cell for offset in range(0, len(history), 512)
            if (cell := history[offset:offset + 512])[:8] == b'PNGUAST2'
            and int.from_bytes(cell[8:16], 'little') == 3
            and int.from_bytes(cell[16:24], 'little') == 0
        ]
        delegated, = [cell for cell in policy_edits if any(cell[112:120])]
        direct = [cell for cell in policy_edits
                  if cell[56:72] == delegated[56:72] and not any(cell[112:120])]
        assert delegated[96:112] != delegated[56:72]
        assert any(cell[56:72] == cell[96:112] for cell in direct)
        screen.logout()
        sign_in(guest, owner, password, 1000, 4)
        screen = Desktop(guest)
        screen.terminal()
        count = guest.text().count(PROMPT)
        command(guest, 'runas Administrator reboot')
        guest.wait(PROMPT, count=count + 1, timeout=50)
        type_text(guest, password + '\n')
        expect_reset(guest, GREETER, 5)
        sign_in(guest, owner, password, 1000, 5)
        screen = Desktop(guest)
        screen.terminal()
        prompted('runas Administrator /bin/remount-root', password, 'owner-remount')
    print(f'Installed {accel}: owner, direct Administrator, delegated Administrator and ordinary denial checks passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
