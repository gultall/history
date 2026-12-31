#!/usr/bin/env python3
"""Qualify graphical Find using installed Gultall, guest input and scanout."""
import argparse
from functools import lru_cache
from pathlib import Path
import subprocess
import time

from PIL import Image, ImageDraw, ImageFont

import disk_layout
from gultall import ROOT, acl_value
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m18a import MENU_HIGHLIGHT
from qualify_m19b import type_text
from qualify_m19c import GRAY, bar
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_login import boot_image
from qualify_m32b import content_origin, region, welcome
from qualify_m33 import sign_in
from qualify_m34a import Launcher, ROW, replace_partition, screen_guest

ROOT_PATH = '/data/shared/m34c'
BULK_PATH = '/data/shared/m34c-bulk'
LONG_ROOT = '/data/shared/m34c-long'
LONG_PARTS = ['a' * 204] * 20
LONG_NAME = 'tail notes.txt'
LONG_FILE = '/'.join([LONG_ROOT, *LONG_PARTS, LONG_NAME])
LONG_DOCUMENT = 'long path document\n'
LONG_EDIT = 'updated '
FILE = 'release notes.txt'
DOCUMENTS = {'alpha': 'ALPHA DOCUMENT\n', 'beta': 'BETA DOCUMENT\n',
             'private': 'PRIVATE DOCUMENT\n'}
FACE = bytes.fromhex('1e242e')
PAPER = bytes.fromhex('121720')
SELECTED = bytes.fromhex('244e95')
ENABLED = bytes.fromhex('343e50')
EDITOR = bytes.fromhex('161d28')
TITLE = bytes.fromhex('2f609f')


def seed(disk, output):
    data = output / 'enrolled.img'
    partition = layout(disk).parts[-1]
    acl = {}
    for key, directory, mode in [('public', True, 0o755), ('private', True, 0o711),
                                 ('file', False, 0o644), ('writable', False, 0o666)]:
        acl[key] = output / (key + '.acl')
        acl[key].write_bytes(acl_value(directory, mode))
    commands = []

    def create(command, address, access):
        commands.extend([command, f'ea_set -f {acl[access]} "{address}" trusted.gultall.acl'])

    fixture = '/shared/m34c'
    create(f'mkdir {fixture}', fixture, 'public')
    for name, contents in DOCUMENTS.items():
        source = output / f'{name}.txt'
        source.write_text(contents)
        directory = f'{fixture}/{name}'
        create(f'mkdir {directory}', directory, 'private' if name == 'private' else 'public')
        path = f'{directory}/{FILE}'
        create(f'write {source} "{path}"', path, 'file')
    bulk = '/shared/m34c-bulk'
    create(f'mkdir {bulk}', bulk, 'public')
    empty = output / 'empty-file'
    empty.touch()
    sample = f'{bulk}/sample'
    create(f'write {empty} {sample}', sample, 'file')
    # A tree large enough to stop with results even when the guest is fast.
    for group in range(96):
        directory = f'{bulk}/group-{group:02}'
        create(f'mkdir {directory}', directory, 'public')
        for entry in range(96):
            path = f'{directory}/entry-{entry:02}'
            commands.append(f'ln {sample} {path}')
    # debugfs does not update the inode's hard-link count when inserting names.
    commands.append(f'set_inode_field {sample} links_count {1 + 96 * 96}')
    # Build component by component so host tools never open a >4 KiB OS path.
    long_source = output / 'long-document'
    long_source.write_text(LONG_DOCUMENT)
    long_source.chmod(0o666)
    relative_root = LONG_ROOT.removeprefix('/data')
    create(f'mkdir {relative_root}', relative_root, 'public')
    commands.append(f'cd {relative_root}')
    for name in LONG_PARTS:
        create(f'mkdir {name}', name, 'public')
        commands.append(f'cd {name}')
    create(f'write {long_source} "{LONG_NAME}"', LONG_NAME, 'writable')
    script = output / 'fixture.debugfs'
    script.write_text('\n'.join(commands) + '\n')
    with (output / 'fixture.log').open('wb') as log:
        subprocess.run(['debugfs', '-w', '-f', script, data], check=True, stdout=log, stderr=log)
    fixture_log = (output / 'fixture.log').read_text()
    assert fixture_log.count('Allocated inode:') == 2 + len(DOCUMENTS)
    assert 'File not found' not in fixture_log and 'Could not allocate' not in fixture_log
    replace_partition(disk, partition, data)


