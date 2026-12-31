#!/usr/bin/env python3
"""Exercise M40a desktop and Trash interactions in an installed guest."""

import argparse
import json
from pathlib import Path
import subprocess
import time

import disk_layout
from m36_launcher import TEAL, launcher
from gultall import acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import opaque_points, replace_partition
from qualify_m34d import click_action, data_snapshot, open_actions
from qualify_m36a import ALICE, OWNER, close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import (
    BLUE, Manager, SIZE, dialog_active, editor_origin, launch_terminal, read_file, wait_file,
)
from qualify_m39b import FOLDER_PICKER, active_application, locate
from qualify_m39f import secondary_fixture


def click(screen, point, key='left', count=1):
    screen.move(*point)
    for _ in range(count):
        mouse(screen.guest, button(True, key), display=screen.display)
        mouse(screen.guest, button(False, key), display=screen.display)
        time.sleep(.07)


def drag(screen, source, target):
    screen.move(*source)
    mouse(screen.guest, button(True), display=screen.display)
    screen.move(*target)
    mouse(screen.guest, button(False), display=screen.display)


def trash(screen):
    click(screen, (60, 31), count=2)
    origin = active_application(screen, SIZE, 'trash-view')
    x, y = origin
    screen.see('trash-menu-bar', lambda im: pixel(im, x + 100, y + 23) == bytes.fromhex('545d6c'))
    return origin


def restore_first(screen, origin):
    x, y = origin
    click(screen, (x + 150, y + 72), 'right')
    time.sleep(.15)
    screen.key('ret')


def resize_left(screen, manager):
    drag(screen, (manager.x + 165, manager.y - 20), (190, 35))
    return Manager(screen, launch=False)


def select_row(manager, index):
    manager.row(index)
    _, y = manager.row_point(index)
    manager.screen.see('item-selected', lambda im:
                       pixel(im, manager.x + 585, manager.y + y) == BLUE)


def verify_app_context(screen, disk, output):
    def context():
        icon = opaque_points(Path(__file__).resolve().parents[1] / 'config/icons/terminal.png')
        row = screen.search('terminal', icon, 'program-result') + 3
        click(screen, (276, row), 'right')
        screen.see('program-context', lambda im: pixel(im, 300, row) == bytes.fromhex('5c7492'))
        return row

    row = context()
    screen.click(320, row + 14)
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        data = data_snapshot(disk, output, 'terminal-shortcut.ext4', screen.guest)
        value = read_file(data, '/home/alice/Desktop/Terminal.gultall-shortcut.jsonc', missing_ok=True)
        if value:
            assert bytes.fromhex(json.loads(value)['application']) == b'/usr/launcher/terminal.jsonc'
            break
        time.sleep(.2)
    else:
        raise AssertionError('application shortcut was not published')
    row = context()
    screen.click(320, row + 40)
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        data = data_snapshot(disk, output, 'quick-launch.ext4', screen.guest)
        value = read_file(data, '/home/alice/etc/launcher.jsonc', missing_ok=True)
        if value and '/usr/launcher/terminal.jsonc' in json.loads(value)['quick_launch']:
            break
        time.sleep(.2)
    else:
        raise AssertionError('Terminal was not pinned')

    click(screen, (60, 244), count=2)
    screen.see('application-shortcut-launch', lambda im: im[2].count(bytes(3)) > 18000)
    # Leave through the launched shell so this check exercises shortcut
    # activation independently of Terminal's asynchronous Alt+F4 teardown.
    time.sleep(.5)
    command(screen.guest, 'exit')
    screen.see('application-shortcut-closed', lambda im: im[2].count(bytes(3)) <= 18000)


def trash_records(image):
    def children(path):
        out = subprocess.check_output(['debugfs', '-R', f'ls -p {path}', image],
                                      text=True, stderr=subprocess.DEVNULL)
        return [line.split('/')[5] for line in out.splitlines() if line.startswith('/')]
    records = []
    for owner in children('/.trash'):
        if owner in ('', '.', '..'):
            continue
        path = f'/.trash/{owner}'
        for name in children(path):
            if name.startswith('item-') and 'data' in children(f'{path}/{name}'):
                records.append(name)
    return records


