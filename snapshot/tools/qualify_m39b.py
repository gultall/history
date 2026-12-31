#!/usr/bin/env python3
"""Exercise shared dialogs on an installed Gultall guest."""
import argparse
import json
import time
from pathlib import Path

from m36_launcher import ACTIVE, active_origin, launcher
from m36i_graphics import CANVAS, RED, WHITE, paint_origin
from qualify_m16 import pixel
from qualify_m34c import origins
from qualify_m12c import label_pixels
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot, data_snapshot
from qualify_m36a import close_welcome
from qualify_m36d import face
from qualify_m37a_administrator import command
from qualify_m38a import BAR as MONITOR_BAR, monitor
from qualify_m39a import (
    BASE, PROPS_SIZE, SIZE, CurrentFind, Manager, dialog_active, editor_origin, launch_terminal,
    read_file, seed,
    wait_dialog, wait_file,
)

PICKER = (650, 390)
FOLDER_PICKER = (440, 340)


def locate(screen, parent, parent_size, label, size=PICKER):
    return wait_dialog(screen, parent, parent_size, size, label)


def click(screen, origin, x, y):
    screen.click(origin[0] + x, origin[1] + y)


def enter(screen, text):
    type_text(screen.guest, text)
    screen.key('ret')


def editor(screen, disk, output):
    guest = screen.guest
    terminal = active_application(screen, (512, 288), 'editor-terminal')
    command(guest, 'mkdir ~/m39b && write ~/m39b/source.txt source && editor')
    image = screen.see('editor-started', lambda im: editor_origin(im) is not None)
    parent = editor_origin(image)
    size = (512, 288)
    screen.chord('ctrl', 'o')
    picker = locate(screen, parent, size, 'editor-open')
    # Home contains the shell directory, etc, M39a fixtures and our folder.
    click(screen, picker, 200, 145)
    click(screen, picker, 490, 365)
    # Back returns to Home and Forward restores the browsed folder.
    icon_pixel = (picker[0] + 136, picker[1] + 73)
    document = bytes.fromhex('dce9f8')
    screen.see('editor-browsed-folder', lambda im: pixel(im, *icon_pixel) == document)
    click(screen, picker, 23, 22)
    screen.see('editor-back-home', lambda im: pixel(im, *icon_pixel) != document)
    click(screen, picker, 62, 22)
    screen.see('editor-forward-folder', lambda im: pixel(im, *icon_pixel) == document)
    # The only directory entry is source.txt. Select its row, then Open.
    click(screen, picker, 200, 76)
    click(screen, picker, 490, 365)
    screen.see('editor-open-completed', lambda im: editor_origin(im) == parent)
    type_text(guest, 'edited-')
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-save-as')
    enter(screen, '~/m39b/copy.txt')
    screen.see('editor-save-completed', lambda im: editor_origin(im) == parent)
    wait_file(guest, disk, output, '/home/alice/m39b/copy.txt', b'edited-source')

    # Save a new document using the first-save picker and a home-relative path.
    screen.chord('ctrl', 'n')
    type_text(guest, 'first save')
    screen.chord('ctrl', 's')
    locate(screen, parent, size, 'editor-first-save')
    enter(screen, '~/m39b/first.txt')
    wait_file(guest, disk, output, '/home/alice/m39b/first.txt', b'first save')
    screen.chord('ctrl', 'o')
    picker = locate(screen, parent, size, 'editor-home-relative-open')
    click(screen, picker, 200, 310)
    enter(screen, '~/m39b/copy.txt')
    screen.see('editor-home-relative-opened', lambda im: editor_origin(im) == parent)

    type_text(guest, 'again-')
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-overwrite-picker')
    screen.key('ret')  # Existing basename.
    screen.see('editor-overwrite', lambda im: dialog_active(im, picker, PICKER)
               and im[2].count(bytes.fromhex('ae7818')) > 50)
    screen.key('esc')  # Dismiss overwrite.
    screen.key('esc')  # Cancel picker.
    screen.see('editor-overwrite-cancelled', lambda im: editor_origin(im) == parent)
    wait_file(guest, disk, output, '/home/alice/m39b/copy.txt', b'edited-source')

    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-shift-overwrite-picker')
    guest.key('shift', True, display=1)
    screen.key('ret')  # Existing basename while Shift is held.
    screen.see('editor-shift-overwrite', lambda im: dialog_active(im, picker, PICKER)
               and im[2].count(bytes.fromhex('ae7818')) > 50)
    guest.key('shift', False, display=1)  # Release Shift while question is visible.
    screen.key('esc')  # Dismiss overwrite.
    screen.see('editor-shift-dismissed', lambda im: dialog_active(im, picker, PICKER)
               and im[2].count(bytes.fromhex('ae7818')) < 50)
    enter(screen, 'lower.txt')
    screen.see('editor-shift-saved', lambda im: editor_origin(im) == parent)
    wait_file(guest, disk, output, '/home/alice/m39b/lower.txt', b'again-edited-source')
    wait_file(guest, disk, output, '/home/alice/m39b/copy.txt', b'edited-source')

    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-confirm-picker')
    enter(screen, 'copy.txt')
    screen.see('editor-confirm-overwrite', lambda im: dialog_active(im, picker, PICKER)
               and im[2].count(bytes.fromhex('ae7818')) > 50)
    screen.key('left')
    screen.key('ret')
    wait_file(guest, disk, output, '/home/alice/m39b/copy.txt', b'again-edited-source')

    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-denied-picker')
    enter(screen, BASE + '/notes with spaces.TXT')
    screen.see('editor-denied-overwrite', lambda im: dialog_active(im, picker, PICKER)
               and im[2].count(bytes.fromhex('ae7818')) > 50)
    screen.key('left')
    screen.key('ret')
    locate(screen, parent, size, 'editor-save-denied', size=(448, 112))
    screen.key('esc')
    wait_file(guest, disk, output, BASE + '/notes with spaces.TXT', b'First note from M39a\n')
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    for attempt in range(2):
        command(guest, 'cat ~/m39b/copy.txt > ~/m39b-shell')
        try:
            wait_file(guest, disk, output, '/home/alice/m39b-shell', b'again-edited-source')
        except AssertionError:
            if attempt:
                raise
            guest.capture('editor-shell-first-readback', display=1)
            print('Retrying the shell readback after Terminal input loss.', flush=True)
            terminal_focus(screen, terminal)
        else:
            break
    command(guest, 'fetch > ~/m39b-fetch && cat /sys/summary > ~/m39b-summary && '
            'write ~/m39b-ready yes')
    witness = wait_file(guest, disk, output, '/home/alice/m39b-ready', b'yes')
    fetch = read_file(witness, '/home/alice/m39b-fetch')
    summary = read_file(witness, '/home/alice/m39b-summary')
    assert b'0.39.2' in fetch and json.loads(summary)['kernel_release'] == '0.39.2'
    (output / 'fetch.txt').write_bytes(fetch)
    (output / 'sys-summary.json').write_bytes(summary)


