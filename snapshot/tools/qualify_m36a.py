#!/usr/bin/env python3
"""Exercise the installed native desktop shell and its restart under QEMU."""
import argparse
import json
from pathlib import Path
import re
import time

from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m32a_power import expect_off, expect_reset
from qualify_m32b import content_origin, region, welcome
from qualify_m33 import GREETER, sign_in
from qualify_m34a import ICONS, Launcher, artwork
from qualify_m34b import HEADER as SWITCHER_HEADER
from qualify_m34c import EDITOR, active_origin
from qualify_m34d import boot, click_action, data_snapshot, open_actions, read_file, see_actions

BLUE = bytes.fromhex('285292')
MINIMIZED = bytes.fromhex('12161b')
STARTED = 'desktop-shell: started'
PUBLISHED = 'compositor: published'
SHELL_PID = r'init: desktop shell retired pid=(\d+) kind=1 status=0'
COMPOSITOR_PID = r'init service=desktop .* exited kind=\d+ status=\d+ pid=(\d+)'
OWNER, ALICE = FIXTURE_ACCOUNTS
DOCUMENT = 'This Editor survived two shell restarts'
ROLE_MARKER = 'm36a-role-denied'
ROLE_DENIED = b'refused'


def close_welcome(guest, screen, label):
    _, (x, y), _ = welcome(guest, label)
    screen.click(x + 414, y - 13)
    screen.see('welcome-closed', lambda im: content_origin(im) is None)


def task_left(ordinal, pins=0):
    # The 800×600 guest has room for three full-width task buttons and pins.
    return 78 + 148 * ordinal + 28 * pins