def wait_trash_records(screen, disk, output, count):
    deadline = time.monotonic() + 10
    actual = None
    while time.monotonic() < deadline:
        snapshot = data_snapshot(disk, output, 'trash-records.ext4', screen.guest)
        actual = len(trash_records(snapshot))
        if actual == count:
            return
        time.sleep(.25)
    raise AssertionError(f'expected {count} Trash records, found {actual}')


def trash_controls(screen, disk, output):
    guest = screen.guest
    launch_terminal(screen)
    command(guest, 'mkdir ~/delete-tests && write ~/delete-tests/temporary trash-me')
    wait_file(guest, disk, output, '/home/alice/delete-tests/temporary', b'trash-me')
    screen.chord('alt', 'f4')

    for shift in (False, True):
        if shift:
            launch_terminal(screen)
            command(guest, 'write ~/delete-tests/temporary trash-me-again')
            wait_file(guest, disk, output, '/home/alice/delete-tests/temporary', b'trash-me-again')
            screen.chord('alt', 'f4')
        manager = resize_left(screen, Manager(screen))
        manager.go('/home/alice/delete-tests', 1, 'test-delete-source')
        select_row(manager, 0)
        if not shift:
            screen.chord('shift', 'delete')
            locate(screen, (manager.x, manager.y), SIZE, 'shift-delete-confirms', size=(448, 156))
            screen.key('esc')
            wait_file(guest, disk, output, '/home/alice/delete-tests/temporary', b'trash-me')
        screen.key('delete')
        wait_trash_records(screen, disk, output, 1)
        screen.chord('alt', 'f4')
        origin = trash(screen)
        def empty():
            x, y = origin
            screen.click(x + 25, y + 12)
            screen.see('trash-empty-menu', lambda im: pixel(im, x + 12, y + 30) != pixel(im, x + 145, y + 30))
            screen.click(x + 35, y + 36)

        if shift:
            guest.key('shift', True, display=screen.display)
            empty()
            guest.key('shift', False, display=screen.display)
        else:
            empty()
            locate(screen, origin, SIZE, 'empty-trash-confirm', size=(448, 112))
            screen.key('esc')
            wait_trash_records(screen, disk, output, 1)
            empty()
            x, y = locate(screen, origin, SIZE, 'empty-trash-confirm-again', size=(448, 112))
            screen.click(x + 172, y + 87)
        wait_trash_records(screen, disk, output, 0)
        screen.chord('alt', 'f4')


def folder_shortcut(screen, disk, output):
    guest = screen.guest
    launch_terminal(screen)
    preference = json.dumps({'folder_actions_on_double_click': 'always'})
    recipe = json.dumps({'actions': [
        {'name': 'Record', 'command': '/bin/write',
         'args': ['/home/alice/folder-action-ran', 'ran'], 'default': True},
    ]})
    command(guest, "mkdir ~/action-folder && write ~/action-folder/document ordinary && "
            f"write ~/etc/file-manager.jsonc '{preference}' && "
            f"write ~/action-folder/.folder.jsonc '{recipe}' && "
            "ln -s /home/alice/action-folder ~/Desktop/Folder && write ~/folder-ready yes")
    wait_file(guest, disk, output, '/home/alice/folder-ready', b'yes')
    screen.chord('alt', 'f4')
    screen.see('folder-shortcut-ready', lambda im: pixel(im, 60, 247) == bytes.fromhex('e8b74e'))
    click(screen, (60, 244), count=2)
    try:
        wait_file(guest, disk, output, '/home/alice/folder-action-ran', b'ran')
    finally:
        guest.capture('folder-action-clicked', display=screen.display)
    click(screen, (60, 244), 'right')
    screen.click(100, 244 + 26 + 13)
    Manager(screen, launch=False).wait_rows('shortcut-open-contents', 1)
    screen.chord('alt', 'f4')

    click(screen, (615, 100), 'right')
    screen.click(652, 100 + 2 * 26 + 13)
    screen.see('shell-action-choices', lambda im: pixel(im, 610, 100) == bytes.fromhex('5c7492'))
    screen.click(652, 100 + 26 + 13)
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        data = data_snapshot(disk, output, 'shell-action.ext4', guest)
        value = read_file(data, '/home/alice/Desktop/Restart.gultall-shortcut.jsonc', missing_ok=True)
        if value and json.loads(value)['action'] == '2':
            return
        time.sleep(.2)
    raise AssertionError('Restart shortcut was not published')


