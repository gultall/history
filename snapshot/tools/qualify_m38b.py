#!/usr/bin/env python3
"""Qualify M38b through applications and native files on an installed guest."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import time

import disk_layout
from qualify_m12c import label_pixels
from qualify_m30a import layout
from qualify_m32a_accounts import debugfs, read
from qualify_m32a_login import boot_image
from qualify_m32a_power import FLUSHED, wait_for
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot, data_snapshot
from qualify_m37a_administrator import Desktop, command, wait_file

HISTORY = '/log/crashes.jsonl'
GUEST_HISTORY = '/data' + HISTORY
PROBE = '/tests/m38b_probe'
ADMIN_PASSWORD = 'm38crashhistory88'
SLOT_BYTES = 2048
SLOTS = 64


def wait_json(guest, disk, output, name, path, ready):
    until = time.monotonic() + 30
    actual = None
    while time.monotonic() < until:
        snapshot = data_snapshot(disk, output, name + '.ext4', guest)
        contents, errors = debugfs(snapshot, f'cat {path}')
        if len(errors.splitlines()) == 1 and contents:
            try:
                actual = [json.loads(line) for line in contents.splitlines()]
            except ValueError:
                pass
            else:
                if ready(actual):
                    (output / (name + '.jsonl')).write_bytes(contents)
                    return actual
        time.sleep(.4)
    raise AssertionError((path, actual, errors))


def terminal(guest, account, password, ordinal):
    sign_in(guest, account, password, ordinal, 1)
    screen = Desktop(guest)
    screen.terminal()


def verify_version(guest, disk, output, home, label, release):
    command(guest, 'fetch > ~/m38b-fetch && cat /sys/summary > ~/m38b-summary'
                   ' && write ~/m38b-version-ready yes')
    snapshot = wait_file(guest, disk, output, home + '/m38b-version-ready', b'yes')
    fetch = read(snapshot, home + '/m38b-fetch')
    summary = read(snapshot, home + '/m38b-summary')
    assert label.encode() in fetch and f'Kernel: {release}'.encode() in fetch, fetch
    assert json.loads(summary)['kernel_release'] == release, summary
    (output / 'fetch.txt').write_bytes(fetch)
    (output / 'summary.json').write_bytes(summary)


def verify_record(guest, row, digest, vector):
    assert row['image_path'] == PROBE and row['sha256'] == digest, row
    assert row['vector'] == vector and row['reason'] == 'exception', row
    assert row['version'] == 1 and row['pid'] > 0 and row['tid'] > 0, row
    assert row['monotonic_ns'] > 0 and int(row['instruction'], 16) > 0, row
    # This guest has a validated CMOS source.
    rtc = int(re.search(r'WALL_CLOCK UTC seconds=(\d+)', guest.text())[1])
    assert rtc <= row['utc_seconds'] <= rtc + row['monotonic_ns'] // 1_000_000_000, row


def shutdown(guest, expected_faults):
    try:
        command(guest, 'shutdown')
    except ValueError as error:
        # The guest can power off between QMP Enter press and release.
        if 'VM not running' not in str(error):
            raise
    guest.wait(FLUSHED, expected_fault=expected_faults)
    wait_for(lambda: guest.qmp('query-status')['status'] == 'shutdown'
             and ('SHUTDOWN', 'guest-shutdown') in guest.power_events, 'guest power-off')
    assert guest.text().count('USER_FAULT') == expected_faults


def deliberate_termination(guest, disk, output, home):
    running = home + '/m38b-running'
    command(guest, 'sleep 60 &')
    time.sleep(.4)
    command(guest, 'cat /sys/processes > ~/m38b-running && write ~/m38b-job yes')
    snapshot = wait_file(guest, disk, output, home + '/m38b-job', b'yes')
    process, = [row for row in json.loads(read(snapshot, running))['processes']
                if row['name'] == 'sleep' and row['can_terminate']]
    pid = process['pid']
    command(guest, f'{PROBE} terminate {pid} && write ~/m38b-terminated yes')
    wait_file(guest, disk, output, home + '/m38b-terminated', b'yes')
    command(guest, 'cat /sys/processes > ~/m38b-after && write ~/m38b-after-ready yes')
    snapshot = wait_file(guest, disk, output, home + '/m38b-after-ready', b'yes')
    assert all(row['pid'] != pid for row in json.loads(
        read(snapshot, home + '/m38b-after'))['processes'])


def normal(system, enrolled, output, accel, args):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    (owner, password), _ = FIXTURE_ACCOUNTS
    home = f'/home/{owner}'
    with boot(disk, output, 'fault', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('m38b-version', display=0), args.label, 181)
        guest.wait('init: started crashd', timeout=60)
        terminal(guest, owner, password, 1000)
        verify_version(guest, disk, output, home, args.label, args.release)
        if args.version_only:
            shutdown(guest, 0)
            return

        command(guest, f'{PROBE} denied && /usr/libexec/crashd || write ~/m38b-daemon-denied yes')
        wait_file(guest, disk, output, home + '/m38b-daemon-denied', b'yes')
        command(guest, f'{PROBE} denied && write ~/m38b-call-denied yes')
        wait_file(guest, disk, output, home + '/m38b-call-denied', b'yes')
        command(guest, 'administrator enable-sign-in && write ~/m38b-enabled yes',
                password, ADMIN_PASSWORD, ADMIN_PASSWORD)
        wait_file(guest, disk, output, home + '/m38b-enabled', b'yes')

        digest = hashlib.sha256(read(output / 'root.img', PROBE)).hexdigest()
        command(guest, f'{PROBE} fault || write ~/m38b-survivor yes')
        wait_file(guest, disk, output, home + '/m38b-survivor', b'yes')
        first, = wait_json(guest, disk, output, 'first-record', HISTORY, lambda rows: bool(rows))
        verify_record(guest, first, digest, 6)
        if args.expect_writer_replacement:
            guest.wait('crashd.jsonc: exited kind=1 status=77', timeout=60, expected_fault=True)
            deadline = time.monotonic() + 60
            while guest.text().count('init: started crashd') < 2:
                if time.monotonic() >= deadline:
                    raise TimeoutError('init did not replace the retired crash writer')
                time.sleep(0.05)
        command(guest, f'cat {GUEST_HISTORY} > ~/m38b-hidden || write ~/m38b-read-denied yes')
        wait_file(guest, disk, output, home + '/m38b-read-denied', b'yes')

        command(guest, f'{PROBE} normal || write ~/m38b-ordinary yes')
        wait_file(guest, disk, output, home + '/m38b-ordinary', b'yes')
        deliberate_termination(guest, disk, output, home)
        command(guest, f'{PROBE} page || write ~/m38b-page-returned yes')
        wait_file(guest, disk, output, home + '/m38b-page-returned', b'yes')
        retained = wait_json(guest, disk, output, 'first-boot-records', HISTORY,
                             lambda rows: any(row['vector'] == 14 for row in rows))
        assert len(retained) == 2 and retained[0] == first, retained
        verify_record(guest, retained[1], digest, 14)
        assert retained[1]['boot_id'] == first['boot_id'], retained
        assert retained[1]['monotonic_ns'] >= first['monotonic_ns'], retained
        shutdown(guest, 2)

    with boot(disk, output, 'restart', accel) as guest:
        guest.wait('init: started crashd', timeout=60)
        terminal(guest, 'Administrator', ADMIN_PASSWORD, 1)
        home = '/home/Administrator'
        command(guest, f'cat {GUEST_HISTORY} > ~/m38b-history && write ~/m38b-readback yes')
        snapshot = wait_file(guest, disk, output, home + '/m38b-readback', b'yes')
        actual = read(snapshot, home + '/m38b-history')
        assert [json.loads(line) for line in actual.splitlines()] == retained, actual
        (output / 'after-reboot.jsonl').write_bytes(actual)
        command(guest, f'mv {GUEST_HISTORY} /data/log/m38b-renamed || write ~/m38b-rename-denied yes')
        wait_file(guest, disk, output, home + '/m38b-rename-denied', b'yes')
        command(guest, f'{PROBE} fault || write ~/m38b-reboot-survivor yes')
        wait_file(guest, disk, output, home + '/m38b-reboot-survivor', b'yes')
        final = wait_json(guest, disk, output, 'second-boot-records', HISTORY,
                          lambda rows: len(rows) >= 3)
        assert final[:2] == retained and len(final) == 3, final
        verify_record(guest, final[2], digest, 6)
        assert final[2]['boot_id'] == final[2]['sequence'] != first['boot_id'], final
        command(guest, f'{PROBE} paced && write ~/m38b-paced yes')
        wait_file(guest, disk, output, home + '/m38b-paced', b'yes', timeout=60)
        wrap = wait_json(guest, disk, output, 'wrapped-records', HISTORY,
                         lambda rows: len(rows) == 64 and
                         max(int(row['sequence'], 16) for row in rows) > 64)
        sequences = sorted(int(row['sequence'], 16) for row in wrap)
        assert sequences == list(range(sequences[-1] - 63, sequences[-1] + 1)), sequences
        assert len({(row['boot_id'], row['event_id']) for row in wrap}) == 64
        shutdown(guest, 73)
    return disk


def damaged_history(wrapped_disk, output, accel):
    output.mkdir(parents=True)
    disk = output / 'boot.img'
    subprocess.run(['cp', '--reflink=auto', '--sparse=always', wrapped_disk, disk], check=True)
    partition = layout(disk).parts[-1]
    data = disk_layout.extract_partition(disk, partition, output / 'fixture.ext4')
    healthy = read(data, HISTORY)
    assert len(healthy) == SLOTS * SLOT_BYTES
    stats, errors = debugfs(data, 'stats')
    assert len(errors.splitlines()) == 1, errors
    block_size = int(re.search(rb'Block size:\s+(\d+)', stats)[1])
    block, errors = debugfs(data, f'bmap {HISTORY} 0')
    assert len(errors.splitlines()) == 1 and int(block) > 0, (block, errors)
    key = b'"monotonic_ns"'
    delimiter = healthy[:SLOT_BYTES].index(key) + len(key)
    assert healthy[delimiter:delimiter + 1] == b':'
    with data.open('r+b') as image:
        image.seek(block_size * int(block) + delimiter)
        assert image.read(1) == b':'
        image.seek(-1, 1)
        image.write(b'!')
    before = read(data, HISTORY)
    assert before == healthy[:delimiter] + b'!' + healthy[delimiter + 1:]
    try:
        json.loads(before[:SLOT_BYTES])
    except json.JSONDecodeError as error:
        assert error.pos == delimiter, error
    else:
        raise AssertionError('damaged slot decoded as JSON')
    replace_partition(disk, partition, data)

    with boot(disk, output, 'damaged', accel) as guest:
        guest.wait('init: started crashd', timeout=60)
        terminal(guest, 'Administrator', ADMIN_PASSWORD, 1)
        home = '/home/Administrator'
        command(guest, f'{PROBE} page || write ~/m38b-damaged-return yes')
        wait_file(guest, disk, output, home + '/m38b-damaged-return', b'yes')
        deadline = time.monotonic() + 15
        state = None
        while time.monotonic() < deadline:
            command(guest, 'cat /sys/crashes > ~/m38b-damaged-status')
            time.sleep(.8)
            snapshot = data_snapshot(disk, output, 'damaged-status.ext4', guest)
            report, errors = debugfs(snapshot, f'cat {home}/m38b-damaged-status')
            if len(errors.splitlines()) == 1 and report:
                state = json.loads(report)
                if state['storage_failures'] >= 2:
                    break
        else:
            raise AssertionError(state)
        assert state['queued'] == 1 and state['dropped'] == 0, state
        assert read(snapshot, HISTORY) == before, 'history changed during retries'
        shutdown(guest, 1)

    after = read(data_snapshot(disk, output, 'damaged-after.ext4'), HISTORY)
    assert after == before, 'history changed before shutdown'
    evidence = {
        'damaged_slot': 0,
        'changed_byte_offset': delimiter,
        'bytes': len(before),
        'before_sha256': hashlib.sha256(before).hexdigest(),
        'after_sha256': hashlib.sha256(after).hexdigest(),
        'guest_status': state,
    }
    (output / 'damaged-history.json').write_text(json.dumps(evidence, indent=2) + '\n')


def unavailable(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    partition = layout(disk).parts[-1]
    data = disk_layout.extract_partition(disk, partition, output / 'blocked.ext4')
    # A conflicting directory leaves the real data volume and application
    # I/O available while the daemon must reject the history binding.
    result = subprocess.run(['debugfs', '-w', '-R', f'mkdir {HISTORY}', data],
                            check=True, capture_output=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    replace_partition(disk, partition, data)
    with boot(disk, output, 'blocked', accel) as guest:
        guest.wait('init: started crashd', timeout=60)
        (_, _), (alice, password) = FIXTURE_ACCOUNTS
        terminal(guest, alice, password, 1001)
        home = f'/home/{alice}'
        command(guest, f'{PROBE} burst && write ~/m38b-retired yes')
        wait_file(guest, disk, output, home + '/m38b-retired', b'yes', timeout=60)
        deadline = time.monotonic() + 15
        state = None
        while time.monotonic() < deadline:
            command(guest, 'cat /sys/crashes > ~/m38b-status')
            time.sleep(.8)
            snapshot = data_snapshot(disk, output, 'blocked-status.ext4', guest)
            report, errors = debugfs(snapshot, f'cat {home}/m38b-status')
            if len(errors.splitlines()) == 1 and report:
                state = json.loads(report)
                if state['queued'] == 64 and state['dropped'] >= 8 and state['storage_failures'] > 0:
                    (output / 'blocked-status.json').write_bytes(report)
                    break
        else:
            raise AssertionError(state)
        stat, errors = debugfs(snapshot, f'stat {HISTORY}')
        assert b'Type: directory' in stat and len(errors.splitlines()) == 1, (stat, errors)
        command(guest, 'fetch > ~/m38b-blocked-fetch && write ~/m38b-still-usable yes')
        wait_file(guest, disk, output, home + '/m38b-still-usable', b'yes')
        shutdown(guest, 72)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--version-only', action='store_true')
    parser.add_argument('--expect-writer-replacement', action='store_true')
    parser.add_argument('--label', default='Milestone 38b')
    parser.add_argument('--release', default='0.38.2')
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    wrapped_disk = normal(args.system.resolve(), args.enrolled.resolve(),
                          args.output.resolve() / 'normal', args.accel, args)
    if args.version_only:
        print(f'{args.accel}: installed splash, fetch, and /sys/summary report {args.label} and {args.release}')
        return
    print(f'{args.accel}: fatal exception and page fault persisted; guest readback across reboot, '
          'authority, deliberate termination and bounded retention verified', flush=True)
    if args.expect_writer_replacement:
        print(f'{args.accel}: replacement acknowledged the already durable head once '
              'and wrote the next event', flush=True)
        return
    unavailable(args.system.resolve(), args.enrolled.resolve(), args.output.resolve() / 'unavailable',
                args.accel)
    print(f'{args.accel}: unavailable history filled the queue; reported lost events and '
          'storage failures while all 72 faulted children retired and the desktop kept working',
          flush=True)
    damaged_history(wrapped_disk, args.output.resolve() / 'damaged', args.accel)
    print(f'{args.accel}: damaged full history stayed byte-identical through retries and shutdown; '
          'the faulted application retired and its notification stayed queued')


if __name__ == '__main__':
    main()
