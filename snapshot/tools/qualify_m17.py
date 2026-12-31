#!/usr/bin/env python3
"""Drive the actual M17 desktop and verify guest scanout, isolation and recovery."""
import argparse
import hashlib
import json
import os
import shutil
import time

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m15d import PAINT, restored_pixels
from qualify_m15e import authority_evidence
from qualify_m16 import button, capture_when, mouse, pixel, rel

ROOT = gultall.BUILD / 'm17'
PROMPT = 'gultall:/ $ '
TEAL = {bytes.fromhex('32b1a5'), bytes.fromhex('2872a7')}
AMBER = {bytes.fromhex('edab40'), bytes.fromhex('a84b22')}
TIP = bytes.fromhex('0c1520')
CASES = ['normal', 'text', 'authority', 'connect', 'late', 'admission',
         'pre-spawn', 'supervisor', 'child', 'early-exit', 'unresponsive',
         'transactions', 'patch', 'pin', 'budget', 'budget-concurrent', 'refresh', 'timeout',
         'input-virtio', 'input-ps2']


def positions(image):
    colors = [pixel(image, 30, 30), pixel(image, 210, 30)]
    if colors[0] in TEAL and colors[1] in AMBER:
        return ((30, 30), (210, 30))
    if colors[1] in TEAL and colors[0] in AMBER:
        return ((210, 30), (30, 30))
    return None


def two_surfaces(guest, name):
    return capture_when(guest, name, positions)


def configure(case):
    fixture_root = ROOT / f'config-{case}'
    fixture_root.mkdir(parents=True, exist_ok=True)
    for file in fixture_root.glob('*.jsonc'):
        file.unlink()
    source = gultall.ROOT / 'config/init'
    detach = case.startswith('input-')
    fixtures = gultall.ROOT / 'config/qualification/m17'
    files = {'desktop': json.loads((source / 'desktop.jsonc').read_text())}
    files['desktop'].update(wait='respawn', restart_delay_ms=100, restart_limit=1)
    files.update({file.stem: json.loads(file.read_text()) for file in fixtures.glob('*.jsonc')})
    cases = {
        'connect': 'pause-connect', 'admission': 'admit-fail', 'child': 'pre-publish',
        'early-exit': 'publish-exit', 'unresponsive': 'unresponsive',
        'transactions': 'image-fail', 'pin': 'pinned-image', 'refresh': 'refresh', 'timeout': 'timeout',
        'authority': 'inherited-lease',
    }
    if case in cases:
        files['desktop']['args'].append(cases[case])
    if case in {'refresh', 'timeout'}:
        files['desktop']['args'].append(str(0x1800))  # QEMU run-graphics PCI map
    modifiers = {'authority': 'authority', 'late': 'late', 'transactions': 'transaction',
                 'budget': 'budget', 'pin': 'pin', 'patch': 'patch'}
    if case in modifiers:
        files['surface-a']['args'].append(modifiers[case])
    if case in {'budget', 'budget-concurrent'}:
        files['desktop']['args'].append('budget')
        files['surface-b']['args'].append('budget-anchor')
        if case == 'budget-concurrent':
            files['surface-a']['args'].append('budget')
            files['surface-c'] = files['surface-a']
    if detach:
        files = {'input-authority': dict(version=1, path='/tests/input_authority_probe',
                                        args=['input_authority_probe', 'create'], wait='once',
                                        startup='completed', grants=[dict(name='default-seat', operations=['consume', 'output'])],
                                        input_authority=25)}
    for file in source.glob('*.jsonc'):
        if file.stem != 'desktop' and (
                not detach or file.stem == 'shell'):
            shutil.copyfile(file, fixture_root / file.name)
    targets = fixture_root / 'targets'
    targets.mkdir(exist_ok=True)
    for file in targets.glob('*.jsonc'):
        file.unlink()
    for file in (source / 'targets').glob('*.jsonc'):
        if not detach or file.stem == 'text-console':
            shutil.copyfile(file, targets / file.name)
    for name, service in files.items():
        (fixture_root / (name+'.jsonc')).write_text(json.dumps(service))
    return fixture_root


def build(case):
    options = {}
    if case != 'text':
        options = dict(GULTALL_INIT_CONFIG=str(configure(case)),
                       GULTALL_LEGACY_DESKTOP_PROBES='1')
        if case.startswith('input-'):
            options.update(GULTALL_M15E_TESTS='1', GULTALL_LED_TESTS='1')
        else:
            options.update(GULTALL_M17_TESTS='1')
        if case in {'pre-spawn', 'supervisor'}:
            options['GULTALL_M17_INIT_FAULT'] = '1' if case == 'pre-spawn' else '2'
    original = {key: os.environ.get(key) for key in options}
    os.environ.update(options)
    try:
        gultall.build()
    finally:
        for key, value in original.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value


def text_works(g):
    count = g.text().count(PROMPT)
    if not count:
        g.wait(PROMPT, timeout=60)
        count = 1
    type_text(g, 'echo m17 text restored\n')
    g.wait('m17 text restored\n', count=2)
    g.wait(PROMPT, count=count+1)


