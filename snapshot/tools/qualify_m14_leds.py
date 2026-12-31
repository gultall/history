#!/usr/bin/env python3
"""Real PS/2 command ACKs and init/shell lock policy; QEMU evidence only.

input-led-tests observes completed production transactions on serial. It neither
injects command replies nor manufactures input. Hardware lamps require ThinkPad
validation. Faults/RESEND/interleaving are covered by core state-machine tests.
"""
import argparse
import json
import os
import time

import gultall
from qualify_m11c import Guest, framebuffer_lines
from qualify_m13a import type_text


def run(cpus, mixed=False):
    g = Guest(cpus, f'leds-{cpus}' + ('-mixed' if mixed else ''),
              keyboards=1 if mixed else 0, keyboard_display_offset=1 if mixed else 0,
              root=gultall.BUILD/'m14-leds', debug_exit=False, ps2=True, hpet=False)
    (g.directory/'result.json').unlink(missing_ok=True)
    try:
        g.wait('ready (US ASCII; observed state only)')
        g.wait('I8042 LED ACK mask=0')
        g.type('echo ')
        g.key('caps_lock', True)
        g.wait('I8042 LED ACK mask=2')
        before = g.text().count('I8042 LED ACK')
        for _ in range(3):
            g.key('caps_lock', True)
        g.type('abc')
        time.sleep(.15)
        assert g.text().count('I8042 LED ACK') == before, 'repeat changed lock policy'
        g.key('caps_lock', False)
        g.tap('num_lock')
        g.wait('I8042 LED ACK mask=3')
        g.tap('ret')
        g.wait('gultall:/ $ ', count=2)
        assert 'ABC' in framebuffer_lines(g.capture('locks-and-text'))
        g.tap('caps_lock')
        g.wait('I8042 LED ACK mask=1')
        g.tap('num_lock')
        g.wait('I8042 LED ACK mask=0', count=2)
        for _ in range(12):
            g.tap('caps_lock', delay=.02)
        time.sleep(.2)
        acks = [line for line in g.text().splitlines() if 'I8042 LED ACK' in line]
        assert acks[-1].endswith('mask=0'), acks[-8:]
        # Cross-source lock policy must update the supported physical source too.
        display = 1 if mixed else 0
        g.tap('caps_lock', display=display)
        g.tap('num_lock', display=display)
        time.sleep(.15)
        assert [s for s in g.text().splitlines() if 'I8042 LED ACK' in s][-1].endswith('mask=3')
        resets = g.text().count('I8042 LED ACK mask=0')
        # Restart shell with both locks on. Fresh userspace policy resets lamps.
        g.key('ctrl', True)
        g.tap('d')
        g.key('ctrl', False)
        g.wait('ready (US ASCII; observed state only)', count=2)
        g.wait('I8042 LED ACK mask=0', count=resets+1)
        type_text(g, 'echo after-led-reset\n')
        g.wait('after-led-reset\ngultall:/ $ ')
        type_text(g, 'now\n')
        g.wait('America/Denver')
        assert 'LED commands disabled' not in g.text()
        lines = framebuffer_lines(g.capture('after-respawn'))
        assert 'after-led-reset' in lines
        result = dict(cpus=cpus, mixed=mixed, result='PASS',
                      ack_masks=[int(s.rsplit('=', 1)[1]) for s in g.text().splitlines() if 'I8042 LED ACK' in s],
                      checks=['initial-reset', 'caps-num-both', 'repeat-policy', 'scan-delivery',
                              'rapid-toggles', 'respawn-reset', 'command-and-clock'],
                      physical_indicators='unverified', command=g.command)
        (g.directory/'result.json').write_text(json.dumps(result, indent=2)+'\n')
        print(f'M14 LEDs cpu={cpus} mixed={mixed}: PASS', flush=True)
    finally:
        g.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--cpus', type=int, choices=[1, 4])
    parser.add_argument('--mixed', action='store_true')
    parser.add_argument('--no-build', action='store_true')
    args = parser.parse_args()
    if not args.no_build:
        os.environ['GULTALL_LED_TESTS'] = '1'
        gultall.build()
    for cpus in [args.cpus] if args.cpus else [1, 4]:
        run(cpus, args.mixed)
