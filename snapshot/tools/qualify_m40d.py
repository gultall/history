#!/usr/bin/env python3
"""Exercise File Manager drag and drop and directory refresh in an installed guest."""

import argparse
import json
from pathlib import Path
import subprocess
import time

from check_framebuffer import read_ppm
from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m36a import ALICE, close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import (
    BLUE, FACE, INSET, MENU_SELECTION, PROMPT_SIZE, SIZE, dialog_active,
    launch_terminal, manager_origins, read_file, wait_dialog, wait_file,
)
from qualify_m39b import active_application, terminal_focus
from qualify_m39f import secondary_fixture

MOVE_PROMPT = (560, 296)
ERROR_PROMPT = (560, 316)
SELECTED = bytes.fromhex('275f66')
FILE_COLORS = (INSET, BLUE, bytes.fromhex('192433'), SELECTED)


# Run long probes through the guest shell's script entry point. Keeping the
# injected command lines short avoids losing transitions during seat resync.
PROBES = {
    'setup': 'fetch > ~/m40d-fetch && cat /sys/summary > ~/m40d-summary && '
             'mkdir ~/m40d-src ~/m40d-target ~/m40d-target/drop ~/m40d-src/tree && '
             'write ~/m40d-src/tree/leaf directory && mkdir /mnt/sec/drop && '
             'write ~/m40d-ready ready',
    'mount': 'disk mount /dev/vd1p1 /mnt/sec > ~/m40d-mounted',
    'unmount': 'disk unmount /dev/vd1p1 && write ~/m40d-unmounted yes',
    'item': 'write ~/m40d-src/item content',
    'collision-value': 'rm ~/m40d-target/drop/item && write ~/m40d-target/drop/item original',
    'mark': 'mv ~/m40d-src/item ~/m40d-src/renamed && quarantine on ~/m40d-src/renamed',
    'deny': 'write ~/m40d-src/denied keep-source && '
            'acl set /mnt/sec/drop --owner rxm --world none',
    'watch-dirs': 'mkdir ~/m40d-watch-a ~/m40d-watch-b',
    'watch-create': 'rmdir ~/m40d-watch-a/new && write ~/m40d-watch-a/one watched',
    'watch-rename': 'mv ~/m40d-watch-a/one ~/m40d-watch-a/two',
    'watch-move': 'mv ~/m40d-watch-a/two ~/m40d-watch-b/two',
    'watch-remove': 'rm ~/m40d-watch-b/two',
    'watch-old': 'write ~/m40d-watch-a/old ignore',
    'watch-current': 'write ~/m40d-watch-b/visible current',
    'limited-directory': 'mkdir ~/m40d-limited',
    'limited-write': 'acl set ~/m40d-limited --owner rwx --world none && '
                     'write ~/m40d-limited/entry no-metadata',
    'same-window-setup': 'mkdir ~/m40d-src/in ~/m40d-src/tree && '
                         'write ~/m40d-src/tree/leaf within',
}
WITNESSES = {
    'move': ('cat ~/m40d-target/drop/tree/leaf', b'directory'),
    'cancel': ('cat ~/m40d-src/item', b'content'),
    'copy': ('cat ~/m40d-src/item ~/m40d-target/drop/item', b'contentcontent'),
    'collision': ('cat ~/m40d-src/item ~/m40d-target/drop/item', b'contentoriginal'),
    'cross-copy': ('cat ~/m40d-src/item /mnt/sec/drop/item', b'contentcontent'),
    'cross-move': ('cat /mnt/sec/drop/renamed', b'content'),
    'cross-quarantine': ('quarantine list /mnt/sec/drop/renamed', b'/mnt/sec/drop/renamed: marked\n'),
    'source-retained': ('cat ~/m40d-src/denied', b'keep-source'),
    'background-paste': ('cat ~/m40d-watch-b/denied', b'keep-source'),
    'same-window': ('cat ~/m40d-src/in/tree/leaf', b'within'),
    'desktop-shortcut': ('cat ~/Desktop/in/tree/leaf', b'within'),
}


