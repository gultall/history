#!/usr/bin/env python3
"""Exercise fixed native ELF publication through the installed Rust runasd."""

import argparse
import json
from pathlib import Path
import shlex
import shutil
import struct
import time
from uuid import UUID

from qualify_m24_replay import free_blocks
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_login import boot_image
from qualify_m32a_retained import ext4, with_crc
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import LOCKED, UNLOCKED, boot, click_action, data_snapshot, lock_visible, open_actions
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_executable import seed_executables
from qualify_m37a_provision import install_data, set_private_file
from qualify_m37a_runasd import LAUNCH_BYTES, read_funded_launches

PROOF = '/home/Administrator/m37-runasd-proof'
LAUNCH = 'GULTALL_RUNAS_NATIVE=1 runas --forget'
AUDIT = '/log/runas/launches'
CELL = 512


def audit_records(journal, expected_path=b'/bin/write'):
    admission = journal[CELL:2 * CELL]
    outcome = journal[2 * CELL:3 * CELL]
    path = journal[3 * CELL:4 * CELL]
    assert admission[:8] == b'PNGRNA01' and with_crc(admission[:-4]) == admission
    assert any(admission[8:24])
    broker, sequence = struct.unpack_from('<2Q', admission, 24)
    assert broker and sequence == 1 and admission[40:72] == bytes(32)
    session, terminal, client, event, _, policy, verification = struct.unpack_from(
        '<4Qq2Q', admission, 72)
    assert session and terminal and client and event and policy and verification == 1
    count, checksum = struct.unpack_from('<QI', admission, 176)
    assert path[:count] == expected_path and not any(path[count:])
    assert with_crc(path[:count])[-4:] == struct.pack('<I', checksum)
    if not any(outcome):
        return admission, 0, 0
    assert outcome[:8] == b'PNGRNO01' and with_crc(outcome[:-4]) == outcome
    assert outcome[8:40] == admission[8:40] and outcome[40:44] == admission[-4:]
    kind, value, finished = struct.unpack_from('<IqQ', outcome, 44)
    assert finished >= event
    return admission, kind, value