@lru_cache(maxsize=128)
def glyph_mask(text):
    # Compare glyph silhouettes independently from the guest's exact hinting
    # and palette blend. The sample positions are Find's 14 px cells.
    font = ImageFont.truetype(ROOT / 'vendor/jetbrains-mono/JetBrainsMonoNL-Regular.ttf', 14)
    mask = Image.new('L', (8 * len(text), 24))
    draw = ImageDraw.Draw(mask)
    for column, glyph in enumerate(text):
        draw.text((8 * column, 18), glyph, font=font, fill=255, anchor='ls')
    return frozenset(i for i, value in enumerate(mask.tobytes()) if value > 16)


def reads(image, x, y, text, background):
    rgb = region(image, x, y, 8 * len(text), 24)
    mask = {i for i, red in enumerate(rgb[::3]) if red > background[0] + 13}
    expected = glyph_mask(text)
    return len(mask & expected) > 0.80 * len(mask | expected)


def origins():
    return [(37 + shift, 65 + shift) for shift in range(0, 6 * 56, 56)]


def active_origin(image, contents):
    return next(((x, y) for x, y in origins()
                 if pixel(image, x + 1, y + 1) == contents
                 and pixel(image, x + 1, y - 21) == TITLE), None)


class Find:
    def __init__(self, screen):
        self.screen = screen
        screen.menu()
        menu_y = screen.main + 2 * ROW + 2
        screen.move(40, menu_y + 12)
        screen.move(265, menu_y + 12)
        screen.check('find-submenu', (400, menu_y + 10, MENU_HIGHLIGHT))
        screen.click(265, menu_y + 12)
        frame = screen.see('find-idle', lambda im: active_origin(im, FACE) is not None)
        self.x, self.y = active_origin(frame, FACE)
        self.actions(frame, terminal=False, edit=False)

    def click(self, x, y):
        self.screen.click(self.x + x, self.y + y)

    def field(self, offset, value):
        self.click(225, offset)
        self.screen.chord('ctrl', 'a')
        type_text(self.screen.guest, value)

    def search(self, root, pattern, trigger):
        self.field(40, pattern)
        self.field(16, root)
        if trigger == 'root':
            self.screen.key('ret')
        elif trigger == 'pattern':
            self.click(225, 40)
            self.screen.key('ret')
        else:
            self.click(625, 20)
        self.screen.move(792, 532)

    def status(self, label, text):
        return self.screen.see(label, lambda im: reads(im, self.x + 10, self.y + 59, text, FACE))

    def row(self, frame, index, path, kind, *, selected=False):
        y = self.y + 108 + index * 24
        background = SELECTED if selected else PAPER
        name = path.rsplit('/', 1)[-1]
        assert reads(frame, self.x + 15, y, name, background), name
        assert reads(frame, self.x + 173, y, path, background), path
        assert reads(frame, self.x + 562, y, kind, background), kind

    def actions(self, frame, *, terminal, edit):
        for x, enabled in [(318, terminal), (502, edit)]:
            assert pixel(frame, self.x + x, self.y + 315) == (ENABLED if enabled else FACE)

    def select(self, index):
        self.click(30, 120 + index * 24)
        self.screen.move(792, 532)
        return self.screen.see('selection', lambda im: pixel(im, self.x + 10,
                                 self.y + 110 + index * 24) == SELECTED)

    def double_click(self, index):
        self.screen.move(self.x + 30, self.y + 120 + index * 24)
        for _ in range(2):
            mouse(self.screen.guest, button(True), display=1)
            mouse(self.screen.guest, button(False), display=1)
            time.sleep(.04)

    def front(self):
        return self.screen.see('find-active', lambda im: active_origin(im, FACE) == (self.x, self.y))


