#!/usr/bin/env python3
"""Repeat the M15e READ/SYNC withdrawal matrix with real relative reports."""
import argparse
import json
import os
import re
import time
from collections import Counter

import gultall
from qualify_m11c import Guest
from qualify_m16 import PROMPT, mouse, rel


def prepare():
    config = gultall.BUILD/'m16'/'authority-config'
    config.mkdir(parents=True, exist_ok=True)
    (config/'shell.jsonc').write_bytes((gultall.ROOT/'config/init/shell.jsonc').read_bytes())
    (config/'pointer.jsonc').write_text(json.dumps(dict(
        version=1, path='/tests/input_authority_probe',
        args=['input_authority_probe', 'pointer'], wait='once',
        startup='completed', grants=[dict(name='default-seat', operations=['consume', 'output'])],
        input_authority=25
    )))
    os.environ['GULTALL_INIT_CONFIG'] = str(config)
    os.environ['GULTALL_M15E_TESTS'] = '1'
    gultall.build()


def run(cpus):
    guest = Guest(cpus, f'{cpus}-pointer-authority', root=gultall.BUILD/'m16',
                  graphics=True, debug_exit=False)
    result = guest.directory/'result.json'
    result.unlink(missing_ok=True)
    try:
        for count in range(1, 6):
            guest.wait('AUTH pointer snapshot held', count=count, timeout=60)
            mouse(guest, rel('x', -count))
        for count in range(1, 5):
            guest.wait('AUTH real pointer ready', count=count)
            mouse(guest, rel('x', 20 + count))
        guest.wait('POINTER overflow queue ready')
        for _ in range(40):
            mouse(guest, rel('x', 1))
            time.sleep(.01)
        guest.wait('POINTER overflow resynchronized')
        mouse(guest, rel('x', -57))
        guest.wait('POINTER caps, report overflow, SYNC fault and fresh motion PASS')
        guest.wait('INPUT authority PASS')
        guest.wait(PROMPT)
        text = guest.text()
        assert text.count('AUTH window PASS') == 19
        assert text.count('AUTH parked read PASS') == 2
        stages = Counter(map(int, re.findall(r'AUTH checkpoint stage=(\d+) task=', text)))
        assert stages == Counter([1,2,3,13,12,4,5,6,7,30,31,32,33,40,41,40,41]), stages
        result.write_text(json.dumps(dict(cpus=cpus, command=guest.command, success=True,
                                         pointer_windows=19, overflow_reports=40), indent=2)+'\n')
        print(f'{cpus} CPU pointer READ/SYNC withdrawal, overflow and recovery: PASS')
    finally:
        guest.close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--cpus', type=int, choices=[1,4], action='append')
    parser.add_argument('--no-build', action='store_true')
    args = parser.parse_args()
    if not args.no_build:
        prepare()
    for cpus in args.cpus or (1,4):
        run(cpus)
