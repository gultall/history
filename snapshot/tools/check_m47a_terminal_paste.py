#!/usr/bin/env python3
"""Check foreground input ordering and visible Terminal paste cancellation."""
import argparse
from pathlib import Path

from check_m47a_input import capture
from m36_launcher import launcher
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import dialog_active, launch_terminal, read_file
from qualify_m39b import active_application, terminal_focus

TERMINAL = (512, 312)
GREETING = (320, 192)


def exercise(screen, terminal, disk, output, delayed):
    guest = screen.guest
    command(guest, 'greeting &')
    active_application(screen, GREETING, 'greeting')
    type_text(guest, 'elm')
    screen.chord('ctrl', 'a')
    screen.chord('ctrl', 'c')
    x, y = terminal
    screen.click(x + 55, y - 15)
    terminal_focus(screen, terminal)

    def expect_bytes(name, expected):
        path = f'/home/user/{name}'
        snapshot = wait_file(guest, disk, output, path, expected)
        assert read_file(snapshot, path) == expected
        return snapshot

    def title(image):
        return region(image, x + 22, y - 20, 220, 18)

    def grid(image):
        return region(image, x + 6, y + 60, 410, 240)

    normal = title(capture(screen, 'ordinary-title'))
    type_text(guest, 'write ~/paste-admitted oak')
    draft = capture(screen, 'admitted-draft')
    screen.chord('ctrl', 'shift', 'v')
    if delayed:
        wait_file(guest, disk, output, '/home/user/m47a-paste-held1', b'')
        wait_file(guest, disk, output, '/home/user/m47a-paste-done1', b'')
    screen.see('paste-admitted', lambda im: grid(im) != grid(draft)
               and title(im) == normal and dialog_active(im, terminal, TERMINAL))
    screen.key('x')
    screen.key('ret')
    expect_bytes('paste-admitted', b'oakelmx')

    if not delayed:
        return

    type_text(guest, 'write ~/paste-interrupted oak')
    screen.chord('ctrl', 'shift', 'v')
    wait_file(guest, disk, output, '/home/user/m47a-paste-held2', b'')
    screen.key('x')
    screen.see('paste-canceled', lambda im: title(im) != normal
               and dialog_active(im, terminal, TERMINAL))
    screen.key('ret')
    witness = expect_bytes('paste-interrupted', b'oakx')
    assert read_file(witness, '/home/user/m47a-paste-done2', missing_ok=True) is None, (
        'input waited for the canceled worker')
    wait_file(guest, disk, output, '/home/user/m47a-paste-done2', b'')
    # Typing at the next prompt also detects a late reply after the first
    # command ran, since stale text would prefix this command.
    command(guest, 'write ~/paste-next-prompt yes')
    expect_bytes('paste-next-prompt', b'yes')

    type_text(guest, 'write ~/paste-unfocused oak')
    screen.chord('ctrl', 'shift', 'v')
    wait_file(guest, disk, output, '/home/user/m47a-paste-held3', b'')
    screen.see('title-reset-on-retry', lambda im: title(im) == normal
               and dialog_active(im, terminal, TERMINAL))
    screen.chord('alt', 'tab')
    active_application(screen, GREETING, 'greeting-refocused')
    screen.click(x + 55, y - 15)
    terminal_focus(screen, terminal)
    witness = data_snapshot(disk, output, 'focus-interruption.img', guest)
    assert read_file(witness, '/home/user/m47a-paste-done3', missing_ok=True) is None
    wait_file(guest, disk, output, '/home/user/m47a-paste-done3', b'')
    screen.see('focus-change-is-silent', lambda im: title(im) == normal
               and dialog_active(im, terminal, TERMINAL))
    screen.key('x')
    screen.key('ret')
    expect_bytes('paste-unfocused', b'oakx')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--delayed', action='store_true',
                        help='expect diagnostic Terminal fetch witness files')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    with boot(disk, output, 'paste', args.accel) as guest:
        sign_in(guest, 'user', 'password', 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, TERMINAL, 'terminal')
        exercise(screen, terminal, disk, output, args.delayed)
    print(f'{args.accel}: admitted paste and following key stayed ordered')
    if args.delayed:
        print('Interrupted paste gave visible feedback and forwarded keys during the hold.')
        print('Focus change retired a held paste without showing key-interruption feedback.')


if __name__ == '__main__':
    main()
