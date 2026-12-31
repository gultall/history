#!/usr/bin/env python3
"""Check qualification-only native broker publication through installed init."""

import argparse
import json
from pathlib import Path
import shlex
import time

from m36_launcher import active_origin
from qualify_m19b import type_text
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_login import boot_image
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import boot
from qualify_m36h import BAR
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_executable import seed_executables

HOME = '/home/Administrator'
PROOF = f'{HOME}/m37-broker-proof'
EDITOR_FILE = '/data/etc/m37-broker-editor'
EDITOR_TEXT = b'protected edit from the origin desktop'
PUBLICATION = 'M37a bootstrap native publication and one-use admission PASS'


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    program = read(output / 'root.img', '/bin/write')
    seed_executables(disk, output, (
        ('m37-broker-write', program), ('m37-broker-replacement', program),
        ('m37-broker-script', b'#!/data/etc/m37-broker-write\n'),
        ('m37-broker-script-replacement', b'#!/data/etc/m37-broker-write\n'),
    ))
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'broker', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, f'write {PROOF} denied || write ~/m37-broker-owner-denied yes')
        denied = wait_file(guest, disk, output, f'/home/{owner}/m37-broker-owner-denied', b'yes')
        assert b'File not found' in debugfs(denied, f'stat {PROOF}')[1]
        default_policy = json.loads(read(denied, '/state/runas.jsonc'))
        assert len(default_policy['rules']) == 1
        rule, = default_policy['rules']
        assert rule['authentication'] == 'timeout'

        def set_policy(rules):
            policy = json.dumps({'version': 1, 'rules': rules}, separators=(',', ':'))
            command(guest, f'write ~/m37-broker-policy {shlex.quote(policy)}')
            wait_file(guest, disk, output, f'/home/{owner}/m37-broker-policy', policy.encode())
            command(guest, 'administrator set-policy ~/m37-broker-policy', password)
            wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())

        def expect_denial(marker, invocation='administrator status'):
            path = f'/home/{owner}/{marker}'
            command(guest, f'{invocation} || write {path} yes')
            return wait_file(guest, disk, output, path, b'yes')

        snapshot = expect_denial('m37-broker-timeout-policy-denied')
        assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
        rule['authentication'] = 'never'
        del rule['timeout_seconds']
        set_policy([rule])
        command(guest, 'administrator status >~/m37-broker-completion')
        guest.wait(PUBLICATION, timeout=45)
        snapshot = wait_file(
            guest, disk, output, f'/home/{owner}/m37-broker-completion',
            b'M37a client completion PASS',
        )
        assert read(snapshot, PROOF) in (b'brokered', b'brokered\n')
        database = read(snapshot, '/state/accounts')
        assert not database[60]
        acl = output / 'proof.acl'
        _, diagnostic = debugfs(snapshot, f'ea_get -f {acl} {PROOF} trusted.gultall.acl')
        assert len(diagnostic.splitlines()) == 1, diagnostic
        assert acl.read_bytes()[4:20] == database[160:176]
        for suffix in ('expired', 'stale', 'replaced', 'script', 'policy-pending',
                       'policy-stale', 'policy-uncertain', 'tags-pending', 'file-rewritten'):
            assert b'File not found' in debugfs(snapshot, f'stat {HOME}/m37-broker-{suffix}')[1]

        editor_completed = f'/home/{owner}/m37-broker-editor-completion'
        command(guest, f'GULTALL_BROKER_EDITOR=1 administrator status >{editor_completed}')
        guest.wait('M37a bootstrap Editor publication PASS', timeout=45)
        screen.see('broker-editor-active', lambda im: active_origin(im, BAR) is not None)
        time.sleep(.7)
        type_text(guest, EDITOR_TEXT.decode())
        screen.chord('ctrl', 's')
        time.sleep(.3)
        type_text(guest, EDITOR_FILE + '\n')
        snapshot = wait_file(guest, disk, output, '/etc/m37-broker-editor', EDITOR_TEXT)
        assert read(snapshot, editor_completed) == b''
        screen.chord('alt', 'f4')
        wait_file(guest, disk, output, editor_completed, b'M37a client completion PASS')
        denied_path = f'/home/{owner}/m37-broker-editor-denial'
        command(guest, f'write {EDITOR_FILE} denied || write {denied_path} yes')
        snapshot = wait_file(guest, disk, output, denied_path, b'yes')
        assert read(snapshot, '/etc/m37-broker-editor') == EDITOR_TEXT
        set_policy([])
        expect_denial('m37-broker-empty-policy-denied', 'GULTALL_BROKER_EDITOR=1 administrator status')
    print(f'Installed {accel} bootstrap publication, target filesystem identity and client wait passed')
    print(f'Installed {accel} brokered Editor joined the origin desktop and saved a protected file')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='image built with GULTALL_M37A_BROKER_TESTS=1')
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
