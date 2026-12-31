#!/usr/bin/env python3
"""Run actual guest process API assertions; host only builds and observes QEMU."""
import argparse
import hashlib
import json
import os
import subprocess
import time
import gultall


def main(environment=False):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1, 4], default=4)
    parser.add_argument('--ram', type=int, default=128, help='guest RAM in MiB')
    parser.add_argument('--timeout', type=float, default=300 if environment else 120, help='guest deadline in seconds')
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--ipc', action='store_true', help='isolate IPC, attachment and backing regressions')
    args = parser.parse_args()
    if not args.no_build:
        gultall.build(qualification=True, process_only=not args.ipc, ipc_only=args.ipc)
    directory = gultall.BUILD / ('m13b' if environment else 'm12a')
    directory.mkdir(exist_ok=True)
    stem = ('ipc-' if args.ipc else '') + f'cpu{args.cpus}'
    log = directory / f'{stem}.log'
    command = gultall.command(args.cpus, args.ram, f'file:{log}')
    started = time.monotonic()
    status = dict(command=command, cpus=args.cpus, ram_mib=args.ram, status='failed',
                  commit=subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=gultall.ROOT, text=True).strip(),
                  dirty=bool(subprocess.check_output(['git', 'status', '--porcelain'], cwd=gultall.ROOT, text=True)),
                  sha256={str(p): hashlib.sha256(p.read_bytes()).hexdigest()
                          for p in [gultall.FIRMWARE, gultall.BUILD / 'gultall-fixture.img',
                                    gultall.ROOT / 'target/x86_64-unknown-none/release/gultall']})
    try:
        with (directory / f'{stem}.stderr').open('wb') as stderr:
            proc = subprocess.run(command, cwd=gultall.ROOT, stdout=stderr, stderr=stderr,
                                  timeout=args.timeout, env={**os.environ, 'TMPDIR': str(gultall.BUILD)})
        status['returncode'] = proc.returncode
        if proc.returncode != 33:
            raise ValueError(f'unexpected QEMU exit {proc.returncode}')
        serial = log.read_text(errors='replace')
        markers = ['M12A userspace process/grant/wait/rollback PASS', 'M12A Rust process ABI PASS', 'M12A_TEST process API PASS']
        if not args.ipc:
            markers += ['M31E shebang argv, grant and allocation rollback PASS exact=1',
                        'M31E shell peer and pipeline stream combinations PASS',
                        'M31E script syntax status and diagnostic delivery PASS',
                        'M31D pipe creation allocation rollback PASS exact=1',
                        'M31C job launch allocation rollback and allocation-free wait PASS',
                        'M31C deferred job delivery, inherited membership and closed admission PASS',
                        'M12A partial RECEIVE/multipage grant/startup allocation sweep PASS exact=1',
                        'M12A multipage wait watcher/signal/timer allocation sweep PASS exact=1',
                        'M36I empty timed wait under allocation pressure PASS exact=1',
                        'M12A child terminal and sibling close before spawn return PASS',
                        'M12A receiving program missing/extra/type/overprivileged rejection PASS',
                        'M12A_TEST termination race PASS mode=5 child-entries=1',
                        'M12A_TEST termination race PASS mode=6 child-entries=1',
                        'M12A_TEST termination race PASS mode=7 child-entries=1',
                        'M12A_TEST termination race PASS mode=8 child-entries=0']
            if args.cpus == 4:
                markers += ['M12A controlled registration before/during/after flag load PASS indefinite=1',
                            'M12A controlled simultaneous completions input order PASS']
        if environment:
            markers += ['M13B inherited/replacement/empty snapshots and synchronized isolation PASS',
                        'M46D retired spawn rejected before descriptor body read PASS',
                        'M13B invalid names/duplicates/NUL/overflow/mappings PASS',
                        'M13B spawn allocation sweep exact recovery PASS',
                        'M13B failure under retained reaper pressure PASS',
                        'M13B runtime allocation rollback PASS',
                        'M13B multipage/population and concurrent independent environments PASS',
                        'M13B Rust runtime/import/spawn/rollback PASS',
                        'M13B_MEMORY phase=index-overlap entries=270',
                        'M13B_MEMORY phase=snapshot entries=270',
                        'M13B_MEMORY phase=child-overlap entries=270']
        if args.ipc:
            markers = ['M17 IPC payload PASS', 'M17 handle index PASS', 'M8A_TEST teardown PASS'] + [f'M11B_TEST nested-wait PASS lock={lock} cancel={cancel}' for lock in ['vm', 'graph'] for cancel in [0, 1]]
            gultall.validate_ipc_guest(serial)
            gultall.validate_attachments_guest(serial)
            gultall.validate_ipc_storage_guest(serial)
        for marker in markers:
            if marker not in serial:
                raise ValueError(f'missing guest marker {marker}')
        if 'FATAL' in serial:
            raise ValueError('guest fatal diagnostic')
        status['status'] = 'passed'
    except (ValueError, subprocess.TimeoutExpired) as error:
        status['error'] = str(error)
    status['elapsed_seconds'] = time.monotonic() - started
    (directory / f'{stem}.json').write_text(json.dumps(status, indent=2) + '\n')
    print(json.dumps(status, indent=2))
    if status['status'] != 'passed':
        raise SystemExit(1)


if __name__ == '__main__':
    main()
