#!/usr/bin/env python3
"""M14 real i8042 IRQ -> input -> init seat -> shell, with HPET absent.

Host sends hardware keys and measures time; guest executes every operation.
This is QEMU evidence only. Physical qualification is a separate mandatory gate.
"""
import argparse
import hashlib
import json
import os
import re
import time
from pathlib import Path
import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m13c import CONSOLE_RESTORE


def run(cpus, mixed=False, image=None, early_keys=False, *, system_image=None):
    name = f'{"mixed" if mixed else "ps2"}-{cpus}' + ('-early' if early_keys else '')
    g = Guest(cpus, name, keyboards=1 if mixed else 0,
              root=gultall.BUILD/'m14', debug_exit=False, ps2=True, hpet=False,
              ram=512, keyboard_display_offset=1 if mixed else 0, image=image, system_image=system_image)
    try:
        g.wait('BOOT 1: kernel entry')
        label_pixels(g.capture('version'), gultall.version_label((gultall.ROOT/'config/version.jsonc').read_bytes()), 181)
        assert (gultall.BUILD/'version.jsonc').read_bytes() == (gultall.ROOT/'config/version.jsonc').read_bytes()
        if early_keys:
            g.key('a', True)
            g.key('shift', True)
        g.wait('gultall:/ $ ')
        if early_keys:
            g.key('a', False)
            g.key('shift', False)
            g.tap('esc')
        text = g.text()
        inventories = re.findall(r'^FRAMEBUFFER modes display=(\d+) current=(\d+x\d+x\d+) count=(\d+)$', text, re.M)
        assert inventories, 'missing revision-1 framebuffer mode inventory'
        for display, current, count in inventories:
            modes = re.findall(rf'^FRAMEBUFFER mode display={display} index=(\d+) (\d+x\d+x\d+) pitch=(\d+) model=(\d+) masks=', text, re.M)
            assert int(count) > 0 and [int(m[0]) for m in modes] == list(range(int(count)))
            assert current in [m[1] for m in modes], (current, modes)
        assert text.index('I8042 initialized default-set2 translation-deferred=1') < text.index(
            'INPUT registered /dev/keyboard-i8042')
        assert f'init: default seat keyboards={2 if mixed else 1}\n' in text
        assert 'CLOCK source=ACPI_PM' in text and 'CLOCK source=HPET' not in text
        assert 'WALL_CLOCK UTC seconds=' in text
        assert text.index('SPLASH complete: textual console active') < text.index('gultall:/ $ ')

        def command(line, expected=None, timeout=35):
            before = g.text()
            count = before.count('gultall:/ $ ')
            type_text(g, line+'\n')
            g.wait('gultall:/ $ ', count=count+1, timeout=timeout)
            output = g.text()[len(before):].replace(CONSOLE_RESTORE, '')
            if expected is not None:
                assert expected in output, (line, output)
            return output

        command('echo "PS2 Shift!"', '\nPS2 Shift!\n')
        # Two separate extended-key taps must move twice. Lowercase input
        # after the uppercase D also checks that Shift release was decoded.
        type_text(g, 'echo ADe')
        g.tap('left')
        g.tap('left')
        command('bc', '\nAbcDe\n')
        if mixed:
            count = g.text().count('gultall:/ $ ')
            g.type('echo virtio\n', display=1)
            g.wait('gultall:/ $ ', count=count+1)
            assert '\nvirtio\n' in g.text().replace(CONSOLE_RESTORE, '')
            count += 1
            type_text(g, 'echo ')
            g.key('shift', True)
            g.tap('a', display=1)
            g.key('shift', False)
            type_text(g, '\n')
            g.wait('gultall:/ $ ', count=count+1)
            assert '\nA\n' in g.text().replace(CONSOLE_RESTORE, '')
        command('/bin/echo explicit-path', '\nexplicit-path\n')
        if system_image is None:
            command('write /tmp/m14 "native file"')
            command('cat /tmp/m14', 'native file')
        else:
            command('cat /etc/version.jsonc', 'Milestone')
            command('write /etc/m14 denied', 'error -13')
        command('ls /dev', 'keyboard-i8042')
        command('export M14_VALUE="owned environment"')
        command('printenv M14_VALUE', '\nowned environment\n')
        command('M14_VALUE=temporary printenv M14_VALUE', '\ntemporary\n')
        command('printenv M14_VALUE', '\nowned environment\n')
        command('unset M14_VALUE')
        command('echo "x${M14_VALUE}y"', '\nxy\n')
        command('PATH=/missing:/bin echo path-search', '\npath-search\n')
        command('unknown-m14-command', 'error -2')
        command('echo $?', '\n127\n')
        command('sleep invalid', 'usage:')
        command('echo $?', '\n2\n')
        # Real extended arrow scan codes navigate the shell's own history.
        g.tap('up'); g.tap('esc')
        command('echo after-arrows', '\nafter-arrows\n')
        before = command('now', 'America/Denver UTC-')
        start = time.monotonic()
        out = command('/tests/clock_probe', 'M14 clock PASS', timeout=40)
        host_elapsed = time.monotonic()-start
        elapsed = int(re.search(r'elapsed-ns=(\d+)', out)[1])/1e9
        # Diagnostic tolerance includes host load and input latency; physical rate checking
        # uses the tighter, longer interval in docs/M14-IMPLEMENTATION.md.
        assert 7.9 <= elapsed <= 10 and 7.5 <= host_elapsed <= 12, (elapsed, host_elapsed)
        assert command('now', 'America/Denver UTC-') != before
        for i in range(5):
            command(f'echo repeat-{i}', f'\nrepeat-{i}\n')
        command('clear')
        command('echo framebuffer-M14', '\nframebuffer-M14\n')
        assert 'framebuffer-M14' in '\n'.join(framebuffer_lines(g.capture('console')))
        command('exit')
        g.wait('keyboard seat=', count=2)  # init performs real delayed respawn
        command('echo respawned', '\nrespawned\n')
        result = dict(passed=True, cpus=cpus, ps2=True, virtio=mixed, hpet=False, early_keys=early_keys,
                      host_elapsed=host_elapsed, guest_elapsed=elapsed, framebuffer_inventories=inventories,
                      image_sha256=hashlib.sha256((system_image or image or gultall.BUILD / gultall.FIXTURE_IMAGE).read_bytes()).hexdigest())
        (g.directory/'result.json').write_text(json.dumps(result, indent=2)+'\n')
        print(f'M14 {name}: PASS', flush=True)
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--no-build', action='store_true')
    parser.add_argument('--cpus', type=int, choices=[1, 4])
    parser.add_argument('--mixed', action='store_true')
    parser.add_argument('--early-keys', action='store_true', help='hold keys across controller and init startup')
    parser.add_argument('--image', type=Path, help='boot an existing prepared image; implies --no-build')
    args = parser.parse_args()
    if not args.no_build and args.image is None:
        os.environ['GULTALL_M14_TESTS'] = '1'
        gultall.build()
    for cpus in [args.cpus] if args.cpus else [1, 4]:
        run(cpus, args.mixed, args.image, args.early_keys)