def active_application(screen, size, name):
    width, _ = size

    def position(im):
        for x, y in [(x, min(y, im[1] - 44 - size[1] - 5)) for x, y in origins()] + origins():
            if not (1 <= x < im[0] - 100 and 24 <= y < im[1]):
                continue
            if x + width < im[0]:
                if dialog_active(im, (x, y), size):
                    return x, y
            elif (pixel(im, x + 100, y - 24) == ACTIVE
                  and pixel(im, x - 1, y - 24) == bytes.fromhex('25364c')):
                # Cascade placement can put the right edge beyond scanout.
                return x, y
        return None

    return position(screen.see(name, lambda im: position(im) is not None))


def terminal_focus(screen, terminal):
    screen.see('terminal-focus-restored',
               lambda im: dialog_active(im, terminal, (512, 288)))
    # Wait for the guest shell to resume input after its foreground app exits.
    time.sleep(1)


def open_path(screen, parent, size, label, path):
    picker = locate(screen, parent, size, label)
    click(screen, picker, 200, 310)
    enter(screen, path)
    screen.see(label + '-closed', lambda im: not dialog_active(im, picker, PICKER))


def paint(screen, _disk, _output):
    guest = screen.guest
    command(guest, 'paint')
    parent = paint_origin(screen.see('paint-open', paint_origin))
    size = (640, 420)
    x, y = parent
    cx, cy = x + CANVAS[0], y + CANVAS[1]
    screen.click(x + 50, y + 66)
    screen.drag(cx + 20, cy + 25, cx + 132, cy + 25)
    screen.move(786, 542)
    at = (cx + 75, cy + 25)
    screen.check('paint-stroke', (*at, RED))
    for close in (False, True):
        screen.chord('ctrl', 'n')
        name = 'paint-new-close' if close else 'paint-new-escape'
        box = locate(screen, parent, size, name, (448, 112))
        if close:
            click(screen, box, 434, -13)
        else:
            screen.key('esc')
        screen.see(name + '-preserved', lambda im:
                   paint_origin(im) == parent and pixel(im, *at) == RED)
    screen.chord('ctrl', 's')
    locate(screen, parent, size, 'paint-save')
    enter(screen, '~/m39b-paint.png')
    screen.see('paint-save-dismissed', lambda im: paint_origin(im) == parent)
    screen.chord('ctrl', 'n')
    locate(screen, parent, size, 'paint-new-discard', (448, 112))
    screen.key('left')
    screen.key('ret')
    screen.see('paint-new-blank', lambda im:
               paint_origin(im) == parent and pixel(im, *at) == WHITE)
    screen.chord('ctrl', 'o')
    open_path(screen, parent, size, 'paint-open-picker', '~/m39b-paint.png')
    screen.see('paint-reopened', lambda im: pixel(im, *at) == RED)
    screen.chord('alt', 'f4')