def stable_text(g, seconds=0.1):
    time.sleep(seconds)
    assert 'init: desktop ready' not in g.text()
    assert 'surfacedemo: connected' not in g.text()


def run(cpus, case, image=None, ram=128):
    ps2 = case == 'input-ps2'
    graphics = case not in {'text', 'input-virtio', 'input-ps2'}
    g = Guest(cpus, f'{case}-cpu{cpus}', root=ROOT, graphics=graphics,
              text_profile=case == 'text', keyboards=0 if ps2 else 2,
              ps2=ps2, hpet=not ps2, image=image, debug_exit=False, ram=ram)
    result = g.directory / 'result.json'
    result.unlink(missing_ok=True)
    try:
        g.wait('BOOT 1: kernel entry', timeout=60)
        label = gultall.version_label((gultall.BUILD / 'version.jsonc').read_bytes())
        label_pixels(g.capture('version', display=0), label, 181)
        if case == 'authority':
            g.wait('M17 init acquired version-2 graphics lease')
            g.wait('M17 child PRESENT before ACQUIRE result ')
            assert 'M17 child PRESENT before ACQUIRE result 0\n' in g.text(), g.text()[-2000:]
        if case == 'text':
            text_works(g)
            type_text(g, 'man man\n')
            g.wait(PAINT)
            g.tap('q')
            g.wait(PROMPT, count=3)
            restored_pixels(g.capture('pager-recovered', display=0))
            type_text(g, 'man --plain surfacedemo\n')
            g.wait('Animate an interactive desktop demo window')
            g.wait(PROMPT, count=4)
            stable_text(g)
        elif case.startswith('input-'):
            for n in range(1, 5):
                g.wait('AUTH real key ready', count=n, timeout=60)
                g.tap('a')
            g.wait('INPUT authority PASS')
            authority_evidence(g.text(), ps2, create=True)
            text_works(g)
        elif case in {'pre-spawn', 'supervisor', 'child', 'unresponsive'}:
            marker = {
                'pre-spawn': 'desktop launch failed errno=-12',
                'supervisor': 'desktop start handshake failed errno=-12',
                'child': 'compositor: service failed -12',
                'unresponsive': 'desktop readiness timeout errno=-110',
            }[case]
            g.wait(marker)
            if case == 'unresponsive':
                assert 'M17 diagnostic child before readiness' in g.text()
                assert PROMPT not in g.text() and 'init: desktop ready' not in g.text()
            g.wait('init: desktop text routing restored')
            text_works(g)
            stable_text(g)
        elif case == 'early-exit':
            g.wait('M17 diagnostic exit after publication')
            g.wait('init service=desktop file=/etc/init/services/desktop.jsonc: exited')
            deadline = time.monotonic() + 20
            while ('init: desktop text routing restored' not in g.text()
                   and 'surfacedemo: connected' not in g.text()):
                assert time.monotonic() < deadline, g.text()[-3000:]
                time.sleep(.01)
            if 'init: desktop text routing restored' in g.text():
                text_works(g)
            else:
                two_surfaces(g, 'publication-retired')
        else:
            g.wait('init: desktop ready', timeout=60)
            if case == 'connect':
                g.wait('M17 diagnostic CONNECT accepted before reply')
                g.tap('esc', display=1)
                g.wait('surfacedemo: reply deadline expired')
                g.wait('M17 client left reply wait within deadline tolerance')
                g.wait('init: desktop ready', count=2)
                two_surfaces(g, 'reconnected-after-abandoned-connect')
            elif case == 'late':
                g.wait('M17 client late attachment retired')
                g.wait('surfacedemo: reply deadline expired')
                g.wait('M17 client left reply wait within deadline tolerance')
                two_surfaces(g, 'reconnected-after-late-reply')
            elif case == 'admission':
                g.wait('M17 diagnostic admission failed before reply')
                g.wait('surfacedemo: reply deadline expired')
                g.wait('M17 client left reply wait within deadline tolerance')
                two_surfaces(g, 'reconnected-after-funding-failure')
            elif case == 'transactions':
                g.wait('M17 partial image staged')
                first = two_surfaces(g, 'partial-upload')
                at, other = positions(first)
                old = pixel(first, *at)
                previous = pixel(first, *other)
                mouse(g, rel('x', 41), rel('y', -32))
                g.wait('compositor: pointer input')
                x, y = first[0]//2+41, first[1]//2-32
                capture_when(g, 'redraw-during-upload', lambda im:
                             pixel(im, *at)==old and pixel(im, *other)!=previous and pixel(im, x, y)==TIP)
                for marker in ['short commit rejected', 'bad offset rejected', 'failed allocation preserved image']:
                    g.wait('M17 '+marker)
                    retained = capture_when(g, marker.replace(' ', '-'), lambda im: pixel(im, *at)==old)
                    assert pixel(retained, *at) == old
                g.wait('M17 valid replacement committed')
                capture_when(g, 'valid-retry', lambda im: pixel(im, *at) in TEAL-{old})
            elif case == 'patch':
                g.wait('M19d test base committed')
                initial = two_surfaces(g, 'patch-base')
                (x, y), _ = positions(initial)
                # Legacy fixture placement is fixed at x=24 or x=204.
                origin = x - 6
                old = pixel(initial, origin + 7, y + 4)
                g.wait('M19d test invalid and short damage rejected')
                capture_when(g, 'malformed-patch-preserved-image', lambda im:
                             pixel(im, origin + 7, y + 4) == old)
                g.wait('M19d test valid damage committed')
                changed = bytes.fromhex('ef4581')
                final = capture_when(g, 'valid-patch', lambda im:
                                     pixel(im, origin + 7, y + 4) == changed)
                for row in range(96):
                    for col in range(128):
                        expected = changed if 7 <= col < 26 and 10 <= row < 21 else pixel(
                            initial, origin + col, y - 6 + row)
                        assert pixel(final, origin + col, y - 6 + row) == expected
            elif case == 'pin':
                g.wait('M17 renderer holds original image')
                g.wait('M17 client replaced and disconnected')
                g.wait('M17 renderer pin survived replacement and disconnect')
                g.wait('M17 retired render pin reclaimed')
            elif case in {'budget', 'budget-concurrent'}:
                g.wait('M17 connection overhead exhausted')
                first = capture_when(g, 'active-at-limit', lambda im: any(
                    pixel(im, 30+i*180, 30) in AMBER for i in range(3)))
                x = next(30+i*180 for i in range(3) if pixel(first, 30+i*180, 30) in AMBER)
                previous = pixel(first, x, 30)
                capture_when(g, 'active-update-at-limit', lambda im: pixel(im, x, 30) in AMBER-{previous})
                g.wait('M17 exact connection recovery PASS')
                g.wait('M17 connection admitted after cleanup', count=2 if case == 'budget-concurrent' else 1)
            elif case == 'refresh':
                g.wait('M17 diagnostic configure invalidate')
                g.wait('compositor: display refreshed')
                first = two_surfaces(g, 'refreshed-surfaces')
                assert pixel(first, first[0]//2, first[1]//2) == TIP
                capture_when(g, 'same-connection-update', lambda im: positions(im) and
                             pixel(im, 30, 30) != pixel(first, 30, 30))
                assert g.text().count('surfacedemo: connected') == 2
            elif case == 'timeout':
                g.wait('M17 diagnostic configure transport timeout')
                g.wait('quiesced=false DMA-retained-bytes=')
                g.wait('compositor: service failed -110')
                g.wait('init: desktop text routing restored', timeout=30)
                text_works(g)
            else:
                if case == 'authority':
                    g.wait('M17 ordinary input and graphics denial, discovery and filesystem PASS')
                    g.wait('M17 graphics metadata v1/v2 stat and ENOTTY PASS')
                    g.wait('M17 compositor cannot redelegate seat or graphics PASS')
                    g.wait('M17 DMA in-flight PCI=')
                first = two_surfaces(g, 'first-surfaces')
                capture_when(g, 'changing-surfaces', lambda im: positions(im) and
                             pixel(im, 30, 30) != pixel(first, 30, 30))
                x, y = first[0]//2, first[1]//2
                mouse(g, rel('x', 41), rel('y', -32))
                g.wait('compositor: pointer input')
                capture_when(g, 'pointer-motion', lambda im: pixel(im, x+41, y-32)==TIP)
                mouse(g, button(True))
                capture_when(g, 'pointer-click', lambda im:
                             pixel(im, x+43, y-22)==bytes.fromhex('f0a241'))
                mouse(g, button(False))
                assert PROMPT not in g.text()
                g.tap('esc', display=1)
                g.wait('init: desktop ready', count=2)
                if case == 'authority':
                    g.wait('M17 retired compositor endpoint denied old SEND PASS')
                    g.wait('M17 previous compositor domain revoked')
                g.wait('surfacedemo: connected', count=4)
                two_surfaces(g, 'replacement-surfaces')
                mouse(g, rel('x', 41), rel('y', -32))
                g.wait('compositor: pointer input', count=2)
                g.tap('esc', display=1)
                g.wait('init: desktop text routing restored')
                text_works(g)
        result.write_text(json.dumps(dict(
            passed=True, case=case, cpus=cpus, qemu=g.command,
            sha256=hashlib.sha256((image or gultall.BUILD/'gultall-fixture.img').read_bytes()).hexdigest(),
        ), indent=2)+'\n')
        print(f'M17 {case} {cpus} CPU PASS', flush=True)
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--case', choices=CASES, action='append')
    parser.add_argument('--cpus', choices=(1, 4), type=int, action='append')
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--ram', type=int, default=128)
    args = parser.parse_args()
    for case in args.case or CASES:
        if not args.no_build:
            build(case)
        for cpus in args.cpus or [1, 4]:
            run(cpus, case, ram=args.ram)
