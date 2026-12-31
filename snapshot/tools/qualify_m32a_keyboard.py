#!/usr/bin/env python3
"""Exercise i8042 hardware emulation and recovery in the live graphical guest."""

import argparse
from pathlib import Path
import re
import shutil

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, rel
from qualify_m19b import type_text
from qualify_m32a_greeter import dialog_point, focus, key, logout, terminal, wait_screen
from qualify_m32a_power import DESKTOP, GREETER
from qualify_m32a_settings import graphical_shell


def keys(guest, strokes):
    guest.qmp('input-send-event', {'events': [
        {'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': code}}}
        for code, down in strokes
    ]})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    system = args.output / 'system.img'
    shutil.copyfile(args.system, system)
    with Guest(4, 'guest', root=args.output, system_image=system, graphics=True,
               ps2_only=True, accel=args.accel, ram=1024, debug_exit=False) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 32a', 181)
        guest.wait('INPUT registered /dev/keyboard-i8042')
        guest.wait('init: default seat keyboards=1')
        guest.wait(DESKTOP)
        logout(terminal(guest, 'user'))
        guest.wait(GREETER)
        wait_screen(guest, 'username-focus', focus)
        for _ in range(4):
            keys(guest, [(code, down) for code in 'abcd' for down in (True, False)])
        key(guest, 'backspace', 16)
        guest.key('shift', True)
        guest.key('f12', True)
        guest.wait('I8042 keyboard resynchronized:')
        assert 'reason=FifoFull' in guest.text()
        assert 'I8042 keyboard disconnected' not in guest.text()
        commands = re.findall(r'I8042 keyboard recovery wrote (0x[0-9a-f]{2})', guest.text())
        assert commands and commands[0] == '0xee' and commands[-1] == '0xf4', commands
        assert set(commands) == {'0xee', '0xf4'}, commands
        guest.key('f12', False)
        # Keep Shift physically down past the first new keys. The previous
        # held state belongs to the lost epoch and must not capitalize them.
        type_text(guest, 'user')
        guest.key('shift', False)
        image = wait_screen(guest, 'recovered-username', focus)
        x, y = dialog_point(image, 352, 397)
        mouse(guest, rel('x', x - image[0] // 2),
              rel('y', y - image[1] // 2), display=1)
        mouse(guest, button(True), button(False), display=1)
        wait_screen(guest, 'pointer-selected-password', lambda im: focus(im, password=True))
        type_text(guest, 'password\n')
        guest.wait(DESKTOP, count=2)
        _, expect = graphical_shell(guest, 'user')
        expect('recovered-terminal-input', 'echo recovered-input', 'recovered-input')
    print('i8042 burst typing, controlled loss, modifiers, and pointer/focus recovery passed')


if __name__ == '__main__':
    main()
