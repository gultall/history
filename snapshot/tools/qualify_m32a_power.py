#!/usr/bin/env python3
"""Drive M32a power controls and native commands against disposable KVM disks."""

import argparse
from contextlib import contextmanager
from pathlib import Path
import shutil

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, capture_when, mouse, pixel, rel
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m26 import arm_flush_error, disk_stats, once_flush_error, wait_for
from qualify_m30a import FIXTURE_ACCOUNTS, terminal_command
from qualify_m31b import Console
from qualify_m32a_greeter import (
    credentials, dialog_point, focus, key, logout, rejected, run_command, terminal, wait_screen,
)
from qualify_m32a_login import SignedInDesktop


LABEL = 'Milestone 32a'
GREETER = 'init: graphical sign-in ready'
DESKTOP = 'init: desktop ready'
FLUSHED = 'power: services retired and native storage flushed'
QUEUED = 'M32a power request queued'
ACCEPTED = 'M32a power request accepted'


@contextmanager
def boot(output, name, args, *, text=False, fault=False, graphics_size=None):
    folder = output / name
    folder.mkdir()
    image = folder / 'boot.img'
    shutil.copyfile((args.recovery or args.system) if text else args.system, image)
    data = None
    if args.data is not None and not text:
        data = folder / 'data.img'
        shutil.copyfile(args.data, data)
    debug = {}
    if fault:
        config = folder / 'flush.conf'
        once_flush_error(config)
        debug['data_blkdebug' if data else 'system_blkdebug'] = config
    with Guest(4, 'guest', root=folder, system_image=image, data_image=data,
               graphics=not text, text_profile=text, accel=args.accel, ram=1024,
               graphics_size=graphics_size,
               debug_exit=False, allow_reboot=True, extra_options=('-no-shutdown',), **debug) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=None if text else 0), args.label, 181)
        if fault:
            yield guest, data or image, 'data' if data else 'system'
        else:
            yield guest


def expect_off(guest):
    guest.wait(FLUSHED)
    wait_for(lambda: guest.qmp('query-status')['status'] == 'shutdown'
             and ('SHUTDOWN', 'guest-shutdown') in guest.power_events, 'guest power-off')


def expect_reset(guest, stage, count):
    guest.wait(FLUSHED)
    guest.wait(stage, count=count, timeout=75)
    assert guest.qmp('query-status')['running']
    assert ('RESET', 'guest-reset') in guest.power_events


def sign_in(guest, name, password, count=1):
    guest.wait(GREETER, count=count, timeout=60)
    credentials(guest, name, password)
    guest.wait(DESKTOP, count=count, timeout=60)


def select(screen, name):
    screen.menu()
    screen.move(25, screen.height - (67 if name == 'shutdown' else 42))
    mouse(screen.guest, button(True), button(False), display=screen.display)


