#!/usr/bin/env python3
"""Exercise two native tray owners, their menu actions and session cleanup."""

import argparse
from pathlib import Path

from m36_launcher import launcher
from qualify_m16 import button, mouse, pixel
from qualify_m32a_login import boot_image
from qualify_m33 import GREETER, sign_in
from qualify_m34d import LOCKED, UNLOCKED, boot, data_snapshot, lock_visible
from qualify_m36a import ALICE, OWNER, close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import launch_terminal, read_file
from qualify_m40b_status import choose

OWNER_GREEN = bytes.fromhex('28d469')
PEER_BLUE = bytes.fromhex('2584eb')
ACTIVE = bytes.fromhex('e63991')
UPDATED = bytes.fromhex('f59e38')
MENU_RIM = bytes.fromhex('657995')
SELECTION_RIM = bytes.fromhex('3569ad')


def icons(screen):
    return ((screen.width - 110 - 39, screen.top + 22),
            (screen.width - 110 - 13, screen.top + 22))


def icon_color(frame, point):
    x, y = point
    return pixel(frame, x + 5, y - 5)


def right_click(screen, point):
    screen.move(*point)
    mouse(screen.guest, button(True, 'right'), button(False, 'right'), display=1)


def menu_visible(screen, frame):
    return pixel(frame, screen.width - 180, screen.top - 56) == MENU_RIM


def menu(screen, point, name):
    right_click(screen, point)
    screen.see(name, lambda frame: menu_visible(screen, frame))


def run(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'tray', accel) as guest:
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        command(guest, '/tests/tray_probe > ~/tray-owner &')
        owner, peer = icons(screen)
        screen.see('registered-owner', lambda frame: icon_color(frame, peer) == OWNER_GREEN)
        command(guest, '/tests/tray_probe peer > ~/tray-peer &')
        screen.see('registered-two-owners', lambda frame: (
            icon_color(frame, owner) == OWNER_GREEN and icon_color(frame, peer) == PEER_BLUE))

        screen.click(*owner)
        screen.see('owner-icon-updated-after-activation', lambda frame: (
            icon_color(frame, owner) == ACTIVE and icon_color(frame, peer) == PEER_BLUE))

        menu(screen, owner, 'owner-menu')
        screen.click(screen.width - 100, screen.top - 41)
        screen.see('disabled-item-keeps-menu-open', lambda frame: menu_visible(screen, frame))
        screen.key('down')
        screen.see('keyboard-skips-disabled-item', lambda frame: (
            pixel(frame, screen.width - 160, screen.top - 27) == SELECTION_RIM))
        screen.key('ret')
        screen.see('owner-context-action-updated-icon', lambda frame: (
            icon_color(frame, owner) == UPDATED and not menu_visible(screen, frame)))
        menu(screen, owner, 'replacement-owner-menu')
        screen.key('esc')
        screen.see('escape-dismissed', lambda frame: not menu_visible(screen, frame))

        menu(screen, peer, 'peer-menu')
        screen.click(screen.width - 100, screen.top - 17)
        screen.see('peer-menu-dismissed', lambda frame: not menu_visible(screen, frame))

        choose(screen, 0)
        guest.wait(LOCKED)
        screen.see('locked', lock_visible)
        command(guest, ALICE[1])
        guest.wait(UNLOCKED)
        screen.see('tray-retained-after-unlock', lambda frame: (
            icon_color(frame, owner) == UPDATED and icon_color(frame, peer) == PEER_BLUE))

        screen.click(*owner)
        menu(screen, owner, 'menu-open-as-owner-exits')
        screen.see('exit-removed-icon-and-menu', lambda frame: (
            icon_color(frame, owner) != UPDATED and icon_color(frame, peer) == PEER_BLUE
            and not menu_visible(screen, frame)))

        choose(screen, 1)
        guest.wait(GREETER, count=2)
        sign_in(guest, *OWNER, 1000, 2)
        screen = launcher(guest)
        close_welcome(guest, screen, 'other-account')
        screen.see('previous-session-tray-retired', lambda frame: (
            all(icon_color(frame, point) not in (PEER_BLUE, UPDATED) for point in (owner, peer))))
        data = data_snapshot(disk, output, 'tray-witness.ext4', guest)
        owner_log = read_file(data, '/home/alice/tray-owner')
        peer_log = read_file(data, '/home/alice/tray-peer')
        for note in (b'rejected ordinary replies and RECEIVE export', b'owner activated',
                     b'owner menu invoked', b'owner exit armed', b'owner exiting'):
            assert note in owner_log, owner_log
        assert owner_log.count(b'owner menu invoked') == 1 and b'peer menu invoked' not in owner_log
        assert peer_log.count(b'peer menu invoked') == 1 and b'owner' not in peer_log
        assert b'probe failed' not in owner_log + peer_log
        (output / 'owner.txt').write_bytes(owner_log)
        (output / 'peer.txt').write_bytes(peer_log)
    print(f'{accel}: registration, icon updates, primary activation, disabled menu item, '
          'keyboard and pointer action routing, Lock, owner exit with open menu and logout passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('system', 'enrolled', 'output'):
        parser.add_argument(arg, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    run(args.system, args.enrolled, args.output, args.accel)


if __name__ == '__main__':
    main()