def appearance(screen, disk, output):
    click(screen, (615, 100), 'right')
    screen.click(652, 100 + 3 * 26 + 13)
    width, height = 522, 352
    x, y = active_application(screen, (width, height), 'appearance')
    if x + width >= screen.width or y + height >= screen.top:
        drag(screen, (x + 150, y - 20), (200, 72))
        x, y = 50, 92
        screen.see('appearance-in-view', lambda im: dialog_active(im, (x, y), (width, height)))
    screen.click(x + 33, y + 274)
    screen.click(x + 73, y + height - 20)
    screen.see('trash-hidden', lambda im: pixel(im, 60, 31) == TEAL)
    snapshot = data_snapshot(disk, output, 'appearance-prefs.ext4', screen.guest)
    opts = json.loads(read_file(snapshot, '/home/alice/etc/desktop.jsonc'))['desktopAppearance']
    assert [opts[key] for key in ('showTrash', 'showHome', 'showFilesystem')] == [False, True, True]
    screen.chord('alt', 'f4')


def profile_preferences(screen, disk, output):
    guest = screen.guest
    appearance(screen, disk, output)
    open_actions(screen)
    click_action(screen, 1)
    sign_in(guest, *OWNER, 1000, 1)
    other = launcher(guest)
    close_welcome(guest, other, 'other-account')
    other.see('other-profile-defaults', lambda im: pixel(im, 60, 31) != TEAL)
    snapshot = data_snapshot(disk, output, 'final-data.ext4', guest)
    other_shortcut = f'/home/{OWNER[0]}/Desktop/Terminal.gultall-shortcut.jsonc'
    assert read_file(snapshot, other_shortcut, missing_ok=True) is None
    open_actions(other)
    click_action(other, 1)
    sign_in(guest, *ALICE, 1001, 2)
    again = launcher(guest)
    close_welcome(guest, again, 'owner-profile-returned')
    again.see('layout-persisted', lambda im: pixel(im, 60, 31) == TEAL and pixel(im, 250, 136) != TEAL)
    click(again, (250, 136), 'right')
    again.click(335, 136 + 26 + 13)
    wait_trash_records(again, disk, output, 1)
    again.see('shortcut-removed', lambda im: pixel(im, 250, 136) == TEAL)
    wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', b'occupied')
    assert 'USER_FAULT' not in guest.text() and 'FATAL' not in guest.text()


def mounted_volume(screen, disk, secondary, output):
    guest = screen.guest
    launch_terminal(screen)
    command(guest, "disk mount /dev/vd1p1 /mnt/secondary && write ~/volume-ready ready")
    try:
        wait_file(guest, disk, output, '/home/alice/volume-ready', b'ready')
    finally:
        guest.capture('secondary-mounted-command', display=screen.display)
    screen.chord('alt', 'f4')
    manager = resize_left(screen, Manager(screen))
    manager.go('/mnt/secondary', 6, 'foreign-source')
    select_row(manager, 1)
    screen.key('delete')
    wait_trash_records(screen, secondary, output, 1)
    screen.chord('alt', 'f4')

    origin = trash(screen)
    x, y = origin

    def has_item(image):
        return pixel(image, x + 125, y + 61) != pixel(image, x + 125, y + 102)

    screen.see('mounted-trash-item', has_item)
    launch_terminal(screen)
    command(guest, "disk unmount /dev/vd1p1 && write ~/detached yes")
    wait_file(guest, disk, output, '/home/alice/detached', b'yes')
    screen.chord('alt', 'f4')
    screen.see('unmounted-trash-empty', lambda im: not has_item(im))
    launch_terminal(screen)
    command(guest, "disk mount /dev/vd1p1 /mnt/reattached && write ~/reattached yes")
    wait_file(guest, disk, output, '/home/alice/reattached', b'yes')
    screen.chord('alt', 'f4')
    screen.see('reattached-trash-item', has_item)
    restore_first(screen, origin)
    wait_trash_records(screen, secondary, output, 0)
    saved = data_snapshot(secondary, output, 'reattached.ext4', guest)
    assert read_file(saved, '/empty-attr') == b'E' * 4100
    print('foreign ext4 provisioned Trash, hid detached entries, and restored to a new mount path')


