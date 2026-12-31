#!/usr/bin/env python3
"""Exercise installed desktop file associations and the shell Open command."""

import argparse
from itertools import product
import json
from pathlib import Path
import subprocess
import time

from PIL import Image

import disk_layout
from check_framebuffer import read_ppm

from m36_launcher import ACTIVE, launcher
from m36i_graphics import paint_origin
from gultall import ROOT, acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m28a import command as console_command
from qualify_m28b import console_ready
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import opaque_points, replace_partition
from qualify_m34d import data_snapshot
from qualify_m36a import ALICE, OWNER, close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import (
    CHOOSER_SIZE, FIND_FACE, CurrentFind, Manager, dialog_active, editor_origin, launch_terminal, logout,
    read_file, wait_dialog, wait_file,
)
from qualify_m39b import PICKER, active_application, enter, locate, terminal_focus
from qualify_m40a_desktop import click

TYPE_FILE = 'file-associations.jsonc'
LEGACY_FILE = 'file-association-jpg.jsonc'
EDITOR = '/usr/launcher/editor.jsonc'
JSON_EDITOR = '/usr/launcher/json-editor.jsonc'
SETTINGS = (650, 412)
RED = bytes((226, 76, 37))
SHARED_JPEG = '/data/shared/m40e-shared.JPEG'
DOCUMENTS = '/data/home/alice/open-test'
BOGUS = '/data/shared/m40e-probe.missing'
LONG_FOLDER = '/shared/m40e-long'
LONG_PART = 'a' * 210
LONG_PATH = '/data' + LONG_FOLDER + ('/' + LONG_PART) * 20 + '/notes.txt'
PROBES = {
    'setup': '''
        mkdir ~/open-test
        write ~/open-test/item.jpg '{"witness":"jpg"}'
        write "/home/alice/open-test/photo with spaces.jpeg" '{"witness":"jpeg"}'
        write ~/open-test/ordinary.txt 'plain-text-witness'
        ln -s '/data/home/alice/open-test/photo with spaces.jpeg' ~/Desktop/Photo
        fetch > ~/m40e-fetch
        cat /sys/summary > ~/m40e-summary
        man --plain open > ~/m40e-open-man
        write ~/m40e-setup ready
    ''',
    'pickers': """
        mkdir ~/inside ~/inside/one ~/inside/one/two ~/inside/one/two/three
        mkdir ~/images ~/images/sub
        cp /data/shared/m40e-shared.JPEG ~/images/photo.jpeg
        cp /data/shared/m40e-shared.JPEG ~/images/sub/photo.jpeg
        write ~/images/extensionless unrelated
        write ~/images/sub/extensionless unrelated
        write ~/m40e-pickers ready
    """,
    'legacy': f'''
        write ~/etc/{LEGACY_FILE} '{{"handler":"{JSON_EDITOR}"}}'
        write ~/m40e-legacy ready
    ''',
    'long': f'''
        open "{LONG_PATH}"
        write ~/m40e-long $?
    ''',
    'unavailable': f'''
        write ~/etc/{TYPE_FILE} '{{"defaults":{{"image/jpeg":"/usr/launcher/gone.jsonc"}}}}'
        write ~/m40e-unavailable ready
    ''',
}
for marker, operand in {
    'unknown': BOGUS, 'open-once': BOGUS, 'unavailable-handler': SHARED_JPEG,
    'custom-ask': '/data/home/alice/example.RENAMED',
    'missing-path': '/data/shared/absent.jpeg', 'directory-rejected': '/data/shared',
}.items():
    PROBES[marker] = f'open "{operand}"\nwrite ~/m40e-{marker} $?'