def allow_native_launch(guest, disk, output, owner, password, snapshot, path='/bin/write'):
    policy = json.loads(read(snapshot, '/state/runas.jsonc'))
    rule, = policy['rules']
    assert rule['authentication'] == 'timeout'
    rule['authentication'] = 'never'
    rule['action'] = path
    del rule['timeout_seconds']
    policy = json.dumps(policy, separators=(',', ':'))
    command(guest, f'write ~/runasd-never {shlex.quote(policy)}')
    wait_file(guest, disk, output, f'/home/{owner}/runasd-never', policy.encode())
    command(guest, 'administrator set-policy ~/runasd-never', password)
    snapshot = wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())
    return rule, snapshot


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'runasd-native', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()

        def invoke(command_line, marker, operator='&&', *, timeout=20):
            path = f'/home/{owner}/{marker}'
            command(guest, f'{command_line} {operator} write {path} yes')
            return wait_file(guest, disk, output, path, b'yes', timeout=timeout)

        snapshot = invoke(f'write {PROOF} denied', 'runasd-owner-denied', '||')
        assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
        snapshot = invoke(LAUNCH, 'runasd-timeout-denied', '||')
        assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
        assert b'File not found' in debugfs(snapshot, f'stat {AUDIT}')[1]

        rule, _ = allow_native_launch(guest, disk, output, owner, password, snapshot)

        snapshot = invoke(LAUNCH, 'runasd-native-completion', timeout=90)
        assert read(snapshot, PROOF) in (b'brokered', b'brokered\n')
        accounts = read(snapshot, '/state/accounts')
        assert not accounts[60], 'Administrator direct sign-in must be disabled'
        acl = output / 'proof.acl'
        _, diagnostic = debugfs(snapshot, f'ea_get -f {acl} {PROOF} trusted.gultall.acl')
        assert len(diagnostic.splitlines()) == 1, diagnostic
        assert acl.read_bytes()[4:20] == accounts[160:176] == UUID(rule['target']).bytes
        journal = read_funded_launches(snapshot)
        assert journal[:CELL] == bytes(CELL) and not any(journal[4 * CELL:])
        record, outcome, process = audit_records(journal)
        assert record[128:144] == record[144:160] == UUID(rule['identity']).bytes
        assert record[160:176] == UUID(rule['target']).bytes
        assert outcome == 1 and process > 0

        snapshot = invoke(LAUNCH, 'runasd-native-replay-denied', '||')
        assert read(snapshot, AUDIT) == journal
        assert read(snapshot, PROOF) in (b'brokered', b'brokered\n')
    assert guest.proc.returncode == -9
    with boot(disk, output, 'runasd-native-reboot', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        marker = f'/home/{owner}/runasd-native-reboot-denied'
        command(guest, f'{LAUNCH} || write {marker} yes')
        snapshot = wait_file(guest, disk, output, marker, b'yes')
        assert read(snapshot, AUDIT) == journal
        assert read(snapshot, PROOF) in (b'brokered', b'brokered\n')
    print(f'Installed {accel} runasd enforced live policy, published the Administrator ELF, '
          'committed its child ID to audit, returned the matching completion, '
          'and preserved the fixture outcome across abrupt restart')


def qualify_pressure(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    armed = f'/home/{owner}/m37-funding-armed'
    failed = f'/home/{owner}/m37-funding-failed'
    with boot(disk, output, 'funding-setup', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, f'write {armed} yes')
        snapshot = wait_file(guest, disk, output, armed, b'yes')
        _, snapshot = allow_native_launch(guest, disk, output, owner, password, snapshot)

    padded = output / 'funding-padded.ext4'
    shutil.copyfile(snapshot, padded)
    # Prior records in sparse, nonadjacent blocks exercise repeated updates
    # to the same external extent node within one reservation transaction.
    retained = bytearray(11 * 4096 + 512)
    for block in range(1, 12, 2):
        retained[block * 4096] = block
    ext4(padded, f'write /dev/null {AUDIT}')
    set_private_file(padded, output / 'retained-launches', AUDIT, retained)
    metadata, _ = debugfs(padded, f'stat {AUDIT}')
    assert b'ETB0' in metadata
    padding = '/m37-funding-pressure'
    ext4(padded, f'write /dev/null {padding}')
    # Leave 4 MiB for boot and the interrupted prefix, less than the required 8 MiB.
    ext4(padded, f'fallocate {padding} 0 {free_blocks(padded) - 1024 - 1}')
    assert 0 < free_blocks(padded) <= 1024
    install_data(disk, padded)
    with boot(disk, output, 'funding-pressure', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, f'{LAUNCH} || mv {armed} {failed}')
        snapshot = wait_file(guest, disk, output, failed, b'yes', timeout=90)
        assert free_blocks(snapshot) < 8
        partial = read(snapshot, AUDIT)
        assert len(retained) < len(partial) < LAUNCH_BYTES
        assert partial[:len(retained)] == retained and not any(partial[len(retained):])
        assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
    assert guest.proc.returncode == -9

    recovered = output / 'funding-recovered.ext4'
    shutil.copyfile(snapshot, recovered)
    ext4(recovered, f'rm {padding}')
    install_data(disk, recovered)
    with boot(disk, output, 'funding-retry', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        repaired = f'/home/{owner}/m37-funding-repaired'
        command(guest, f'administrator recover-audit && write {repaired} yes', password)
        snapshot = wait_file(guest, disk, output, repaired, b'yes', timeout=90)
        assert read_funded_launches(snapshot)[:len(retained)] == retained
        assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
        marker = f'/home/{owner}/m37-funding-retried'
        command(guest, f'{LAUNCH} && write {marker} yes')
        snapshot = wait_file(guest, disk, output, marker, b'yes', timeout=90)
        journal = read_funded_launches(snapshot)
        assert journal[4 * CELL:len(retained)] == retained[4 * CELL:]
        assert read(snapshot, PROOF) in (b'brokered', b'brokered\n')
    print(f'Installed {accel} audit reservation exhausted native ext4 space before publication, '
          'then resumed the partial reservation and launched after space was restored')


def wait_journal_cut(guest, disk, output, case, diagnostics):
    deadline = time.monotonic() + 90
    expected_kind = {'admission': 0, 'publication': 0, 'outcome': 1, 'expired': 2}[case]
    while time.monotonic() < deadline:
        snapshot = data_snapshot(disk, output, 'journal-cut.ext4', guest)
        error, _ = debugfs(snapshot, f'cat {diagnostics}')
        if case != 'expired' and error:
            raise AssertionError(error)
        journal, _ = debugfs(snapshot, f'cat {AUDIT}')
        if len(journal) == LAUNCH_BYTES and journal[CELL:CELL + 8] == b'PNGRNA01':
            outcome = journal[2 * CELL:3 * CELL]
            if (not any(outcome)) == (expected_kind == 0):
                _, kind, value = audit_records(journal)
                assert kind == expected_kind
                if kind == 2:
                    assert value == -110
                proof, missing = debugfs(snapshot, f'cat {PROOF}')
                if case in ('publication', 'outcome'):
                    if proof in (b'brokered', b'brokered\n'):
                        return journal
                else:
                    assert b'File not found' in missing
                    return journal
        time.sleep(.5)
    raise AssertionError(f'timed out waiting for durable {case} cut, diagnostic {error!r}')


def qualify_journal_cut(system, enrolled, output, accel, case):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'before-cut', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-cut-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-cut-ready', b'yes')
        allow_native_launch(guest, disk, output, owner, password, snapshot)
        diagnostics = f'/home/{owner}/m37-cut-diagnostic'
        command(guest, f'GULTALL_RUNAS_NATIVE={case} runas --forget 2>{diagnostics}')
        journal = wait_journal_cut(guest, disk, output, case, diagnostics)
    assert guest.proc.returncode == -9

    result = {'admission': b'indeterminate', 'publication': b'indeterminate',
              'outcome': b'launched', 'expired': b'not launched'}[case]
    for boot_count in (1, 2):
        with boot(disk, output, f'recovered-{boot_count}', accel) as guest:
            sign_in(guest, owner, password, 1000, 1)
            Desktop(guest).terminal()
            report = f'/home/{owner}/m37-recovered-{boot_count}'
            denied = report + '-replay'
            command(guest, f'GULTALL_RUNAS_NATIVE=query runas --forget >{report}')
            wait_file(guest, disk, output, report, result)
            command(guest, f'{LAUNCH} || write {denied} yes')
            snapshot = wait_file(guest, disk, output, denied, b'yes')
            assert read(snapshot, AUDIT) == journal
            if case in ('admission', 'expired'):
                assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
            else:
                assert read(snapshot, PROOF) in (b'brokered', b'brokered\n')
    print(f'Installed {accel} recovered {case} as {result.decode()} across two boots')


def qualify_corruption(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'before-corruption', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-corrupt-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-corrupt-ready', b'yes')
        allow_native_launch(guest, disk, output, owner, password, snapshot)
        marker = f'/home/{owner}/m37-corrupt-started'
        command(guest, f'{LAUNCH} && write {marker} yes')
        snapshot = wait_file(guest, disk, output, marker, b'yes', timeout=90)
        journal = read_funded_launches(snapshot)
        assert audit_records(journal)[1] == 1

    corrupt = output / 'corrupt-path.ext4'
    shutil.copyfile(snapshot, corrupt)
    mapping, diagnostic = debugfs(corrupt, f'bmap {AUDIT} 0')
    assert diagnostic.count(b'\n') == 1
    block = int(mapping)
    assert block > 0
    with corrupt.open('r+b') as stream:
        stream.seek(block * 4096 + 3 * CELL)
        assert stream.read(1) == b'/'
        stream.seek(-1, 1)
        stream.write(b'*')
    ext4(corrupt, f'rm {PROOF}')
    install_data(disk, corrupt)

    with boot(disk, output, 'corrupted-path', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        report = f'/home/{owner}/m37-corrupt-result'
        command(guest, f'GULTALL_RUNAS_NATIVE=query runas --forget 2>{report}')
        snapshot = wait_file(guest, disk, output, report,
                             b'runas: qualification launch: error -74')
        damaged = read(snapshot, AUDIT)
        assert damaged == journal[:3 * CELL] + b'*' + journal[3 * CELL + 1:]
        denied = report + '-replay'
        command(guest, f'{LAUNCH} || write {denied} yes')
        snapshot = wait_file(guest, disk, output, denied, b'yes')
        assert read(snapshot, AUDIT) == damaged
        assert b'File not found' in debugfs(snapshot, f'stat {PROOF}')[1]
    print(f'Installed {accel} broker rejected corrupted journal path bytes and blocked reuse')


def qualify_script(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    name = 'm37-runasd-script'
    path = '/data/etc/' + name
    source = (f'#!/bin/shell\nwrite {path} replaced\n'.encode()
              + (b'#' + bytes(b'x' * 100) + b'\n') * 48
              + b'cat\ncat /dev/fd/runas-script || write m37-script-private yes\n'
              + b'write m37-script-proof immutable\n')
    seed_executables(disk, output, ((name, source),))
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'immutable-script', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        marker = f'/home/{owner}/m37-script-ready'
        command(guest, f'cat /dev/fd/runas-script || write {marker} yes')
        snapshot = wait_file(guest, disk, output, marker, b'yes')
        allow_native_launch(guest, disk, output, owner, password, snapshot, path)
        command(guest, "echo inherited | GULTALL_RUNAS_NATIVE=script runas --forget "
                ">~/m37-script-stdout 2>~/m37-script-stderr && write ~/m37-script-done yes")
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-script-done', b'yes',
                             timeout=90)
        assert read(snapshot, f'/etc/{name}').rstrip(b'\n') == b'replaced'
        assert read(snapshot, '/home/Administrator/m37-script-proof').rstrip(b'\n') == b'immutable'
        assert read(snapshot, '/home/Administrator/m37-script-private').rstrip(b'\n') == b'yes'
        assert read(snapshot, f'/home/{owner}/m37-script-stdout').rstrip(b'\n') == b'inherited'
        assert audit_records(read_funded_launches(snapshot), path.encode())[1] == 1
    print(f'Installed {accel} brokered interpreter read immutable source and inherited stdin/stdout')


def cursor(head, used):
    return with_crc(struct.pack('<8s2Q', b'PNGRNR01', head, used).ljust(CELL - 4, b'\0'))


def qualify_command(system, enrolled, output, accel, rotate=False):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'runasd-command', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-command-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-command-ready', b'yes')
        allow_native_launch(guest, disk, output, owner, password, snapshot)
        command(guest, "runas Administrator /bin/write m37-command-value '--opaque argument' "
                '&& write ~/m37-command-done yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-command-done', b'yes',
                             timeout=90)
        assert read(snapshot, '/home/Administrator/m37-command-value').rstrip(b'\n') == b'--opaque argument'
        journal = read_funded_launches(snapshot)
        assert journal[:CELL] == cursor(0, 3)
        assert audit_records(journal)[1] == 1
    if rotate:
        capacity = LAUNCH_BYTES // CELL - 1
        full = bytearray(journal)
        full[:CELL] = cursor(2, capacity)
        template_admit, template_outcome, source = (
            journal[i * CELL:(i + 1) * CELL] for i in (1, 2, 3))
        for offset in range(0, capacity, 3):
            admission, outcome = bytearray(template_admit), bytearray(template_outcome)
            struct.pack_into('<Q', admission, 32, offset // 3 + 1)
            admission = with_crc(admission[:-4])
            outcome[8:40], outcome[40:44] = admission[8:40], admission[-4:]
            outcome = with_crc(outcome[:-4])
            for index, cell in enumerate((admission, outcome, source)):
                slot = 1 + (2 + offset + index) % capacity
                full[slot * CELL:(slot + 1) * CELL] = cell
        rotated = output / 'rotate-seeded.ext4'
        shutil.copyfile(snapshot, rotated)
        ext4(rotated, f'rm {AUDIT}')
        ext4(rotated, f'write /dev/null {AUDIT}')
        set_private_file(rotated, output / 'rotate-seeded-records', AUDIT, full)
        install_data(disk, rotated)
        with boot(disk, output, 'runasd-rotation', accel) as guest:
            sign_in(guest, owner, password, 1000, 1)
            Desktop(guest).terminal()
            command(guest, 'runas Administrator /bin/write m37-rotated successful '
                    '&& write ~/m37-rotation-done yes')
            snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-rotation-done',
                                 b'yes', timeout=120)
            actual = read_funded_launches(snapshot)
            assert actual[:CELL] == cursor(5, capacity)
            assert actual[CELL:3 * CELL] == full[CELL:3 * CELL]
            assert actual[6 * CELL:] == full[6 * CELL:]
            assert actual[3 * CELL + 8:3 * CELL + 24] != template_admit[8:24]
            assert actual[4 * CELL:4 * CELL + 8] == b'PNGRNO01'
            assert read(snapshot, '/home/Administrator/m37-rotated').rstrip(b'\n') == b'successful'
        print(f'Installed {accel} launch journal reclaimed the oldest extent in a full wrapped ring')
    print(f'Installed {accel} runas transported the account, executable and exact operands')


def qualify_verification(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    label = b'init: trusted runas prompt ready'
    with boot(disk, output, 'runasd-verification', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        serial = output / 'runasd-verification' / 'serial.log'

        def prompt(count):
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline:
                if serial.read_bytes().count(label) == count:
                    guest.capture(f'runas-prompt-{count}', display=1)
                    return
                time.sleep(.1)
            raise AssertionError(serial.read_bytes()[-6500:])

        command(guest, 'runas Administrator /bin/write m37-fresh yes && write ~/m37-fresh yes')
        prompt(1)
        command(guest, password)
        wait_file(guest, disk, output, f'/home/{owner}/m37-fresh', b'yes', timeout=90)
        command(guest, 'runas Administrator /bin/cat m37-fresh && write ~/m37-cached yes')
        wait_file(guest, disk, output, f'/home/{owner}/m37-cached', b'yes')
        assert serial.read_bytes().count(label) == 1

        command(guest, 'runas --forget && runas Administrator /bin/write m37-forgot yes '
                '&& write ~/m37-forgot yes')
        prompt(2)
        command(guest, 'invalidpassword')
        time.sleep(.8)
        command(guest, password)
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-forgot', b'yes')
        audit = read_funded_launches(snapshot)
        assert audit[:CELL] == cursor(0, 9)
        assert [struct.unpack_from('<Q', audit, slot * CELL + 120)[0] for slot in (1, 4, 7)] == [2, 3, 2]

        open_actions(screen)
        click_action(screen, 0)
        guest.wait(LOCKED)
        screen.see('lock-screen', lock_visible)
        command(guest, password)
        guest.wait(UNLOCKED)
        command(guest, 'runas Administrator /bin/write m37-after-lock yes '
                '&& write ~/m37-after-lock yes')
        prompt(3)
        command(guest, password)
        wait_file(guest, disk, output, f'/home/{owner}/m37-after-lock', b'yes')

        command(guest, 'runas --forget && runas Administrator /bin/write m37-cancelled bad '
                '|| write ~/m37-cancelled yes')
        prompt(4)
        screen.key('esc')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-cancelled', b'yes')
        assert b'File not found' in debugfs(snapshot, 'stat /home/Administrator/m37-cancelled')[1]
    print(f'Installed {accel} verified on the trusted desktop, reused the terminal cache, '
          'and required a fresh comparison after forget and desktop lock')


def qualify_reply(system, enrolled, output, accel, restart=False, concurrent=False):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    script = '/data/etc/m37-reply-loss'
    delay = b'5' if concurrent else b'1'
    seed_executables(disk, output, (('m37-reply-loss',
        b'#!/bin/shell\ncat /home/Administrator/once 2>> /home/Administrator/m37-reply-count\n'
        b'sleep ' + delay + b'\nexit 37\n'),))
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'runasd-reply', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-reply-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-reply-ready', b'yes')
        allow_native_launch(guest, disk, output, owner, password, snapshot, script)
        fault = 'concurrent' if concurrent else 'restart' if restart else 'drop-reply'
        command(guest, f'GULTALL_RUNAS_NATIVE={fault} runas Administrator ' + script
                + ' || echo $? > ~/m37-reply-status')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-reply-status', b'37',
                             timeout=90)
        assert read(snapshot, '/home/Administrator/m37-reply-count').count(b'/once') == 1
        journal = read_funded_launches(snapshot)
        assert journal[:CELL] == cursor(0, 3)
        assert audit_records(journal, script.encode())[1] == 1
        if restart:
            guest.wait('init: restarted runasd')
    print(f'Installed {accel} recovered {fault} with exit 37 and one execution')


def qualify_retention(system, enrolled, output, accel):
    """Use the opt-in 12-cell ring so real launch traffic can reach expiry."""
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    with boot(disk, output, 'runasd-retention', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-retention-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-retention-ready', b'yes')
        allow_native_launch(guest, disk, output, owner, password, snapshot)
        for index in range(5):
            command(guest, f'runas Administrator /bin/write m37-retention-{index} live')
            snapshot = wait_file(guest, disk, output, f'/home/Administrator/m37-retention-{index}', b'live')
            journal = read_funded_launches(snapshot)
            if index == 0:
                assert journal[:CELL] == cursor(0, 3)
                old = journal[CELL + 8:CELL + 40]
        assert journal[:CELL] == cursor(3, 12)
        assert journal[CELL + 8:CELL + 24] == old[:16]
        assert journal[CELL + 8:CELL + 40] != old
        command(guest, f'GULTALL_RUNAS_EXPIRED_ID={old.hex()} runas Administrator /bin/write '
                'm37-retention-0 live && write ~/m37-retention-refused yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-retention-refused', b'yes')
        assert read_funded_launches(snapshot) == journal
    print(f'Installed {accel} aged a real ID out of the ring in its original boot, '
          'then refused both recovery and duplicate submission')


def denial_cursor(head, used, discarded=0, stamp=bytes(24)):
    body = struct.pack('<8s3Q', b'PNGRNF01', head, used, discarded)
    if discarded:
        body += stamp * 2
    return with_crc(body.ljust(CELL - 4, b'\0'))


def qualify_denial_rotation(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    protected = '/data/etc/m37-denied'
    path = '/log/runas/denials'
    with boot(disk, output, 'denial-initial', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-denial-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-denial-ready', b'yes')
        policy = '{"version":1,"rules":[]}'
        command(guest, f'write ~/m37-empty-policy {shlex.quote(policy)}')
        wait_file(guest, disk, output, f'/home/{owner}/m37-empty-policy', policy.encode())
        command(guest, 'administrator set-policy ~/m37-empty-policy', password)
        wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())
        command(guest, f'runas Administrator /bin/write {protected} no || write ~/m37-denial yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-denial', b'yes', timeout=90)
        denial = read(snapshot, path)
        assert denial[:CELL] == denial_cursor(0, 2)
        assert denial[CELL:CELL + 8] == b'PNGRND01'
        assert b'File not found' in debugfs(snapshot, 'stat /etc/m37-denied')[1]
    capacity = 4 * 1024 * 1024 // CELL - 1
    used = capacity - 1
    template, payload = denial[CELL:2 * CELL], denial[2 * CELL:3 * CELL]
    full = bytearray((capacity + 1) * CELL)
    full[:CELL] = denial_cursor(0, used)
    for offset in range(0, used, 2):
        header = bytearray(template[:-4])
        struct.pack_into('<Q', header, 32, offset // 2 + 1)
        full[(1 + offset) * CELL:(2 + offset) * CELL] = with_crc(header)
        full[(2 + offset) * CELL:(3 + offset) * CELL] = payload
    rotated = output / 'denial-seeded.ext4'
    shutil.copyfile(snapshot, rotated)
    ext4(rotated, f'rm {path}')
    ext4(rotated, f'write /dev/null {path}')
    set_private_file(rotated, output / 'denial-seeded-records', path, full)
    install_data(disk, rotated)
    with boot(disk, output, 'denial-rotate', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, f'runas Administrator /bin/write {protected} no || write ~/m37-denial-rotation yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-denial-rotation', b'yes')
        logged = read(snapshot, path)
        stamp = template[8:24] + template[128:136]
        assert len(logged) == len(full)
        assert logged[:CELL] == denial_cursor(2, used, 1, stamp)
        assert logged[2 * CELL:capacity * CELL] == full[2 * CELL:capacity * CELL]
        assert logged[capacity * CELL:capacity * CELL + 8] == b'PNGRND01'
        command(guest, 'administrator audit denials 0 > ~/m37-audit-slot')
        wait_file(guest, disk, output, f'/home/{owner}/m37-audit-slot', logged[:CELL])
        initial = '{"version":1,"rules":[{"identity":"' + str(UUID(bytes=template[88:104])) + \
                  '","target":"' + str(UUID(bytes=read(snapshot, '/state/accounts')[160:176])) + \
                  '","authentication":"never","require_direct_login":true,"action":"/bin/write"}]}'
        command(guest, f'write ~/m37-allow-policy {shlex.quote(initial)}')
        wait_file(guest, disk, output, f'/home/{owner}/m37-allow-policy', initial.encode())
        command(guest, 'administrator set-policy ~/m37-allow-policy', password)
        wait_file(guest, disk, output, '/state/runas.jsonc', initial.encode())
        command(guest, f'runas Administrator /bin/write {protected} yes && write ~/m37-denial-allows yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-denial-allows', b'yes')
        assert read(snapshot, '/etc/m37-denied').rstrip(b'\n') == b'yes'
        assert read_funded_launches(snapshot)[:CELL] == cursor(0, 3)
    print(f'Installed {accel} rotated denial records, coalesced overflow, and retained launch funding')


def qualify_chained(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), (other, other_password) = FIXTURE_ACCOUNTS
    prompt = 'init: trusted runas prompt ready'
    with boot(disk, output, 'runasd-chained', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        Desktop(guest).terminal()
        command(guest, 'write ~/m37-chain-ready yes')
        snapshot = wait_file(guest, disk, output, f'/home/{owner}/m37-chain-ready', b'yes')
        accounts = read(snapshot, '/state/accounts')
        identity = {}
        for offset in range(48, len(accounts), 132):
            record = accounts[offset:offset + 132]
            identity[record[16:48].rstrip(b'\0').decode()] = str(UUID(bytes=record[112:128]))
        policy = json.dumps({'version': 1, 'rules': [
            {'identity': identity[owner], 'target': identity[other], 'action': '/bin/shell',
             'authentication': 'never', 'require_direct_login': True},
            {'identity': identity[other], 'target': identity['Administrator'], 'action': '/bin/write',
             'authentication': 'always'},
        ]}, separators=(',', ':'))
        command(guest, f'write ~/m37-chain-policy {shlex.quote(policy)}')
        wait_file(guest, disk, output, f'/home/{owner}/m37-chain-policy', policy.encode())
        command(guest, 'administrator set-policy ~/m37-chain-policy', password)
        wait_file(guest, disk, output, '/state/runas.jsonc', policy.encode())
        command(guest, f'runas {other} /bin/shell || echo $? > ~/m37-chain-exit')
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            snapshot = data_snapshot(disk, output, 'borrower-published.ext4', guest)
            stored, _ = debugfs(snapshot, f'cat {AUDIT}')
            if stored[2 * CELL:2 * CELL + 8] == b'PNGRNO01':
                assert struct.unpack_from('<I', stored, 2 * CELL + 44)[0] == 1
                break
            time.sleep(.5)
        else:
            raise AssertionError('borrowed shell was not durably launched')
        time.sleep(.8)
        command(guest, 'write m37-nested-home borrower')
        wait_file(guest, disk, output, f'/home/{other}/m37-nested-home', b'borrower', timeout=90)
        command(guest, 'runas Administrator /bin/write /data/etc/m37-nested-launch nested')
        guest.wait(prompt)
        time.sleep(.25)
        guest.capture('effective-caller-authorization', display=1)
        command(guest, password)
        time.sleep(.8)
        command(guest, other_password)
        snapshot = wait_file(guest, disk, output, '/etc/m37-nested-launch', b'nested')
        journal = read_funded_launches(snapshot)
        outer = journal[CELL:2 * CELL]
        inner = journal[4 * CELL:5 * CELL]
        assert journal[:CELL] == cursor(0, 6)
        assert inner[40:72] == outer[8:40]
        assert inner[128:144] == UUID(identity[owner]).bytes
        assert inner[144:160] == UUID(identity[other]).bytes
        assert inner[160:176] == UUID(identity['Administrator']).bytes
        command(guest, 'exit 37')
        wait_file(guest, disk, output, f'/home/{owner}/m37-chain-exit', b'37')
    print(f'Installed {accel} chained an interactive borrower shell with the effective caller password')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='image built with GULTALL_M37A_RUNAS_NATIVE_TESTS=1')
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--funding-pressure', action='store_true')
    mode.add_argument('--journal-cut', choices=('admission', 'publication', 'outcome', 'expired'))
    mode.add_argument('--journal-corruption', action='store_true')
    mode.add_argument('--script', action='store_true')
    mode.add_argument('--command', action='store_true')
    mode.add_argument('--rotation', action='store_true')
    mode.add_argument('--verification', action='store_true')
    mode.add_argument('--reply-loss', action='store_true')
    mode.add_argument('--concurrent-duplicates', action='store_true')
    mode.add_argument('--retention-expiry', action='store_true')
    mode.add_argument('--reply-restart', action='store_true')
    mode.add_argument('--denial-rotation', action='store_true')
    mode.add_argument('--chained', action='store_true')
    args = parser.parse_args()
    inputs = (args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
    if args.journal_cut:
        qualify_journal_cut(*inputs, args.journal_cut)
    elif args.funding_pressure:
        qualify_pressure(*inputs)
    elif args.journal_corruption:
        qualify_corruption(*inputs)
    elif args.script:
        qualify_script(*inputs)
    elif args.command or args.rotation:
        qualify_command(*inputs, rotate=args.rotation)
    elif args.verification:
        qualify_verification(*inputs)
    elif args.reply_loss or args.reply_restart or args.concurrent_duplicates:
        qualify_reply(*inputs, restart=args.reply_restart, concurrent=args.concurrent_duplicates)
    elif args.retention_expiry:
        qualify_retention(*inputs)
    elif args.denial_rotation:
        qualify_denial_rotation(*inputs)
    elif args.chained:
        qualify_chained(*inputs)
    else:
        qualify(*inputs)
