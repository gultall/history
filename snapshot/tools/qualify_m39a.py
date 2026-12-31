#!/usr/bin/env python3
"""Drive M39a on an installed guest using graphical input and VFS witnesses."""
import argparse
from contextlib import nullcontext
import json
import re
from pathlib import Path
import shutil
import struct
import subprocess
import time

from PIL import Image

from m36_launcher import ACTIVE, MENU_SPACING, ROW, ModernLauncher, launch_program, launcher
from gultall import ROOT, acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel, rel
from qualify_m19b import type_text
from qualify_m23 import crc32c
from qualify_m25b import backend as virtiofs_backend
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_greeter import logout as legacy_logout
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import opaque_points, replace_partition
from qualify_m34c import EDITOR, FACE as FIND_FACE, Find, origins
from qualify_m34d import boot, click_action, data_snapshot, open_actions
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command

APP = ROOT / 'config/icons/file-manager.png'
BASE = '/home/alice/m39a'
SHARED = '/data/shared/m39a access.txt'
PROFILE = '/data/shared/m39a-profile.jsonc'
FACE = bytes.fromhex('202936')
INSET = bytes.fromhex('141e2c')
EDGE = bytes.fromhex('596980')
BLUE = bytes.fromhex('22549b')
STOCK = bytes.fromhex('f3ca72')
BUILTIN = bytes.fromhex('f2c264')
LOCAL = bytes.fromhex('d82391')
OTHER = bytes.fromhex('25ed35')
JPG = bytes.fromhex('e24c25')
TAG = '10000000000000000000000000000011'
TAG_NAME = 'm39a-reviewers'
TEXT = 'First note from M39a\n'
UNKNOWN = {'review-token': {'revision': 3, 'labels': ['one', 'two']}}
SIZE = (704, 424)
PROPS_SIZE = (672, 452)
PROPS_H = PROPS_SIZE[1]
CHOOSER_SIZE = (516, 366)
PROMPT_SIZE = (500, 173)