def seed(disk, output):
    data = output / 'enrolled.img'
    photo = output / 'photo.jpg'
    Image.new('RGB', (148, 112), tuple(RED)).save(photo, quality=96)
    acl = output / 'readable.acl'
    acl.write_bytes(acl_value(False, 0o644))
    lines = [
        f'write {photo} /shared/{Path(SHARED_JPEG).name}',
        f'ea_set -f {acl} /shared/{Path(SHARED_JPEG).name} trusted.gultall.acl',
        f'write {photo} /shared/{Path(BOGUS).name}',
        f'ea_set -f {acl} /shared/{Path(BOGUS).name} trusted.gultall.acl',
    ]
    folder_acl = output / 'directory.acl'
    folder_acl.write_bytes(acl_value(True, 0o755))
    for folder in ('/shared/outside', '/shared/outside/one', '/shared/outside/one/two',
                   '/shared/outside/one/two/three'):
        lines.extend((f'mkdir {folder}', f'ea_set -f {folder_acl} {folder} trusted.gultall.acl'))
    text = output / 'long-notes'
    text.write_bytes(b'Long native path witness')
    lines.extend((f'mkdir {LONG_FOLDER}', f'ea_set -f {folder_acl} {LONG_FOLDER} trusted.gultall.acl',
                  f'cd {LONG_FOLDER}'))
    for _ in range(20):
        lines.extend((f'mkdir {LONG_PART}', f'ea_set -f {folder_acl} {LONG_PART} trusted.gultall.acl',
                      f'cd {LONG_PART}'))
    lines.extend((f'write {text} notes.txt', f'ea_set -f {acl} notes.txt trusted.gultall.acl', 'cd /'))
    for name, code in PROBES.items():
        script = output / name
        script.write_text('\n'.join(line.strip() for line in code.splitlines() if line.strip()) + '\n')
        lines.append(f'write {script} /home/alice/.m40e-{name}')
    batch = output / 'seed.debugfs'
    batch.write_text('\n'.join(lines) + '\n')
    result = subprocess.run(['debugfs', '-w', '-f', batch, data], check=True, capture_output=True, text=True)
    assert result.stdout.count('Allocated inode:') == len(PROBES) + 3, result
    replace_partition(disk, layout(disk).parts[2], data)


def root_window(screen, size, label, sample, expected):
    w, h = size

    def position(im):
        return next(((x, y)
                     for y in range(24, im[1] - h)
                     for x in range(1, im[0] - w)
                     if pixel(im, x + sample[0], y + sample[1]) == expected
                     and dialog_active(im, (x, y), size)), None)

    return position(screen.see(label, lambda im: position(im) is not None))


class FindWindow(CurrentFind):
    def __init__(self, screen):
        self.screen = screen

        def position(im):
            # Find uses ordinary cascading placement. A partially visible
            # window still has a title bar and a visible upper-left client.
            return next(((x, y) for y in range(24, screen.top)
                         for x in range(1, im[0] - 101)
                         if pixel(im, x + 100, y - 24) == ACTIVE
                         and pixel(im, x - 1, y - 24) == bytes.fromhex('25364c')
                         and pixel(im, x + 1, y + 1) == FIND_FACE), None)

        self.x, self.y = position(screen.see('find-active-shell-launch', lambda im: position(im) is not None))
        self.screen.drag(self.x + 100, self.y - 13, 150, 70)
        self.x, self.y = root_window(self.screen, (688, 346), 'find-positioned', (1, 1), FIND_FACE)


def observed_file(desktop, path, predicate):
    until = time.monotonic() + 10
    while time.monotonic() < until:
        snapshot = data_snapshot(desktop.disk, desktop.output, 'observed.ext4', desktop.guest)
        try:
            value = read_file(snapshot, path, missing_ok=True)
        except AssertionError as error:
            if b'bitmap checksum does not match bitmap' not in error.args[0]:
                raise
        else:
            if predicate(value):
                return value
        time.sleep(.15)
    raise AssertionError(f'expected file state was not observed at {path}')