def seed_probes(disk, output):
    commands = PROBES | {
        label: f'{line} > ~/m40d-{label}' for label, (line, _) in WITNESSES.items()
    }
    script_ids = {}
    debugfs = []
    for index, (label, line) in enumerate(commands.items()):
        name = f'.d{index:02}'
        fixture = output / name
        fixture.write_text(line + '\n')
        debugfs.append(f'write "{fixture}" /home/alice/{name}')
        script_ids[label] = name
    setup = output / 'probes.debugfs'
    setup.write_text('\n'.join(debugfs) + '\n')
    data = output / 'enrolled.img'
    result = subprocess.run(['debugfs', '-w', '-f', setup, data],
                            check=True, capture_output=True, text=True)
    assert result.stdout.count('Allocated inode:') == len(commands), result
    replace_partition(disk, layout(disk).parts[2], data)
    return script_ids


def active_manager(image):
    return next((point for point in manager_origins(image)
                 if pixel(image, point[0] - 1, point[1] - 24) == bytes.fromhex('25364c')), None)


class Desktop:
    def __init__(self, guest, disk, output, probes):
        self.guest = guest
        self.screen = launcher(guest)
        self.disk = disk
        self.output = output
        close_welcome(guest, self.screen, 'alice-welcome')
        launch_terminal(self.screen)
        self.terminal = active_application(self.screen, (512, 288), 'terminal-active')
        self.tasks = {}
        self.probes = probes

    def shell(self, line):
        image = read_ppm(self.guest.capture('shell-focus', display=1))
        if not dialog_active(image, self.terminal, (512, 288)):
            self.screen.click(150, self.screen.height - 23)
        terminal_focus(self.screen, self.terminal)
        command(self.guest, line)

    def probe(self, label):
        self.shell('shell ~/' + self.probes[label])

    def check_file(self, label, expected):
        return wait_file(self.guest, self.disk, self.output, f'/home/alice/m40d-{label}', expected)

    def witness(self, label):
        self.probe(label)
        return self.check_file(label, WITNESSES[label][1])

    def manager(self, path, position):
        self.shell(f'file-manager {path} &')
        image = self.screen.see('manager-open', lambda im: active_manager(im) is not None)
        origin = active_manager(image)
        x, y = origin
        self.screen.drag(x + 128, y - 13, position[0] + 128, position[1] - 13)
        self.screen.see('manager-positioned', lambda im: active_manager(im) == position)
        self.tasks[position] = 340 + len(self.tasks) * 148
        return position

    def title(self, origin):
        image = read_ppm(self.guest.capture('manager-focus', display=1))
        if active_manager(image) != origin:
            self.screen.click(self.tasks[origin], self.screen.height - 23)
            self.screen.see('manager-activated', lambda im: active_manager(im) == origin)

    @staticmethod
    def row(origin, index):
        return origin[0] + 180, origin[1] + 119 + 35 * index

    @staticmethod
    def fill(origin, index):
        return origin[0] + 144, origin[1] + 105 + 35 * index

    def rows(self, label, origin, count):
        self.title(origin)
        return self.screen.see(label, lambda im: (
            (not count or pixel(im, *self.fill(origin, count - 1)) in FILE_COLORS)
            and pixel(im, *self.fill(origin, count)) not in FILE_COLORS
        ))

    def navigate(self, origin, path, count):
        self.title(origin)
        self.screen.chord('ctrl', 'l')
        type_text(self.guest, path)
        self.screen.key('ret')
        self.rows('navigation-' + str(count), origin, count)

    def drag(self, source, index, target, target_row=0, *, modifier=None, cancel=None,
             confirm=True, label='drop'):
        self.title(target)
        self.title(source)
        src = self.row(source, index)
        dst = self.row(target, target_row)
        self.screen.move(*src)
        mouse(self.guest, button(True), display=1)
        self.screen.move(*dst)
        before = self.screen.see(label + '-target', lambda im:
                                 pixel(im, *self.fill(target, target_row)) == SELECTED)
        if modifier:
            self.guest.key(modifier, True, display=1)
            x, y = dst
            self.screen.see(label + '-modifier', lambda im:
                            region(im, x + 19, y - 24, 70, 20)
                            != region(before, x + 19, y - 24, 70, 20))
        if cancel == 'gesture':
            self.screen.key('esc')
            self.screen.see('drop-canceled', lambda im:
                            pixel(im, *self.fill(target, target_row)) != SELECTED)
        mouse(self.guest, button(False), display=1)
        if modifier:
            self.guest.key(modifier, False, display=1)
        if cancel == 'gesture' or not confirm:
            return
        modal = wait_dialog(self.screen, source, SIZE, MOVE_PROMPT, 'confirm-drop')
        self.screen.key('esc' if cancel == 'dialog' else 'tab')
        if not cancel:
            self.screen.key('ret')
        self.screen.see('drop-confirmation-closed', lambda im:
                        not dialog_active(im, modal, MOVE_PROMPT))

    def error(self, source):
        modal = wait_dialog(self.screen, source, SIZE, ERROR_PROMPT, 'drop-error')
        self.screen.key('esc')
        self.screen.see('drop-error-closed', lambda im:
                        not dialog_active(im, modal, ERROR_PROMPT))

    def background(self, origin, label, *, paste):
        self.title(origin)
        x, y = origin[0] + 200, origin[1] + 194
        self.screen.move(x, y)
        mouse(self.guest, button(True, 'right'), display=1)
        mouse(self.guest, button(False, 'right'), display=1)
        self.screen.see(label, lambda im:
                        pixel(im, x + 84, y + 8) == MENU_SELECTION)
        if paste:
            self.screen.key('down')
            self.screen.see(label + '-paste', lambda im:
                            pixel(im, x + 84, y + 32) == MENU_SELECTION)
        else:
            # Allow the asynchronous clipboard check to settle before testing
            # that keyboard navigation still has only one action.
            time.sleep(.3)
            self.screen.key('down')
            self.screen.see(label + '-only-new-folder', lambda im:
                            pixel(im, x + 84, y + 8) == MENU_SELECTION
                            and pixel(im, x + 84, y + 40) == FACE)

    def row_context(self, origin):
        x, y = self.row(origin, 0)
        self.screen.move(x, y)
        mouse(self.guest, button(True, 'right'), display=1)
        mouse(self.guest, button(False, 'right'), display=1)
        self.screen.see('entry-context', lambda im: any(
            pixel(im, x + 84, at) == MENU_SELECTION for at in range(y - 90, y + 20)
        ))
        self.screen.key('esc')

    def logs(self):
        assert 'file-manager:' not in self.guest.text(), self.guest.text()[-2500:]


