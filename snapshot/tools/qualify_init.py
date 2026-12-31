#!/usr/bin/env python3
"""Build altered service directories and observe the real guest init supervisor."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import gultall
from qualify_m11c import Guest

CASES = ['parse_order', 'once_crash', 'nonzero_zero', 'fatal_zero', 'nonzero_bad',
         'nonzero_crash', 'respawn_zero', 'restart_fatal', 'empty', 'all_invalid',
         'spawn_failure', 'init_exit', 'init_crash', 'missing_directory',
         'disappeared', 'file_allocation', 'job_allocation', 'service_oom',
         'init_oom', 'init_last_thread', 'all_completed', 'respawn_default',
         'respawn_long', 'replacement_failure', 'equal_deadlines',
         'race_before', 'race_after', 'race_construct', 'race_publish', 'retained_grant', 'unreadable', 'unreadable_directory',
         'multiple_deadlines', 'once_oom', 'respawn_oom', 'once_nonzero', 'arguments']


# The guest can be between writes to its serial log when the host reads it.
CHILD_START = re.compile(r'SERVICE_TEST name=child start_ns=(\d+)\n')


def service(name, mode='exit', code=0, policy='once', **extra):
    args = ['service_probe', name, mode]
    if mode == 'exit':
        args.append(str(code))
    result = dict(version=1, path='/tests/service_probe', args=args, wait=policy, grants=[])
    result.update(extra)
    return result


def configurations(case):
    hold = service('hold', 'hold', policy='fatal')
    if case == 'arguments':
        child = service('unicode space', 'arguments')
        child['args'] += ['', 'caf\u00e9', 'line with spaces']
        return {'child': child, 'z_hold': hold}
    if case.startswith('race_'):
        return {'a_fatal': service('fatal', 'gate', policy='fatal'),
                'b_restart': service('restart', policy='respawn', restart_delay_ms=100)}
    if case == 'multiple_deadlines':
        return {'a_fast': service('fast', policy='respawn', restart_delay_ms=100),
                'b_slow': service('slow', policy='respawn', restart_delay_ms=300)}
    if case in {'once_oom', 'once_nonzero'}:
        return {'child': service('child', 'oom' if case == 'once_oom' else 'exit', code=9), 'z_hold': hold}
    if case == 'respawn_oom':
        return {'child': service('child', 'oom', policy='respawn', restart_delay_ms=100)}
    if case == 'equal_deadlines':
        return {'b_restart': service('beta', policy='respawn', restart_delay_ms=100),
                'a_restart': service('alpha', policy='respawn', restart_delay_ms=100)}
    if case == 'retained_grant':
        return {'child': service('child', 'grant_exit', policy='respawn', restart_delay_ms=100,
                                 grants=[dict(name='session', operations=['lookup'])])}
    if case in {'disappeared', 'file_allocation', 'job_allocation', 'unreadable'}:
        child = service('failed', policy='once')
        child['args'] += ['extra'] * 300  # grow argument descriptors after input allocation
        return {'a_failed': child, 'z_hold': hold}
    if case == 'service_oom':
        return {'child': service('child', 'oom', policy='fatal_nonzero')}
    if case == 'all_completed':
        return {'child': service('child')}
    if case == 'replacement_failure':
        return {'child': service('child', 'remove_self', policy='respawn', restart_delay_ms=100)}
    if case in {'respawn_default', 'respawn_long'}:
        child = service('child', policy='respawn')
        if case == 'respawn_long':
            child['restart_delay_ms'] = 1500
        return {'child': child}
    if case == 'parse_order':
        return {'z_hold': hold, 'beta': service('beta'), 'alpha': service('alpha'), 'long_' + 'x'*180: service('long'),
                'bad': '{broken', 'bad_source': service('bad', grants=[dict(name='unknown')]), 'bad_authority': service('bad', grants=[dict(name='system', operations=['consume'])]),
                'bad_delay': service('bad-delay', policy='respawn', restart_delay_ms=99),
                'disabled': dict(version=1, path='/missing/ignored', args=[], wait='ignore', grants=[])}
    if case == 'once_crash':
        return {'child': service('child', 'crash'), 'z_hold': hold}
    if case == 'nonzero_zero':
        return {'child': service('child', policy='fatal_nonzero'), 'z_hold': hold}
    if case == 'fatal_zero':
        return {'child': service('child', policy='fatal')}
    if case == 'nonzero_bad':
        return {'child': service('child', code=9, policy='fatal_nonzero')}
    if case == 'nonzero_crash':
        return {'child': service('child', 'crash', policy='fatal_nonzero')}
    if case == 'respawn_zero':
        return {'child': service('child', policy='respawn', restart_delay_ms=100)}
    if case == 'restart_fatal':
        child = service('fatal', 'delay', policy='fatal_nonzero')
        child['args'] += ['250', '9']
        return {'a_fatal': child, 'b_restart': service('restart', policy='respawn', restart_delay_ms=100)}
    if case == 'all_invalid':
        return {'bad1': '{broken', 'bad2': dict(version=99)}
    if case == 'spawn_failure':
        child = service('missing')
        child['path'] = '/missing/program'
        return {'child': child}
    return {}


def build_case(case):
    saved = {key: os.environ.get(key) for key in ['GULTALL_INIT_CONFIG', 'GULTALL_SERVICE_TESTS', 'GULTALL_INIT_TEST']}
    with tempfile.TemporaryDirectory(dir=gultall.BUILD, prefix='init-config-') as temporary:
        config = Path(temporary)
        for name, content in configurations(case).items():
            (config / f'{name}.jsonc').write_text(content if isinstance(content, str) else json.dumps(content))
        if case == 'parse_order':
            (config / 'ignored.txt').write_text('not json')
        os.environ['GULTALL_INIT_CONFIG'] = str(config)
        os.environ['GULTALL_SERVICE_TESTS'] = '1'
        os.environ['GULTALL_INIT_TEST'] = {'init_exit': 'exit', 'init_crash': 'crash',
                                        'missing_directory': 'missing_directory', 'disappeared': 'disappeared',
                                        'file_allocation': 'file_allocation', 'job_allocation': 'job_allocation',
                                        'init_oom': 'oom', 'init_last_thread': 'last_thread',
                                        **{name: name for name in ['race_before', 'race_after', 'race_construct', 'race_publish', 'equal_deadlines', 'unreadable', 'unreadable_directory']}}.get(case, '')
        try:
            gultall.build()
        finally:
            for key, value in saved.items():
                if value is None:
                    os.environ.pop(key, None)
                else:
                    os.environ[key] = value


def observe_case(case, cpus, root, accel, ram):
    directory = root / f'{case}-cpu{cpus}'
    directory.mkdir(parents=True, exist_ok=True)
    (directory / 'configuration.json').write_text(json.dumps(configurations(case), indent=2) + '\n')
    status = dict(case=case, cpus=cpus, status='failed',
                  commit=subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=gultall.ROOT, text=True).strip(),
                  dirty=bool(subprocess.check_output(['git', 'status', '--porcelain'], cwd=gultall.ROOT, text=True)),
                  image_sha256=hashlib.sha256((gultall.BUILD / 'gultall-fixture.img').read_bytes()).hexdigest())
    guest = Guest(cpus, f'{case}-cpu{cpus}', keyboards=0, root=root, debug_exit=False, accel=accel, ram=ram)
    started = time.monotonic()
    try:
        expected_fatal = case not in {'parse_order', 'once_crash', 'nonzero_zero', 'respawn_zero', 'respawn_default', 'respawn_long', 'disappeared', 'file_allocation', 'equal_deadlines', 'retained_grant', 'unreadable', 'multiple_deadlines', 'once_oom', 'respawn_oom', 'once_nonzero', 'arguments'}
        end = time.monotonic() + 30
        while time.monotonic() < end:
            text = guest.text()
            if expected_fatal and 'INIT_FATAL' in text:
                break
            if not expected_fatal:
                if 'FATAL' in text:
                    raise ValueError('unexpected guest fatal: '+text[-2000:])
                if (case.startswith('respawn_') or case == 'retained_grant') and len(CHILD_START.findall(text)) >= 4:
                    break
                if case == 'multiple_deadlines' and text.count('SERVICE_TEST name=fast') >= 4 and text.count('SERVICE_TEST name=slow') >= 2:
                    break
                if case == 'equal_deadlines' and text.count(': launched ') >= 4:
                    break
                if not case.startswith('respawn_') and case != 'retained_grant' and 'service=child' in text and ': exited kind=' in text:
                    break
                if case in {'parse_order', 'disappeared', 'file_allocation', 'unreadable'} and 'SERVICE_TEST name=hold' in text and 'z_hold.jsonc: launched handle=' in text and (': exited kind=' in text or (case in {'disappeared', 'file_allocation', 'unreadable'} and '; skipped' in text)):
                    break
            time.sleep(.01)
        else:
            raise ValueError('guest observation deadline: ' + guest.text()[-2000:])
        text = guest.text()
        if expected_fatal:
            assert 'INIT_FATAL' in text
            fatal = text.index('init: FATAL') if 'init: FATAL' in text else text.index('INIT_FATAL')
            assert ': launched ' not in text[fatal:]
        else:
            assert 'FATAL' not in text
        running = set()
        for name, record in re.findall(r'init service=(\w+)(.*?)(?=init service=|\Z)', text, re.S):
            if ': launched ' in record:
                assert name not in running, f'overlapping instances: {name}'
                running.add(name)
            if ': exited ' in record:
                assert name in running, f'exit without launch: {name}'
                running.remove(name)
        if case == 'parse_order':
            for name in ['bad', 'bad_authority', 'bad_delay', 'bad_source']:
                assert re.search(f'init service={name} .*: ERROR .*skipped', text)
            records = re.findall(r'init service=(\w+)(.*?)(?=init service=|\Z)', text, re.S)
            launches = [name for name, record in records if ': launched ' in record]
            assert launches == ['alpha', 'beta', 'long_' + 'x'*180, 'z_hold'], launches
            assert 'SERVICE_TEST name=alpha' in text and 'SERVICE_TEST name=beta' in text
        if case in {'once_crash', 'nonzero_crash'}:
            assert 'exited kind=2 status=0' in text
        if case in {'nonzero_bad', 'restart_fatal'}:
            assert 'exited kind=1 status=9' in text
        if case in {'fatal_zero', 'nonzero_zero'}:
            assert 'exited kind=1 status=0' in text
        if case.startswith('respawn_') or case == 'retained_grant':
            samples = list(map(int, CHILD_START.findall(text)))
            delay = {'respawn_zero': 100, 'respawn_default': 1000, 'respawn_long': 1500, 'retained_grant': 100, 'respawn_oom': 100}[case] * 1_000_000
            assert all(b - a >= delay for a, b in zip(samples, samples[1:])), samples
            assert 'no processes remain' not in text
            assert re.search(r'INIT_TEST wait handles=0 park_delta=[1-9]', text), text
            status['restart_start_ns'] = samples
        if case in {'empty', 'all_invalid', 'all_completed'}:
            assert 'no processes remain to monitor' in text
        if case == 'all_invalid':
            assert text.count('; skipped') == 2
        if case == 'spawn_failure':
            assert 'spawn failed errno=-2' in text
        if case in {'disappeared', 'file_allocation', 'unreadable'}:
            assert re.search(r'init service=a_failed .*: ERROR .*skipped', text)
            assert 'SERVICE_TEST name=hold' in text
            if case == 'disappeared':
                assert 'read errno=-2' in text
            elif case == 'unreadable':
                assert 'read errno=-5' in text
            else:
                assert 'INIT_TEST per-file rollback exact mapped-bytes' in text
                assert 'INIT_TEST per-file exact frames/slab rollback PASS' in text
        if case.startswith('race_'):
            assert 'INIT_TEST forced fatal completion' in text
            launches = re.findall(r'init service=b_restart .*: launched ', text)
            assert len(launches) == (1 if case == 'race_before' else 2), launches
            assert 'exited kind=1 status=9' in text
        if case == 'equal_deadlines':
            launches = re.findall(r'init service=(\w+) .*: launched ', text)
            assert launches[:4] == ['a_restart', 'b_restart', 'a_restart', 'b_restart'], launches
        if case == 'retained_grant':
            assert text.count('retained grant validated') >= 4
        if case == 'arguments':
            assert 'SERVICE_TEST JSONC argument reader PASS' in text and 'exited kind=1 status=0' in text
        if case == 'multiple_deadlines':
            for name, minimum in [('fast', 100_000_000), ('slow', 300_000_000)]:
                samples = list(map(int, re.findall(rf'SERVICE_TEST name={name} start_ns=(\d+)', text)))
                assert len(samples) >= 2 and all(b-a >= minimum for a, b in zip(samples, samples[1:])), samples
        if case == 'once_oom' or case == 'respawn_oom':
            assert 'exited kind=3 status=0' in text
        if case == 'once_nonzero':
            assert 'exited kind=1 status=9' in text
        if case == 'unreadable_directory':
            assert 'cannot open /etc/init' in text
        if case == 'job_allocation':
            assert 'job-list allocation' in text and ': launched ' not in text
        if case == 'replacement_failure':
            assert text.count(': launched ') == 1 and 'spawn failed errno=-2' in text
        if case == 'service_oom':
            assert 'exited kind=3 status=0' in text
        if case == 'init_oom':
            assert 'INIT_FATAL kind=3 status=0' in text
        if case == 'init_last_thread':
            assert 'INIT_FATAL kind=1 status=0' in text
        if case == 'init_exit':
            assert 'INIT_FATAL kind=1 status=0' in text
        if case == 'init_crash':
            assert 'INIT_FATAL kind=2 status=0' in text
        if case == 'missing_directory':
            assert 'cannot open /etc/init' in text
        status['framebuffer'] = str(guest.capture('framebuffer'))
        status['status'] = 'passed'
    except (AssertionError, ValueError) as error:
        status['error'] = str(error)
        raise
    finally:
        status['command'] = guest.command
        status['elapsed_seconds'] = time.monotonic() - started
        (directory / 'result.json').write_text(json.dumps(status, indent=2) + '\n')
        guest.close()
    print(json.dumps({key: status[key] for key in ['case', 'cpus', 'status', 'elapsed_seconds']}), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1, 4], action='append')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--ram', type=int, default=512, help='guest memory in MiB')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm12a-init')
    parser.add_argument('--case', choices=CASES + ['all'], nargs='+', default=['all'])
    args = parser.parse_args()
    gultall.BUILD.mkdir(exist_ok=True)
    for case in CASES if 'all' in args.case else args.case:
        build_case(case)
        for cpus in args.cpus or [1]:
            observe_case(case, cpus, args.output.resolve(), args.accel, args.ram)


if __name__ == '__main__':
    main()