def task_icon(image, screen, ordinal, name, pins=0):
    points = {(x, y): color for x, y, color in ICONS[name]}
    x, y = task_left(ordinal, pins) + 4, screen.top + 6
    return all(pixel(image, x + dx, y + dy) == color
               for dx in range(18) for dy in range(18)
               if (color := points.get((dx * 24 // 18, dy * 24 // 18))) is not None)


def task_color(image, screen, ordinal, color, pins=0):
    return pixel(image, task_left(ordinal, pins) + 125, screen.top + 22) == color


def task_click(screen, ordinal, pins=0):
    screen.click(task_left(ordinal, pins) + 76, screen.top + 12)
    screen.move(786, screen.top - 20)


def quick_click(guest, screen, ordinal, release=None):
    y = screen.top + 14
    screen.move(90 + 28 * ordinal, y)
    mouse(guest, button(True, 'middle'), display=1)
    if release is not None:
        screen.move(90 + 28 * release, y)
    mouse(guest, button(False, 'middle'), display=1)
    screen.move(786, screen.top - 20)


def launch_from_search(screen, name):
    screen.search(name.replace('-', ' '), ICONS[name])
    screen.key('ret')
    screen.see(f'{name}-menu-dismissed', lambda image: not screen.is_open(image))


def restart_then_secure_attention(guest, display):
    # Keep Ctrl and Alt held between the two chords. Send adjacent seat events
    # so the compositor can see Delete before the retiring shell's next poll.
    transitions = (('ctrl', True), ('alt', True), ('shift', True), ('esc', True),
                   ('esc', False), ('shift', False), ('delete', True),
                   ('delete', False), ('alt', False), ('ctrl', False))
    guest.qmp('input-send-event', {'device': f'display{display}', 'events': [
        {'type': 'key', 'data': {'down': down, 'key': {'type': 'qcode', 'data': key}}}
        for key, down in transitions]})


def wait_for_role_denial(disk, output, guest):
    # The Terminal can stay focused throughout command execution. Observe the
    # complete conditional write before asking init to retire the session.
    deadline = time.monotonic() + 15
    while True:
        state = data_snapshot(disk, output, 'role-witness.img', guest)
        observed = read_file(state, ROLE_MARKER, missing_ok=True)
        if observed == ROLE_DENIED:
            return
        if time.monotonic() >= deadline:
            raise AssertionError(f'role-denial marker write did not complete: {observed!r}')
        time.sleep(.25)


def run(system, enrolled, output, accel):
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'desktop', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 36a', 181)
        sign_in(guest, *ALICE, 1001, 1)
        screen = Launcher(guest, find_row=True)
        close_welcome(guest, screen, 'welcome')
        launch_from_search(screen, 'terminal')
        screen.see('terminal-task-icon', lambda im: task_icon(im, screen, 0, 'terminal'))

        guest.tap('meta_l', display=1)
        screen.see('launcher-key', screen.is_open)
        type_text(guest, 'editor')
        search_y = screen.list_y(1)
        screen.see('editor-search', lambda im: artwork(im, 227, search_y + 3, ICONS['editor']))
        screen.key('ret')
        frame = screen.see('editor-open-with-icon', lambda im: (
            active_origin(im, EDITOR) is not None and task_icon(im, screen, 1, 'editor')))
        x, y = active_origin(frame, EDITOR)
        type_text(guest, DOCUMENT)
        screen.move(786, screen.top - 20)
        before = screen.see('unsaved-edit', lambda im: region(im, x, y, 305, 22)
                            != region(frame, x, y, 305, 22))
        retained = lambda im: region(im, x, y, 305, 22) == region(before, x, y, 305, 22)

        guest.key('alt', True, display=screen.display)
        screen.key('tab')
        screen.see('editor-switcher-open', lambda im: pixel(im, 400, 184) == SWITCHER_HEADER)
        # The secure attention chord starts while Alt is still down. Its
        # release reaches the modal before we use the pointer to cancel.
        open_actions(screen)
        click_action(screen, 4)
        screen.see('security-cancel-retains-editor', lambda im:
                   pixel(im, 400, 184) != SWITCHER_HEADER
                   and active_origin(im, EDITOR) == (x, y) and retained(im)
                   and task_color(im, screen, 1, BLUE))

        task_click(screen, 1)
        screen.see('minimized-editor-icon', lambda im: task_color(im, screen, 1, MINIMIZED)
                   and task_icon(im, screen, 1, 'editor'))

        for count in (2, 3):
            if count == 2:
                open_actions(screen)
                screen.chord('ctrl', 'alt', 'shift', 'esc')
            else:
                restart_then_secure_attention(guest, screen.display)
            guest.wait(STARTED, count=count, timeout=20)
            see_actions(screen, f'security-after-replacement-{count}')
            click_action(screen, 4)
            screen.see(f'rebuilt-{count}', lambda im: (
                task_color(im, screen, 1, MINIMIZED)
                and task_icon(im, screen, 0, 'terminal')
                and task_icon(im, screen, 1, 'editor')))
            assert guest.text().count(PUBLISHED) == 1

        task_click(screen, 1)
        screen.see('same-editor-restored', lambda im: active_origin(im, EDITOR) == (x, y)
                   and retained(im) and task_color(im, screen, 1, BLUE))
        # Maximize, verify the frame stops above the reserved panel, then restore.
        screen.move(x + 74, y - 18)
        for _ in range(2):
            mouse(guest, button(True), display=1)
            mouse(guest, button(False), display=1)
        screen.see('maximized-to-panel', lambda im: pixel(im, 6, 30) == EDITOR
                   and pixel(im, 700, screen.top - 6) == bytes.fromhex('262930')
                   and task_color(im, screen, 1, BLUE))
        screen.move(70, 15)
        for _ in range(2):
            mouse(guest, button(True), display=1)
            mouse(guest, button(False), display=1)
        screen.see('normal-editor-bounds', lambda im: active_origin(im, EDITOR) == (x, y)
                   and retained(im))

        type_text(guest, '!')
        screen.chord('ctrl', 's')
        type_text(guest, f'/home/{ALICE[0]}/m36a-editor\n')
        screen.see('editor-saved', lambda im:
                   region(im, x + 5, y - 22, 155, 15) != region(before, x + 5, y - 22, 155, 15))

        for name in ('terminal', 'teal-demo', 'editor'):
            row = screen.search(name.replace('-', ' '), ICONS[name])
            screen.click(423, row + 16)
            screen.close_menu()
        screen.quick([ICONS[name] for name in ('terminal', 'teal-demo', 'editor')])
        screen.click(118, screen.top + 14)
        screen.move(786, screen.top - 20)
        screen.see('teal-open', lambda im: task_icon(im, screen, 2, 'teal-demo', 3))

        quick_click(guest, screen, 1, release=2)
        screen.quick([ICONS[name] for name in ('terminal', 'teal-demo', 'editor')], 'cross-release')
        quick_click(guest, screen, 1)
        screen.see('unpinned-window-remains', lambda im: (
            artwork(im, 78, screen.top + 3, ICONS['terminal'])
            and artwork(im, 106, screen.top + 3, ICONS['editor'])
            and task_icon(im, screen, 2, 'teal-demo', 2)
            and pixel(im, task_left(3, 2) + 40, screen.top + 22) == bytes.fromhex('262930')))

        state = data_snapshot(disk, output, 'before-role-probe.img', guest)
        assert read_file(state, ROLE_MARKER, missing_ok=True) is None, 'stale role-denial marker'
        task_click(screen, 0, 2)
        type_text(guest, f'/bin/desktop-shell || write {ROLE_MARKER} {ROLE_DENIED.decode()}\n')
        wait_for_role_denial(disk, output, guest)
        assert guest.text().count(STARTED) == 3
        screen.see('ordinary-launch-cannot-replace-shell', lambda im:
                   task_color(im, screen, 0, BLUE, 2) and task_icon(im, screen, 2, 'teal-demo', 2))

        open_actions(screen)
        click_action(screen, 1)
        guest.wait(GREETER, count=2)
        state = data_snapshot(disk, output, 'after-logout.img', guest)
        assert read_file(state, ROLE_MARKER) == ROLE_DENIED
        assert read_file(state, 'm36a-editor') == (DOCUMENT + '!').encode()
        saved = json.loads(read_file(state, 'etc/launcher.jsonc'))
        assert saved['quick_launch'] == ['/usr/launcher/terminal.jsonc',
                                         '/usr/launcher/editor.jsonc']
        ids = [int(pid) for pid in re.findall(SHELL_PID, guest.text())]
        compositor = [int(pid) for pid in re.findall(COMPOSITOR_PID, guest.text())]
        assert len(ids) == 2 and len(set(ids)) == 2, ids
        assert len(compositor) == 1 and compositor[0] not in ids, compositor
        print(f'{accel}: compositor PID {compositor[0]} retained across shell PIDs {ids}', flush=True)

        sign_in(guest, *ALICE, 1001, 2)
        screen = Launcher(guest, find_row=True)
        close_welcome(guest, screen, 'welcome-after-logout')
        screen.quick([ICONS['terminal'], ICONS['editor']], 'same-account-saved-order')
        screen.see('previous-session-tasks-retired', lambda im: pixel(im, 210, screen.top + 22)
                   == bytes.fromhex('262930'))
        open_actions(screen)
        click_action(screen, 3)
        expect_reset(guest, GREETER, 3)

        # The restarted system grants a fresh shell to a different account.
        # The login counters from before the machine restart remain in serial.
        sign_in(guest, *OWNER, 1000, 3)
        screen = Launcher(guest, find_row=True)
        close_welcome(guest, screen, 'owner-welcome')
        screen.see('owner-quick-launch-independent', lambda im: pixel(im, 90, screen.top + 14)
                   == bytes.fromhex('262930'))
        open_actions(screen)
        click_action(screen, 2)
        expect_off(guest)
    print(f'{accel}: startup version, Security across shell replacement, task icons, window state, '
          'Quick Launch, role denial, session retirement, reboot and shutdown passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    run(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)


if __name__ == '__main__':
    main()