class Desktop:
    def __init__(self, guest, disk, output):
        self.guest = guest
        self.disk = disk
        self.output = output
        self.terminal = None

    def login(self, account, ordinal, count):
        sign_in(self.guest, *account, ordinal, count)
        self.screen = launcher(self.guest)
        self.home = '/home/' + account[0]
        close_welcome(self.guest, self.screen, f'welcome-{count}')
        launch_terminal(self.screen)
        self.terminal = active_application(self.screen, (512, 288), 'shell-terminal')

    def shell(self, line, *, focus=True):
        if focus:
            self.screen.click(self.terminal[0] + 98, self.terminal[1] + 85)
            terminal_focus(self.screen, self.terminal)
        command(self.guest, line)

    def witness(self, name, expected=b'ready'):
        return wait_file(self.guest, self.disk, self.output, f'{self.home}/m40e-{name}', expected)

    def probe(self, name):
        self.shell(f'shell ~/.m40e-{name}')
        return self.witness(name)

    def profile(self, name, handler, *, missing=False):
        path = f'{self.home}/etc/{name}'
        if name == TYPE_FILE and not missing:
            return self.mapping('defaults', 'image/jpeg', handler)
        if missing:
            return observed_file(self, path, lambda value: value is None)
        else:
            snapshot = wait_file(self.guest, self.disk, self.output, path,
                                 json.dumps({'handler': handler}, separators=(',', ':')).encode())
        return snapshot

    def mapping(self, table, key, expected):
        def matches(raw):
            if raw is None:
                return False
            values = json.loads(raw).get(table, {})
            return key in values and values[key] == expected

        return observed_file(self, f'{self.home}/etc/{TYPE_FILE}', matches)

    def settings(self):
        icon = opaque_points(ROOT / 'config/icons/appearance.png')
        self.screen.search('file associations', icon, 'settings-search')
        self.screen.key('ret')
        return root_window(self.screen, SETTINGS, 'file-associations', (12, 32), bytes.fromhex('596980'))

    def choose_type(self, origin, *, index=2):
        x, y = origin
        self.screen.click(x + 58, y + 43 + index * 24)
        self.screen.see('association-selected', lambda im:
                        pixel(im, x + 230, y + 43 + index * 24) == bytes.fromhex('22549b'))

    def set_editor(self):
        x, y = origin = self.settings()
        self.choose_type(origin)
        self.screen.click(x + 320, y + 43)
        self.screen.click(x + 295, y + 388)
        self.profile(TYPE_FILE, EDITOR)
        self.screen.chord('alt', 'f4')

    def reset(self, *, index, file):
        x, y = origin = self.settings()
        self.choose_type(origin, index=index)
        self.screen.click(x + 420, y + 388)
        self.profile(file, None, missing=file != TYPE_FILE)
        self.screen.chord('alt', 'f4')

    def editor(self, name):
        def document(im):
            origin = editor_origin(im)
            if not origin:
                return False
            x, y = origin
            # A populated, focused document has foreground text on its first line.
            return sum(rgb > 135 for rgb in region(im, x + 18, y + 32, 168, 32)[::3]) > 50
        self.screen.see(name, document)
        self.screen.chord('alt', 'f4')

    def image(self, name):
        colors = tuple(bytes(rgb) for rgb in product(*(range(c - 2, c + 3) for c in RED)))
        self.screen.see(name, lambda im: any(im[2].count(color) > 4000 for color in colors)
                        and editor_origin(im) is None)
        self.screen.chord('alt', 'f4')

    def open_cli(self, operand):
        self.shell(f'open "{operand}"')

    def cli_status(self, marker, expected):
        self.shell(f'write ~/m40e-{marker} $?')
        return self.witness(marker, expected)

    def find(self, root, pattern, search=None):
        if search is None:
            self.shell('find-window &')
            search = FindWindow(self.screen)
        def filename(im):
            row = region(im, search.x + 14, search.y + 109, 144, 21)
            return bytes(channel > 110 for channel in row[::3])

        before = filename(read_ppm(self.guest.capture('find-before-search', display=1)))
        search.search(root, pattern, 'root')
        self.screen.see('find-replaced-result', lambda im: filename(im) != before and
                        filename(im).count(1) > 28)
        search.wait_rows('find-result', 1)
        search.select(0)
        return search

    def open_find(self, root, pattern, search=None):
        search = self.find(root, pattern, search)
        search.click(540, 324)
        return search

    def cancel_cli(self, marker):
        self.shell(f'shell ~/.m40e-{marker}')
        root_window(self.screen, CHOOSER_SIZE, marker + '-chooser', (12, 88), bytes.fromhex('657b96'))
        self.screen.key('esc')
        self.witness(marker, b'1')