MENU_SELECTION = bytes.fromhex('174681')
def dialog_origin(parent, parent_size, dialog_size):
    return tuple(p + (old - new)//2 for p, old, new in zip(parent, parent_size, dialog_size))


def dialog_active(im, position, size):
    x, y = position
    # The side gradient rounds differently on short frames. Require both
    # title edges so a wider parent cannot satisfy a child dialog wait.
    edges = (bytes.fromhex('25364c'), bytes.fromhex('25364b'))
    return (pixel(im, x + min(100, size[0]//2), y - 24) == ACTIVE
            and pixel(im, x, y - 24) == ACTIVE
            and pixel(im, x - 1, y - 24) in edges
            and pixel(im, x + size[0] - 1, y - 24) == ACTIVE
            and pixel(im, x + size[0], y - 24) in edges)


def wait_dialog(screen, parent, parent_size, dialog_size, label):
    x, y = dialog_origin(parent, parent_size, dialog_size)
    max_x = screen.width - dialog_size[0] - 1
    xs = ((x,) if 1 <= x <= max_x else ()) + tuple(cx for cx in range(1, max_x + 1) if cx != x)
    ys = tuple(range(25, min(screen.height - 25, y + 80)))

    def location(im):
        return next(((cx, cy) for cx in xs for cy in ys
                     if dialog_active(im, (cx, cy), dialog_size)), None)

    return location(screen.see(label, lambda im: location(im) is not None))


def read_file(image, path, *, missing_ok=False):
    result = subprocess.run(['debugfs', '-R', f'cat "{path}"', image],
                            check=True, capture_output=True)
    errors = result.stderr.splitlines()[1:]
    if missing_ok and len(errors) == 1 and b'File not found' in errors[0]:
        return None
    assert not errors, result.stderr
    return result.stdout


def wait_file(guest, disk, output, path, expected):
    deadline = time.monotonic() + 15
    actual = None
    checkpoint = None
    while time.monotonic() < deadline:
        snapshot = output_data(disk, output, guest, 'witness')
        try:
            actual = read_file(snapshot, path, missing_ok=True)
        except AssertionError as error:
            # Pausing the VM may catch a bitmap write before its checksum
            # reaches the home block. Keep polling for a consistent witness.
            if b'bitmap checksum does not match bitmap' not in error.args[0]:
                raise
            checkpoint = error.args[0]
            time.sleep(.15)
            continue
        if actual == expected:
            return snapshot
        time.sleep(.15)
    raise AssertionError((path, actual, expected, checkpoint))


def seed(disk, output, corrupt):
    data = output / 'enrolled.img'
    accounts = read_file(data, '/state/accounts')
    records = struct.Struct('<IIIBB2x32sIIII16s32s16sI')
    users = {row[0]: row[12] for row in records.iter_unpack(accounts[40:])}
    owner = users[1001]
    tags = output / 'fixture-tags'
    seal = lambda record: record + struct.pack('<I', crc32c(record) ^ 0xffffffff)
    header = seal(struct.pack('<8sIII', b'PNGTAGS\0', 1, 1, 0))
    entry = seal(struct.pack('<16s32sBB2x', bytes.fromhex(TAG), TAG_NAME.encode(), len(TAG_NAME), 1))
    tags.write_bytes(header + entry)
    commands = [] if read_file(data, '/state/tags', missing_ok=True) is None else ['rm /state/tags']
    commands.append(f'write "{tags}" /state/tags')
    index = 0

    def make(path, directory=False, content=None, mode=0o644, identity=owner, raw_acl=None):
        nonlocal index
        index += 1
        acl = output / f'fixture-{index}.acl'
        acl.write_bytes(raw_acl if raw_acl is not None else acl_value(directory, mode, owner=identity))
        if directory:
            commands.append(f'mkdir "{path}"')
        else:
            src = output / f'fixture-{index}'
            src.write_bytes(content)
            commands.append(f'write "{src}" "{path}"')
        commands.append(f'ea_set -f "{acl}" "{path}" trusted.gultall.acl')

    restricted_manifest_acl = (
        bytes([1, 0, 0, 0])
        + owner
        + struct.pack('<BBH', 11, 0, 1)
        + bytes.fromhex(TAG)
        + bytes([0, 1, 0, 0])
    )
    (output / 'restricted-manifest.acl').write_bytes(restricted_manifest_acl)

    sources = {
        'cover.png': ('RGB', (32, 32), LOCAL, 'PNG'),
        'other.png': ('RGB', (32, 32), OTHER, 'PNG'),
        'photo.jpg': ('RGB', (160, 100), JPG, 'JPEG'),
        'huge.png': ('RGB', (2049, 2), LOCAL, 'PNG'),
    }
    for name, (kind, size, color, encoding) in sources.items():
        Image.new(kind, size, tuple(color)).save(output / name, format=encoding)
    png = lambda name: (output / name).read_bytes()
    for dir in ('', '/album', '/backup', '/media', '/media/huge', '/media/unknown',
                '/records', '/records/alpha', '/records/beta'):
        make(BASE + dir, directory=True, mode=0o755)
    make(BASE + '/album/.folder.jsonc', content=json.dumps(UNKNOWN).encode(),
         raw_acl=restricted_manifest_acl)
    make(BASE + '/album/cover.png', content=png('cover.png'))
    make(BASE + '/album/program', content=png('other.png'))
    make(BASE + '/media/huge/.folder.jsonc', content=b'{"icon":"large.png"}')
    make(BASE + '/media/huge/large.png', content=png('huge.png'))
    make(BASE + '/media/unknown/.folder.jsonc', content=b'{"icon":{"global":"unknown"}}')
    make(BASE + '/records/alpha/duplicate.txt', content=b'alpha witness\n')
    make(BASE + '/records/beta/duplicate.txt', content=b'beta witness\n')
    make(BASE + '/notes with spaces.TXT', content=TEXT.encode(), identity=users[1000])
    make(BASE + '/photo with spaces.JPG', content=png('photo.jpg'))
    make(BASE + '/settings.jsonc', content=b'{"candidate":42}\n')
    make(BASE + '/unknown.zzz', content=b'unknown\n')
    make(SHARED.removeprefix('/data'), content=b'ACL witness\n')
    script = output / 'fixture.debugfs'
    script.write_text('\n'.join(commands) + '\n')
    result = subprocess.run(['debugfs', '-w', '-f', script, data],
                            check=True, capture_output=True, text=True)
    (output / 'fixture.log').write_text(result.stdout + result.stderr)
    assert 'File not found' not in result.stderr and 'Could not allocate' not in result.stderr, result.stderr
    replace_partition(disk, layout(disk).parts[-1], data)
    if corrupt:
        root = output / 'root.img'
        bad = output / 'corrupt'
        bad.write_bytes(b'invalid PNG')
        subprocess.run(['debugfs', '-w', '-R', 'rm /usr/icons/folder.png', root], check=True)
        subprocess.run(['debugfs', '-w', '-R', f'write {bad} /usr/icons/folder.png', root], check=True)
        replace_partition(disk, layout(disk).parts[1], root)


def manager_origins(im):
    width, height, rgb = im
    offset = 0
    while (at := rgb.find(EDGE, offset)) >= 0:
        offset = at + 3
        if at % 3:
            continue
        y, x = divmod(at // 3, width)
        if x < 5 or y < 99 or x + 100 >= width or y + 18 >= height:
            continue
        x, y = x - 5, y - 75
        if (pixel(im, x + 6, y + 76) == INSET and pixel(im, x + 7, y + 77) == INSET
                and pixel(im, x + 4, y + 70) == FACE
                and pixel(im, x + 100, y - 24) == ACTIVE):
            yield x, y


def manager_origin(im):
    return next(manager_origins(im), None)


class Manager:
    def __init__(self, screen, *, launch=True):
        self.screen = screen
        self.guest = screen.guest
        if launch:
            launch_program(screen, opaque_points(APP), 'file-manager-in-programs')
        im = screen.see('file-manager-open', lambda im: manager_origin(im) is not None)
        self.x, self.y = manager_origin(im)

    def click(self, x, y):
        self.screen.click(self.x + x, self.y + y)

    def row_point(self, index):
        return 235, 103 + 35 * index + 16

    def row(self, index):
        self.click(*self.row_point(index))

    def double(self, index):
        x, y = self.row_point(index)
        self.screen.move(self.x + x, self.y + y)
        for _ in range(2):
            mouse(self.guest, button(True), display=self.screen.display)
            mouse(self.guest, button(False), display=self.screen.display)
            time.sleep(.04)

    def wait_rows(self, name, count):
        def filled(im, index):
            return pixel(im, self.x + 142, self.y + 105 + 35*index) in {
                INSET, BLUE, bytes.fromhex('192433')}
        return self.screen.see(name, lambda im: filled(im, count - 1) and not filled(im, count))

    def go(self, path, count, label='directory'):
        self.screen.chord('ctrl', 'l')
        type_text(self.guest, path)
        self.screen.key('ret')
        return self.wait_rows(label, count)

    def context(self, index, action, *, folder=False):
        x, y = self.row_point(index)
        self.screen.move(self.x + x, self.y + y)
        mouse(self.guest, button(True, 'right'), display=self.screen.display)
        mouse(self.guest, button(False, 'right'), display=self.screen.display)
        groups = [('open', 'terminal') if folder else ('open', 'with', 'terminal'),
                  ('copy', 'move'), ('rename', 'delete'), ('properties',)]
        offset = 4
        rows = {}
        for group in groups:
            for entry in group:
                rows[entry] = offset
                offset += 24
            offset += 5
        top = min(y, SIZE[1] - (offset - 1))
        self.screen.see('context-menu', lambda im:
                        pixel(im, self.x+x+180, self.y+top+8) == MENU_SELECTION)
        self.click(x+80, top + rows[action] + 12)

    def properties(self, index, *, folder=False):
        self.context(index, 'properties', folder=folder)
        self.property_origin = wait_dialog(self.screen, (self.x, self.y), SIZE,
                                           PROPS_SIZE, 'properties')

    def props(self, x, y):
        self.screen.click(self.property_origin[0] + x, self.property_origin[1] + y)

    def prompt(self, name):
        return wait_dialog(self.screen, (self.x, self.y), SIZE, PROMPT_SIZE, name)

    def icon(self, index, color, name):
        return self.screen.see(name, lambda im: pixel(
            im, self.x + 140 + 4 + 15, self.y + 103 + 35*index + 13) == color)

    def chooser(self, name, index=None, save=False, close=False):
        x, y = wait_dialog(self.screen, (self.x, self.y), SIZE, CHOOSER_SIZE, name)
        if close:
            self.screen.click(x + CHOOSER_SIZE[0] - 12, y - 13)
        elif index is None:
            self.screen.key('esc')
        else:
            self.screen.click(x + 65, y + 87 + 25*index + 12)
            self.screen.click(x + (208 if save else 37), y + 342)
        self.screen.move(22, 548)
        self.screen.see(name + '-dismissed', lambda im:
                        not dialog_active(im, (x, y), CHOOSER_SIZE))

    def transfer(self, index, target, action, *, folder=False):
        self.context(index, action, folder=folder)
        self.prompt(action + '-dialog')
        self.screen.chord('ctrl', 'a')
        type_text(self.guest, target)
        self.screen.key('ret')


def capture_png(guest, output, name):
    with Image.open(guest.capture(name, display=1)) as captured:
        captured.save(output / f'{name}.png')


def output_data(disk, output, guest, name):
    return data_snapshot(disk, output, name + '.ext4', guest)


def editor_origin(im):
    return next(((x, y) for x, y in origins()
                 if pixel(im, x + 100, y - 24) == ACTIVE
                 and pixel(im, x + 25, y + 69) == EDITOR), None)


def open_editor(screen, guest, label):
    screen.see(label, lambda im: editor_origin(im) is not None)
    screen.chord('alt', 'f4')


def color_pixels(im, color):
    return im[2].count(color)


def associate(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    manager.go(BASE, 8, 'association-fixtures')
    manager.double(4)
    open_editor(screen, guest, 'spaced-text-open')
    manager.double(5)
    screen.see('spaced-jpeg-open', lambda im: any(
        color_pixels(im, bytes((r, g, b))) > 3500
        for r in range(JPG[0] - 2, JPG[0] + 3)
        for g in range(JPG[1] - 2, JPG[1] + 3)
        for b in range(JPG[2] - 2, JPG[2] + 3)))
    screen.chord('alt', 'f4')

    manager.context(6, 'with')
    manager.chooser('choose-once', 0)
    open_editor(screen, guest, 'editor-once')
    data = output_data(disk, output, guest, 'once')
    assert read_file(data, '/home/alice/etc/file-association-jsonc.jsonc', missing_ok=True) is None

    manager.double(6)
    screen.see('structured-editor-default', lambda im: color_pixels(im, bytes.fromhex('171d27')) > 3000
               and editor_origin(im) is None)
    screen.chord('alt', 'f4')
    manager.context(6, 'with')
    manager.chooser('choose-as-default', 0, save=True)
    open_editor(screen, guest, 'editor-saved-default')
    wait_file(guest, disk, output, '/home/alice/etc/file-association-jsonc.jsonc',
              b'{"handler":"/usr/launcher/editor.jsonc"}')

    manager.double(7)
    manager.chooser('cancel-unknown', close=True)
    assert editor_origin(screen.see('manager-after-cancel', lambda im: manager_origin(im) is not None)) is None


class CurrentFind(Find):
    def __init__(self, screen):
        if not isinstance(screen, ModernLauncher):
            super().__init__(screen)
            return
        self.screen = screen
        screen.menu()
        y = screen.main + 2 * MENU_SPACING + 3 * ROW + ROW // 2
        screen.move(40, y)
        screen.click(265, y)
        def location(im):
            return next(((x, y) for x, y in origins()
                         if pixel(im, x + 100, y - 24) == ACTIVE
                         and pixel(im, x + 1, y + 1) == FIND_FACE), None)
        frame = screen.see('find-idle', lambda im: location(im) is not None)
        self.x, self.y = location(frame)

    def front(self):
        if not isinstance(self.screen, ModernLauncher):
            return super().front()
        return self.screen.see('find-active', lambda im:
            pixel(im, self.x + 100, self.y - 24) == ACTIVE
            and pixel(im, self.x + 1, self.y + 1) == FIND_FACE)

    def wait_rows(self, label, count):
        def occupied(im, row):
            name = region(im, self.x + 14, self.y + 109 + row * 24, 125, 21)
            return sum(channel > 110 for channel in name[::3]) > 28
        return self.screen.see(label, lambda im:
            all(occupied(im, row) for row in range(count)) and not occupied(im, count))


def find_actions(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    dialog = CurrentFind(screen)
    dialog.search(BASE + '/records', 'duplicate.txt', 'pattern')
    dialog.wait_rows('duplicate-results', 2)
    x, y = 155, 142
    screen.move(dialog.x + x, dialog.y + y)
    mouse(guest, button(True, 'right'), display=screen.display)
    mouse(guest, button(False, 'right'), display=screen.display)
    screen.see('find-context', lambda im:
               pixel(im, dialog.x+x+180, dialog.y+y+8) == MENU_SELECTION)
    dialog.click(x+52, y+40)
    dx, dy = wait_dialog(screen, (dialog.x, dialog.y), (688, 346),
                         CHOOSER_SIZE, 'find-open-with')
    capture_png(guest, output, 'find-open-with')
    screen.click(dx + 37, dy + 342)
    screen.see('duplicate-second-editor', lambda im: editor_origin(im) is not None)
    # Scratch copy is a VFS witness of the selected document's actual bytes.
    screen.chord('ctrl', 'shift', 's')
    type_text(guest, '/home/alice/m39a-selected-result\n')
    wait_file(guest, disk, output, '/home/alice/m39a-selected-result', b'beta witness\n')
    screen.chord('alt', 'f4')
    dialog.front()
    dialog.search(BASE + '/records', 'alpha', 'pattern')
    dialog.wait_rows('folder-result', 1)
    dialog.double_click(0)
    child = Manager(screen, launch=False)
    child.wait_rows('find-folder-opened', 1)
    screen.chord('alt', 'f4')
    dialog.front()
    screen.chord('alt', 'f4')


def check_manifest(disk, output, guest, path, icon, expected_acl=None):
    expected = UNKNOWN | ({'icon': icon} if icon is not None else {})
    deadline = time.monotonic() + 10
    raw = output / 'manifest-acl.xattr'
    while time.monotonic() < deadline:
        data = output_data(disk, output, guest, 'manifest-check')
        document = json.loads(read_file(data, path + '/.folder.jsonc'))
        if document == expected:
            if expected_acl is not None:
                subprocess.run(
                    ['debugfs', '-R',
                     f'ea_get -f "{raw}" "{path}/.folder.jsonc" trusted.gultall.acl',
                     data],
                    check=True, capture_output=True)
                actual_acl = raw.read_bytes()
                assert actual_acl == expected_acl, (path, actual_acl.hex(), expected_acl.hex())
            return
        time.sleep(.15)
    capture_png(guest, output, 'manifest-failure')
    raise AssertionError((path, document, expected))


def check_icons(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    restricted_acl = (output / 'restricted-manifest.acl').read_bytes()
    manager.go(BASE, 8, 'folder-icon-fixtures')
    manager.icon(0, STOCK, 'initial-stock-icon')
    manager.properties(0, folder=True)
    manager.props(265, 24)
    manager.props(32, 151)
    manager.props(445, PROPS_H - 22)
    check_manifest(disk, output, guest, BASE + '/album', 'cover.png', restricted_acl)
    capture_png(guest, output, 'local-icon-properties')
    screen.key('esc')
    manager.icon(0, LOCAL, 'local-icon')
    manager.context(0, 'rename', folder=True)
    manager.prompt('rename-dialog')
    screen.chord('ctrl', 'a')
    type_text(guest, 'travel')
    screen.key('ret')
    manager.icon(3, LOCAL, 'renamed-folder-keeps-icon')
    manager.transfer(3, BASE + '/backup', 'copy', folder=True)
    wait_file(guest, disk, output, BASE + '/backup/travel/cover.png', (output / 'cover.png').read_bytes())
    manager.go(BASE + '/backup', 1, 'copied-folder-list')
    manager.icon(0, LOCAL, 'copied-folder-keeps-icon')
    manager.double(0)
    manager.wait_rows('copied-folder-content', 2)
    manager.context(0, 'delete')
    # Delete's Enter is intentionally inert. Activate the explicit button.
    x, y = manager.prompt('delete-dialog')
    screen.click(x + 320, y + 149)
    manager.wait_rows('local-image-removed', 1)
    manager.go(BASE + '/backup', 1, 'return-from-copied-folder')
    manager.icon(0, STOCK, 'removed-image-falls-back')

    manager.go(BASE, 8, 'original-folder')
    manager.properties(3, folder=True)
    manager.props(265, 24)
    manager.props(175, 115)
    manager.props(32, 179)
    manager.props(445, PROPS_H - 22)
    check_manifest(disk, output, guest, BASE + '/travel', {'global': 'program'}, restricted_acl)
    capture_png(guest, output, 'gallery-properties')
    screen.key('esc')
    program = opaque_points(ROOT / 'config/icons/program.png')
    def shipped_pixels(im):
        left, top = manager.x + 144, manager.y + 103 + 35 * 3 + 1
        return (pixel(im, left + 16, top + 16) != OTHER and all(
            pixel(im, left + (x * 32 + 23) // 24, top + (y * 32 + 23) // 24) == color
            for x, y, color in program))
    screen.see('program-icon-resolves-to-system-gallery', shipped_pixels)
    capture_png(guest, output, 'global-program-icon')
    manager.properties(3, folder=True)
    manager.props(265, 24)
    manager.props(315, 115)
    check_manifest(disk, output, guest, BASE + '/travel', None, restricted_acl)
    screen.key('esc')
    manager.icon(3, STOCK, 'default-restored')
    manager.go(BASE + '/media', 2, 'large-and-unknown')
    manager.icon(0, STOCK, 'oversized-image-falls-back')
    manager.icon(1, STOCK, 'unknown-id-falls-back')
    manager.double(0)
    manager.wait_rows('navigates-with-oversized-image', 1)


def check_permissions(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    manager.go('/data/shared', 1, 'shared-file')
    manager.properties(0)
    manager.props(155, 24)
    manager.props(145, 165)
    manager.props(560, 197)
    type_text(guest, TAG)
    screen.key('ret')
    wait_dialog(screen, (manager.x, manager.y), SIZE, (448, 112), 'raw-uuid-rejected')
    screen.key('ret')
    manager.property_origin = wait_dialog(screen, (manager.x, manager.y), SIZE, PROPS_SIZE, 'properties-returned')
    screen.chord('ctrl', 'a')
    type_text(guest, TAG_NAME)
    screen.key('ret')
    manager.props(375, 250)
    manager.props(490, 250)
    manager.props(540, PROPS_H - 22)
    wait_acl(guest, disk, output, SHARED.removeprefix('/data'),
             lambda policy: len(policy) == 44 and policy[21] == 8
             and policy[24:40] == bytes.fromhex(TAG) and policy[40:42] == b'\x01\x02')
    capture_png(guest, output, 'edited-permissions')
    screen.key('esc')


def wait_acl(guest, disk, output, path, ready):
    deadline = time.monotonic() + 10
    raw = output / 'observed-acl.xattr'
    while time.monotonic() < deadline:
        data = output_data(disk, output, guest, 'published-acl')
        subprocess.run(['debugfs', '-R',
                        f'ea_get -f "{raw}" "{path}" trusted.gultall.acl',
                        data], check=True, capture_output=True)
        policy = raw.read_bytes()
        if ready(policy):
            return policy
        time.sleep(.15)
    capture_png(guest, output, 'permissions-write-failure')
    raise AssertionError((path, policy.hex()))


def directory_defaults(manager, disk, output):
    guest = manager.guest
    manager.go(BASE, 8, 'directory-ACL-entry')
    manager.properties(0, folder=True)
    manager.props(155, 24)
    manager.props(145, PROPS_H - 71)
    manager.props(260, 165)
    manager.props(540, PROPS_H - 22)
    folder = BASE + '/album'
    wait_acl(guest, disk, output, folder,
             lambda p: len(p) == 32 and p[20:32] == bytes((15, 13, 0, 0, 11, 11, 0, 0, 15, 9, 0, 0)))
    manager.props(257, PROPS_H - 71)
    manager.props(365, 165)
    manager.props(540, PROPS_H - 22)
    witness = wait_acl(guest, disk, output, folder,
                       lambda p: len(p) == 32 and p[20:32] == bytes((15, 13, 0, 0, 11, 11, 0, 0, 15, 13, 0, 0)))
    output.joinpath('directory-defaults.txt').write_text(witness.hex(' ') + '\n')
    capture_png(guest, output, 'directory-defaults')


def launch_terminal(screen):
    icon = opaque_points(ROOT / 'config/icons/terminal.png')
    launch_program(screen, icon, 'terminal-in-programs')
    screen.see('terminal-open', lambda im: color_pixels(im, bytes(3)) > 18000)
    time.sleep(.5)


def verify_profile(screen, disk, output, *, alice, count):
    guest = screen.guest
    login = FIXTURE_ACCOUNTS[1 if alice else 0]
    sign_in(guest, *login, 1001 if alice else 1000, count)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome-after-login')
    launch_terminal(screen)
    if alice:
        command(guest, 'fetch > ~/m39a-fetch && cat /sys/summary > ~/m39a-summary && '
                f'cp ~/m39a/settings.jsonc {PROFILE} && write ~/m39a-shell-ready yes')
        wait_file(guest, disk, output, '/home/alice/m39a-shell-ready', b'yes')
        snap = output_data(disk, output, guest, 'kernel-release')
        summary = json.loads(read_file(snap, '/home/alice/m39a-summary'))
        output.joinpath('sys-summary.json').write_text(json.dumps(summary, indent=2) + '\n')
        fetch = read_file(snap, '/home/alice/m39a-fetch')
        output.joinpath('fetch.txt').write_bytes(fetch)
        assert summary['kernel_release'] == '0.39.1' and b'0.39.1' in fetch
        manager = Manager(screen)
        manager.go('/data/shared', 2, 'alice-returns')
        manager.double(1)
        open_editor(screen, guest, 'editor-default-after-login')
    else:
        home = '/home/' + login[0]
        command(guest, 'cat "/data/shared/m39a access.txt" > ~/m39a-access '
                '|| write ~/m39a-acl-denied yes')
        wait_file(guest, disk, output, home + '/m39a-acl-denied', b'yes')
        data = output_data(disk, output, guest, 'isolated-preference')
        assert not read_file(data, home + '/m39a-access')
        assert read_file(data, home + '/etc/file-association-jsonc.jsonc', missing_ok=True) is None
        command(guest, 'acl get "/data/shared/m39a access.txt" > ~/m39a-acl && '
                'write ~/m39a-acl-ready yes')
        wait_file(guest, disk, output, home + '/m39a-acl-ready', b'yes')
        data = output_data(disk, output, guest, 'observed-acl')
        observed = read_file(data, home + '/m39a-acl')
        assert TAG.encode() in observed and b'world=m' in observed, observed
        output.joinpath('acl-shell.txt').write_bytes(observed)
        manager = Manager(screen)
        manager.go('/data/shared', 2, 'other-profile')
        manager.double(1)
        screen.see('other-profile-uses-structured-editor', lambda im:
                   color_pixels(im, bytes.fromhex('171d27')) > 3000 and editor_origin(im) is None)
        screen.chord('alt', 'f4')
    return screen


def logout(screen):
    if isinstance(screen, ModernLauncher):
        open_actions(screen)
        click_action(screen, 1)
    else:
        legacy_logout(screen)


def check_tree(manager, output):
    screen, guest = manager.screen, manager.guest
    def marker(label, column, row, color):
        return screen.see(label, lambda im:
                          pixel(im, manager.x + column, manager.y + 79 + 22*row + 10) == color)

    marker('home-shows-real-child-folders', 50, 3, bytes.fromhex('f2c264'))
    manager.click(26, 112)
    marker('home-collapsed', 44, 2, bytes.fromhex('899cb0'))
    manager.click(26, 112)
    marker('home-expanded', 50, 3, bytes.fromhex('f2c264'))
    manager.click(62, 178)
    marker('filesystem-selected', 128, 4, BLUE)
    manager.click(26, 178)
    marker('filesystem-collapsed', 44, 5, bytes.fromhex('899cb0'))
    manager.click(64, 200)
    marker('data-selected', 128, 5, BLUE)
    manager.click(26, 200)
    manager.click(74, 156)
    manager.wait_rows('navigated-by-tree', 8)
    marker('selected-folder-in-tree', 128, 3, BLUE)
    capture_png(guest, output, 'sidebar-tree')
    screen.chord('alt', 'left')
    # The four folders beneath m39a stay expanded above Data.
    marker('tree-selection-follows-back', 128, 9, BLUE)
    screen.chord('alt', 'right')
    manager.wait_rows('tree-forward', 8)
    marker('tree-selection-follows-forward', 128, 3, BLUE)


def check_toolbar(manager, output):
    screen, guest = manager.screen, manager.guest
    manager.go(BASE, 8, 'toolbar-directory')
    manager.click(23, 46)
    manager.wait_rows('toolbar-back', 2)
    manager.click(SIZE[0] - 20, 46)
    screen.check('address-history-open', (manager.x + SIZE[0] - 90, manager.y + 70, BLUE))
    manager.click(164, 72)
    manager.wait_rows('address-history-navigated', 8)
    manager.go(BASE + '/records/alpha/..', 2, 'dotdot-directory')
    manager.click(96, 46)
    manager.wait_rows('up-after-dotdot', 8)
    manager.click(25, 12)
    screen.check('file-menu-open', (manager.x + 3, manager.y + 4, bytes.fromhex('32548a')))
    screen.key('esc')
    screen.move(22, 548)
    capture_png(guest, output, 'file-manager-toolbar')


def check_overlays(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    manager.go(BASE, 8, 'overlay-directory')
    x, y = manager.row_point(4)
    screen.move(manager.x+x, manager.y+y)
    mouse(guest, button(True, 'right'), display=screen.display)
    mouse(guest, button(False, 'right'), display=screen.display)
    top = min(y, SIZE[1] - 215)
    screen.see('context-first-action', lambda im:
               pixel(im, manager.x+x+180, manager.y+top+8) == MENU_SELECTION)
    screen.move(manager.x+x+66, manager.y+top+40)
    screen.see('context-hover', lambda im:
               pixel(im, manager.x+x+180, manager.y+top+32) == MENU_SELECTION)
    capture_png(guest, output, 'file-manager-context')
    screen.key('ret')
    wait_dialog(screen, (manager.x, manager.y), SIZE, CHOOSER_SIZE, 'chooser-title')
    capture_png(guest, output, 'file-manager-open-with')
    manager.chooser('dismiss-with-close', close=True)
    associate(manager, disk, output)
    find_actions(manager, disk, output)


def move_dialog(screen, origin, size, label):
    x, y = origin
    w = size[0]
    screen.see(label + '-close-only', lambda im:
               pixel(im, x + w - 50, y - 13) == pixel(im, x + w - 100, y - 13))
    screen.drag(x + 85, y - 14, x + 54, y - 34)
    moved = (x - 31, y - 20)
    screen.see(label, lambda im: dialog_active(im, moved, size))
    return moved


def inode_times(snapshot, path):
    result = subprocess.run(['debugfs', '-R', 'stat ' + path, snapshot],
                            check=True, capture_output=True)
    return {name.decode(): int(value, 16) for name, value in re.findall(
        rb'^\s*(crtime|mtime|atime): 0x([0-9a-f]+):', result.stdout, re.MULTILINE)}


def check_timestamp_updates(manager, disk, output):
    guest = manager.guest
    path = BASE + '/m39a-time-probe'
    launch_terminal(manager.screen)
    command(guest, f'write {path} first')
    initial = inode_times(wait_file(guest, disk, output, path, b'first'), path)
    assert len(set(initial.values())) == 1 and initial['crtime'] > 0, initial
    time.sleep(1.05)
    command(guest, f'write {path} second')
    changed = inode_times(wait_file(guest, disk, output, path, b'second'), path)
    assert changed['crtime'] == initial['crtime'] < changed['mtime'], (initial, changed)
    time.sleep(1.05)
    witness = BASE + '/m39a-access-witness'
    command(guest, f'cat {path} > {witness}')
    accessed = inode_times(wait_file(guest, disk, output, witness, b'second'), path)
    assert accessed['mtime'] == changed['mtime'] < accessed['atime'], (changed, accessed)
    output.joinpath('timestamp-updates.json').write_text(json.dumps(
        {'created': initial, 'modified': changed, 'accessed': accessed}, indent=2) + '\n')


def check_dialogs(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    manager.go(BASE, 8, 'dialog-fixture')
    screen.chord('ctrl', 'shift', 'n')
    pos = manager.prompt('new-folder-dialog')
    x, y = move_dialog(screen, pos, PROMPT_SIZE, 'new-folder-moved')
    capture_png(guest, output, 'new-folder-moved')
    screen.click(x + PROMPT_SIZE[0] - 12, y - 13)
    screen.see('new-folder-dismissed', lambda im: not dialog_active(im, (x, y), PROMPT_SIZE))
    screen.chord('ctrl', 'shift', 'n')
    manager.prompt('new-folder-reopened')
    type_text(guest, 'zz-created-from-dialog')
    screen.key('ret')
    deadline = time.monotonic() + 10
    while True:
        snapshot = output_data(disk, output, guest, 'new-folder')
        check = subprocess.run(['debugfs', '-R', 'stat ' + BASE + '/zz-created-from-dialog',
                                snapshot], check=True, capture_output=True)
        if b'Type: directory' in check.stdout:
            fields = [line
                      for line in check.stdout.splitlines()
                      if line.lstrip().startswith((b'crtime:', b'mtime:', b'atime:'))]
            assert len(fields) == 3 and all(b'0x00000000:' not in line for line in fields), fields
            (output / 'new-folder-timestamps.txt').write_bytes(b'\n'.join(fields) + b'\n')
            break
        assert time.monotonic() < deadline, check.stderr
        time.sleep(.15)
    manager.context(5, 'with')
    pos = wait_dialog(screen, (manager.x, manager.y), SIZE, CHOOSER_SIZE, 'open-with-dialog')
    x, y = move_dialog(screen, pos, CHOOSER_SIZE, 'open-with-moved')
    capture_png(guest, output, 'open-with-moved')
    screen.click(x + CHOOSER_SIZE[0] - 12, y - 13)
    screen.see('chooser-closed', lambda im: not dialog_active(im, (x, y), CHOOSER_SIZE))
    manager.properties(5)
    x, y = move_dialog(screen, manager.property_origin, PROPS_SIZE, 'properties-moved')
    manager.property_origin = (x, y)
    capture_png(guest, output, 'general-properties')
    manager.props(160, 24)
    screen.see('permissions-tab-active', lambda im: pixel(im, x+127, y+16) == BLUE)
    capture_png(guest, output, 'file-permissions')
    screen.click(x + PROPS_SIZE[0] - 12, y - 13)
    screen.see('properties-closed', lambda im: not dialog_active(im, (x, y), PROPS_SIZE))
    check_permissions(manager, disk, output)
    check_timestamp_updates(manager, disk, output)


def check_resize(manager, output):
    screen, guest = manager.screen, manager.guest
    x, y = manager.x, manager.y
    screen.drag(x + 110, y - 15, 147, 50)
    x, y = 37, 65
    screen.see('manager-moved', lambda im: manager_origin(im) == (x, y))
    manager.x, manager.y = x, y
    # Drag through several distinct extents while the guest uploads frames.
    start = (x + SIZE[0] + 2, y + SIZE[1] + 2)
    screen.move(*start)
    mouse(guest, button(True), display=screen.display)
    px, py = start
    motions = [(-37, -23), (29, 16), (-13, 8), (21, -1)] * 10
    motions += [(-45, -30), (-52, -32), (23, 12), (-95, -65), (28, 25),
                (-117, -83), (18, 15), (-115, -60), (-42, -50)]
    for dx, dy in motions:
        mouse(guest, rel('x', dx), rel('y', dy), display=screen.display)
        px += dx
        py += dy
        time.sleep(.018)
    mouse(guest, button(False), display=screen.display)
    screen.x, screen.y = px, py
    # The old bottom-right corner must now be outside the client, and the
    # narrowed window still has to paint its navigation pane and title.
    screen.see('resized-manager-visible', lambda im:
               manager_origin(im) == (x, y) and pixel(im, x + 650, y + 380) != FACE)
    capture_png(guest, output, 'file-manager-resized')
    width = px - x - 2
    screen.click(x + width - 50, y - 13)
    screen.see('maximized-manager', lambda im: manager_origin(im) == (5, 29))
    screen.click(screen.width - 55, 15)
    screen.see('restored-manager', lambda im: manager_origin(im) == (x, y))
    screen.chord('ctrl', 'l')
    screen.check('address-still-editable', (x + 150, y + 38, BLUE))
    screen.key('esc')
    assert 'file-manager:' not in guest.text(), guest.text()[-1800:]


def exercise(manager, disk, output):
    screen, guest = manager.screen, manager.guest
    check_tree(manager, output)
    capture_png(guest, output, 'file-manager')
    associate(manager, disk, output)
    check_icons(manager, disk, output)
    manager.go(BASE, 8, 'moves-source')
    manager.transfer(4, BASE + '/backup', 'move')
    wait_file(guest, disk, output, BASE + '/backup/notes with spaces.TXT', TEXT.encode())
    manager.go(BASE + '/backup', 2, 'moved-file')
    manager.transfer(1, BASE, 'move')
    wait_file(guest, disk, output, BASE + '/notes with spaces.TXT', TEXT.encode())
    check_permissions(manager, disk, output)
    find_actions(manager, disk, output)
    logout(screen)
    screen = verify_profile(screen, disk, output, alice=True, count=2)
    logout(screen)
    verify_profile(screen, disk, output, alice=False, count=3)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm','tcg'), default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--corrupt-stock', action='store_true')
    mode.add_argument('--directory-defaults', action='store_true')
    mode.add_argument('--tree', action='store_true')
    mode.add_argument('--resize', action='store_true')
    mode.add_argument('--overlays', action='store_true')
    mode.add_argument('--dialogs', action='store_true')
    mode.add_argument('--abi-probe', action='store_true',
                      help='use a system built with GULTALL_M33_PROBE=1')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    seed(disk, output, args.corrupt_stock)
    export = None
    if args.abi_probe:
        export = output / 'host-export'
        export.mkdir()
        (export / 'src').write_bytes(b'host-src\n')
        (export / 'folder').mkdir()
        virtiofsd = shutil.which('virtiofsd') or '/usr/libexec/virtiofsd'
        share_ctx = virtiofs_backend(virtiofsd, export, output / 'virtiofsd.log')
    else:
        share_ctx = nullcontext((None, None))
    with share_ctx as (_, socket):
        guest_ctx = (
            Guest(4, 'desktop', root=output, graphics=True, system_image=disk, ram=1024,
                  debug_exit=False, accel=args.accel, graphics_size=(800, 600),
                  allow_reboot=True, extra_options=('-no-shutdown',),
                  host_share_socket=socket)
            if socket is not None
            else boot(disk, output, 'desktop', args.accel)
        )
        with guest_ctx as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            if socket is not None:
                guest.wait('virtio-fs: mounted /mnt/host', timeout=60)
            label_pixels(guest.capture('version', display=0), 'Milestone 39a', 181)
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            screen = launcher(guest)
            close_welcome(guest, screen, 'welcome')
            if args.abi_probe:
                launch_terminal(screen)
                command(guest,
                        '/tests/acl_probe 2 > ~/m39a-abi-probe && '
                        'mkdir ~/nometa-parent && mkdir ~/nometa-parent/target && '
                        'acl set ~/nometa-parent/target --owner rwx --world none && '
                        'write ~/m39a-probe-done yes')
                data = wait_file(guest, disk, output, '/home/alice/m39a-probe-done', b'yes')
                proof = read_file(data, '/home/alice/m39a-abi-probe')
                assert proof == b'M33 ACL probe passed\n', proof
                output.joinpath('abi-probe.txt').write_bytes(proof)
                command(guest, 'exit')
                # R39A-07: attempting a fresh manifest icon save on writable virtio-fs
                # must fail cleanly without leaving hidden .gultall-settings-* files.
                manager = Manager(screen)
                manager.go('/mnt/host', 2, 'virtiofs-root')
                manager.properties(0, folder=True)
                manager.props(265, 24)
                manager.props(175, 115)
                manager.props(32, 179)
                manager.props(445, PROPS_H - 22)
                time.sleep(1.0)
                screen.key('esc')
                assert list((export / 'folder').iterdir()) == [], list((export / 'folder').iterdir())
                assert (export / 'src').read_bytes() == b'host-src\n'
                assert not (export / 'dst').exists()
                # R39A-08: an owner-rwx folder without directory FS_METADATA must
                # still allow saving a shipped folder icon via File Manager Properties.
                manager.go('/data/home/alice/nometa-parent', 1, 'nometa-parent')
                manager.properties(0, folder=True)
                manager.props(265, 24)
                manager.props(175, 115)
                manager.props(32, 179)
                manager.props(445, PROPS_H - 22)
                data = wait_file(guest, disk, output,
                                 '/home/alice/nometa-parent/target/.folder.jsonc',
                                 b'{"icon":{"global":"program"}}')
                manifest_bytes = read_file(data, '/home/alice/nometa-parent/target/.folder.jsonc')
                assert manifest_bytes == b'{"icon":{"global":"program"}}', manifest_bytes
                print(f'M39a {args.accel}: native ACL, conditional rename/remove, staging, and virtio-fs probe')
                return
            manager = Manager(screen)
            if args.dialogs:
                check_dialogs(manager, disk, output)
                print(f'M39a {args.accel}: draggable native file dialogs and permission editor')
                return
            if args.overlays:
                check_overlays(manager, disk, output)
                print(f'M39a {args.accel}: shared file context menu and Open With')
                return
            if args.resize:
                check_toolbar(manager, output)
                check_resize(manager, output)
                print(f'M39a {args.accel}: drag resize, maximize and restore')
                return
            if args.tree:
                check_tree(manager, output)
                print(f'M39a {args.accel}: expandable navigation tree and history selection')
                return
            if args.directory_defaults:
                directory_defaults(manager, disk, output)
                print(f'M39a {args.accel}: independent default file and folder ACL edits')
                return
            if args.corrupt_stock:
                manager.go(BASE + '/media', 2)
                manager.icon(0, BUILTIN, 'oversized-icon-built-in-fallback')
                manager.icon(1, BUILTIN, 'unknown-id-built-in-fallback')
                manager.double(0)
                manager.wait_rows('navigation-with-corrupt-stock', 1)
                capture_png(guest, output, 'built-in-fallback')
            else:
                exercise(manager, disk, output)
    print(f'M39a {args.accel}: {"corrupt stock fallback" if args.corrupt_stock else "installed desktop workflows"}')


if __name__ == '__main__':
    main()
