#!/usr/bin/env python3
"""Qualify an installed desktop lock using native input, scanout and disk readback."""
import argparse
from pathlib import Path
import subprocess
import time

import disk_layout
from gultall import ROOT, acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel, rel
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_greeter import dialog_point, focus, rejected
from qualify_m32a_login import boot_image
from qualify_m32a_power import expect_off, expect_reset
from qualify_m32b import content_origin, region, welcome
from qualify_m33 import GREETER, READY, sign_in
from qualify_m34a import ICONS, Launcher, replace_partition
from qualify_m34c import EDITOR, active_origin


LOCKED = 'init: session lock screen ready'
UNLOCKED = 'init: current graphical session unlocked'
CONFINEMENT_PASSED = 'init: unlock confinement probe passed (call 54 op 1 denied)'
USER, PASSWORD = FIXTURE_ACCOUNTS[1]
DOCUMENT = 'Unsaved before locking\nLeave these bytes intact'
BLUE = bytes.fromhex('285292')


def boot(disk, output, name, accel, *, system_blkdebug=None, host_share_socket=None):
    return Guest(4, name, root=output, graphics=True, system_image=disk, ram=1024,
                 debug_exit=False, accel=accel, graphics_size=(800, 600),
                 allow_reboot=True, extra_options=('-no-shutdown',),
                 system_blkdebug=system_blkdebug, host_share_socket=host_share_socket)


def open_actions(screen):
    screen.chord('ctrl', 'alt', 'delete')
    return see_actions(screen, 'session-actions')


