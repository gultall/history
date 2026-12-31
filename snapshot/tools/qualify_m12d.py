#!/usr/bin/env python3
"""Guest seat contracts and real init/two-keyboard console integration."""
import argparse
import json
import os
import shutil
import subprocess
import time
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m12c import label_pixels


def native(cpus, recovery=False, ram=None, lock_routing=False):
    gultall.build(qualification=True, seat_only=True)
    root = gultall.BUILD / 'm12d'
    root.mkdir(exist_ok=True)
    mode = 'lock-routing' if lock_routing else 'recovery' if recovery else 'native'
    run = f'{mode}-{cpus}'
    log = root / f'{run}.log'
    command = gultall.command(cpus, ram if ram is not None else (512 if recovery else 128),
                            f'file:{log}', keyboard=True)
    command += ['-device', 'virtio-keyboard-pci']
    with (root / f'{run}.stderr').open('wb') as stderr:
        result = subprocess.run(command, cwd=gultall.ROOT, stdout=stderr, stderr=stderr,
                                timeout=150, env={**os.environ, 'TMPDIR': str(gultall.BUILD)})
    assert result.returncode == 33, (result.returncode, log.read_text()[-2500:])
    text = log.read_text()
    if lock_routing:
        assert 'M34d seat suspension, exclusive publication and fresh resume PASS' in text
        print(f'M34d native lock routing cpu={cpus}: PASS', flush=True)
        return
    if recovery:
        assert 'M20 pointer loss, raw and seat sync, and allocation-denied unregister PASS' in text
        assert 'M20 input recovery exact reclamation PASS' in text
        print(f'M20 input recovery cpu={cpus}: PASS', flush=True)
        return
    for token in ['native binding/state/attribution/independent/direct', 'whole-report/loss/SYNC suffix/race',
                  'startup rights/shared identity/lifetime/disappearance', 'construction allocation rollback',
                  'read invalidation/prefix/SYNC output fault', 'multipage inventory/partial funding rollback',
                  'generation exhaustion', 'Rust seat ABI',
                  'malformed seat descriptors/ranges/ioctls',
                  'deterministic wait report/release/terminal/cancellation',
                  'deterministic read cancellation commit',
                  'deterministic competing binding',
                  'deterministic report binding boundary',
                  'deterministic report unbind boundary',
                  'deterministic SYNC membership/terminal commit',
                  'shared READ SYNC reservation release',
                  'allocation-disabled read/unbind/final-retirement',
                  'deterministic final retirement/reassignment/report',
                  'deterministic removal SYNC commit',
                  'whole-report independent loss/exact-fit/prefix',
                  'deterministic SYNC cancellation commit',
                  'manager/control reduced startup grants',
                  'delayed child UNSYNCHRONIZED/OVERFLOWED grant',
                  'seat grant spawn allocation rollback',
                  'removal before binding capture']:
        assert f'M12D {token} PASS' in text
    assert 'M14 LED source/partial/disconnect/terminal/reclamation PASS' in text
    assert 'M14 LED rights/grants/invalid masks PASS' in text
    assert 'M12D_TEST complete PASS exact-reclamation=1' in text
    for readers in [1, 16, 64]:
        assert f'M12D cancellation PASS readers={readers} exact=1 allocation-disabled=1' in text
    print(f'native cpu={cpus}: PASS', flush=True)


def build_echo_fixture():
    """Select the retained echo app after M13a changed the normal service to shell."""
    config=gultall.BUILD/'m12d'/'echo-config'
    config.mkdir(parents=True,exist_ok=True)
    for stale in config.glob("*.jsonc"):stale.unlink()
    for path in (gultall.ROOT/'config/init').iterdir():
        if path.is_file():shutil.copyfile(path,config/path.name)
    seat=json.loads((config/'shell.jsonc').read_text())
    (config/'shell.jsonc').unlink()
    seat.update(path='/bin/keyboard',args=['keyboard'],wait='fatal',input_authority=0,grants=[dict(name='default-seat', operations=['consume'])])
    seat.pop('restart_delay_ms',None)
    seat.pop('start',None)
    (config/'keyboard.jsonc').write_text(json.dumps(seat))
    previous=os.environ.get('GULTALL_INIT_CONFIG')
    try:
        os.environ['GULTALL_INIT_CONFIG']=str(config)
        gultall.build()
    finally:
        if previous is None:os.environ.pop('GULTALL_INIT_CONFIG',None)
        else:os.environ['GULTALL_INIT_CONFIG']=previous


