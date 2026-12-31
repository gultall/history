#!/usr/bin/env python3
"""Exercise shared text selection and clipboard actions in the installed guest."""
import argparse
from pathlib import Path
import time

from m36_launcher import launcher
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import Manager, launch_terminal, wait_file
from qualify_m39b import active_application, locate, terminal_focus


def exercise(screen, disk, output):
    guest = screen.guest
    terminal = active_application(screen, (512, 288), 'textbox-terminal')
    command(guest, 'appearance')
    x, y = active_application(screen, (522, 308), 'textbox-appearance')
    start, field_y = x + 184, y + 156
    screen.click(start + 2, field_y)
    screen.chord('ctrl', 'a')
    type_text(guest, 'abcdef')

    screen.drag(start, field_y, start + 20, field_y)
    screen.see('textbox-drag-selection', lambda im: (
        pixel(im, start + 2, field_y + 7) == bytes.fromhex('214d87')
        and pixel(im, start + 52, field_y + 7) != bytes.fromhex('214d87')
    ))

    def leading_three():
        screen.key('home')
        for _ in range(3):
            screen.chord('shift', 'right')

    leading_three()
    screen.chord('ctrl', 'c')
    time.sleep(.5)
    screen.key('end')
    screen.chord('ctrl', 'v')
    time.sleep(.5)
    leading_three()
    screen.chord('ctrl', 'x')
    time.sleep(.5)

    menu_x, menu_y = start + 5, field_y
    screen.move(menu_x, menu_y)
    mouse(guest, button(True, 'right'), button(False, 'right'), display=screen.display)
    screen.see('textbox-context-actions',
               lambda im: pixel(im, menu_x + 70, menu_y) == bytes.fromhex('657995'))
    screen.key('down')
    screen.key('ret')
    screen.chord('ctrl', 'c')
    time.sleep(.5)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    command(guest, 'file-manager')
    manager = Manager(screen, launch=False)
    screen.chord('ctrl', 'shift', 'n')
    locate(screen, (manager.x, manager.y), (704, 424), 'textbox-new-folder', (500, 173))
    screen.chord('ctrl', 'v')
    time.sleep(.6)
    screen.key('ret')
    manager.wait_rows('folder-created-from-textbox', 2)
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    command(guest, 'cd ~/defabc && write ~/textbox-witness defabc')
    wait_file(guest, disk, output, '/home/alice/textbox-witness', b'defabc')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    with boot(disk, output, 'desktop', args.accel) as guest:
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        exercise(screen, disk, output)
    print(f'M39c shared textbox checks passed ({args.accel})')


if __name__ == '__main__':
    main()