def see_actions(screen, label):
    x, top = action_point(screen, 0, edge=True)
    wallpaper = (ROOT / 'payloads/compositor/art/sas-wallpaper.rgb').read_bytes()
    points = ((5, 5), (5, screen.height - 5), (screen.width - 5, 5),
              (screen.width - 5, screen.height - 5), (x, screen.height - 5))

    def wallpaper_at(x, y):
        offset = (y * 350 // screen.height * 600 + x * 600 // screen.width) * 3
        return wallpaper[offset:offset + 3]

    def matches(im):
        if (pixel(im, x, top) != bytes.fromhex('5ac5ff')
                or any(pixel(im, *point) != wallpaper_at(*point) for point in points)):
            return False
        cancel_x, cancel_y = action_point(screen, 4)
        columns = [col for row in range(cancel_y - 10, cancel_y + 11)
                   for col in range(cancel_x - 65, cancel_x + 66)
                   if min(pixel(im, col, row)) > 200]
        return columns and abs(min(columns) + max(columns) - 2 * cancel_x) <= 6

    return screen.see(label, matches)


def action_point(screen, index, *, edge=False):
    scale = min(screen.width * 100 // 600, screen.height * 100 // 350, 200)
    panel_x = (screen.width - 387 * scale // 100) // 2
    panel_y = (screen.height - 298 * scale // 100) // 2
    if index == 4:
        x, y = 414, 287
    else:
        x = 211 + 175 * (index % 2)
        y = (140 if edge else 161) + 55 * (index // 2)
    return panel_x + (x - 108) * scale // 100, panel_y + (y - 31) * scale // 100


def click_action(screen, index):
    screen.click(*action_point(screen, index))


def lock_visible(im):
    red, green, blue = pixel(im, *dialog_point(im, 400, 292))
    return focus(im, password=True) and 16 <= red <= 21 and green > red and blue > green


def read_file(data, name, *, missing_ok=False):
    read = subprocess.run(['debugfs', '-R', f'cat /home/{USER}/{name}', data],
                          check=True, capture_output=True)
    errors = read.stderr.splitlines()[1:]
    if missing_ok and len(errors) == 1 and b'File not found' in errors[0]:
        return None
    assert not errors, read.stderr
    return read.stdout


def data_snapshot(disk, output, name, guest=None):
    if guest is not None:
        guest.qmp('stop')
        assert guest.qmp('query-status')['status'] == 'paused'
    try:
        return disk_layout.extract_partition(disk, layout(disk).parts[-1], output / name)
    finally:
        if guest is not None:
            guest.qmp('cont')


def seed_background_job(disk, output, confinement):
    partition = layout(disk).parts[-1]
    data = disk_layout.extract_partition(disk, partition, output / 'job-fixture.img')
    source = output / 'job.txt'
    source.write_text('sleep 12\nwrite m34d-progress continued\n')
    acl = output / 'job.acl'
    acl.write_bytes(acl_value(False, 0o644))
    path = f'/home/{USER}/m34d-job'
    commands = output / 'job-fixture.debugfs'
    script = f'write "{source}" {path}\nea_set -f "{acl}" {path} trusted.gultall.acl\n'
    if confinement:
        directory = '/m34d-confinement'
        for suffix, is_dir, mode in (('', True, 0o777), ('/existing', False, 0o666)):
            target = directory + suffix
            policy = output / f'confinement-{mode:o}.acl'
            policy.write_bytes(acl_value(is_dir, mode))
            script += (f'mkdir {target}\n' if is_dir else f'write "{source}" {target}\n')
            script += f'ea_set -f "{policy}" {target} trusted.gultall.acl\n'
    commands.write_text(script)
    subprocess.run(['debugfs', '-w', '-f', commands, data], check=True, capture_output=True)
    assert read_file(data, 'm34d-job') == source.read_bytes()
    replace_partition(disk, partition, data)


def desktop(disk, output, accel, confinement):
    with boot(disk, output, 'lock', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 34d', 181)
        sign_in(guest, USER, PASSWORD, 1001, 1)
        screen = Launcher(guest, find_row=True)
        _, (x, y), _ = welcome(guest, 'welcome')
        screen.click(x + 414, y - 13)
        screen.see('welcome-closed', lambda im: content_origin(im) is None)

        screen.search('terminal', ICONS['terminal'])
        screen.key('ret')
        screen.see('terminal-open', lambda im: pixel(im, 210, screen.top + 22) == BLUE)
        screen.search('editor', ICONS['editor'])
        screen.key('ret')
        frame = screen.see('editor-open', lambda im: active_origin(im, EDITOR) is not None)
        x, y = active_origin(frame, EDITOR)
        type_text(guest, DOCUMENT)
        screen.move(790, 548)
        before = screen.see('unsaved-editor', lambda im: region(im, x, y, 300, 40)
                            != region(frame, x, y, 300, 40))
        same_editor = lambda im: (active_origin(im, EDITOR) == (x, y)
                                  and region(im, x, y, 300, 40)
                                  == region(before, x, y, 300, 40))

        open_actions(screen)
        screen.key('esc')
        screen.see('escape-cancelled', same_editor)
        open_actions(screen)
        click_action(screen, 4)
        screen.see('pointer-cancelled', same_editor)

        screen.click(210, screen.top + 15)
        type_text(guest, f'shell /home/{USER}/m34d-job &\n')
        screen.click(358, screen.top + 15)
        screen.see('editor-restored-before-lock', same_editor)
        open_actions(screen)
        click_action(screen, 0)
        guest.wait(LOCKED)
        assert not confinement or guest.text().count(CONFINEMENT_PASSED) == 1, (
            'first unlock greeter did not report the call 54 confinement probe')
        screen.see('lock-screen', lock_visible)
        assert read_file(data_snapshot(disk, output, 'before-progress.img', guest),
                         'm34d-progress', missing_ok=True) is None

        # Use the greeter's independent pointer, targeting the old document.
        mouse(guest, rel('x', x + 10 - screen.width // 2),
              rel('y', y + 10 - screen.height // 2), display=1)
        mouse(guest, button(True), button(False), display=1)
        type_text(guest, FIXTURE_ACCOUNTS[0][1] + '\n')
        screen.see('other-account-password-rejected', rejected)
        assert UNLOCKED not in guest.text()
        time.sleep(12)
        still_locked = screen.see('still-locked-after-job', rejected)
        assert active_origin(still_locked, EDITOR) is None
        assert read_file(data_snapshot(disk, output, 'while-locked.img', guest),
                         'm34d-progress') == b'continued'

        type_text(guest, PASSWORD + '\n')
        guest.wait(UNLOCKED)
        screen.see('same-editor-after-unlock', same_editor)
        assert guest.text().count(READY) == 1

        open_actions(screen)
        screen.key('ret')
        guest.wait(LOCKED, count=2)
        assert not confinement or guest.text().count(CONFINEMENT_PASSED) == 2, (
            'second unlock greeter did not report the call 54 confinement probe')
        screen.see('second-lock', lock_visible)
        type_text(guest, PASSWORD)
        guest.key('shift', True, display=1)
        mouse(guest, button(True), display=1)
        guest.tap('ret', display=1)
        guest.wait(UNLOCKED, count=2)
        screen.see('second-unlock', same_editor)
        # A modifier and button held across the new seat snapshot are inert.
        mouse(guest, button(False), display=1)
        guest.tap('z', display=1)
        guest.key('shift', False, display=1)
        screen.chord('ctrl', 's')
        type_text(guest, f'/home/{USER}/m34d-editor\n')
        screen.see('editor-saved', lambda im: region(im, x + 7, y - 20, 190, 14)
                   != region(before, x + 7, y - 20, 190, 14))

        open_actions(screen)
        click_action(screen, 1)
        guest.wait(GREETER, count=2)
        screen.see('logged-out', focus)

    data = data_snapshot(disk, output, 'after-logout.img')
    assert read_file(data, 'm34d-editor') == (DOCUMENT + 'z').encode()
    print(f'{accel}: lock, rejection, owner unlock, same Editor bytes, background job, '
          'cancellation and logout passed', flush=True)


def power(disk, output, accel):
    with boot(disk, output, 'power', accel) as guest:
        sign_in(guest, USER, PASSWORD, 1001, 1)
        screen = Launcher(guest, find_row=True)
        open_actions(screen)
        click_action(screen, 3)
        expect_reset(guest, GREETER, 2)
        sign_in(guest, USER, PASSWORD, 1001, 2)
        screen = Launcher(guest, find_row=True)
        open_actions(screen)
        click_action(screen, 2)
        expect_off(guest)
    print(f'{accel}: security dialog restart and shutdown passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    parser.add_argument('--confinement', action='store_true',
                        help='seed probes for a GULTALL_M34D_CONFINEMENT_TEST build')
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, args.output, installed_mode=True)
    seed_background_job(disk, args.output, args.confinement)
    desktop(disk, args.output, args.accel, args.confinement)
    power(disk, args.output, args.accel)


if __name__ == '__main__':
    main()