def normal(cpus, keyboards=2):
    build_echo_fixture()
    guest = Guest(cpus, f'normal-{cpus}-{keyboards}', keyboards=keyboards,
                  root=gultall.BUILD / 'm12d', debug_exit=False, ram=512)
    try:
        # The kernel entry stage dwells only for observation; version pixels are
        # rendered from the packaged snapshot, not inferred from serial output.
        for _ in range(3500):
            if 'BOOT 1: kernel entry' in guest.text():
                break
            time.sleep(.01)
        capture = guest.capture('version')
        label_pixels(capture, gultall.version_label((gultall.BUILD/'version.jsonc').read_bytes()), 181)
        assert gultall.BUILD.joinpath('version.jsonc').read_bytes() == gultall.ROOT.joinpath('config/version.jsonc').read_bytes()
        guest.wait('ready (US ASCII')
        guest.wait('SPLASH complete: textual console active')
        assert f'init: default seat keyboards={keyboards}' in guest.text()
        if keyboards:
            guest.key('shift', True, 0)
            guest.key('shift_r', True, 1)
            guest.type('a', 1)
            guest.key('shift', False, 0)
            guest.type('b', 0)
            guest.key('shift_r', False, 1)
            guest.type('c\b', 1)
            # No partial line is echoed before Enter.
            assert '\nAB\n' not in guest.text()
            guest.type('\n', 1)
            guest.wait('\nAB\n')
            guest.type('hello\n', 0)
            guest.wait('\nhello\n')
            time.sleep(.1)
            lines = framebuffer_lines(guest.capture('console'))
            assert 'AB' in lines and 'hello' in lines, lines
        assert 'M9C C filesystem PASS' in guest.text()
        assert 'M9C Rust filesystem PASS' in guest.text()
        assert 'SHARED_SYNC:' in guest.text()
        (guest.directory / 'result.json').write_text(json.dumps(dict(passed=True, cpus=cpus, keyboards=keyboards), indent=2)+'\n')
        print(f'normal cpu={cpus} keyboards={keyboards}: PASS', flush=True)
    finally:
        guest.close()


def respawn(cpus):
    root=gultall.BUILD/'m12d'
    config=root/'respawn-config'
    config.mkdir(parents=True,exist_ok=True)
    (config/'seat.jsonc').write_text(json.dumps(dict(version=1,path='/tests/seat_service',args=['seat_service'],wait='respawn',restart_delay_ms=100,input_authority=0,grants=[dict(name='default-seat', operations=['consume'])])))
    previous={k:os.environ.get(k) for k in ['GULTALL_INIT_CONFIG','GULTALL_SERVICE_TESTS']}
    try:
        os.environ['GULTALL_INIT_CONFIG']=str(config)
        os.environ['GULTALL_SERVICE_TESTS']='1'
        gultall.build()
        guest=Guest(cpus,f'respawn-{cpus}',root=root,debug_exit=False,ram=512)
        try:
            guest.wait('M12D respawn first synchronized')
            guest.key('shift',True,0)
            guest.wait('M12D respawn first partial report left unread')
            guest.wait('M12D respawn replacement synchronized held Shift')
            guest.key('shift',False,0)
            guest.wait('M12D respawn fresh subscription PASS')
            assert guest.text().count(': launched handle=')==2
            guest.capture('replacement')
            print(f'respawn cpu={cpus}: PASS',flush=True)
        finally:
            guest.close()
    finally:
        for key,value in previous.items():
            if value is None:os.environ.pop(key,None)
            else:os.environ[key]=value


def held_before_bind(cpus):
    previous = os.environ.get('GULTALL_INIT_TEST')
    try:
        os.environ['GULTALL_INIT_TEST'] = 'seat_held'
        build_echo_fixture()
        guest = Guest(cpus, f'held-{cpus}', root=gultall.BUILD / 'm12d',
                      debug_exit=False, ram=512)
        try:
            guest.wait('init: held-before-bind qualification gate')
            guest.key('shift', True, 0)
            guest.wait('ready (US ASCII')
            guest.wait('SPLASH complete: textual console active')
            guest.type('a\n', 1)
            guest.wait('\nA\n')
            guest.key('shift', False, 0)
            time.sleep(.1)
            assert 'A' in framebuffer_lines(guest.capture('held-console'))
            print(f'held-before-bind cpu={cpus}: PASS', flush=True)
        finally:
            guest.close()
    finally:
        if previous is None:
            os.environ.pop('GULTALL_INIT_TEST', None)
        else:
            os.environ['GULTALL_INIT_TEST'] = previous


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1, 4], default=4)
    parser.add_argument('--mode', choices=['all', 'native', 'normal', 'empty', 'respawn',
                                         'held', 'recovery', 'lock-routing'], default='all')
    parser.add_argument('--ram', type=int, help='guest RAM in MiB for native seat tests')
    args = parser.parse_args()
    if args.mode in ['all', 'native']:
        native(args.cpus, ram=args.ram)
    if args.mode == 'recovery':
        os.environ['GULTALL_M20_RECOVERY_TEST'] = '1'
        native(args.cpus, recovery=True, ram=args.ram)
    if args.mode == 'lock-routing':
        os.environ['GULTALL_M34D_SEAT_TEST'] = '1'
        native(args.cpus, ram=args.ram, lock_routing=True)
    if args.mode in ['all', 'held']:
        held_before_bind(args.cpus)
    if args.mode in ['all', 'normal']:
        normal(args.cpus)
    if args.mode in ['all', 'respawn']:
        respawn(args.cpus)
    if args.mode in ['all', 'empty']:
        normal(args.cpus, 0)


if __name__ == '__main__':
    main()
