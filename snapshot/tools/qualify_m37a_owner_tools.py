#!/usr/bin/env python3
"""Verify the installed owner command layout, audit reporting and pipeline pager."""

import argparse
from pathlib import Path

from qualify_m12c import label_pixels
from qualify_m32a_accounts import read
from qualify_m32a_login import boot_image
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import boot
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_corrections import owner_records


def status_bar(image):
    width, height, rgb = image
    blue = b'\x00\x00\xaa'
    for y in range(height):
        row = rgb[y * width * 3:(y + 1) * width * 3]
        if row.find(blue * 56) >= 0:
            return y
    return None


def page_body(image):
    row = status_bar(image)
    return None if row is None else image[2][:row * image[0] * 3]


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), (other, other_password) = FIXTURE_ACCOUNTS
    home = f'/home/{owner}'
    with boot(disk, output, 'owner-tools', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 37a', 181)
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()

        def witness(name, expected=b'yes'):
            return wait_file(guest, disk, output, f'{home}/{name}', expected)

        command(guest, 'administrator sign-in status > ~/m37-sign-in')
        witness('m37-sign-in', b'Administrator sign-in disabled.\n')
        command(guest, 'administrator runas status > ~/m37-runas-state')
        witness('m37-runas-state', b'Runas service available.\nDelegation policy configured.\n')
        command(guest, 'administrator runas policy get ~/m37-policy-original && write ~/m37-export yes')
        snapshot = witness('m37-export')
        original = read(snapshot, '/state/runas.jsonc')
        assert read(snapshot, f'{home}/m37-policy-original') == original

        empty = b'{"version":1,"rules":[]}'
        command(guest, "write ~/m37-policy-empty '" + empty.decode() + "'")
        witness('m37-policy-empty', empty)
        command(guest, 'administrator runas policy set ~/m37-policy-empty && write ~/m37-policy-set yes',
                password)
        snapshot = witness('m37-policy-set')
        assert read(snapshot, '/state/runas.jsonc').rstrip(b'\n') == empty
        command(guest, 'administrator runas status > ~/m37-runas-empty')
        witness('m37-runas-empty', b'Runas service available.\nDelegation policy empty.\n')
        command(guest, 'runas Administrator /bin/pwd || write ~/m37-empty-denied yes')
        witness('m37-empty-denied')
        command(guest, 'administrator runas policy set ~/m37-policy-original && write ~/m37-policy-back yes',
                password)
        snapshot = witness('m37-policy-back')
        assert read(snapshot, '/state/runas.jsonc') == original

        command(guest, 'administrator sign-in enable && administrator sign-in status > ~/m37-enabled',
                password, 'm37newpass', 'm37newpass')
        witness('m37-enabled', b'Administrator sign-in enabled.\n')
        command(guest, 'administrator sign-in disable && administrator sign-in status > ~/m37-disabled',
                password)
        witness('m37-disabled', b'Administrator sign-in disabled.\n')

        command(guest, 'runas Administrator /bin/pwd > ~/m37-launched')
        guest.wait('init: trusted runas prompt ready')
        command(guest, password)
        witness('m37-launched', b'/data/home/Administrator')
        command(guest, 'administrator runas audit > ~/m37-audit && write ~/m37-audit-done yes')
        snapshot = witness('m37-audit-done')
        report = read(snapshot, f'{home}/m37-audit')
        assert b'Runas launches' in report and b'Runas denials' in report
        assert b'executable "/bin/pwd"' in report and b'Verification Fresh' in report
        assert b'outcome started process' in report and b'refusal (errno 13)' in report
        assert password.encode() not in report
        assert [event for _, event, _ in owner_records(snapshot)].count(4) == 1
        command(guest, 'runas Administrator /bin/pager /etc/version.jsonc'
                ' && write ~/m37-delegated-no-steal yes')
        witness('m37-delegated-no-steal')
        command(guest, 'cat ~/m37-audit | pager > ~/m37-pager-copy && cmp ~/m37-audit ~/m37-pager-copy'
                ' && write ~/m37-passthrough yes')
        witness('m37-passthrough')

        command(guest, 'administrator runas audit | pager && write ~/m37-pager-done yes')
        first = screen.see('pager-first', lambda image: status_bar(image) is not None)
        screen.key('pgdn')
        second = screen.see('pager-next', lambda image: page_body(image) not in (None, page_body(first)))
        screen.key('pgup')
        screen.see('pager-back', lambda image: page_body(image) == page_body(first))
        assert page_body(first) != page_body(second)
        screen.key('q')
        witness('m37-pager-done')
        screen.see('pager-restored', lambda image: status_bar(image) is None)

        # The general pager reuses man’s controls. Check the original entry too.
        command(guest, 'man man && write ~/m37-man-done yes')
        screen.see('man-first', lambda image: status_bar(image) is not None)
        screen.key('q')
        witness('m37-man-done')

        screen.logout()
        sign_in(guest, other, other_password, 1001, 2)
        Desktop(guest).terminal()
        command(guest, 'administrator runas policy get ~/m37-forbidden || write ~/m37-export-denied yes')
        wait_file(guest, disk, output, f'/home/{other}/m37-export-denied', b'yes')
        command(guest, 'administrator runas audit > ~/m37-private-audit || write ~/m37-audit-denied yes')
        snapshot = wait_file(guest, disk, output, f'/home/{other}/m37-audit-denied', b'yes')
        assert read(snapshot, f'/home/{other}/m37-private-audit') == b''

    print(f'Installed {accel}: sign-in and delegation commands, exact policy export and replacement, '
          'decoded audit, foreground pipeline paging, byte-exact passthrough and ordinary denial passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