def watch_and_background(desktop, source, target):
    desktop.probe('watch-dirs')
    desktop.navigate(target, '~/m40d-watch-a', 0)
    desktop.background(target, 'empty-folder-menu', paste=False)
    desktop.screen.key('ret')
    prompt = wait_dialog(desktop.screen, target, SIZE, PROMPT_SIZE, 'background-folder-prompt')
    type_text(desktop.guest, 'new')
    desktop.screen.key('ret')
    desktop.screen.see('background-folder-created', lambda im:
                       not dialog_active(im, prompt, PROMPT_SIZE))
    desktop.rows('new-folder-row', target, 1)
    desktop.row_context(target)

    desktop.probe('watch-create')
    im = desktop.rows('watch-create', target, 1)
    x, y = target
    old_name = region(im, x + 182, y + 108, 130, 22)
    desktop.probe('watch-rename')
    desktop.title(target)
    desktop.screen.see('watch-rename', lambda frame:
                       region(frame, x + 182, y + 108, 130, 22) != old_name
                       and pixel(frame, *desktop.fill(target, 0)) in FILE_COLORS)
    desktop.probe('watch-move')
    desktop.rows('watch-outgoing-move', target, 0)
    desktop.navigate(target, '~/m40d-watch-b', 1)
    desktop.probe('watch-remove')
    desktop.rows('watch-delete', target, 0)
    desktop.probe('watch-old')
    time.sleep(.4)
    desktop.rows('ignore-previous-directory', target, 0)
    desktop.probe('watch-current')
    desktop.rows('watch-current-directory', target, 1)

    # A text-only entry cannot enable Paste on the folder background.
    desktop.screen.chord('ctrl', 'l')
    desktop.screen.chord('ctrl', 'c')
    time.sleep(.4)
    desktop.screen.key('esc')
    desktop.background(target, 'text-only-background-menu', paste=False)
    desktop.screen.key('esc')

    # Querying the cut offer preserves it. Only confirmed Paste may claim it.
    desktop.title(source)
    desktop.screen.click(*desktop.row(source, 0))
    desktop.screen.chord('ctrl', 'x')
    time.sleep(.4)
    desktop.background(target, 'file-background-menu', paste=True)
    desktop.screen.key('esc')
    desktop.background(target, 'file-background-menu-again', paste=True)
    desktop.screen.key('ret')
    confirm = wait_dialog(desktop.screen, target, SIZE, MOVE_PROMPT, 'background-paste-confirm')
    desktop.screen.key('tab')
    desktop.screen.key('ret')
    desktop.screen.see('background-paste-confirmed', lambda im:
                       not dialog_active(im, confirm, MOVE_PROMPT))
    desktop.rows('background-paste-row', target, 2)
    desktop.witness('background-paste')
    desktop.rows('background-cut-source-updated', source, 0)