def rejected_search(dialog):
    path = '/etc/version.jsonc'
    dialog.search(path, 'version.jsonc', 'root')
    dialog.status('before-rejected-search', 'Search complete — 1 match')
    selected = dialog.select(0)
    dialog.row(selected, 0, path, 'Regular file', selected=True)
    dialog.actions(selected, terminal=True, edit=True)

    dialog.click(225, 16)
    dialog.screen.chord('ctrl', 'a')
    dialog.screen.key('backspace')
    dialog.screen.key('ret')
    frame = dialog.status('rejected-search', 'No matches — search incomplete (error -22)')
    assert region(frame, dialog.x + 14, dialog.y + 108, 645, 24) == PAPER * (645 * 24)
    dialog.actions(frame, terminal=False, edit=False)

    dialog.search(path, 'version.jsonc', 'root')
    frame = dialog.status('after-rejected-search', 'Search complete — 1 match')
    dialog.row(frame, 0, path, 'Regular file')
    dialog.actions(frame, terminal=False, edit=False)


def long_paths(dialog):
    assert len(LONG_FILE.encode()) > 4096
    screen = dialog.screen
    guest = screen.guest
    dialog.search(LONG_ROOT, LONG_NAME, 'root')
    dialog.status('long-path-found', 'Search complete — 1 match')
    selected = dialog.select(0)
    dialog.actions(selected, terminal=True, edit=True)

    # Pan until the basename at the end of the full path is visible.
    steps = (len(LONG_FILE) - 32) // 8
    guest.repeated('right', steps, display=1)
    screen.see('long-path-inspected', lambda im: reads(
        im, dialog.x + 173, dialog.y + 108, LONG_FILE[steps * 8:], SELECTED))
    dialog.click(540, 324)
    frame = screen.see('long-editor-open', lambda im: active_origin(im, EDITOR) is not None)
    x, y = active_origin(frame, EDITOR)
    screen.move(792, 532)
    screen.see('long-document-painted', lambda im: region(im, x + 6, y + 4, 122, 18)
               .count(EDITOR) < 122 * 18 - 50)
    type_text(guest, LONG_EDIT)
    screen.chord('ctrl', 's')
    screen.click(x + 500, y - 13)
    dialog.front()

    # Enter the full file path in Start in and search the file itself.
    dialog.search('/etc/version.jsonc', LONG_NAME, 'root')
    dialog.status('before-long-start-in', 'Search complete — no matches')
    dialog.field(16, LONG_ROOT)
    for part in LONG_PARTS:
        screen.key('slash')
        guest.repeated('a', len(part), display=1)
    type_text(guest, '/' + LONG_NAME)
    screen.key('ret')
    frame = dialog.status('long-start-in-search', 'Search complete — 1 match')
    dialog.actions(frame, terminal=False, edit=False)
    dialog.actions(dialog.select(0), terminal=True, edit=True)


def terminal(guest, screen, path, marker, *, cli=False):
    prompt = f'gultall:{path} $ '

    def ready(im):
        origin = active_origin(im, bytes(3))
        return origin is not None and bar(im, origin, len(prompt), 2, GRAY)

    screen.see(f'{marker}-terminal-cwd', ready)
    type_text(guest, f'pwd > "$HOME/{marker}"\n')
    if cli:
        type_text(guest, f"find {ROOT_PATH} -name 'release n[o]tes.txt' > \"$HOME/cli-find\"\n")
        type_text(guest, "grep -F -r DOCUMENT . > \"$HOME/cli-grep\"\n")
    type_text(guest, 'exit\n')