def find(screen, _disk, _output):
    view = CurrentFind(screen)
    parent = (view.x, view.y)
    size = (688, 346)
    view.field(16, BASE + '/records/alpha')
    view.field(40, 'duplicate.txt')
    view.click(526, 16)
    picker = locate(screen, parent, size, 'find-browse-cancel', FOLDER_PICKER)
    screen.key('esc')
    view.front()
    view.click(225, 40)
    screen.key('ret')
    view.wait_rows('find-retained-root', 1)

    view.click(526, 16)
    picker = locate(screen, parent, size, 'find-browse-success', FOLDER_PICKER)
    click(screen, picker, 102, 22)  # One level up, alpha -> records.
    click(screen, picker, 280, 315)
    view.front()
    view.click(225, 40)
    screen.key('ret')
    view.wait_rows('find-selected-root', 2)

    view.click(526, 16)
    picker = locate(screen, parent, size, 'find-browse-beta', FOLDER_PICKER)
    # Click directly on the "beta" label (row 1 under ancestors m39a, records).
    click(screen, picker, 70, 191)
    click(screen, picker, 280, 315)
    view.front()
    view.click(225, 40)
    screen.key('ret')
    view.wait_rows('find-selected-beta', 1)
    screen.chord('alt', 'f4')


def viewers(screen, disk, output):
    guest = screen.guest
    terminal = active_application(screen, (512, 288), 'viewer-terminal')
    command(guest, 'image-viewer')
    size = (624, 420)
    parent = active_application(screen, size, 'image-viewer-started')
    screen.chord('ctrl', 'o')
    open_path(screen, parent, size, 'image-viewer-picker', BASE + '/photo with spaces.JPG')
    def image_displayed(im):
        red, green, blue = pixel(im, parent[0] + 250, parent[1] + 135)
        return red > 200 and 40 < green < 100 and blue < 60
    screen.see('image-viewer-rendered', image_displayed)
    screen.chord('alt', 'f4')

    terminal_focus(screen, terminal)
    command(guest, 'font-viewer')
    size = (704, 455)
    parent = active_application(screen, size, 'font-viewer-started')
    screen.chord('ctrl', 'o')
    open_path(screen, parent, size, 'font-viewer-picker', '/usr/fonts/Inter-Regular.ttf')
    screen.see('font-viewer-opened', lambda im: face(im, parent, 'Inter-Regular.ttf'))
    screen.chord('alt', 'f4')

    terminal_focus(screen, terminal)
    command(guest, 'json-editor')
    size = (674, 400)
    parent = active_application(screen, size, 'json-editor-started')
    screen.chord('ctrl', 'o')
    open_path(screen, parent, size, 'json-editor-picker', BASE + '/settings.jsonc')
    screen.chord('ctrl', 'shift', 's')
    locate(screen, parent, size, 'json-editor-save-as')
    enter(screen, '~/m39b-json-copy.jsonc')
    wait_file(guest, disk, output, '/home/alice/m39b-json-copy.jsonc', b'{"candidate":42}\n')
    screen.chord('alt', 'f4')


def appearance(screen, disk, output):
    guest = screen.guest
    command(guest, 'appearance')
    size = (522, 308)
    parent = active_application(screen, size, 'appearance-started')
    click(screen, parent, 54, 56)
    for x, y, label, path in (
        (324, 80, 'wallpaper', '/usr/share/wallpapers/granite-lake.jpg'),
        (459, 177, 'menu-icon', '/usr/images/launcher/screenshot.png'),
        (459, 230, 'interface-font', '/usr/fonts/Inter-Regular.ttf'),
    ):
        click(screen, parent, x, y)
        open_path(screen, parent, size, f'appearance-{label}-picker', path)
    click(screen, parent, 100, 289)
    screen.see('appearance-applied', lambda im: dialog_active(im, parent, size))
    screen.chord('alt', 'f4')
    # The picker edits the draft and Apply publishes the native preferences.
    names = (b'granite-lake.jpg', b'screenshot.png', b'Inter-Regular.ttf')
    deadline = time.monotonic() + 8
    while True:
        data = data_snapshot(disk, output, 'appearance-witness.ext4', guest)
        preferences = read_file(data, '/home/alice/etc/desktop.jsonc', missing_ok=True)
        if preferences is not None and all(name in preferences for name in names):
            break
        assert time.monotonic() < deadline, preferences
        time.sleep(.15)
    (output / 'appearance.jsonc').write_bytes(preferences)


