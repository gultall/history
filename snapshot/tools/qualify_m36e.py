#!/usr/bin/env python3
"""Qualify the installed structured editor with guest input and disk readback."""
import argparse
import json
from pathlib import Path
import subprocess
import time

import disk_layout
from gultall import acl_value
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34a import ICON_DIR, artwork, opaque_points, replace_partition
from qualify_m34c import origins
from qualify_m34d import boot, data_snapshot, read_file
from qualify_m36a import ALICE, close_welcome
from qualify_m36g import ACTIVE, CASCADE_LEFT, MENU_SPACING, TEAL, AppearanceDesktop

BAR = bytes.fromhex('282f3a')
BLUE = bytes.fromhex('32548a')
PANEL = bytes.fromhex('242b36')
PAPER = bytes.fromhex('171d27')
FORM = bytes.fromhex('204175')
WIDTH, HEIGHT = 674, 400
BODY, ROW = 60, 25
DX, DY = (WIDTH - 410) // 2, (HEIGHT - 210) // 2
EDITOR = bytes.fromhex('161d28')
PREF = b'{\n  // Personal tab width\n  "tab_width": 4, /* columns */\n  "retained": {"notes": [true, null]},\n}\n'
STRICT = b'{"items":[{"flag":true},null],"keep":null,"remove":{"n":1}}\n'
DENIED = b'{"flag":true}\n'
ARRAY = b'[1, /* keep this separator */ {"x":3}, // and this tail\n null,]\n'


def editor_origin(image):
    return next(((x, y) for x, y in origins()
                 if pixel(image, x + 1, y + 1) == BAR
                 and pixel(image, x + 100, y - 24) == ACTIVE), None)


