#!/usr/bin/env python3
"""Verify owned Terminal and File Manager errors in an installed guest."""
import argparse
from pathlib import Path
import subprocess

from m36_launcher import launcher
from gultall import acl_value
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import (Manager, PROPS_SIZE, SIZE, dialog_active, dialog_origin,
                         launch_terminal, wait_dialog)
from qualify_m39b import active_application

TERMINAL = (512, 312)
SETTINGS = (488, 218)


def dismiss_error(screen, parent, size, label):
    def alert(im):
        # Check the exact title width and shared error icon inside the child.
        cx = min(max(parent[0] + (size[0] - 448) // 2, 1), screen.width - 449)
        for x in range(max(1, cx - 4), min(screen.width - 448, cx + 5)):
            for y in range(25, screen.height - 64):
                if dialog_active(im, (x, y), (448, 112)):
                    red, green, blue = pixel(im, x + 27, y + 32)
                    if red > 160 and green < 110 and blue < 130:
                        return True
        return False

    image = screen.see(label, alert)
    assert not dialog_active(image, parent, size)
    screen.key('esc')
    return screen.see(label + '-dismissed', lambda im: dialog_active(im, parent, size) and not alert(im))


def terminal_errors(screen, terminal, disk, out):
    guest = screen.guest
    personal = b'{"font":"relative.ttf"}'
    command(guest, f"write ~/etc/terminal.jsonc '{personal.decode()}'")
    wait_file(guest, disk, out, '/home/user/etc/terminal.jsonc', personal)
    screen.chord('alt', 'a')
    for _ in range(5):
        screen.key('down')
    screen.key('ret')
    # The font error can take focus before the settings window's first scanout.
    settings = dialog_origin(terminal, TERMINAL, SETTINGS)
    settings = (settings[0], settings[1] - 2)
    before = dismiss_error(screen, settings, SETTINGS, 'invalid-font')
    sx, sy = settings
    checkbox = lambda im: region(im, sx + 16, sy + 14, 17, 23)
    screen.click(sx + 25, sy + 25)
    screen.see('terminal-settings-still-usable', lambda im: dialog_active(im, settings, SETTINGS)
               and checkbox(im) != checkbox(before))
    screen.key('esc')
    screen.see('terminal-after-settings', lambda im: dialog_active(im, terminal, TERMINAL))

    x, y = terminal
    face = lambda im: pixel(im, x + 10, y + 36)
    first = face(screen.see('first-tab', lambda im: dialog_active(im, terminal, TERMINAL)))
    for count in range(2, 9):
        screen.chord('ctrl', 'shift', 't')
        edge = min(TERMINAL[0], count * 136) * (count - 1) // count
        screen.see(f'tab-{count}', lambda im: pixel(im, x + edge + 10, y + 36) == first
                   and face(im) != first)
    screen.chord('ctrl', 'shift', 't')
    dismiss_error(screen, terminal, TERMINAL, 'tab-limit')
    screen.click(x + 42, y + 36)
    screen.see('original-tab-active', lambda im: face(im) == first)
    command(guest, 'write ~/m47a-original-tab yes')
    wait_file(guest, disk, out, '/home/user/m47a-original-tab', b'yes')


def permissions_fixture(disk, out):
    data = out / 'enrolled.img'
    source = out / 'locked-file'
    source.write_text('Permissions probe\n')
    acl = out / 'locked-file.acl'
    acl.write_bytes(acl_value(False, 0))
    script = out / 'fixture.debugfs'
    script.write_text(
        'mkdir /home/user/m47a-properties\n'
        f'write "{source}" /home/user/m47a-properties/locked.txt\n'
        f'ea_set -f "{acl}" /home/user/m47a-properties/locked.txt trusted.gultall.acl\n'
    )
    result = subprocess.run(['debugfs', '-w', '-f', script, data], check=True,
                            capture_output=True, text=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    replace_partition(disk, layout(disk).parts[-1], data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, out, installed_mode=True)
    permissions_fixture(disk, out)
    with boot(disk, out, 'errors', args.accel) as guest:
        sign_in(guest, 'user', 'password', 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, TERMINAL, 'terminal')
        terminal_errors(screen, terminal, disk, out)
        command(guest, 'file-manager --properties /home/user/m47a-properties/locked.txt &')
        manager = Manager(screen, launch=False)
        manager.property_origin = wait_dialog(
            screen, (manager.x, manager.y), SIZE, PROPS_SIZE, 'properties')
        manager.props(175, 23)
        before = dismiss_error(screen, manager.property_origin, PROPS_SIZE, 'permissions-unreadable')
        px, py = manager.property_origin
        panel = lambda im: region(im, px + 34, py + 120, 200, 75)
        manager.props(60, 23)
        screen.see('general-tab-restored', lambda im: dialog_active(im, manager.property_origin, PROPS_SIZE)
                   and panel(im) != panel(before))
        screen.key('esc')
        screen.see('manager-restored', lambda im: not dialog_active(
            im, manager.property_origin, PROPS_SIZE))
    print(f'{args.accel}: invalid Terminal font, tab limit and unreadable permissions dialogs passed')


if __name__ == '__main__':
    main()