def exercise(desktop):
    screen, guest = desktop.screen, desktop.guest
    snapshot = desktop.probe('setup')
    fetch = read_file(snapshot, '/home/alice/m40e-fetch')
    summary = read_file(snapshot, '/home/alice/m40e-summary')
    manual = read_file(snapshot, '/home/alice/m40e-open-man')
    assert b'Milestone 40e' in fetch and b'0.40.5' in fetch
    assert json.loads(summary)['kernel_release'] == '0.40.5'
    assert b'Exit status is 0' in manual and b'chooser was cancelled' in b' '.join(manual.split())
    (desktop.output / 'fetch.txt').write_bytes(fetch)
    (desktop.output / 'sys-summary.json').write_bytes(summary)
    (desktop.output / 'open-man.txt').write_bytes(manual)

    desktop.set_editor()
    desktop.shell(f'file-manager {DOCUMENTS} &')
    manager = Manager(screen, launch=False)
    manager.wait_rows('file-manager-association-files', 3)
    manager.double(0)
    desktop.editor('jpg-opens-in-editor')
    screen.chord('alt', 'f4')

    desktop.shell(f'cd {DOCUMENTS}')
    desktop.open_cli('photo with spaces.jpeg')
    desktop.editor('jpeg-with-spaces-opens-in-editor')
    desktop.cli_status('cli-spaces', b'0')

    search = desktop.open_find(DOCUMENTS, 'item.jpg')
    desktop.editor('find-jpg-opens-in-editor')
    search.front()
    screen.chord('alt', 'f4')

    screen.see('desktop-photo-shortcut', lambda im:
               pixel(im, 60, 242) != pixel(im, 20, 242))
    click(screen, (60, 244), count=2)
    desktop.editor('shortcut-jpeg-opens-in-editor')

    desktop.probe('legacy')
    desktop.open_cli(f'{DOCUMENTS}/item.jpg')
    screen.see('legacy-exception-launches-json-editor', lambda im:
               im[2].count(bytes.fromhex('171d27')) > 3000 and editor_origin(im) is None)
    screen.chord('alt', 'f4')
    desktop.cli_status('legacy-status', b'0')
    desktop.reset(index=9, file=LEGACY_FILE)
    desktop.open_cli(f'{DOCUMENTS}/item.jpg')
    desktop.editor('jpg-inherits-editor-after-reset')
    desktop.cli_status('legacy-reset-status', b'0')

    logout(screen)
    desktop.login(OWNER, 1000, 2)
    desktop.profile(TYPE_FILE, None, missing=True)
    desktop.open_cli(SHARED_JPEG)
    desktop.image('other-account-uses-image-viewer')
    desktop.cli_status('owner-default', b'0')
    logout(desktop.screen)

    desktop.login(ALICE, 1001, 3)
    desktop.profile(TYPE_FILE, EDITOR)
    desktop.open_cli(f'{DOCUMENTS}/photo with spaces.jpeg')
    desktop.editor('jpeg-default-persists-for-alice')
    desktop.cli_status('persistent', b'0')
    desktop.reset(index=2, file=TYPE_FILE)

    search = desktop.open_find('/data/shared', Path(SHARED_JPEG).name)
    desktop.image('find-image-after-reset')
    search.front()
    search = desktop.open_find(DOCUMENTS, 'ordinary.txt', search)
    desktop.editor('find-ordinary-text')
    search.front()
    search = desktop.open_find('/data/home/alice', 'open-test', search)
    manager = Manager(desktop.screen, launch=False)
    manager.wait_rows('find-opens-directory', 3)
    desktop.screen.chord('alt', 'f4')
    search.front()

    search = desktop.open_find('/bin', 'bitblast', search)
    wait_dialog(desktop.screen, (search.x, search.y), (688, 346), CHOOSER_SIZE, 'find-bitblast-chooser')
    desktop.screen.key('esc')
    search.front()
    desktop.screen.chord('alt', 'f4')

    exercise_open_outcomes(desktop)


def exercise_mappings(desktop):
    from qualify_m19b import type_text

    screen = desktop.screen
    mime = 'text/x-notebook'
    x, y = origin = desktop.settings()

    def field(index, value):
        screen.click(x + 110, y + 70 + index * 60)
        screen.chord('ctrl', 'a')
        type_text(desktop.guest, value)

    screen.click(x + 47, y + 388)
    field(0, mime)
    field(1, 'Notebook')
    field(2, '.PNOTE')
    screen.click(x + 295, y + 388)
    desktop.mapping('types', mime, 'Notebook')
    desktop.mapping('extensions', 'pnote', mime)

    desktop.choose_type(origin, index=5)
    screen.click(x + 321, y + 43)
    screen.click(x + 295, y + 388)
    desktop.mapping('defaults', mime, EDITOR)

    screen.click(x + 165, y + 388)
    field(1, 'Personal notes')
    field(2, '.renamed, .txt')
    screen.click(x + 295, y + 388)
    desktop.mapping('types', mime, 'Personal notes')
    desktop.mapping('extensions', 'pnote', None)
    desktop.mapping('extensions', 'renamed', mime)
    desktop.mapping('extensions', 'txt', mime)
    screen.chord('alt', 'f4')

    desktop.shell('write ~/example.RENAMED personalized')
    desktop.open_cli(f'{desktop.home}/example.RENAMED')
    desktop.editor('custom-mime-opens-in-editor')
    desktop.cli_status('custom-mime', b'0')

    x, y = origin = desktop.settings()
    desktop.choose_type(origin, index=6)
    screen.click(x + 323, y + 43 + 4 * 24)
    screen.click(x + 295, y + 388)
    desktop.mapping('defaults', mime, 'ask')
    screen.chord('alt', 'f4')
    desktop.cancel_cli('custom-ask')

    x, y = origin = desktop.settings()
    desktop.choose_type(origin, index=6)
    screen.click(x + 165, y + 388)
    screen.click(x + 423, y + 388)
    desktop.mapping('types', mime, None)
    desktop.mapping('extensions', 'renamed', None)
    desktop.mapping('extensions', 'txt', None)
    screen.chord('alt', 'f4')

    exercise_overlapping_mappings(desktop)


