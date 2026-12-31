#!/usr/bin/env python3
"""Exercise M37a account reservations and launch generations in an installed guest."""

import argparse
from pathlib import Path
import re
import time

from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34d import LOCKED, UNLOCKED, boot, click_action, lock_visible, open_actions
from qualify_m37a_administrator import Desktop, command, wait_file

CONTEXT = re.compile(
    r'M37a launch context PASS session_epoch=(\d+) terminal=(\d+) '
    r'terminal_epoch=(\d+) job_epoch=(\d+)'
)
RESERVATIONS = 'M37a pending account reservations and retirement fence PASS'


def terminal_visible(image):
    black = bytes(3)
    return pixel(image, 400, 300) == black and pixel(image, 520, 400) == black


def qualify(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]

    def context(guest, step, index, probe='administrator status'):
        marker = f'm37-context-{step}'
        command(guest, f'{probe} && write ~/{marker} yes')
        guest.wait('M37a launch context PASS', count=index)
        wait_file(guest, disk, output, f'/home/{owner}/{marker}', b'yes')
        matches = CONTEXT.findall(guest.text())
        assert len(matches) == index, matches
        return tuple(map(int, matches[-1]))

    with boot(disk, output, 'context', accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        guest.wait(RESERVATIONS)
        screen = Desktop(guest)
        screen.terminal()
        before = context(guest, 'before', 1)
        repeat = context(guest, 'repeat', 2)
        assert repeat[:2] == before[:2] and repeat[2] == before[2] + 1
        assert repeat[3] == before[3] > 0
        pipeline = context(guest, 'pipeline', 3, 'administrator status | cat')
        assert pipeline[:2] == repeat[:2] and pipeline[2] == repeat[2] + 1
        redirected = context(
            guest, 'redirected', 4,
            'administrator status </bin/true >~/m37-status-output 2>~/m37-status-error',
        )
        assert redirected[:2] == pipeline[:2] and redirected[2] == pipeline[2] + 1

        open_actions(screen)
        click_action(screen, 0)
        guest.wait(LOCKED)
        screen.see('lock-screen', lock_visible)
        type_text(guest, password + '\n')
        guest.wait(UNLOCKED)
        after = context(guest, 'after-lock', 5)
        assert after == (before[0] + 1, before[1], redirected[2] + 1, before[3])

        screen.chord('alt', 'f4')
        screen.see('terminal-closed', lambda image: not terminal_visible(image))
        screen.menu()
        type_text(guest, 'terminal')
        time.sleep(.25)
        screen.key('ret')
        screen.see('replacement-terminal', terminal_visible)
        time.sleep(.5)
        replacement = context(guest, 'replacement', 6)
        assert replacement[0] == after[0] and replacement[1] != after[1]
        assert replacement[2:] == before[2:]
    print(f'Installed {accel} account reservations and launch context passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--system', type=Path, required=True,
                        help='image built with GULTALL_M37A_ACCOUNT_TESTS=1')
    parser.add_argument('--enrolled', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    qualify(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)


if __name__ == '__main__':
    main()