def editor(guest, screen, marker):
    frame = screen.see(f'{marker}-editor-open', lambda im: active_origin(im, EDITOR) is not None)
    x, y = active_origin(frame, EDITOR)
    screen.move(792, 532)
    screen.see(f'{marker}-document-painted', lambda im: region(im, x + 6, y + 4, 122, 18)
               .count(EDITOR) < 122 * 18 - 50)
    screen.chord('ctrl', 'shift', 's')
    type_text(guest, f'/data/home/alice/{marker}\n')
    # A successful Save As changes the title. Closing the unmodified window
    # after it returns also proves the document path prompt finished.
    screen.see(f'{marker}-saved', lambda im: region(im, x + 7, y - 20, 190, 14)
               != region(frame, x + 7, y - 20, 190, 14))
    screen.click(x + 500, y - 13)


def read_results(disk, output):
    part = layout(disk).parts[-1]
    data = disk_layout.extract_partition(disk, part, output / 'checked-data.img')

    def read(name):
        result = subprocess.run(['debugfs', '-R', f'cat /home/alice/{name}', data],
                                check=True, capture_output=True, text=True)
        assert len(result.stderr.splitlines()) == 1, result.stderr
        return result.stdout

    assert read('pwd-file') == f'{ROOT_PATH}/alpha\n'
    assert read('pwd-directory') == f'{ROOT_PATH}/alpha\n'
    assert read('pwd-stop') == f'{BULK_PATH}\n'
    assert read('file-button') == DOCUMENTS['beta']
    assert read('file-double') == DOCUMENTS['alpha']
    assert read('cli-find').splitlines() == [f'{ROOT_PATH}/{name}/{FILE}' for name in ('alpha', 'beta')]
    assert read('cli-grep') == f'./{FILE}:ALPHA DOCUMENT\n'
    dumped = output / 'long-saved.txt'
    script = output / 'long-readback.debugfs'
    script.write_text('\n'.join([f"cd {LONG_ROOT.removeprefix('/data')}",
                                *(f'cd {part}' for part in LONG_PARTS),
                                f'dump "{LONG_NAME}" {dumped}']) + '\n')
    subprocess.run(['debugfs', '-f', script, data], check=True, capture_output=True)
    assert dumped.read_bytes() == (LONG_EDIT + LONG_DOCUMENT).encode()