def exercise_overlapping_mappings(desktop):
    from qualify_m19b import type_text

    screen = desktop.screen

    def field(origin, index, value):
        x, y = origin
        screen.click(x + 110, y + 70 + index * 60)
        screen.chord('ctrl', 'a')
        type_text(desktop.guest, value)

    # Disjoint edits across two open File Associations windows: Window 1 edits
    # only the JPEG display name while Window 2 reassigns `jpeg` to PNG first.
    first = desktop.settings()
    desktop.choose_type(first, index=2)
    screen.click(first[0] + 165, first[1] + 388)
    field(first, 1, 'Reviewer JPEG')

    second = desktop.settings()
    desktop.choose_type(second, index=5)
    screen.click(second[0] + 165, second[1] + 388)
    field(second, 2, 'png, jpeg')
    screen.click(second[0] + 295, second[1] + 388)
    desktop.mapping('extensions', 'jpeg', 'image/png')
    screen.chord('alt', 'f4')

    screen.click(first[0] + 100, first[1] - 12)
    screen.see('first-editor-refocused', lambda im: dialog_active(im, first, SETTINGS))
    screen.click(first[0] + 295, first[1] + 388)
    raw = desktop.mapping('types', 'image/jpeg', 'Reviewer JPEG')
    assert json.loads(raw).get('extensions', {}).get('jpeg') == 'image/png', raw
    screen.chord('alt', 'f4')

    # Genuine same-mapping conflict: two windows edit Bitmap's display name.
    # First save in Window 1 must report a conflict without overwriting;
    # resubmitting Save applies Window 1's change while keeping `jpeg -> image/png`.
    first = desktop.settings()
    desktop.choose_type(first, index=0)
    screen.click(first[0] + 165, first[1] + 388)
    field(first, 1, 'First Bitmap')

    second = desktop.settings()
    desktop.choose_type(second, index=0)
    screen.click(second[0] + 165, second[1] + 388)
    field(second, 1, 'Second Bitmap')
    screen.click(second[0] + 295, second[1] + 388)
    desktop.mapping('types', 'image/bmp', 'Second Bitmap')
    screen.chord('alt', 'f4')

    screen.click(first[0] + 100, first[1] - 12)
    screen.see('conflict-editor-refocused', lambda im: dialog_active(im, first, SETTINGS))
    screen.click(first[0] + 295, first[1] + 388)

    def conflict_banner(im):
        band = region(im, first[0] + 16, first[1] + 343, 420, 24)
        return sum(band[i] > 180 and band[i] - band[i + 1] > 40 for i in range(0, len(band), 3)) > 20

    screen.see('same-mapping-conflict', conflict_banner)
    raw = desktop.mapping('types', 'image/bmp', 'Second Bitmap')
    assert json.loads(raw).get('extensions', {}).get('jpeg') == 'image/png', raw

    screen.click(first[0] + 295, first[1] + 388)
    raw = desktop.mapping('types', 'image/bmp', 'First Bitmap')
    assert json.loads(raw).get('extensions', {}).get('jpeg') == 'image/png', raw
    screen.chord('alt', 'f4')


