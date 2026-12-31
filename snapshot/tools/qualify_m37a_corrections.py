#!/usr/bin/env python3
"""Exercise M37a corrective installed paths with disposable data volumes."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import shlex
import shutil
import struct
import time
from uuid import UUID

from PIL import Image, ImageDraw, ImageFont

from m36_launcher import active_origin
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m24_replay import free_blocks
from qualify_m27_usb_root import require_power_event
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_greeter import credentials, focus, rejected, wait_screen
from qualify_m32a_login import boot_image
from qualify_m32a_retained import ext4, with_crc
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import LOCKED, UNLOCKED, boot, click_action, data_snapshot, lock_visible, open_actions
from qualify_m36a import task_click
from qualify_m36h import BAR
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_executable import seed_executables
from qualify_m37a_provision import install_data
from qualify_m37a_runasd import read_funded_launches

OWNER_LOG = '/log/runas/owner'
CELL = 512
PROMPT_FONT = Path(__file__).resolve().parents[1] / 'vendor/source-sans-3/SourceSans3-Regular.ttf'


def owner_records(volume):
    metadata, _ = debugfs(volume, f'stat {OWNER_LOG}')
    assert int(re.search(rb'Blockcount:\s*(\d+)', metadata)[1]) * CELL >= 64 * 1024
    contents = read(volume, OWNER_LOG)
    assert len(contents) == 64 * 1024
    records = []
    for slot in range(128):
        cell = contents[slot * CELL:(slot + 1) * CELL]
        if any(cell):
            assert cell[:8] == b'PNGUAST2' and with_crc(cell[:-4]) == cell
            event, result = struct.unpack_from('<Qq', cell, 8)
            sequence, = struct.unpack_from('<Q', cell, 88)
            assert sequence > 0 and (sequence - 1) % 128 == slot
            records.append((sequence, event, result))
    return sorted(records)


def account_ids(volume):
    database = read(volume, '/state/accounts')
    ids = {}
    for offset in range(48, len(database), 132):
        cell = database[offset:offset + 132]
        ids[cell[16:48].rstrip(b'\0').decode()] = UUID(bytes=cell[112:128])
    return ids


def wait_launches(guest, disk, output, count):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        snapshot = data_snapshot(disk, output, 'launch-witness.ext4', guest)
        journal, _ = debugfs(snapshot, 'cat /log/runas/launches')
        if len(journal) >= CELL * 3 * count:
            used, = struct.unpack_from('<Q', journal, 16)
            outcome = journal[(3 * count - 1) * CELL:3 * count * CELL]
            if used == 3 * count and outcome[:8] == b'PNGRNO01' and (
                    struct.unpack_from('<I', outcome, 44)[0] == 1):
                # Runnable publication precedes the borrowed shell's input lease.
                time.sleep(.8)
                return
        time.sleep(.4)
    raise AssertionError(f'missing durable launch {count}')


def owner_audit(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    with boot(disk, output, 'fund-reserve', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'runas Administrator /bin/pwd && write ~/audit-armed yes')
        guest.wait('init: trusted runas prompt ready')
        command(guest, password)
        snapshot = wait_file(guest, disk, output, f'{home}/audit-armed', b'yes')
        cursor = read_funded_launches(snapshot)[:CELL]
        assert owner_records(snapshot) == []
        # Finish native journal checkpointing before host-side free-block
        # padding. The padded fixture tests inspection, not crash replay.
        command(guest, 'shutdown')
        require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')
        snapshot = data_snapshot(disk, output, 'audit-clean.ext4')
        assert read_funded_launches(snapshot)[:CELL] == cursor

    padded = output / 'full.ext4'
    shutil.copyfile(snapshot, padded)
    padding = '/m37-owner-audit-padding'
    ext4(padded, f'write /dev/null {padding}')
    ext4(padded, f'fallocate {padding} 0 {free_blocks(padded) - 1}')
    assert free_blocks(padded) == 0
    install_data(disk, padded)

    with boot(disk, output, 'inspect-full', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        digest = hashlib.sha256(cursor).hexdigest()
        command(guest, 'administrator audit launches 0 | sha256sum '
                f'| grep -F {digest} && mv ~/audit-armed ~/audit-inspected')
        snapshot = wait_file(guest, disk, output, f'{home}/audit-inspected', b'yes')
        assert free_blocks(snapshot) == 0
        assert owner_records(snapshot) == [(1, 4, 0)]
        assert read_funded_launches(snapshot)[:CELL] == cursor
        guest.capture('owner-inspected-with-zero-free-blocks', display=1)
        command(guest, 'administrator runas audit | grep -F "outcome started process" '
                '&& mv ~/audit-inspected ~/audit-decoded')
        snapshot = wait_file(guest, disk, output, f'{home}/audit-decoded', b'yes')
        assert free_blocks(snapshot) == 0
        assert owner_records(snapshot) == [(1, 4, 0), (2, 4, 0)]
        command(guest, 'administrator runas recover-audit && mv ~/audit-decoded ~/audit-funded', password)
        snapshot = wait_file(guest, disk, output, f'{home}/audit-funded', b'yes')
        assert free_blocks(snapshot) == 0
        assert owner_records(snapshot) == [(1, 4, 0), (2, 4, 0), (3, 5, 0)]
        command(guest, 'shutdown')
        require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')
        snapshot = data_snapshot(disk, output, 'audit-still-full.ext4')
        assert free_blocks(snapshot) == 0

    relieved = output / 'relieved.ext4'
    shutil.copyfile(snapshot, relieved)
    ext4(relieved, f'rm {padding}')
    assert free_blocks(relieved) > 0
    install_data(disk, relieved)
    with boot(disk, output, 'inspect-recovered', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'administrator runas recover-audit && write ~/audit-recovered yes', password)
        snapshot = wait_file(guest, disk, output, f'{home}/audit-recovered', b'yes')
        assert owner_records(snapshot) == [(1, 4, 0), (2, 4, 0), (3, 5, 0), (4, 5, 0)]
        assert read_funded_launches(snapshot)[:CELL] == cursor
    print(f'{accel}: direct owner read the cursor and decoded audit at zero free blocks, '
          'logged both inspections and repair, and retained the records after reboot')


def prompt_text(capture, expected, baseline):
    with Image.open(capture) as screen:
        assert screen.size == (800, 600)
        # Layout uses the 690/1000 scale at this resolution. Rasterize the
        # shipped face independently and compare the bright text silhouettes.
        font = ImageFont.truetype(PROMPT_FONT, 20)
        width = int(sum(font.getlength(char) for char in expected)) + 4
        mask = Image.new('L', (width, 25))
        draw = ImageDraw.Draw(mask)
        pen = 0
        for char in expected:
            draw.text((int(pen), 20), char, font=font, fill=255, anchor='ls')
            pen += font.getlength(char)
        x = 113
        y = 76 + baseline * 690 // 1000 - 20
        actual = screen.crop((x, y, x + width, y + 25)).getchannel('R')
        wanted = {i for i, alpha in enumerate(mask.tobytes()) if alpha > 78}
        observed = {i for i, red in enumerate(actual.tobytes()) if red > 100}
        overlap = len(wanted & observed) / len(wanted | observed)
        assert overlap > .60, (capture.name, expected, overlap)


def prompt(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    program = 'm37-authorization-confirm-long-program'
    seed_executables(disk, output, ((program, read(output / 'root.img', '/bin/true')),))
    with boot(disk, output, 'authorization', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 37a', 181)
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        for count, (name, executable) in enumerate((
            ('short', '/bin/pwd'), ('long', '/data/etc/' + program),
        ), 1):
            command(guest, f'runas --forget && runas Administrator {executable} '
                    f'|| write ~/m37-prompt-{name} canceled')
            guest.wait('init: trusted runas prompt ready', count=count)
            time.sleep(.25)
            guest.capture(f'authorize-{name}', display=1)
            guest.tap('esc', display=1)
            wait_file(guest, disk, output, f'/home/{owner}/m37-prompt-{name}', b'canceled')
    print(f'{accel}: captured short and wrapped executable authorization at 800x600')


def prompt_location(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    seed_executables(disk, output, (
        ('pwd', read(output / 'root.img', '/bin/echo')),
        ('do', b'#!/bin/shell\necho script-source\n'),
    ))
    with boot(disk, output, 'location', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 37a', 181)
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        for count, (cwd, operand, expected, result) in enumerate((
            ('/bin', './pwd', '/bin/pwd', b'/data/home/Administrator'),
            ('/data/etc', './pwd data-program', '/data/etc/pwd', b'data-program'),
            ('/', '/bin/pwd', '/bin/pwd', b'/data/home/Administrator'),
            ('/bin', '../data/etc/do', '/data/etc/do', b'script-source'),
        ), 1):
            marker = f'm37-location-{count}'
            command(guest, f'cd {cwd} && runas --forget && '
                    f'runas Administrator {operand} > ~/{marker}')
            guest.wait('init: trusted runas prompt ready', count=count)
            time.sleep(.25)
            capture = guest.capture(marker, display=1)
            prompt_text(capture, f'Authorize {owner} to run {expected} as Administrator?', 135)
            command(guest, password)
            wait_file(guest, disk, output, f'/home/{owner}/{marker}', result)
    print(f'{accel}: verified distinct absolute prompt locations and launch results for ./pwd '
          'from /bin and /data/etc, absolute /bin/pwd, and a relative script source')


def delegated_editor(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    path = '/data/etc/m37-corrected-editor'
    document = b'M37a delegated protected edit'

    def editor_active(image):
        origin = active_origin(image, BAR)
        return origin is not None and pixel(image, origin[0] + 1, origin[1] + 25) == bytes.fromhex('161d28')

    with boot(disk, output, 'editor', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'runas Administrator /bin/editor && write ~/m37-editor-complete yes')
        guest.wait('init: trusted runas prompt ready')
        command(guest, password)
        screen.see('delegated-editor-active', editor_active)
        time.sleep(.7)
        type_text(guest, document.decode())
        screen.chord('ctrl', 's')
        time.sleep(.3)
        command(guest, path)
        snapshot = wait_file(guest, disk, output, '/etc/m37-corrected-editor', document)
        assert b'File not found' in debugfs(snapshot, f'stat {home}/m37-editor-complete')[1]
        screen.chord('alt', 'f4')
        wait_file(guest, disk, output, f'{home}/m37-editor-complete', b'yes')
        command(guest, f'write {path} denied || write ~/m37-editor-denied yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-editor-denied', b'yes')
        assert read(snapshot, '/etc/m37-corrected-editor') == document
    print(f'{accel}: production delegated Editor saved protected bytes and returned after close, '
          'and ordinary overwrite was denied')


def enrollment(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'enrollment', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        for account, boundary in (('m37-cancel-enrollment', 'before admission'),
                                  ('m37-admitted-enrollment', 'after intent commit')):
            home = f'/home/{account}'
            command(guest, f'useradd {account}', 'enrollment37', 'enrollment37')
            guest.wait(f'M37a enrollment paused {boundary}')
            screen.chord('ctrl', 'c')
            guest.wait(f'M37a enrollment canceled {boundary}')
            command(guest, f'write ~/m37-{account} done')
            snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-{account}', b'done')
            assert b'File not found' in debugfs(snapshot, 'stat /state/account-intent')[1]
            assert (account.encode() in read(snapshot, '/state/accounts')) == ('admitted' in account)
            if 'admitted' in account:
                assert b'Type: directory' in debugfs(snapshot, f'stat {home}')[0]
            else:
                assert b'File not found' in debugfs(snapshot, f'stat {home}')[1]
    print(f'{accel}: sender cancellation before admission left no intent or account, '
          'and the previously committed intent provisioned exactly one account')


def missing_policy(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    with boot(disk, output, 'provision-policy', accel) as guest:
        guest.wait('init: Administrator provisioning ready')
        snapshot = data_snapshot(disk, output, 'policy-ready.ext4', guest)
    assert struct.unpack_from('<I', read(snapshot, '/state/accounts'), 40)[0] == 2
    ext4(snapshot, 'rm /state/runas.jsonc')
    install_data(disk, snapshot)
    for attempt in (1, 2, 3):
        with boot(disk, output, f'policy-request-{attempt}', accel) as guest:
            sign_in(guest, owner, password, 1000, 1)
            Desktop(guest).terminal()
            command(guest, 'runas Administrator /bin/write m37-policy-bypass no '
                    f'|| write ~/policy-denied-{attempt} yes')
            snapshot = wait_file(guest, disk, output, f'{home}/policy-denied-{attempt}', b'yes')
            assert struct.unpack_from('<I', read(snapshot, '/state/accounts'), 40)[0] == 2
            assert b'File not found' in debugfs(snapshot, 'stat /home/Administrator/m37-policy-bypass')[1]
            if attempt < 3:
                assert b'File not found' in debugfs(snapshot, 'stat /state/runas.jsonc')[1]
            if attempt == 2:
                policy = '{"version":1,"rules":[]}'
                command(guest, f'write ~/m37-empty-policy {shlex.quote(policy)}')
                wait_file(guest, disk, output, f'{home}/m37-empty-policy', policy.encode())
                command(guest, 'administrator set-policy ~/m37-empty-policy', password)
                wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())
            if attempt == 3:
                assert read(snapshot, '/state/runas.jsonc') == policy.encode()
    print(f'{accel}: owner launches denied on both boots with a missing policy and after explicit empty repair')


def pending_failure(disk, output, accel, indeterminate=False):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    with boot(disk, output, 'pending', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        fault = 'indeterminate-pending' if indeterminate else 'discard-pending'
        error = -117 if indeterminate else -61
        command(guest, f'GULTALL_RUNAS_NATIVE={fault} runas Administrator /bin/write '
                'm37-pending-side-effect no 2>~/m37-pending-error || write ~/m37-pending-failed yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-pending-failed', b'yes')
        denial = read(snapshot, '/log/runas/denials')[CELL:2 * CELL]
        assert denial[:8] == b'PNGRND01' and with_crc(denial[:-4]) == denial
        assert struct.unpack_from('<q', denial, 168) == (error,)
        issued = denial[8:40].hex().encode()
        diagnostic = read(snapshot, f'{home}/m37-pending-error')
        reported = re.findall(rb'runas: request ([0-9a-f]{64})', diagnostic)
        assert reported == [issued], (issued, diagnostic)
        assert f'error {error}'.encode() in diagnostic
        assert b'File not found' in debugfs(snapshot, 'stat /home/Administrator/m37-pending-side-effect')[1]
    print(f'{accel}: a pending client reported the original ID after query returned {error}')


def input_handoff(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    prompt_message = 'init: trusted runas prompt ready'
    tally_message = 'M37a input handoff observed'
    with boot(disk, output, 'input', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'runas Administrator /bin/write m37-auth-input yes')
        guest.wait(prompt_message)
        command(guest, password)
        guest.wait(tally_message)
        wait_file(guest, disk, output, '/home/Administrator/m37-auth-input', b'yes')
        command(guest, 'runas --forget && runas Administrator /bin/write m37-cancel-input no '
                '|| write ~/m37-cancel-input yes')
        guest.wait(prompt_message, count=2)
        guest.key('z', True, display=1)
        guest.tap('esc', display=1)
        guest.wait(tally_message, count=2)
        wait_file(guest, disk, output, f'{home}/m37-cancel-input', b'yes')
        guest.key('z', False, display=1)
        command(guest, 'write ~/m37-input-restored yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-input-restored', b'yes')
        assert b'File not found' in debugfs(snapshot, 'stat /home/Administrator/m37-cancel-input')[1]
        samples = re.findall(r'keys=(\d+) desktop=(\d+) text=(\d+)', guest.text())
        assert len(samples) == 2 and all(int(keys) > 0 and desktop == text == '0'
                                         for keys, desktop, text in samples), samples
    print(f'{accel}: neither ordinary seat queue received key events during password entry or '
          'held-key cancellation, and the same Terminal accepted the first fresh command')


def direct_retirement(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    admin_password = 'm37retire37'
    with boot(disk, output, 'direct-retirement', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'administrator enable-sign-in && write ~/m37-enabled yes',
                password, admin_password, admin_password)
        wait_file(guest, disk, output, f'/home/{owner}/m37-enabled', b'yes')
        screen.logout()
        sign_in(guest, 'Administrator', admin_password, 1, 2)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'sleep 600 &')
        command(guest, 'write ~/m37-direct-running yes')
        wait_file(guest, disk, output, '/home/Administrator/m37-direct-running', b'yes')
        command(guest, 'GULTALL_M37A_RETIRE_DIRECT=1 administrator status')
        guest.wait('M37a active direct Administrator retirement committed')
        guest.wait('init: graphical sign-in ready', count=3)
        wait_screen(guest, 'direct-administrator-retired', lambda image: focus(image, password=False))
        credentials(guest, 'Administrator', admin_password)
        wait_screen(guest, 'direct-administrator-disabled', rejected)
        assert len(re.findall(r'init: manual login admitted account=1(?!\d)', guest.text())) == 1
        Desktop(guest).chord('shift', 'tab')
        guest.repeated('backspace', len('Administrator'), display=1)
        sign_in(guest, owner, password, 1000, 3)
        Desktop(guest).terminal()
        command(guest, 'runas Administrator /bin/write m37-after-direct-retirement yes')
        guest.wait('init: trusted runas prompt ready')
        command(guest, password)
        snapshot = wait_file(guest, disk, output, '/home/Administrator/m37-after-direct-retirement', b'yes')
        record = read(snapshot, '/state/accounts')[48:180]
        assert record[12] == 0 and not any(record[48:112])
    print(f'{accel}: disabled an active direct Administrator through the commit path, '
          'returned to sign-in, denied its old verifier, and preserved approved delegation')


def mixed_identity(disk, output, accel):
    (owner, password), (other, _) = FIXTURE_ACCOUNTS
    home = f'/home/{owner}'
    borrowed = f'/home/{other}'
    shared = '/data/shared/m37-tag-file'
    reader = b'''#!/bin/shell
head -n 1 > ~/m37-first-read-"$1" || exit 1
write ~/m37-reader-started-"$1" yes
sleep 20
head -n 1 2> ~/m37-next-error-"$1" && write ~/m37-next-allowed-"$1" yes
write ~/m37-reader-finished-"$1" yes
'''
    local = f'#!/bin/shell\n/bin/shell /data/etc/m37-tag-reader 0 < {shared}\n'.encode()
    seed_executables(disk, output, (('m37-tag-reader', reader), ('m37-open-tag-file', local),
                                   ('m37-tag-fixture', b'readable\n' * 1024)))
    source_acl = output / 'tag-source.acl'
    source_acl.write_bytes(bytes((1, 0, 0, 0)) + bytes(16) + bytes((15, 9, 0, 0)))
    source_volume = output / 'enrolled.img'
    ext4(source_volume, f'ea_set -f {source_acl} /etc/m37-tag-fixture trusted.gultall.acl')
    install_data(disk, source_volume)
    with boot(disk, output, 'mixed', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'write ~/m37-mixed-ready yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-mixed-ready', b'yes')
        ids = account_ids(snapshot)
        rules = [{'identity': str(ids[left]), 'target': str(ids[right]), 'action': '/bin/shell',
                  'authentication': 'never'}
                 for left, right in ((owner, other), (other, owner))]
        policy = json.dumps({'version': 1, 'rules': rules}, separators=(',', ':'))
        command(guest, f'write ~/m37-mixed-policy {shlex.quote(policy)}')
        wait_file(guest, disk, output, f'{home}/m37-mixed-policy', policy.encode())
        command(guest, 'administrator set-policy ~/m37-mixed-policy', password)
        wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())
        command(guest, f'tag add m37-lived && cp /data/etc/m37-tag-fixture {shared}'
                f' && acl set {shared} --owner rwm --world none --tag $(tag show m37-lived) r:none'
                ' && write ~/m37-tag-ready yes')
        wait_file(guest, disk, output, f'{home}/m37-tag-ready', b'yes', timeout=60)
        screen.terminal(welcome=False)
        time.sleep(.8)
        task_click(screen, 0)
        command(guest, f'runas {other} /bin/shell')
        wait_launches(guest, disk, output, 1)
        command(guest, 'write ~/m37-other-home yes && tag add m37-denied '
                '|| write ~/m37-other-denied yes')
        snapshot = wait_file(guest, disk, output, f'{borrowed}/m37-other-denied', b'yes')
        acl = output / 'effective-owner.acl'
        _, diagnostic = debugfs(snapshot, f'ea_get -f {acl} {borrowed}/m37-other-home trusted.gultall.acl')
        assert len(diagnostic.splitlines()) == 1 and acl.read_bytes()[4:20] == ids[other].bytes
        command(guest, f'runas {owner} /bin/shell')
        wait_launches(guest, disk, output, 2)
        command(guest, 'tag add m37-denied || write ~/m37-roundtrip-denied yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-roundtrip-denied', b'yes')
        assert b'm37-denied' not in read(snapshot, '/state/tags')
        command(guest, 'exit')
        time.sleep(1)
        command(guest, 'exit')
        time.sleep(1)
        command(guest, 'tag add m37-denied && write ~/m37-direct-allowed yes')
        wait_file(guest, disk, output, f'{home}/m37-direct-allowed', b'yes')

        for index, path in enumerate((
            '/data/etc/m37-open-tag-file', f'/data/etc/m37-tag-reader 1 < {shared}',
        )):
            command(guest, f'tag assign m37-lived {other} && write ~/m37-assigned-{index} yes')
            wait_file(guest, disk, output, f'{home}/m37-assigned-{index}', b'yes')
            command(guest, f'runas {other} /bin/shell {path} && write ~/m37-read-ended-{index} yes')
            wait_file(guest, disk, output, f'{borrowed}/m37-reader-started-{index}', b'yes')
            snapshot = wait_file(guest, disk, output, f'{borrowed}/m37-first-read-{index}', b'readable')
            assert b'File not found' in debugfs(snapshot, f'stat {borrowed}/m37-reader-finished-{index}')[1]
            task_click(screen, 1)
            command(guest, f'userdel {other} 2>~/m37-retire-busy-{index}')
            command(guest, f'tag unassign m37-lived {other} && write ~/m37-revoked-{index} yes')
            snapshot = wait_file(guest, disk, output, f'{home}/m37-revoked-{index}', b'yes')
            assert b'error -16' in read(snapshot, f'{home}/m37-retire-busy-{index}')
            snapshot = wait_file(guest, disk, output, f'{home}/m37-read-ended-{index}', b'yes', timeout=30)
            assert b'error -13' in read(snapshot, f'{borrowed}/m37-next-error-{index}')
            assert b'File not found' in debugfs(snapshot, f'stat {borrowed}/m37-next-allowed-{index}')[1]
            task_click(screen, 0)
        command(guest, f'head -n 1 {shared} > ~/m37-owner-still-reads')
        wait_file(guest, disk, output, f'{home}/m37-owner-still-reads', b'readable')
        command(guest, f'userdel {other} && write ~/m37-retired yes')
        wait_file(guest, disk, output, f'{home}/m37-retired', b'yes')
    print(f'{accel}: round-trip delegation did not confer direct owner authority. '
          'Live tag revocation blocked retained and transferred reads, and retirement waited for descendants.')


def job_lifetime(disk, output, accel):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    inner = b'''#!/bin/shell
write ~/m37-job-started-"$1" yes
sleep 20
write ~/m37-job-survived-"$1" no
'''
    outer = b'#!/bin/shell\n/bin/shell /data/etc/m37-job-inner "$1"\n'
    seed_executables(disk, output, (('m37-job-outer', outer), ('m37-job-inner', inner)))
    with boot(disk, output, 'job', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'runas Administrator /data/etc/m37-job-outer interrupt')
        guest.wait('init: trusted runas prompt ready')
        command(guest, password)
        wait_file(guest, disk, output, '/home/Administrator/m37-job-started-interrupt', b'yes')
        screen.chord('ctrl', 'z')
        time.sleep(.7)
        command(guest, 'jobs')
        guest.capture('delegated-descendant-stopped', display=1)
        command(guest, 'bg')
        command(guest, 'fg')
        time.sleep(.6)
        screen.chord('ctrl', 'c')
        time.sleep(.6)
        command(guest, 'echo $? > ~/m37-interrupted')
        wait_file(guest, disk, output, f'{home}/m37-interrupted', b'130')
        command(guest, 'runas Administrator /data/etc/m37-job-outer logout')
        wait_file(guest, disk, output, '/home/Administrator/m37-job-started-logout', b'yes')
        screen.logout()
        sign_in(guest, owner, password, 1000, 2)
        Desktop(guest).terminal()
        # Wait out the descendant's full sleep before inspecting its effects.
        command(guest, 'sleep 20 && write ~/m37-after-job-logout yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-after-job-logout', b'yes', timeout=40)
        for case in ('interrupt', 'logout'):
            assert b'File not found' in debugfs(
                snapshot, f'stat /home/Administrator/m37-job-survived-{case}')[1]
    print(f'{accel}: interrupted a resumed delegated job with a live descendant and '
          'logged out a separate delegated family before either descendant could write')


def held_comparison(disk, output, accel, case):
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    executable = 'm37-held-comparison'
    helper = b'#!/bin/shell\nsleep 12\nrunas --forget && write ~/m37-forgot-held yes\n'
    write = read(output / 'root.img', '/bin/write')
    seed_executables(disk, output, ((executable, write), ('m37-fresh-comparison', write),
                                   ('m37-forget-helper', helper)))
    policy = '/state/runas.jsonc'
    prompt_message = 'init: trusted runas prompt ready'
    release = 'GULTALL_RUNAS_NATIVE=release-comparison runas --forget'
    invocation = f'runas Administrator /data/etc/{executable} m37-held-proof'
    with boot(disk, output, 'held', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'write ~/m37-held-ready yes')
        snapshot = wait_file(guest, disk, output, f'{home}/m37-held-ready', b'yes')
        if case == 'delegated-password':
            caller, caller_password = FIXTURE_ACCOUNTS[1]
            ids = account_ids(snapshot)
            rules = [{'identity': str(ids[owner]), 'target': str(ids[caller]),
                      'action': '/bin/shell', 'authentication': 'never'},
                     {'identity': str(ids[caller]), 'target': str(ids['Administrator']),
                      'action': '*', 'authentication': 'timeout', 'timeout_seconds': 300}]
            updated = json.dumps({'version': 1, 'rules': rules}, separators=(',', ':'))
            command(guest, f'write ~/m37-caller-policy {shlex.quote(updated)}')
            wait_file(guest, disk, output, f'{home}/m37-caller-policy', updated.encode())
            command(guest, 'administrator set-policy ~/m37-caller-policy', password)
            wait_file(guest, disk, output, policy, updated.encode())
            home, password = f'/home/{caller}', caller_password
            screen.terminal(welcome=False)
            command(guest, f'runas {caller} /bin/shell')
            wait_launches(guest, disk, output, 1)
            command(guest, 'write ~/m37-second-caller yes')
            wait_file(guest, disk, output, f'{home}/m37-second-caller', b'yes')
            task_click(screen, 0)
            command(guest, f'runas {caller} /bin/shell')
            wait_launches(guest, disk, output, 2)
            command(guest, 'write ~/m37-first-caller yes')
            wait_file(guest, disk, output, f'{home}/m37-first-caller', b'yes')
        if case == 'forget':
            command(guest, '/data/etc/m37-forget-helper &')
        if case == 'policy':
            updated = json.loads(read(snapshot, policy))
            updated['rules'][0]['timeout_seconds'] += 1
            updated = json.dumps(updated, separators=(',', ':'))
            command(guest, f'write ~/m37-still-permits {shlex.quote(updated)}')
            wait_file(guest, disk, output, f'{home}/m37-still-permits', updated.encode())
        command(guest, invocation + ' stale || write ~/m37-held-refused yes')
        guest.wait(prompt_message)
        command(guest, password)
        guest.wait('M37a sent successful comparison')
        screen = Desktop(guest)
        if case == 'logout':
            screen.see('original-terminal-restored', lambda image: pixel(image, 120, 260) == bytes(3))
            time.sleep(.6)
            screen.chord('ctrl', 'alt', 'esc')
            sign_in(guest, owner, password, 1000, 2)
            Desktop(guest).terminal()
        elif case == 'lock':
            open_actions(screen)
            click_action(screen, 0)
            guest.wait(LOCKED)
            screen.see('lock-screen', lock_visible)
            command(guest, password)
            guest.wait(UNLOCKED)
        elif case == 'terminal':
            screen.see('original-terminal-restored', lambda image: pixel(image, 120, 260) == bytes(3))
            time.sleep(.6)
            screen.chord('alt', 'f4')
            screen.see('original-terminal-closed', lambda image: pixel(image, 120, 260) != bytes(3))
            screen.terminal(welcome=False)
        elif case == 'forget':
            wait_file(guest, disk, output, f'{home}/m37-forgot-held', b'yes')
        elif case == 'deadline':
            # Let the real 120-second request deadline expire without repeatedly
            # pausing the guest to inspect its data volume.
            time.sleep(120)
        elif case in ('policy', 'password', 'delegated-password'):
            if case == 'delegated-password':
                time.sleep(.6)
                screen.chord('alt', 'tab')
                time.sleep(.6)
            else:
                screen.terminal(welcome=False)
            if case == 'policy':
                command(guest, 'administrator set-policy ~/m37-still-permits', password)
                wait_file(guest, disk, output, policy, updated.encode())
            else:
                command(guest, 'passwd && write ~/m37-password-changed yes',
                        password, 'corrected37', 'corrected37')
                wait_file(guest, disk, output, f'{home}/m37-password-changed', b'yes')
                password = 'corrected37'
            if case == 'delegated-password':
                screen.chord('alt', 'tab')
                time.sleep(.6)
            else:
                task_click(screen, 0)
        if case not in ('terminal', 'logout'):
            wait_file(guest, disk, output, f'{home}/m37-held-refused', b'yes')
        if case == 'logout':
            command(guest, release + ' 2> ~/m37-held-release-error')
            snapshot = wait_file(guest, disk, output, f'{home}/m37-held-release-error',
                                 b'runas: release held comparison: error -2')
        else:
            command(guest, release + ' && write ~/m37-held-released yes')
            snapshot = wait_file(guest, disk, output, f'{home}/m37-held-released', b'yes')
        assert b'File not found' in debugfs(snapshot, 'stat /home/Administrator/m37-held-proof')[1]
        fresh = invocation.replace(executable, 'm37-fresh-comparison') if case == 'logout' else invocation
        command(guest, fresh + ' fresh')
        guest.wait(prompt_message, count=2)
        command(guest, password)
        snapshot = wait_file(guest, disk, output, '/home/Administrator/m37-held-proof', b'fresh')
        journal = read_funded_launches(snapshot)
        prior_delegations = 2 if case == 'delegated-password' else 0
        assert struct.unpack_from('<QQ', journal, 8) == (0, 3 * (prior_delegations + 1))
        assert struct.unpack_from('<Q', journal, (3 * prior_delegations + 1) * CELL + 120)[0] == 2
    print(f'{accel}: held a successful comparison across {case}, observed zero stale launches, '
          'and required a fresh comparison for the sole durable launch')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    checks = {'owner-audit': owner_audit, 'prompt': prompt, 'enrollment': enrollment,
              'prompt-location': prompt_location,
              'editor': delegated_editor,
              'missing-policy': missing_policy, 'pending-unavailable': pending_failure,
              'pending-indeterminate': lambda *args: pending_failure(*args, indeterminate=True),
              'direct-retirement': direct_retirement, 'mixed-identity': mixed_identity,
              'input-handoff': input_handoff, 'job-lifetime': job_lifetime}
    held_cases = ('lock', 'logout', 'terminal', 'forget', 'deadline', 'policy', 'password',
                  'delegated-password')
    parser.add_argument('mode', choices=(*checks, *(f'held-{case}' for case in held_cases)))
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system.resolve(), args.enrolled.resolve(), output, installed_mode=True)
    if args.mode.startswith('held-'):
        held_comparison(disk, output, args.accel, args.mode[5:])
    else:
        checks[args.mode](disk, output, args.accel)