def greeter_click(guest, shutdown, *, traverse_edges=False):
    image = wait_screen(guest, 'power-greeter', focus)
    width, height = image[:2]
    pointer = (width // 2, height // 2)
    if traverse_edges:
        for edge, travel in (((width - 1, height - 1), width + height),
                             ((0, 0), -(width + height))):
            mouse(guest, rel('x', travel), rel('y', travel))
            capture_when(guest, f'greeter-pointer-{edge[0]}-{edge[1]}',
                         lambda frame: pixel(frame, *edge) == bytes.fromhex('080e19'))
        pointer = (0, 0)
    target = dialog_point(image, 150 if shutdown else 374, 576)
    mouse(guest, rel('x', target[0] - pointer[0]), rel('y', target[1] - pointer[1]), display=1)
    if traverse_edges:
        capture_when(guest, 'greeter-pointer-over-power',
                     lambda frame: pixel(frame, *target) == bytes.fromhex('080e19'))
    mouse(guest, button(True), button(False), display=1)


def prelogin(output, args):
    with boot(output, 'prelogin', args) as guest:
        guest.wait(GREETER)
        # Wrap Tab backwards from Username to Restart and activate with Enter.
        guest.key('shift', True, display=1)
        key(guest, 'tab')
        guest.key('shift', False, display=1)
        key(guest, 'ret')
        expect_reset(guest, GREETER, 2)
        greeter_click(guest, shutdown=True, traverse_edges=True)
        expect_off(guest)
        assert 'init: manual login admitted' not in guest.text()
    print('pre-login Restart and Shut down passed', flush=True)


def desktop_and_commands(output, args):
    owner = FIXTURE_ACCOUNTS[0]
    with boot(output, 'desktop-menu', args) as guest:
        sign_in(guest, *owner)
        select(SignedInDesktop(guest), 'reboot')
        expect_reset(guest, GREETER, 2)
        credentials(guest, *owner)
        guest.wait(DESKTOP, count=2)
        screen = terminal(guest, owner[0])
        run_command(guest, screen, owner[0], 'echo reboot > power-script')
        type_text(guest, 'shell power-script\n')
        guest.wait(GREETER, count=3, timeout=75)
        guest.qmp('query-status')
        assert guest.power_events.count(('RESET', 'guest-reset')) == 2
        credentials(guest, *owner)
        guest.wait(DESKTOP, count=3)
        terminal(guest, owner[0])
        type_text(guest, 'shutdown &')
        guest.key('ret', True, display=1, delay=0)
        expect_off(guest)
    with boot(output, 'desktop-shutdown', args) as guest:
        sign_in(guest, *owner)
        select(SignedInDesktop(guest), 'shutdown')
        expect_off(guest)
    print('desktop controls, script reboot, and background shutdown passed', flush=True)


def flush_failure(output, args):
    with boot(output, 'flush-failure', args, fault=True) as (guest, disk, drive):
        guest.wait(GREETER, timeout=60)
        arm_flush_error(guest, disk, drive)
        greeter_click(guest, shutdown=True)
        wait_screen(guest, 'greeter-power-error', rejected)
        assert guest.qmp('query-status')['running']
        assert not guest.power_events and FLUSHED not in guest.text()
        assert disk_stats(guest, drive)['failed_flush_operations'] == 1
        guest.key('shift', True, display=1)
        key(guest, 'tab', 3)
        guest.key('shift', False, display=1)
        wait_screen(guest, 'greeter-after-power-error', focus)
        credentials(guest, *FIXTURE_ACCOUNTS[0])
        guest.wait(DESKTOP)
        screen = terminal(guest, FIXTURE_ACCOUNTS[0][0])
        type_text(guest, 'cd /\n')
        letters = normal_letters(guest, screen, punctuation='.:[]-/~$_')
        terminal_command(guest, screen, letters, 'write /home/root/after-power available')
        terminal_command(guest, screen, letters, 'cat /home/root/after-power', 'available')
        select(screen, 'shutdown')
        expect_off(guest)
    print('failed pre-login flush left the session usable and shutdown could be retried', flush=True)


def outside_session(output, args):
    with boot(output, 'outside-login', args, text=True) as guest:
        guest.wait('init: starting console recovery shell')
        guest.wait(PROMPT)
        shell = Console(guest)
        shell.command("shell -c '/bin/shutdown'", 'error -13')
        shell.command("shell -c '/bin/reboot'", 'error -13')
        shell.command('man --plain shutdown', 'Shut down the local workstation')
        shell.command('man --plain reboot', 'Restart the local workstation')
        assert guest.qmp('query-status')['running']
        assert not guest.power_events and FLUSHED not in guest.text()
    print('nested recovery-shell power requests were denied and manuals rendered', flush=True)


def command_flush_failure(output, args):
    owner = FIXTURE_ACCOUNTS[0]
    with boot(output, 'command-flush-failure', args, fault=True) as (guest, disk, drive):
        sign_in(guest, *owner)
        screen = terminal(guest, owner[0])
        type_text(guest, 'cd /\nclear\n')
        screen.see('clear-terminal', lambda image: bar(image, A, len(PROMPT), 1, GRAY))
        letters = normal_letters(guest, screen)
        type_text(guest, 'clear\n')
        screen.see('clear-after-training', lambda image: bar(image, A, len(PROMPT), 1, GRAY))
        arm_flush_error(guest, disk, drive)
        type_text(guest, 'shutdown\n')
        screen.see('command-finished', lambda image: any(
            bar(image, A, len(PROMPT), row, GRAY) for row in range(2, 11)
        ) and any('power transition failed: error -5' in row for row in
                  read_rows(image, letters, A, 48, 11)))
        assert guest.qmp('query-status')['running']
        assert not guest.power_events and FLUSHED not in guest.text()
        assert disk_stats(guest, drive)['failed_flush_operations'] == 1
        type_text(guest, 'shutdown')
        guest.key('ret', True, display=1, delay=0)
        expect_off(guest)
    print('native shutdown returned EIO and a second invocation powered off', flush=True)


def revoked(output, args):
    with boot(output, 'revoked-request', args) as guest:
        guest.wait(DESKTOP, timeout=60)
        screen = terminal(guest, 'alice')
        type_text(guest, 'shutdown &\n')
        guest.wait(QUEUED)
        logout(screen)
        guest.wait(GREETER)
        credentials(guest, *FIXTURE_ACCOUNTS[1])
        guest.wait(DESKTOP, count=2)
        assert guest.qmp('query-status')['running']
        assert not guest.power_events and FLUSHED not in guest.text()
        terminal(guest, 'alice')
        type_text(guest, 'shutdown &\n')
        guest.wait(QUEUED, count=2)
        expect_off(guest)
    print('logout revoked the queued request and the next generation retained its permission', flush=True)


def accepted(output, args):
    with boot(output, 'accepted-request', args) as guest:
        guest.wait(DESKTOP, timeout=60)
        screen = terminal(guest, 'alice')
        type_text(guest, 'shutdown &\n')
        guest.wait(ACCEPTED)
        logout(screen)
        guest.wait('M32a logout busy during accepted power request')
        assert GREETER not in guest.text()
        expect_off(guest)
    print('accepted power transition won against logout', flush=True)

def direct_client(output, args):
    from qualify_m37a_administrator import Desktop

    with boot(output, 'direct-client', args, graphics_size=(800, 600)) as guest:
        account = FIXTURE_ACCOUNTS[1]
        sign_in(guest, *account)
        Desktop(guest).terminal()
        type_text(guest, '/tests/power_request_probe reboot\n')
        expect_reset(guest, GREETER, 2)
    with boot(output, 'direct-client-recovery', args, text=True) as guest:
        guest.wait('init: starting console recovery shell')
        guest.wait(PROMPT)
        Console(guest).command('/tests/power_request_probe reboot', 'error -13')
        assert guest.qmp('query-status')['running'] and not guest.power_events
    print('ordinary program rebooted in a signed-in session and was denied in recovery',
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--data', type=Path)
    parser.add_argument('--recovery', type=Path, help='combined image with its data partition removed')
    parser.add_argument('--label', default=LABEL)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    cases = {'prelogin': prelogin, 'desktop': desktop_and_commands,
             'flush': flush_failure, 'outside': outside_session, 'revoked': revoked,
             'accepted': accepted, 'command-flush': command_flush_failure,
             'direct-client': direct_client}
    parser.add_argument('--case', choices=cases, action='append', required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    for case in args.case:
        cases[case](output, args)


if __name__ == '__main__':
    main()
