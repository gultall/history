#!/usr/bin/env python3
"""Check Editor's owned tab-width dialog on the installed guest."""
import argparse
from pathlib import Path

from m36_launcher import launcher
from qualify_m16 import pixel
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import editor_origin, launch_terminal
from qualify_m39b import active_application, locate
from qualify_m39c_clipboard import wait_settings


def exercise(screen, disk, output):
    guest = screen.guest
    active_application(screen, (512, 288), 'terminal-active')
    command(guest, 'editor &')
    editor = editor_origin(screen.see('editor-active', editor_origin))
    screen.key('tab')
    screen.chord('shift', 'x')

    def verify_tab(label, width):
        x, y = editor

        def matches(image):
            if editor_origin(image) != editor:
                return False
            columns = [column for column in range(x + 6, x + 130)
                       if any(min(pixel(image, column, line)) > 190
                              for line in range(y + 27, y + 43))]
            return bool(columns and abs(min(columns) - (x + 6 + width * 10)) < 4)

        screen.see(label, matches)

    def settings(label):
        screen.chord('alt', 'a')
        screen.key('ret')
        x, y = locate(screen, editor, (512, 284), label, (400, 132))
        # This part of the App menu is outside the owned dialog.
        screen.see(label + '-menu-dismissed',
                   lambda im: pixel(im, editor[0] + 45, editor[1] + 31) == bytes.fromhex('161d28'))
        return x, y

    verify_tab('editor-width-four', 4)
    x, y = settings('editor-settings-default')
    type_text(guest, '33')
    screen.key('ret')
    screen.see('editor-settings-invalid', lambda im: any(
        pixel(im, col, row) == bytes.fromhex('ffaaaa')
        for col in range(x + 15, x + 235) for row in range(y + 46, y + 68)
    ))
    screen.chord('ctrl', 'a')
    type_text(guest, '12')
    screen.key('esc')
    verify_tab('editor-width-cancelled', 4)

    settings('editor-settings-reopened')
    screen.key('8')
    screen.key('ret')
    verify_tab('editor-width-eight', 8)
    wait_settings(guest, disk, output, {'tab_width': 8}, 'editor.jsonc')
    (output / 'editor-saved-width.jsonc').write_bytes((output / 'editor.jsonc').read_bytes())

    x, y = settings('editor-settings-saved')
    screen.click(x + 55, y + 104)
    screen.see('editor-settings-inherited', lambda im: any(
        pixel(im, col, row) == bytes.fromhex('b1c3d8')
        for col in range(x + 15, x + 235) for row in range(y + 46, y + 68)
    ))
    screen.click(x + 258, y + 104)
    verify_tab('editor-width-inherited', 4)
    wait_settings(guest, disk, output, {}, 'editor.jsonc')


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
    print(f'M39c Editor Settings checks passed ({args.accel})')


if __name__ == '__main__':
    main()