def exercise_open_outcomes(desktop):
    desktop.cancel_cli('unknown')
    desktop.shell('shell ~/.m40e-open-once')
    x, y = root_window(desktop.screen, CHOOSER_SIZE, 'open-once-chooser',
                       (12, 88), bytes.fromhex('657b96'))
    desktop.screen.click(x + 85, y + 147)
    desktop.screen.click(x + 53, y + 342)
    desktop.image('open-once-launches-image-viewer')
    desktop.witness('open-once', b'0')
    desktop.profile('file-association-missing.jsonc', None, missing=True)
    desktop.probe('unavailable')
    desktop.cancel_cli('unavailable-handler')
    for marker in ('missing-path', 'directory-rejected'):
        desktop.shell(f'shell ~/.m40e-{marker}')
        desktop.witness(marker, b'1')
    assert len(LONG_PATH) > 4096
    desktop.shell('shell ~/.m40e-long')
    desktop.editor('long-native-path-opens-in-editor')
    desktop.witness('long', b'0')
    desktop.shell('editor /bin/bitblast')
    root_window(desktop.screen, (448, 134), 'editor-invalid-utf8', (5, 5), bytes.fromhex('172333'))
    desktop.screen.key('ret')


def picker_location(screen, picker, directory):
    x, y = picker
    screen.click(x + 205, y + 22)
    screen.chord('ctrl', 'a')
    enter(screen, directory)


def picker_parents(screen, picker, label):
    x, y = picker
    for scope, directory in [('home', '~/inside/one/two/three'),
                             ('outside', '/data/shared/outside/one/two/three')]:
        picker_location(screen, picker, directory)
        # A deep location displays its nearest three components. Up and the
        # first ancestor each change the path in the location field.
        field = lambda im: region(im, x + 156, y + 10, 450, 23)
        image = screen.see(f'{label}-{scope}-deep', lambda im:
                           pixel(im, x + 110, y + 65 + 4 * 23 + 10)[2] > 77)
        before = field(image)
        screen.click(x + 99, y + 22)
        image = screen.see(f'{label}-{scope}-up', lambda im: field(im) != before)
        before = field(image)
        screen.click(x + 65, y + 65 + 2 * 23 + 10)
        screen.see(f'{label}-{scope}-ancestor', lambda im: field(im) != before)


def picker_name(screen, picker, name):
    x, y = picker
    screen.click(x + 205, y + 312)
    screen.chord('ctrl', 'a')
    enter(screen, name)


def overwrite_cancel(screen, picker, label):
    screen.see(label, lambda im: dialog_active(im, picker, PICKER)
               and im[2].count(bytes.fromhex('ae7818')) > 50)
    screen.key('esc')
    screen.key('esc')