def manager(screen, disk, output):
    guest = screen.guest
    view = Manager(screen)
    view.go(BASE, 8, 'manager-entries')
    view.context(6, 'copy')
    picker = locate(screen, (view.x, view.y), SIZE, 'manager-copy', FOLDER_PICKER)
    # Click directly on the "backup" label (row 1 under ancestor m39a).
    click(screen, picker, 70, 168)
    click(screen, picker, 280, 315)
    wait_file(guest, disk, output, BASE + '/backup/settings.jsonc', b'{"candidate":42}\n')

    view.context(7, 'move')
    picker = locate(screen, (view.x, view.y), SIZE, 'manager-move', FOLDER_PICKER)
    click(screen, picker, 70, 168)
    click(screen, picker, 280, 315)
    data = wait_file(guest, disk, output, BASE + '/backup/unknown.zzz', b'unknown\n')
    assert read_file(data, BASE + '/unknown.zzz', missing_ok=True) is None

    view.properties(0, folder=True)
    view.props(270, 21)
    view.props(61, 115)
    picker = locate(screen, (view.x, view.y), SIZE, 'manager-folder-image')
    click(screen, picker, 202, 99)  # cover.png, below the existing manifest.
    click(screen, picker, 490, 365)
    view.property_origin = locate(screen, (view.x, view.y), SIZE, 'manager-folder-preview', PROPS_SIZE)
    view.props(495, 426)
    screen.chord('alt', 'f4')
    view.icon(0, bytes.fromhex('d82391'), 'manager-local-icon-rendered')
    screen.chord('alt', 'f4')


def resource_monitor(screen, disk, output):
    guest = screen.guest
    terminal = active_application(screen, (512, 288), 'monitor-terminal')
    x, y = parent = monitor(guest, screen)
    size = (632, 368)
    screen.click(x + 130, y + 37)  # Processes.
    screen.chord('alt', 'tab')
    terminal_focus(screen, terminal)
    command(guest, 'dmesg -w > ~/monitor-klog &')
    time.sleep(.5)
    command(guest, 'cat /sys/processes > ~/monitor-before && write ~/monitor-ready yes')
    witness = wait_file(guest, disk, output, '/home/alice/monitor-ready', b'yes')
    before = json.loads(read_file(witness, '/home/alice/monitor-before'))
    process = next(row for row in before['processes'] if row['name'] == 'dmesg')
    assert process['can_terminate']
    screen.chord('alt', 'tab')
    screen.see('monitor-processes-focused', lambda im: active_origin(im, MONITOR_BAR) == parent)
    time.sleep(1.8)  # Shell helpers leave the sampled table before PID sort.
    screen.click(x + 280, y + 75)
    screen.click(x + 280, y + 75)
    screen.click(x + 80, y + 101)

    screen.key('delete')
    locate(screen, parent, size, 'monitor-end-default', (448, 156))
    screen.key('ret')
    screen.see('monitor-default-cancelled', lambda im: active_origin(im, MONITOR_BAR) == parent)
    screen.key('delete')
    locate(screen, parent, size, 'monitor-end-confirm', (448, 156))
    screen.key('left')
    screen.key('ret')
    screen.see('monitor-end-dismissed', lambda im: active_origin(im, MONITOR_BAR) == parent)
    screen.chord('alt', 'tab')
    terminal_focus(screen, terminal)
    command(guest, 'cat /sys/processes > ~/monitor-after && write ~/monitor-ended yes')
    witness = wait_file(guest, disk, output, '/home/alice/monitor-ended', b'yes')
    after = json.loads(read_file(witness, '/home/alice/monitor-after'))
    assert all(row['pid'] != process['pid'] for row in after['processes'])
    (output / 'terminated-pid.txt').write_text(f'{process["pid"]}\n')


WORKFLOWS = {
    'editor': editor,
    'paint': paint,
    'find': find,
    'viewers': viewers,
    'appearance': appearance,
    'manager': manager,
    'resource-monitor': resource_monitor,
}


def qualify(args, output, name):
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    seed(disk, output, False)
    with boot(disk, output, 'desktop', args.accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 39b', 181)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        if name not in ('find', 'manager'):
            launch_terminal(screen)
        try:
            WORKFLOWS[name](screen, disk, output)
        except (AssertionError, ValueError):
            guest.capture(f'{name}-failure', display=1)
            raise
        print(f'M39b {name}: passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--workflow', choices=('all', *WORKFLOWS), default='all')
    args = parser.parse_args()
    output = args.output.resolve()
    if args.workflow == 'all':
        for name in WORKFLOWS:
            qualify(args, output / name, name)
    else:
        qualify(args, output, args.workflow)


if __name__ == '__main__':
    main()