def forbid_trash_setup(image, output):
    volume = output / 'secondary.ext4'
    native_acl = 'trusted.gultall.acl'
    root_acl = output / 'root-acl'
    child_acl = output / 'child-acl'
    root_acl.write_bytes(acl_value(True, 0o755))
    witness = output / 'foreign-witness'
    witness.write_bytes(b'foreign data')

    def edit(command):
        subprocess.run(['debugfs', '-w', '-R', command, volume], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

    edit(f'ea_get -f {child_acl} / {native_acl}')
    edit(f'ea_set -f {root_acl} / {native_acl}')
    edit('mkdir /work')
    edit(f'ea_set -f {child_acl} /work {native_acl}')
    edit(f'write {witness} /work/witness')
    with image.open('rb') as disk:
        partition, = disk_layout.read_layout(disk).parts
    replace_partition(image, partition, volume)


def denied_volume(screen, disk, secondary, output):
    guest = screen.guest
    launch_terminal(screen)
    command(guest, "disk mount /dev/vd1p1 /mnt/secondary && write ~/volume-ready ready")
    wait_file(guest, disk, output, '/home/alice/volume-ready', b'ready')
    screen.chord('alt', 'f4')
    manager = resize_left(screen, Manager(screen))
    manager.go('/mnt/secondary/work', 1, 'denied-source')
    select_row(manager, 0)
    screen.key('delete')
    origin = manager.x, manager.y
    x, y = locate(screen, origin, SIZE, 'trash-unavailable', size=(448, 134))
    screen.click(x + 172, y + 109)
    locate(screen, origin, SIZE, 'separate-permanent-delete-confirmation', size=(448, 156))
    screen.key('esc')
    saved = data_snapshot(secondary, output, 'denied.ext4', guest)
    assert read_file(saved, '/work/witness') == b'foreign data'
    screen.chord('shift', 'delete')
    x, y = locate(screen, origin, SIZE, 'confirm-foreign-permanent-delete', size=(448, 156))
    screen.click(x + 172, y + 131)
    wait_file(guest, secondary, output, '/work/witness', None)
    print('foreign root denied Trash provisioning, and permanent deletion required separate confirmation')


def fill_volume(image, output):
    volume = output / 'secondary.ext4'

    def free_blocks():
        stats = subprocess.check_output(['debugfs', '-R', 'stats', volume], text=True,
                                        stderr=subprocess.DEVNULL)
        return int(next(line.split(':')[1] for line in stats.splitlines()
                        if line.startswith('Free blocks:')))

    empty = output / 'empty-filler'
    empty.touch()
    for instruction in (f'write {empty} /filler', f'fallocate /filler 0 {free_blocks() - 65}'):
        subprocess.run(['debugfs', '-w', '-R', instruction, volume], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    assert 0 < free_blocks() <= 64
    with image.open('rb') as disk:
        partition, = disk_layout.read_layout(disk).parts
    replace_partition(image, partition, volume)


def full_volume(screen, disk, secondary, output):
    guest = screen.guest
    launch_terminal(screen)
    command(guest, 'disk mount /dev/vd1p1 /mnt/secondary && mkdir ~/restore-test && '
            'cp /bin/editor ~/restore-test/item && write ~/restore-ready yes')
    before = wait_file(guest, disk, output, '/home/alice/restore-ready', b'yes')
    expected = read_file(before, '/home/alice/restore-test/item')
    assert len(expected) > 64 * 4096
    screen.chord('alt', 'f4')

    manager = resize_left(screen, Manager(screen))
    manager.go('/home/alice/restore-test', 1, 'large-restore-source')
    select_row(manager, 0)
    screen.key('delete')
    wait_trash_records(screen, disk, output, 1)
    screen.chord('alt', 'f4')

    launch_terminal(screen)
    command(guest, 'write ~/restore-test/item occupied')
    wait_file(guest, disk, output, '/home/alice/restore-test/item', b'occupied')
    screen.chord('alt', 'f4')
    x, y = trash(screen)
    drag(screen, (x + 150, y - 20), (190, 48))
    origin = x, y = 40, 68
    screen.see('full-volume-trash', lambda im: dialog_active(im, origin, SIZE))
    restore_first(screen, origin)
    picker = locate(screen, origin, SIZE, 'full-volume-picker', size=FOLDER_PICKER)
    screen.click(picker[0] + 160, picker[1] + 33)
    screen.chord('ctrl', 'a')
    type_text(guest, '/mnt/secondary')
    screen.key('ret')
    screen.click(picker[0] + 282, picker[1] + FOLDER_PICKER[1] - 18)
    screen.see('full-volume-restore-error', lambda im: bytes.fromhex('ffaaaa') in
               region(im, x + 5, y + SIZE[1] - 26, SIZE[0] - 10, 24))

    trash_image = data_snapshot(disk, output, 'full-volume-trash.ext4', guest)
    destination = data_snapshot(secondary, output, 'full-volume-target.ext4', guest)
    root_listing = subprocess.check_output(['debugfs', '-R', 'ls -p /', destination],
                                           stderr=subprocess.DEVNULL)
    assert b'.restore-' not in root_listing and b'/item/' not in root_listing
    owners = subprocess.check_output(['debugfs', '-R', 'ls -p /.trash', trash_image],
                                     text=True, stderr=subprocess.DEVNULL)
    names = [line.split('/')[5] for line in owners.splitlines() if line.startswith('/')]
    owner, = [name for name in names if name not in ('', '.', '..')]
    record, = trash_records(trash_image)
    assert read_file(trash_image, f'/.trash/{owner}/{record}/data') == expected
    print('cross-volume restore reported exhaustion, cleaned staging, and preserved the complete item')


def run(system, enrolled, output, accel, volume_only=False, volume_denied=False, volume_full=False):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    secondary, _ = secondary_fixture(output)
    if volume_denied:
        forbid_trash_setup(secondary, output)
    if volume_full:
        fill_volume(secondary, output)
    extra = ('-drive', f'if=none,id=secondary,format=raw,file={secondary}',
             '-device', 'virtio-blk-pci,disable-legacy=on,drive=secondary,addr=0b.0')
    with Guest(4, 'guest', root=output, system_image=disk, graphics=True, graphics_size=(800, 600),
               ram=1024, debug_exit=False, accel=accel, extra_options=extra) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 40a', 181)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        screen.see('default-desktop', lambda im: all(pixel(im, x, y) != TEAL for x, y in ((52, 27), (50, 108), (50, 178))))

        if volume_only:
            mounted_volume(screen, disk, secondary, output)
            return
        if volume_denied:
            denied_volume(screen, disk, secondary, output)
            return
        if volume_full:
            full_volume(screen, disk, secondary, output)
            return

        for icon, name in [((60, 108), 'home'), ((60, 178), 'filesystem')]:
            click(screen, icon, count=2)
            active_application(screen, SIZE, name)
            screen.chord('alt', 'f4')

        launch_terminal(screen)
        command(guest, 'mkdir ~/m40a && write ~/m40a/item.jsonc "{}" && '
                'write ~/etc/file-association-jsonc.jsonc \'{"handler":"/usr/launcher/editor.jsonc"}\' && '
                'disk mount /dev/vd1p1 /mnt/secondary && fetch > ~/m40a-release && '
                'cat /sys/summary > ~/m40a-summary && write ~/m40a-ready ready')
        snapshot = wait_file(guest, disk, output, '/home/alice/m40a-ready', b'ready')
        for name in ('m40a-release', 'm40a-summary'):
            assert b'0.40.1' in read_file(snapshot, f'/home/alice/{name}')
        screen.chord('alt', 'f4')

        manager = Manager(screen)
        manager.go('/home/alice/m40a', 1, 'original-file')
        manager.double(0)
        screen.see('file-manager-handler-override', lambda im: editor_origin(im) is not None)
        screen.chord('alt', 'f4')
        x, y = manager.row_point(0)
        drag(screen, (manager.x + x, manager.y + y), (16, 301))
        screen.chord('alt', 'f4')
        screen.see('dragged-link', lambda im: pixel(im, 61, 320) != TEAL)
        drag(screen, (65, 327), (250, 137))
        screen.see('repositioned-link', lambda im: pixel(im, 61, 320) == TEAL and pixel(im, 250, 136) != TEAL)
        click(screen, (250, 136), count=2)
        screen.see('desktop-handler-override', lambda im: editor_origin(im) is not None)
        screen.chord('alt', 'f4')

        manager = resize_left(screen, Manager(screen))
        manager.go('/home/alice/m40a', 1, 'trash-source')
        select_row(manager, 0)
        screen.key('delete')
        wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', None)
        screen.chord('alt', 'f4')
        origin = trash(screen)
        restore_first(screen, origin)
        wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', b'{}')
        screen.chord('alt', 'f4')

        manager = resize_left(screen, Manager(screen))
        manager.go('/home/alice/m40a', 1, 'cross-volume-source')
        select_row(manager, 0)
        screen.key('delete')
        wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', None)
        screen.chord('alt', 'f4')
        launch_terminal(screen)
        command(guest, 'write ~/m40a/item.jsonc occupied')
        wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', b'occupied')
        screen.chord('alt', 'f4')
        origin = trash(screen)
        restore_first(screen, origin)
        locate(screen, origin, SIZE, 'restore-cancel', size=FOLDER_PICKER)
        screen.key('esc')
        wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', b'occupied')
        restore_first(screen, origin)
        picker = locate(screen, origin, SIZE, 'restore-elsewhere', size=FOLDER_PICKER)
        screen.click(picker[0] + 160, picker[1] + 33)
        screen.chord('ctrl', 'a')
        type_text(guest, '/mnt/secondary')
        screen.key('ret')
        screen.click(picker[0] + 282, picker[1] + FOLDER_PICKER[1] - 18)
        wait_trash_records(screen, disk, output, 0)
        screen.chord('alt', 'f4')
        launch_terminal(screen)
        command(guest, 'cat /mnt/secondary/item.jsonc > ~/m40a-cross')
        wait_file(guest, disk, output, '/home/alice/m40a-cross', b'{}')
        wait_file(guest, disk, output, '/home/alice/m40a/item.jsonc', b'occupied')
        screen.chord('alt', 'f4')

        trash_controls(screen, disk, output)
        verify_app_context(screen, disk, output)
        folder_shortcut(screen, disk, output)
        profile_preferences(screen, disk, output)

    for disk_path, output_name in ((disk, 'data-final.ext4'), (secondary, 'secondary-final.ext4')):
        with disk_path.open('rb') as file:
            data = disk_layout.read_layout(file).parts[-1]
        saved = disk_layout.extract_partition(disk_path, data, output / output_name)
        subprocess.run(['e2fsck', '-fn', saved], check=True)
    print(f'{accel}: desktop links, file association, Trash, cross-volume restore, and profile persistence')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    cases = parser.add_mutually_exclusive_group()
    cases.add_argument('--volume-only', action='store_true',
                       help='exercise on-demand Trash and remount on a secondary ext4 volume')
    cases.add_argument('--volume-denied', action='store_true',
                       help='verify fallback when a foreign root denies Trash provisioning')
    cases.add_argument('--volume-full', action='store_true',
                       help='verify cross-volume restore cleanup after destination exhaustion')
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel,
        args.volume_only, args.volume_denied, args.volume_full)


if __name__ == '__main__':
    main()