def exercise_pickers(desktop):
    desktop.probe('pickers')
    screen = desktop.screen

    def visible(path):
        return observed_file(desktop, desktop.home + '/' + path, lambda value: value is not None)

    desktop.shell('editor')
    frame = screen.see('picker-editor-started', editor_origin)
    parent = editor_origin(frame)
    size = (512, 288)
    screen.chord('ctrl', 'o')
    picker = locate(screen, parent, size, 'editor-open-ancestors')
    picker_parents(screen, picker, 'open')
    screen.key('esc')

    enter(screen, 'typed')
    screen.chord('ctrl', 's')
    picker = locate(screen, parent, size, 'editor-first-save')
    picker_parents(screen, picker, 'save')
    picker_name(screen, picker, '~/inside/first')
    assert visible('inside/first.txt').startswith(b'typed')
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-save-as')
    picker_name(screen, picker, 'second')
    assert visible('inside/second.txt').startswith(b'typed')
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-explicit-extension')
    picker_name(screen, picker, 'explicit.custom')
    assert visible('inside/explicit.custom').startswith(b'typed')
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'editor-overwrite-extension')
    picker_name(screen, picker, 'first')
    overwrite_cancel(screen, picker, 'editor-confirm-auto-suffixed-destination')
    assert visible('inside/first.txt').startswith(b'typed')
    screen.chord('ctrl', 'n')
    enter(screen, 'explicit')
    screen.chord('ctrl', 's')
    picker = locate(screen, parent, size, 'editor-first-save-explicit')
    picker_name(screen, picker, '~/inside/first.explicit')
    assert visible('inside/first.explicit').startswith(b'explicit')
    screen.chord('alt', 'f4')

    desktop.shell('paint')
    parent = paint_origin(screen.see('picker-paint-started', paint_origin))
    size = (640, 420)
    screen.chord('ctrl', 's')
    picker = locate(screen, parent, size, 'paint-first-save')
    picker_name(screen, picker, '~/inside/sketch')
    png = b'\x89PNG\r\n\x1a\n'
    original = visible('inside/sketch.png')
    assert original.startswith(png)
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'paint-save-as')
    picker_name(screen, picker, 'second-sketch')
    assert visible('inside/second-sketch.png').startswith(png)
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'paint-explicit-extension')
    picker_name(screen, picker, 'explicit.sketch')
    assert visible('inside/explicit.sketch').startswith(png)
    screen.chord('ctrl', 'shift', 's')
    picker = locate(screen, parent, size, 'paint-overwrite-extension')
    picker_name(screen, picker, 'sketch')
    overwrite_cancel(screen, picker, 'paint-confirm-auto-suffixed-destination')
    assert visible('inside/sketch.png') == original
    screen.chord('ctrl', 'n')
    locate(screen, parent, size, 'paint-new-canvas', (448, 112))
    screen.key('left')
    screen.key('ret')
    screen.chord('ctrl', 's')
    picker = locate(screen, parent, size, 'paint-first-save-explicit')
    picker_name(screen, picker, '~/inside/first-sketch.explicit')
    assert visible('inside/first-sketch.explicit').startswith(png)
    screen.chord('alt', 'f4')

    desktop.shell('image-viewer')
    size = (624, 420)
    parent = active_application(screen, size, 'picker-viewer-started')
    screen.chord('ctrl', 'o')
    picker = locate(screen, parent, size, 'image-viewer-filter')
    picker_location(screen, picker, '~/images')
    x, y = picker

    def row(im, at):
        return sum(channel > 150 for channel in region(im, x + 156, y + 65 + at * 23, 132, 23)[::3]) > 30

    screen.see('filter-all-files', lambda im: row(im, 2))
    screen.click(x + 250, y + 337)
    # Choose the JPEG-only filter with the pointer.
    screen.click(x + 220, y + 317)
    screen.see('filter-jpeg-keeps-folder', lambda im: row(im, 0) and row(im, 1) and not row(im, 2))
    screen.click(x + 205, y + 76)
    screen.key('ret')
    screen.move(23, 532)
    screen.see('filter-retained-in-child', lambda im: row(im, 0) and not row(im, 1))
    screen.click(x + 250, y + 337)
    screen.key('home')
    screen.key('ret')
    screen.move(23, 532)
    screen.see('all-files-restores-extensionless', lambda im: row(im, 0) and row(im, 1))
    screen.key('esc')
    screen.chord('alt', 'f4')


def exercise_recovery(system, enrolled, output, accel):
    boot = boot_image(system, enrolled, output, installed_mode=True)
    installed = layout(boot)
    recovery = output / 'recovery.img'
    disk_layout.create_image(recovery, installed.identity, [
        (part.kind, part.identity, part.name, output / file)
        for part, file in zip(installed.parts[:2], ('efi.img', 'root.img'), strict=True)
    ])
    with Guest(4, 'recovery', root=output, graphics=True, system_image=recovery,
               ram=1024, debug_exit=False, accel=accel) as guest:
        console_ready(guest)
        console_command(guest, 'open /etc/version.jsonc', 'open: desktop session unavailable')
        console_command(guest, 'echo $?', '1')
        console_command(guest, 'open', 'usage: open PATH')
        console_command(guest, 'echo $?', '2')
    print(f'{accel}: Open rejects a missing desktop session and incorrect operand count')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--recovery', action='store_true', help='exercise Open in the recovery shell')
    mode.add_argument('--mappings', action='store_true', help='exercise editing the MIME and extension maps')
    mode.add_argument('--open-outcomes', action='store_true', help='exercise chooser and shell status paths')
    mode.add_argument('--pickers', action='store_true', help='exercise the Open and Save dialog debt')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    if args.recovery:
        exercise_recovery(args.system, args.enrolled, output, args.accel)
        return
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    seed(disk, output)
    with Guest(4, 'associations', root=output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=args.accel, graphics_size=(800, 600)) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 40e', 181)
        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)
        try:
            if args.mappings:
                exercise_mappings(desktop)
            elif args.pickers:
                exercise_pickers(desktop)
            elif args.open_outcomes:
                exercise_open_outcomes(desktop)
            else:
                exercise(desktop)
        except (AssertionError, ValueError):
            guest.capture('qualification-failure', display=1)
            raise
    scope = 'MIME mapping editor' if args.mappings else 'Open and Save debt' if args.pickers else 'file associations and shell Open'
    print(f'{args.accel}: installed {scope} passed')


if __name__ == '__main__':
    main()