def run(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    seed(disk, output)
    with screen_guest(disk, output, 'find', accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 34c', 181)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = Launcher(guest, find_row=True)
        _, (x, y), _ = welcome(guest, 'welcome')
        screen.click(x + 414, y - 13)
        screen.see('welcome-closed', lambda im: content_origin(im) is None)
        dialog = Find(screen)

        dialog.search(ROOT_PATH, 'release n[o]tes.txt', 'pattern')
        result = dialog.status('acl-search', 'Search incomplete — 2 matches (error -13)')
        dialog.row(result, 0, f'{ROOT_PATH}/alpha/{FILE}', 'Regular file')
        dialog.row(result, 1, f'{ROOT_PATH}/beta/{FILE}', 'Regular file')
        assert region(result, dialog.x + 14, dialog.y + 156, 645, 24) == PAPER * (645 * 24)
        dialog.actions(result, terminal=False, edit=False)

        selected = dialog.select(0)
        dialog.row(selected, 0, f'{ROOT_PATH}/alpha/{FILE}', 'Regular file', selected=True)
        dialog.actions(selected, terminal=True, edit=True)
        assert reads(selected, dialog.x + 170, dialog.y + 238, FILE, FACE)
        assert reads(selected, dialog.x + 170, dialog.y + 262, f'{ROOT_PATH}/alpha', FACE)
        assert reads(selected, dialog.x + 170, dialog.y + 286, 'Regular file', FACE)
        guest.capture('file-selected', display=1)
        dialog.click(391, 324)
        terminal(guest, screen, f'{ROOT_PATH}/alpha', 'pwd-file', cli=True)
        dialog.front()

        dialog.select(1)
        dialog.click(540, 324)
        editor(guest, screen, 'file-button')
        dialog.front()
        dialog.double_click(0)
        editor(guest, screen, 'file-double')
        dialog.front()

        dialog.search(f'{ROOT_PATH}/alpha', 'no-match', 'root')
        empty = dialog.status('empty-search', 'Search complete — no matches')
        dialog.actions(empty, terminal=False, edit=False)

        rejected_search(dialog)

        dialog.search(ROOT_PATH, 'a[l]ph?', 'button')
        dialog.status('directory-search', 'Search incomplete — 1 match (error -13)')
        directory = dialog.select(0)
        dialog.row(directory, 0, f'{ROOT_PATH}/alpha', 'Directory', selected=True)
        dialog.actions(directory, terminal=True, edit=False)
        guest.capture('directory-selected', display=1)
        dialog.double_click(0)
        terminal(guest, screen, f'{ROOT_PATH}/alpha', 'pwd-directory')
        dialog.front()

        dialog.search(BULK_PATH, '*', 'pattern')
        screen.see('search-in-progress', lambda im:
                   reads(im, dialog.x + 10, dialog.y + 59, 'Searching...', FACE)
                   and reads(im, dialog.x + 15, dialog.y + 108, 'm34c-bulk', PAPER)
                   and pixel(im, dialog.x + 585, dialog.y + 38) == ENABLED)
        dialog.click(625, 38)
        screen.move(792, 532)
        stopped = dialog.status('stopped-with-matches', 'Search stopped')
        dialog.row(stopped, 0, BULK_PATH, 'Directory')
        assert pixel(stopped, dialog.x + 585, dialog.y + 38) == FACE
        selected = dialog.select(0)
        dialog.actions(selected, terminal=True, edit=False)
        dialog.click(391, 324)
        terminal(guest, screen, BULK_PATH, 'pwd-stop')
        dialog.front()

        long_paths(dialog)

        dialog.click(630, 324)
        screen.see('find-closed', lambda im: active_origin(im, FACE) is None)
        assert 'find-window:' not in guest.text(), guest.text()
    read_results(disk, output)
    print(f'M34c {accel}: version, ACL-limited Find, empty, rejected and stopped searches, '
          'literal Terminal and Editor actions, long pathname entry and save, '
          'and CLI find/grep passed', flush=True)


def close_controls(system, enrolled, output, accel, version):
    from m36_launcher import active_origin, launcher
    from qualify_m34d import boot
    from qualify_m36a import close_welcome

    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'find-close', accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        label_pixels(guest.capture('version', display=0), version, 181)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        for route in ('alt-f4', 'title-close', 'dialog-close'):
            screen.menu()
            for key in ('down', 'down', 'down', 'right', 'ret'):
                screen.key(key)
            frame = screen.see(f'{route}-find-open', lambda im: active_origin(im, FACE) is not None)
            x, y = active_origin(frame, FACE)
            if route != 'alt-f4' and x + 688 - 16 >= screen.width:
                screen.drag(x + 110, y - 15, 147, 50)
                x, y = (37, 65)
                screen.see(f'{route}-find-moved', lambda im: active_origin(im, FACE) == (37, 65))
            if route == 'alt-f4':
                screen.chord('alt', 'f4')
            elif route == 'title-close':
                screen.click(x + 688 - 16, y - 13)
            else:
                screen.click(x + 630, y + 324)
            screen.see(f'{route}-find-closed', lambda im: active_origin(im, FACE) is None)
        assert 'find-window:' not in guest.text(), guest.text()
    print(f'{accel}: Find opens without an App menu and all three close controls work.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--close-only', action='store_true')
    parser.add_argument('--version-label', default='Milestone 36j',
                        help='splash label for the close-only check')
    args = parser.parse_args()
    if args.close_only:
        close_controls(args.system, args.enrolled, args.output.resolve(), args.accel, args.version_label)
    else:
        run(args.system, args.enrolled, args.output.resolve(), args.accel)