def native(data, command, *, write=False):
    flags = ['-w'] if write else []
    result = subprocess.run(['debugfs', *flags, '-R', command, data], check=True,
                            capture_output=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    return result.stdout


def seed(disk, output):
    partition = layout(disk).parts[-1]
    data = disk_layout.extract_partition(disk, partition, output / 'fixture.img')
    home = f'/home/{ALICE[0]}'
    access = output / 'home.acl'
    native(data, f'ea_get -f {access} {home} trusted.gultall.acl')
    owner = access.read_bytes()[4:20]
    assert any(owner)
    if not any(entry.endswith(b'/etc//') for entry in native(data, f'ls -p {home}').splitlines()):
        native(data, f'mkdir {home}/etc', write=True)
    access.write_bytes(acl_value(True, 0o700, owner))
    native(data, f'ea_set -f {access} {home}/etc trusted.gultall.acl', write=True)
    docs = {
        'etc/editor.jsonc': (PREF, 0o600),
        'structure.json': (STRICT, 0o604),
        'denied.json': (DENIED, 0o400),
        'scalar.json': (b'null\n', 0o600),
        'array.jsonc': (ARRAY, 0o600),
        'invalid.json': (b'{"broken":[1,}', 0o600),
        'tabs.txt': (b'\tX\n', 0o600),
    }
    for name, (contents, mode) in docs.items():
        path = f'{home}/{name}'
        source = output / 'input'
        source.write_bytes(contents)
        native(data, f'write {source} {path}', write=True)
        access.write_bytes(acl_value(False, mode, owner))
        native(data, f'ea_set -f {access} {path} trusted.gultall.acl', write=True)
        assert read_file(data, name) == contents
    native(data, f'symlink {home}/linked.json structure.json', write=True)
    replace_partition(disk, partition, data)
    return owner


class App:
    def __init__(self, guest):
        self.guest = guest
        self.screen = AppearanceDesktop(guest, TEAL)
        close_welcome(guest, self.screen, 'welcome')
        self.screen.menu()
        type_text(guest, 'json editor')
        icon = opaque_points(ICON_DIR / 'json-editor.png')
        self.screen.see('json-editor-result', lambda im: artwork(
            im, CASCADE_LEFT + 11, self.screen.main + MENU_SPACING + 8, icon))
        self.screen.key('ret')
        self.screen.move(780, 530)
        opened = self.screen.see('json-editor-launched', lambda im: self.active(im) is not None)
        self.x, self.y = self.active(opened)
        self.bottom = self.y + HEIGHT - ROW

    @staticmethod
    def active(im):
        origin = editor_origin(im)
        if origin is None:
            return None
        x, y = origin
        return origin if pixel(im, x + 2, y + 25) == PANEL else None

    def click(self, x, y):
        self.screen.click(self.x + x, self.y + y)

    def table_row(self, row):
        return WIDTH // 3 + 32, BODY + ROW * (row + 1) + 11

    def tree_row(self, row):
        return 78, BODY + ROW * row + 11

    def select(self, row, *, tree=False):
        x, y = (self.tree_row if tree else self.table_row)(row)
        self.click(x, y)
        self.screen.move(790, 530)
        sample_x = 166 if tree else WIDTH // 3 + 2
        self.screen.see(f'{"tree" if tree else "property"}-{row}-selected',
                        lambda im: pixel(im, self.x + sample_x, self.y + y) == BLUE)

    def context(self, x, y, ordinal, name, *, pointer=False):
        self.screen.move(self.x + x, self.y + y)
        mouse(self.guest, button(True, 'right'))
        mouse(self.guest, button(False, 'right'))
        self.screen.see(name, lambda im: pixel(im, self.x + x + 158, self.y + y + 8) == BLUE)
        if pointer:
            self.click(x + 16, y + 7 + ordinal * 24)
        else:
            for _ in range(ordinal):
                self.screen.key('down')
            self.screen.key('ret')

    def double_click(self, row):
        x, y = self.table_row(row)
        self.screen.move(self.x + x, self.y + y)
        for _ in range(2):
            mouse(self.guest, button(True))
            mouse(self.guest, button(False))
            time.sleep(.065)

    def dialog(self, name):
        self.screen.move(790, 530)
        return self.screen.see(name, lambda im: pixel(im, self.x + DX + 2, self.y + DY + 2) == FORM)

    def value_type(self, index):
        self.click(DX + 27 + index % 3 * 128, DY + 105 + index // 3 * 20)

    def open(self, path, name, *, valid=True, discard=False):
        self.screen.chord('ctrl', 'o')
        if discard:
            self.dialog('unsaved-continuation')
            self.screen.key('d')
        self.dialog('open-field')
        type_text(self.guest, path + '\n')
        if valid:
            self.screen.see(name, lambda im: pixel(im, self.x + 166, self.y + BODY + 8) == BLUE
                            and pixel(im, self.x + DX + 2, self.y + DY + 2) != FORM)
        else:
            self.error(name)

    def save_as(self, path):
        self.screen.chord('ctrl', 'shift', 's')
        self.dialog('save-as')
        type_text(self.guest, path + '\n')

    def error(self, name):
        def has_error(im):
            return any(
                (p := pixel(im, x, y))[0] > 140 and p[0] > p[1] + 25
                for y in range(self.bottom + 5, self.bottom + 22)
                for x in range(self.x + 8, self.x + 330)
            )
        self.screen.see(name, has_error)

    def changed_file(self, disk, output, token, name, expected):
        # Check the guest's persistent data after the application processed
        # the save. The driver reads from a paused snapshot of the actual disk.
        for _ in range(10):
            snapshot = data_snapshot(disk, output, token, self.guest)
            if read_file(snapshot, name, missing_ok=True) == expected:
                return snapshot
            time.sleep(.2)
        raise AssertionError(f'{name} contents: {read_file(snapshot, name)!r}')

    def exercise_new(self, disk, output):
        # File → New is the first File menu action.
        self.screen.chord('alt', 'f')
        self.screen.key('ret')
        self.screen.see('new-empty-document', lambda im:
                        pixel(im, self.x + 166, self.y + BODY + 8) == BLUE)
        self.screen.chord('ctrl', 's')
        self.dialog('first-save-asks-for-path')
        type_text(self.guest, '~/new-empty.json\n')
        self.changed_file(disk, output, 'new-empty-check.img', 'new-empty.json', b'{}\n')

        self.screen.chord('ctrl', 'n')
        self.context(WIDTH // 3 + 25, 141, 0, 'add-to-new-document', pointer=True)
        self.dialog('new-property')
        type_text(self.guest, 'kept\n')
        self.screen.chord('ctrl', 'n')
        self.dialog('new-confirms-unsaved-document')
        self.screen.key('ret')
        self.dialog('save-untitled-before-new')
        self.screen.key('esc')
        self.select(0)
        self.screen.chord('ctrl', 'n')
        self.dialog('confirm-again-after-cancel')
        self.screen.key('ret')
        self.dialog('save-untitled-retry')
        type_text(self.guest, '~/missing-directory/new.json\n')
        self.error('failed-first-save')
        self.screen.chord('ctrl', 'a')
        type_text(self.guest, '~/new-empty.json\n')
        self.dialog('replace-from-untitled')
        self.screen.key('ret')
        self.changed_file(disk, output, 'new-saved-before-transition.img', 'new-empty.json',
                          b'{"kept": null}\n')
        self.screen.see('new-continues-after-save', lambda im:
                        pixel(im, self.x + 166, self.y + BODY + 8) == BLUE
                        and pixel(im, self.x + DX + 2, self.y + DY + 2) != FORM)

    def exercise(self, disk, output, owner):
        self.exercise_new(disk, output)
        self.open('~/invalid.json', 'malformed-json-error', valid=False)
        self.screen.key('esc')
        self.open('~/etc/editor.jsonc', 'commented-preference')
        self.double_click(0)
        self.dialog('number-dialog')
        type_text(self.guest, '8e\n')
        self.error('invalid-number-edit')
        self.screen.chord('ctrl', 'a')
        type_text(self.guest, '8\n')
        self.screen.chord('ctrl', 's')
        self.changed_file(disk, output, 'preference-check.img', 'etc/editor.jsonc',
                          PREF.replace(b': 4,', b': 8,'))

        self.open('~/structure.json', 'structured-document')
        self.double_click(0)
        self.select(1, tree=True)
        self.double_click(0)
        self.select(2, tree=True)
        self.double_click(0)
        self.dialog('boolean-dialog')
        self.click(DX + 116, DY + 113)
        self.screen.key('ret')

        self.select(1, tree=True)
        self.context(*self.table_row(1), 1, 'insert-array-context')
        self.dialog('insert-array-dialog')
        self.value_type(1)
        self.screen.key('tab')
        type_text(self.guest, '23\n')
        self.context(*self.table_row(1), 2, 'array-move-up-context')
        self.screen.chord('ctrl', 'z')
        self.context(*self.table_row(1), 3, 'array-move-down-context')
        self.select(1)
        self.screen.key('delete')
        self.dialog('confirm-array-delete')
        self.screen.key('esc')

        self.select(0, tree=True)
        self.select(1)
        self.screen.key('f2')
        self.dialog('rename-dialog')
        type_text(self.guest, 'retained\n')
        self.context(WIDTH // 3 + 25, 191, 0, 'empty-pane-context', pointer=True)
        self.dialog('add-from-empty-space')
        type_text(self.guest, 'added')
        self.value_type(0)
        self.screen.key('tab')
        type_text(self.guest, 'bright-blue\n')
        self.double_click(3)
        self.dialog('string-dialog')
        self.screen.key('esc')
        self.context(*self.tree_row(3), 3, 'delete-subtree-context')
        self.dialog('delete-subtree-dialog')
        self.screen.key('ret')
        self.screen.chord('ctrl', 's')
        expected = b'{"items":[{"flag":false},null, 23],"retained":null, "added": "bright-blue"}\n'
        saved = self.changed_file(disk, output, 'nested-check.img', 'structure.json', expected)
        assert json.loads(read_file(saved, 'structure.json')) == {
            'items': [{'flag': False}, None, 23], 'retained': None, 'added': 'bright-blue',
        }
        acl = output / 'result.acl'
        native(saved, f'ea_get -f {acl} /home/{ALICE[0]}/structure.json trusted.gultall.acl')
        assert acl.read_bytes() == acl_value(False, 0o604, owner)
        self.save_as('~/copy.json')
        self.changed_file(disk, output, 'copy-check.img', 'copy.json', expected)

        self.open('~/scalar.json', 'root-scalar')
        self.double_click(0)
        self.dialog('root-null-type-picker')
        self.value_type(1)
        self.screen.key('tab')
        type_text(self.guest, '5.25\n')
        self.save_as('~/copy.json')
        self.dialog('confirm-copy-replacement')
        self.screen.key('ret')
        copy = self.changed_file(disk, output, 'copy-replaced.img', 'copy.json', b'5.25\n')
        assert read_file(copy, 'scalar.json') == b'null\n'

        self.open('~/array.jsonc', 'root-array')
        self.context(*self.table_row(1), 2, 'root-array-move-up')
        self.save_as('~/strict-copy.json')
        self.error('strict-copy-rejects-jsonc')
        self.screen.key('esc')
        self.screen.chord('ctrl', 'o')
        self.dialog('save-before-open')
        self.screen.key('ret')
        self.dialog('open-after-save')
        self.screen.key('esc')
        self.changed_file(disk, output, 'array-check.img', 'array.jsonc',
                          ARRAY.replace(b'1, /* keep this separator */ {"x":3}',
                                        b'{"x":3}, /* keep this separator */ 1'))

        self.open('~/denied.json', 'read-only-json')
        self.double_click(0)
        self.dialog('denied-boolean')
        self.screen.key('f')
        self.screen.key('ret')
        self.screen.chord('ctrl', 's')
        self.error('denied-save')
        assert read_file(data_snapshot(disk, output, 'denied-check.img', self.guest), 'denied.json') == DENIED
        self.screen.chord('alt', 'f4')
        self.dialog('close-unsaved')
        self.screen.key('esc')
        self.assert_active()
        self.open('~/linked.json', 'opened-symlink', discard=True)
        self.double_click(1)
        self.dialog('linked-null')
        self.value_type(2)
        self.screen.key('ret')
        self.screen.chord('ctrl', 's')
        self.error('symlink-save-refused')
        linked = data_snapshot(disk, output, 'symlink-check.img', self.guest)
        assert b'Type: symlink' in native(linked, f'stat /home/{ALICE[0]}/linked.json')
        assert read_file(linked, 'structure.json') == expected
        assert b'.gultall-json-' not in native(linked, f'ls /home/{ALICE[0]}')
        self.screen.chord('alt', 'f4')
        self.dialog('close-linked-unsaved')
        self.screen.key('d')
        self.screen.see('closed-json-editor', lambda im: self.active(im) is None)
        self.verify_text_editor()

    def assert_active(self):
        self.screen.see('kept-unsaved-change', lambda im: self.active(im) is not None)

    def verify_text_editor(self):
        screen = self.screen
        screen.search('editor')
        screen.key('ret')
        screen.move(780, 530)
        opened = screen.see('reopened-text-editor', lambda im: editor_origin(im) is not None)
        x, y = editor_origin(opened)
        screen.chord('ctrl', 'o')
        type_text(self.guest, '/data/home/alice/tabs.txt\n')

        def tab_at_eight(im):
            # Editor uses 10-pixel cells with six pixels of padding. The
            # first ink on the first line belongs to X after one tab.
            if pixel(im, x + 1, y + 26) != EDITOR:
                return False
            columns = [column for column in range(x + 6, x + 130)
                       if any(min(pixel(im, column, line)) > 190
                              for line in range(y + 27, y + 43))]
            return bool(columns and abs(min(columns) - (x + 6 + 8 * 10)) < 4)

        screen.see('tab-width-eight-in-reopened-editor', tab_at_eight)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    owner = seed(disk, output)
    with boot(disk, output, 'desktop', args.accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        guest.capture('version', display=0)
        sign_in(guest, *ALICE, 1001, 1)
        App(guest).exercise(disk, output, owner)
    print(f'{args.accel}: new documents, structured panes, typed dialogs, context menus, array ordering, Undo, Save As, JSONC preservation, ACLs and Editor reopen passed')


if __name__ == '__main__':
    main()