def exercise(guest, disk, output, probes):
    desktop = Desktop(guest, disk, output, probes)
    desktop.probe('mount')
    desktop.check_file('mounted', b'Mounted /mnt/sec\n')
    desktop.probe('setup')
    snapshot = desktop.check_file('ready', b'ready')
    fetch = read_file(snapshot, '/home/alice/m40d-fetch')
    summary = read_file(snapshot, '/home/alice/m40d-summary')
    assert b'Milestone 40d' in fetch and b'0.40.4' in fetch
    assert json.loads(summary)['kernel_release'] == '0.40.4'
    (output / 'fetch.txt').write_bytes(fetch)
    (output / 'sys-summary.json').write_bytes(summary)
    target = desktop.manager('~/m40d-target', (48, 54))
    source = desktop.manager('~/m40d-src', (12, 235))
    desktop.rows('source-initial', source, 1)
    desktop.drag(source, 0, target, label='same-volume-move')
    desktop.rows('source-move-refresh', source, 0)
    desktop.witness('move')

    desktop.probe('item')
    desktop.rows('source-shell-create', source, 1)
    desktop.drag(source, 0, target, cancel='gesture', label='cancel-gesture')
    desktop.drag(source, 0, target, modifier='ctrl', cancel='dialog', label='cancel-dialog')
    desktop.witness('cancel')
    desktop.drag(source, 0, target, modifier='ctrl', label='forced-copy')
    desktop.witness('copy')
    desktop.probe('collision-value')
    desktop.drag(source, 0, target, label='collision')
    desktop.error(source)
    desktop.witness('collision')

    desktop.navigate(target, '/mnt/sec', 7)
    desktop.drag(source, 0, target, label='cross-volume-copy')
    desktop.witness('cross-copy')
    desktop.probe('mark')
    desktop.drag(source, 0, target, modifier='shift', label='forced-cross-volume-move')
    desktop.rows('cross-move-refresh', source, 0)
    desktop.witness('cross-move')
    desktop.witness('cross-quarantine')
    desktop.probe('deny')
    desktop.rows('denied-source', source, 1)
    desktop.drag(source, 0, target, modifier='shift', label='denied-cross-volume-move')
    desktop.error(source)
    desktop.witness('source-retained')
    watch_and_background(desktop, source, target)
    desktop.probe('limited-directory')
    desktop.navigate(target, '~/m40d-limited', 0)
    desktop.probe('limited-write')
    desktop.rows('watch-without-metadata-right', target, 1)
    desktop.probe('unmount')
    desktop.check_file('unmounted', b'yes')
    desktop.probe('same-window-setup')
    desktop.rows('same-window-source', source, 2)
    desktop.drag(source, 1, source, confirm=False, label='same-window-folder')
    desktop.rows('same-window-refreshed', source, 1)
    desktop.witness('same-window')
    desktop.title(source)
    desktop.screen.drag(*desktop.row(source, 0), 787, 470)
    snapshot = desktop.witness('desktop-shortcut')
    link = subprocess.run(['debugfs', '-R', 'stat /home/alice/Desktop/in', snapshot],
                          check=True, capture_output=True)
    assert b'Fast link dest: "/data/home/alice/m40d-src/in"' in link.stdout
    desktop.logs()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=True)
    disk = boot_image(args.system, args.enrolled, args.output, installed_mode=True)
    secondary, _ = secondary_fixture(args.output)
    probes = seed_probes(disk, args.output)
    extra = ('-drive', f'if=none,id=secondary,format=raw,cache=writeback,file={secondary}',
             '-device', 'virtio-blk-pci,disable-legacy=on,drive=secondary,addr=0b.0')
    with Guest(4, 'drag', root=args.output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=args.accel, graphics_size=(800, 600),
               extra_options=extra) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 40d', 181)
        sign_in(guest, *ALICE, 1001, 1)
        try:
            exercise(guest, disk, args.output, probes)
        except (AssertionError, ValueError):
            guest.capture('qualification-failure', display=1)
            raise
    print(f'{args.accel}: installed File Manager drag, transfer outcomes and refresh passed')


if __name__ == '__main__':
    main()
