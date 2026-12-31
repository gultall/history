#!/usr/bin/env python3
"""Exercise Menu and desktop shortcut Run As on a disposable installed disk."""

import argparse
import json
from pathlib import Path
import shlex
import time
from uuid import UUID

from m36_launcher import ModernLauncher, launcher
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_greeter import focus, rejected, wait_screen
from qualify_m32a_login import boot_image
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34a import opaque_points
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m37a_runasd import SLOT_BYTES, read_funded_launches
from qualify_m39a import capture_png, dialog_active, editor_origin, read_file, wait_file
from qualify_m40a_desktop import click
from qualify_m42c import account_record

PROMPT = 'init: trusted runas prompt ready'
PANEL_TITLE = bytes.fromhex('1e4d99')
CONTEXT_RIM = bytes.fromhex('5c7492')
INSET = bytes.fromhex('141e2c')


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), (peer, peer_password) = FIXTURE_ACCOUNTS
    home = f'/home/{owner}'
    private = f'/home/{peer}/m42d peer.txt'
    machine = '/etc/m42d-machine.txt'
    tag = 'm42d-admin'
    icons = Path(__file__).resolve().parents[1] / 'config/icons'
    editor_icon = opaque_points(icons / 'editor.png')
    program_icon = opaque_points(icons / 'program.png')
    terminal_icon = opaque_points(icons / 'terminal.png')

    with boot(disk, output, 'graphical-run-as', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 42d', 181)
        sign_in(guest, owner, password, 1000, 1)
        screen = launcher(guest)
        assert isinstance(screen, ModernLauncher)
        close_welcome(guest, screen, 'welcome')

        def launch_terminal():
            screen.search('terminal', terminal_icon)
            screen.key('ret')
            screen.see('terminal-prompt', lambda im: im[2].count(bytes(3)) > 18000
                       and im[2].count(bytes.fromhex('55ff55')) > 30)

        launch_terminal()
        command(guest, 'fetch > ~/m42d-fetch && cat /sys/summary > ~/m42d-summary && write ~/m42d-ready yes')
        snap = wait_file(guest, disk, output, home + '/m42d-ready', b'yes')
        assert b'0.42.4' in read_file(snap, home + '/m42d-fetch')
        assert json.loads(read_file(snap, home + '/m42d-summary'))['kernel_release'] == '0.42.4'

        def uid(name):
            return str(UUID(bytes=account_record(snap, name)[112:128]))

        rules = [{'identity': uid(owner), 'target': uid(target), 'action': path,
                  'require_direct_login': True, 'authentication': mode,
                  **({'timeout_seconds': 300} if mode == 'timeout' else {})}
                 for target, path, mode in [
                     (peer, '/bin/write', 'never'), (peer, '/bin/editor', 'timeout'),
                     ('Administrator', '*', 'timeout'),
                 ]]
        policy = json.dumps({'version': 1, 'rules': rules}, separators=(',', ':'))
        command(guest, f'write ~/m42d-policy {shlex.quote(policy)}')
        wait_file(guest, disk, output, home + '/m42d-policy', policy.encode())
        command(guest, 'administrator runas policy set ~/m42d-policy', password)
        wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())
        command(guest, f'runas {peer} /bin/write {shlex.quote("/data" + private)} peer')
        wait_file(guest, disk, output, private, b'peer')

        def next_prompt(count, label):
            guest.wait(PROMPT, count=count + 1, timeout=45)
            wait_screen(guest, label, lambda im: focus(im, password=True))
            capture_png(guest, output, label)

        count = guest.text().count(PROMPT)
        command(guest, f'runas Administrator /bin/write /data{machine} machine')
        next_prompt(count, 'cli-fixture-authorization')
        command(guest, password)
        wait_file(guest, disk, output, machine, b'machine')

        def descriptor(leaf, label, exe, *args):
            entry = {'name': label, 'executable': exe, 'arguments': args}
            if exe == '/bin/tag':
                entry['icon'] = '/usr/icons/program.png'
            doc = json.dumps(entry, separators=(',', ':'))
            command(guest, f'runas Administrator /bin/write /usr/local/launcher/{leaf}.jsonc '
                           + shlex.quote(doc))
            wait_file(guest, disk, output, f'/local/launcher/{leaf}.jsonc', doc.encode())

        descriptor('m42d-peer', 'M42d Peer Edit', '/bin/editor', '/data' + private)
        descriptor('m42d-machine', 'M42d Machine Edit', '/bin/editor', '/data' + machine)
        descriptor('m42d-tag', 'M42d Tag Add', '/bin/tag', 'add', tag)
        command(guest, 'exit')
        screen.see('fixture-terminal-closed', lambda im: im[2].count(bytes(3)) < 18000)
        print('Installed fixture and verified splash, fetch and system summary', flush=True)

        def context(query, icon=editor_icon):
            y = screen.search(query, icon) + 3
            click(screen, (276, y), 'right')
            screen.see('program-context', lambda im: pixel(im, 300, y) == CONTEXT_RIM)
            return y

        def choose(x, y, row, label):
            screen.click(x + 40, y + 14 + 26 * row)
            screen.see(label, lambda im: pixel(im, 217, 205) == PANEL_TITLE
                       and pixel(im, 230, 283) == INSET)

        def submit(target):
            count = guest.text().count(PROMPT)
            type_text(guest, target)
            screen.key('ret')
            return count

        def desktop_restored(label):
            screen.see(label, lambda im: pixel(im, 12, 12) == bytes.fromhex('008080')
                       and pixel(im, 217, 205) != PANEL_TITLE and editor_origin(im) is None)

        def edit(prefix, path, expected):
            screen.see('delegated-editor', lambda im: editor_origin(im) is not None)
            screen.chord('ctrl', 'home')
            type_text(guest, prefix)
            screen.chord('ctrl', 's')
            wait_file(guest, disk, output, path, expected)
            screen.chord('alt', 'f4')
            desktop_restored('delegated-editor-closed')

        before = read_funded_launches(data_snapshot(disk, output, 'before-graphical.ext4', guest))
        choose(276, context('m42d peer edit'), 2, 'menu-account-selector')
        capture_png(guest, output, 'menu-account-selector')
        count = guest.text().count(PROMPT)
        screen.key('esc')
        desktop_restored('selector-canceled')
        assert guest.text().count(PROMPT) == count

        choose(276, context('m42d peer edit'), 2, 'menu-cancel-selector')
        next_prompt(submit(peer), 'trusted-cancel-prompt')
        screen.key('esc')
        desktop_restored('trusted-prompt-canceled')

        choose(276, context('m42d peer edit'), 2, 'menu-reject-selector')
        next_prompt(submit(peer), 'trusted-reject-prompt')
        command(guest, peer_password)
        wait_screen(guest, 'peer-password-rejected', rejected)
        capture_png(guest, output, 'peer-password-rejected')
        screen.key('esc')
        desktop_restored('rejected-request-canceled')
        snap_after = data_snapshot(disk, output, 'after-canceled.ext4', guest)
        assert read_funded_launches(snap_after)[:SLOT_BYTES] == before[:SLOT_BYTES]
        assert read_file(snap_after, private) == b'peer'
        print('Selector cancellation, trusted cancellation and a rejected password published no child', flush=True)

        choose(276, context('m42d peer edit'), 2, 'menu-peer-selector')
        next_prompt(submit(peer), 'trusted-menu-authorization')
        command(guest, password)
        edit('menu-', private, b'menu-peer')

        # Add the same launcher to the desktop and use its context menu.
        y = context('m42d peer edit')
        screen.click(320, y + 14)
        shortcut = home + '/Desktop/M42d Peer Edit.gultall-shortcut.jsonc'
        expected = b'/usr/local/launcher/m42d-peer.jsonc'
        deadline = time.monotonic() + 15
        while True:
            snap = data_snapshot(disk, output, 'shortcut.ext4', guest)
            value = read_file(snap, shortcut, missing_ok=True)
            if value:
                assert bytes.fromhex(json.loads(value)['application']) == expected
                break
            assert time.monotonic() < deadline
            time.sleep(.2)

        click(screen, (60, 244), 'right')
        screen.see('shortcut-context', lambda im: pixel(im, 100, 244) == CONTEXT_RIM
                   and pixel(im, 100, 351) == CONTEXT_RIM)
        choose(60, 244, 3, 'shortcut-peer-selector')
        capture_png(guest, output, 'shortcut-peer-selector')
        next_prompt(submit(peer), 'trusted-shortcut-authorization')
        command(guest, password)
        edit('shortcut-', private, b'shortcut-menu-peer')
        print('Menu and shortcut Editor launches saved the peer’s private file', flush=True)

        choose(276, context('m42d machine edit'), 2, 'administrator-editor-selector')
        next_prompt(submit('Administrator'), 'trusted-administrator-editor')
        command(guest, password)
        edit('administrator-', machine, b'administrator-machine')

        y = screen.search('m42d peer edit', editor_icon)
        screen.click(316, y + 12)
        size = (448, 112)
        screen.see('ordinary-editor-open-denied', lambda im: any(
            dialog_active(im, (x, y), size)
            for y in range(24, im[1] - size[1])
            for x in range(1, im[0] - size[0])))
        capture_png(guest, output, 'ordinary-editor-open-denied')
        screen.key('ret')
        screen.see('ordinary-editor', lambda im: editor_origin(im) is not None)
        screen.chord('alt', 'f4')
        desktop_restored('ordinary-editor-closed')

        choose(276, context('m42d tag add', program_icon), 2, 'administrator-tag-selector')
        next_prompt(submit('Administrator'), 'trusted-administrator-tag')
        command(guest, password)
        desktop_restored('administrator-action-completed')

        launch_terminal()
        command(guest, 'whoami > ~/m42d-identity')
        wait_file(guest, disk, output, home + '/m42d-identity', owner.encode() + b'\n')
        command(guest, f'tag show {tag} && write ~/m42d-tag-proven yes')
        wait_file(guest, disk, output, home + '/m42d-tag-proven', b'yes')
        command(guest, f'write /data{machine} wrong || write ~/m42d-machine-denied yes')
        wait_file(guest, disk, output, home + '/m42d-machine-denied', b'yes')
        command(guest, f'cat {shlex.quote("/data" + private)} || write ~/m42d-peer-denied yes')
        final = wait_file(guest, disk, output, home + '/m42d-peer-denied', b'yes')
        assert read_file(final, machine) == b'administrator-machine'
        assert read_file(final, private) == b'shortcut-menu-peer'
        print(f'{accel}: Menu and shortcut delegated Editor, Administrator file and tag authority, '
              'unchanged ordinary credentials, canceled and rejected requests, splash and release', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system, args.enrolled, args.output, args.accel)
