#!/usr/bin/env python3
"""Exercise the M34a launcher with native guest input and scanout."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

from PIL import Image

import disk_layout
from gultall import LEGACY_DESKTOP_FIXTURES, ROOT, acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel, read_ppm
from qualify_m18a import AMBER, MENU_HIGHLIGHT, TEAL, Desktop
from qualify_m19b import A, PROMPT, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m30a import FIXTURE_ACCOUNTS, PRIMARY, attach, layout, terminal_command
from qualify_m32a_retained import ext4
from qualify_m32a_login import boot_image
from qualify_m32b import content_origin, welcome
from qualify_m33 import sign_in


ICON_DIR = ROOT / 'config/icons'
BUILT_INS = ['amber-demo', 'editor', 'font-demo', 'installer', 'teal-demo', 'terminal', 'welcome']
CHARCOAL = bytes.fromhex('262930')
MINIMIZED = bytes.fromhex('12161b')
TASK_EDGE = bytes.fromhex('565d68')
NOTICE_EDGE = bytes.fromhex('a82e3b')
ROW = 26


def opaque_points(path):
    with Image.open(path) as image:
        rgba = image.convert('RGBA')
        assert rgba.size == (24, 24)
        return tuple((x, y, bytes(color[:3])) for y in range(24) for x in range(24)
                     if (color := rgba.getpixel((x, y)))[3] == 255)


ICONS = {name: opaque_points((LEGACY_DESKTOP_FIXTURES / 'icons'
                             if name.endswith('-demo') else ICON_DIR) / f'{name}.png')
         for name in BUILT_INS + ['generic']}


def artwork(frame, x, y, points):
    return all(pixel(frame, x + dx, y + dy) == color for dx, dy, color in points)


class Launcher(Desktop):
    def __init__(self, guest, *, find_row=False):
        super().__init__(guest)
        self.top = self.height - 30
        self.main = self.top - ((5 + find_row) * ROW + 6)

    def is_open(self, frame):
        return pixel(frame, 63, self.top + 14) == MENU_HIGHLIGHT

    def menu(self):
        self.click(20, self.top + 15)
        self.see('menu', self.is_open)

    def close_menu(self):
        self.click(20, self.top + 15)
        self.see('menu-closed', lambda im: not self.is_open(im))

    def list_y(self, total, *, programs=False):
        return min(self.main + (ROW + 2 if programs else 0), self.top - (total * ROW + 4))

    def programs(self, entries, label='programs'):
        self.menu()
        self.move(40, self.main + ROW + 14)
        self.move(21, self.top + 17)
        y = self.list_y(len(entries), programs=True)
        self.see(label, lambda im: all(artwork(im, 227, y + 3 + row * ROW, icon)
                                      for row, icon in enumerate(entries)))
        return y

    def search(self, text, points, label='search'):
        self.menu()
        type_text(self.guest, text)
        y = self.list_y(1)
        self.see(label, lambda im: artwork(im, 227, y + 3, points))
        return y

    def quick(self, icons, label='quick-launch'):
        return self.see(label, lambda im: all(artwork(im, 78 + ordinal * 28, self.top + 3, icon)
                                             for ordinal, icon in enumerate(icons)))

    def windows_key(self, *, focused=False):
        # Distinguish a release action from typematic activation and verify
        # that Ctrl+Escape and the taskbar button still work.
        key = 'meta_r' if focused else 'meta_l'
        self.guest.key(key, True, display=1)
        time.sleep(.8)
        frame = read_ppm(self.guest.capture('super-held', display=1))
        assert not self.is_open(frame)
        self.guest.key(key, False, display=1)
        self.see('super-released', self.is_open)
        self.key('down')
        self.see('super-menu-arrow', lambda im: pixel(im, 200, self.main + ROW + 10) == MENU_HIGHLIGHT)
        self.key('esc')
        self.see('super-menu-dismissed', lambda im: not self.is_open(im))
        self.chord('ctrl', 'esc')
        self.see('ctrl-escape-opens-menu', self.is_open)
        self.close_menu()

    def super_pointer_chords(self, x, y):
        self.move(x, y)
        for button_first in (True, False):
            if button_first:
                mouse(self.guest, button(True))
                self.key('meta_l')
            else:
                self.guest.key('meta_r', True, display=1)
                mouse(self.guest, button(True))
                self.guest.key('meta_r', False, display=1)
            time.sleep(.2)
            frame = read_ppm(self.guest.capture(f'super-pointer-order-{button_first}', display=1))
            assert not self.is_open(frame), 'pointer chord opened Menu'
            mouse(self.guest, button(False))


def replace_partition(disk, partition, data):
    with data.open('rb') as source, disk.open('r+b') as destination:
        destination.seek(partition.first * disk_layout.SECTOR)
        shutil.copyfileobj(source, destination)


def boot(guest):
    guest.wait('BOOT 1: kernel entry', timeout=60)
    label_pixels(guest.capture('version', display=0), 'Milestone 34a', 181)


def screen_guest(image, output, name, accel):
    return Guest(4, name, root=output, graphics=True, system_image=image, ram=1024,
                 debug_exit=False, accel=accel, graphics_size=(800, 600))


def live(image, output, accel):
    disk = output / 'live.img'
    subprocess.run(['cp', '--reflink=auto', '--sparse=always', image, disk], check=True)
    target = output / 'installer-target.img'
    with target.open('wb') as file:
        file.truncate(1024 ** 3)
    with Guest(4, 'live', root=output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=accel, extra_options=attach([target])) as guest:
        boot(guest)
        guest.wait('init: desktop ready', timeout=60)
        screen = Launcher(guest)
        screen.programs([ICONS[name] for name in BUILT_INS], 'every-built-in-icon')
        screen.close_menu()
        _, (x, y), _ = welcome(guest, 'login-action')
        screen.click(x + 414, y - 13)
        screen.see('welcome-closed', lambda im: content_origin(im) is None)
        screen.windows_key()
        y = screen.search('installer', ICONS['installer'])
        screen.click(260, y + 12)
        screen.see('live-installer-launched', lambda im: pixel(im, 98, 136) in (
            bytes.fromhex('07172d'), PRIMARY))


def seed(enrolled, output, terminal):
    disk = output / 'enrolled-fixture.img'
    subprocess.run(['cp', '--reflink=auto', '--sparse=always', enrolled, disk], check=True)
    partition, = [part for part in layout(disk).parts if part.name == 'Gultall data']
    data = disk_layout.extract_partition(disk, partition, output / 'fixture-data.ext4')
    acl = (output / 'acl').resolve()
    ext4(data, f'ea_get -f {acl} /home/root trusted.gultall.acl')
    owner = acl.read_bytes()[4:20]
    assert len(owner) == 16 and any(owner)
    ext4(data, 'mkdir /local/m34a')
    for directory in ('/local/launcher', '/local/m34a'):
        acl.write_bytes(acl_value(True, 0o755, owner))
        ext4(data, f'ea_set -f {acl} {directory} trusted.gultall.acl')

    def write(path, source, mode, user=owner):
        ext4(data, f'write {source.resolve()} {path}')
        acl.write_bytes(acl_value(False, mode, user))
        ext4(data, f'ea_set -f {acl} {path} trusted.gultall.acl')

    stripped = output / 'stripped-terminal'
    subprocess.run(['llvm-strip', '--strip-all', '--keep-section=.gultall.icon',
                    '--keep-section=.gultall.command', '-o', stripped, terminal], check=True)
    headers = subprocess.run(['llvm-readelf', '-SW', stripped], check=True,
                             capture_output=True, text=True).stdout
    assert '.gultall.icon' in headers and '.symtab' not in headers
    write('/local/m34a/terminal', stripped, 0o755)
    write('/local/m34a/editor.png', ICON_DIR / 'editor.png', 0o644)
    write('/local/m34a/private.png', ICON_DIR / 'editor.png', 0o600, bytes(16))
    source = output / 'source'
    source.write_text('not PNG\n')
    write('/local/m34a/bad.png', source, 0o644)
    source.write_text('#!/bin/shell\necho M34A-GUEST:$USER > "$HOME/launcher-ran"\n')
    write('/local/m34a/script', source, 0o755)
    for variant, icon in [('override', 'editor.png'), ('embedded', None),
                          ('bad', 'bad.png'), ('denied', 'private.png'), ('generic', None)]:
        executable = 'script' if variant == 'generic' else 'terminal'
        descriptor = {'name': 'Fixture App', 'executable': f'/usr/local/m34a/{executable}'}
        if icon is not None:
            descriptor['icon'] = f'/usr/local/m34a/{icon}'
        source.write_text(json.dumps(descriptor))
        write(f'/local/m34a/{variant}', source, 0o644)

    # This fixture grants exactly the signed-in machine owner write access to
    # the local launcher directory. The running guest performs all changes.
    replace_partition(disk, partition, data)
    return disk


def installed(system, enrolled, output, terminal, accel):
    disk = boot_image(system, seed(enrolled, output, terminal), output, installed_mode=True)
    # The release root carries Bitblast beside the installation archive.
    # Reproduce Bitblast's exclusion of this live-only executable.
    partition = layout(disk).parts[1]
    root = disk_layout.extract_partition(disk, partition, output / 'installed-root.ext4')
    ext4(root, 'rm /bin/bitblast')
    replace_partition(disk, partition, root)
    installed_icons = [ICONS[name] for name in BUILT_INS if name != 'installer']
    with screen_guest(disk, output, 'installed', accel) as guest:
        boot(guest)
        sign_in(guest, *FIXTURE_ACCOUNTS[0], 1000, 1)
        screen = Launcher(guest)
        _, (x, y), _ = welcome(guest, 'welcome-before-commands')
        screen.click(x + 414, y - 13)
        screen.see('welcome-closed', lambda im: content_origin(im) is None)

        # First pin Editor and Terminal from search using pointer and keyboard.
        y = screen.search('edIt', ICONS['editor'], 'editor-search')
        screen.click(428, y + 14)
        screen.quick([ICONS['editor']])
        screen.close_menu()
        screen.search('term', ICONS['terminal'], 'terminal-search')
        screen.key('down')
        screen.chord('ctrl', 'ret')
        screen.quick([ICONS['editor'], ICONS['terminal']])
        screen.close_menu()
        screen.click(119, screen.top + 15)
        origin = (A[0] + 56, A[1] + 56)
        screen.see('terminal-launched', lambda im: bar(im, origin, len('gultall:/data/home/root $ '), 2, GRAY))
        screen.windows_key(focused=True)
        screen.super_pointer_chords(origin[0] + 52, origin[1] + 44)
        type_text(guest, 'cd /\n')
        screen.see('keyboard-restored', lambda im: bar(im, origin, len(PROMPT), 3, GRAY))
        letters = normal_letters(guest, screen, punctuation='.:[]-/~$_=*#!', origin=origin)

        def command(line, expected=None):
            terminal_command(guest, screen, letters, line, expected, origin=origin)

        # The owner adds a registration while the ordinary desktop runs.
        command('cp /usr/local/m34a/override /usr/local/launcher/test.jsonc')
        y = screen.programs([*installed_icons[:2], ICONS['editor'], *installed_icons[2:]],
                            'descriptor-override-in-programs')
        screen.click(428, y + 2 * ROW + 14)
        screen.quick([ICONS['editor'], ICONS['terminal'], ICONS['editor']], 'descriptor-override-in-quick')
        screen.close_menu()

        for variant, icon in [('override', 'editor'), ('embedded', 'terminal'),
                              ('bad', 'terminal'), ('denied', 'terminal'), ('generic', 'generic')]:
            if variant != 'override':
                command(f'cp /usr/local/m34a/{variant} /usr/local/launcher/test.jsonc')
            y = screen.search('fixture', ICONS[icon], f'{variant}-in-search')
            screen.quick([ICONS['editor'], ICONS['terminal'], ICONS[icon]], f'{variant}-in-quick')
            screen.close_menu()
            screen.programs([*installed_icons[:2], ICONS[icon], *installed_icons[2:]],
                            f'{variant}-in-programs')
            screen.close_menu()

        # The generic registration has a real shebang target. Its output goes
        # to the selected user's home, where the open Terminal reads it.
        screen.search('fixture', ICONS['generic'])
        screen.key('ret')
        screen.see('script-menu-closed', lambda im: not screen.is_open(im))
        command('cat ~/launcher-ran', 'M34A-GUEST:root')

        command('rm /usr/local/launcher/test.jsonc')
        screen.programs(installed_icons, 'programs-after-removal')
        screen.close_menu()
        screen.menu()
        type_text(guest, 'fixture')
        y = screen.list_y(1)
        screen.see('search-after-removal', lambda im: (
            pixel(im, 225, y + 5) == CHARCOAL and
            not artwork(im, 227, y + 3, ICONS['generic'])))
        screen.close_menu()

        # Launch a second window through Programs. M18b task actions still
        # minimize and restore windows after the strip reserves its width.
        y = screen.programs(installed_icons)
        screen.click(275, y + 3 * ROW + 14)
        screen.see('programs-launched-teal', lambda im: any(
            pixel(im, x, y) in TEAL for x, y in [(55, 91), (111, 147), (167, 203), (223, 259)]))
        first_task, second_task = 76 + 2 * 28 + 12, 76 + 2 * 28 + 148 + 12
        screen.click(first_task, screen.top + 15)
        screen.check('terminal-task-active', (first_task, screen.top + 5, MENU_HIGHLIGHT),
                     (second_task, screen.top + 5, CHARCOAL))
        screen.click(first_task, screen.top + 15)
        screen.check('terminal-task-minimized', (first_task, screen.top + 5, MINIMIZED),
                     (second_task, screen.top + 5, MENU_HIGHLIGHT))
        screen.click(first_task, screen.top + 15)
        screen.check('terminal-task-restored', (first_task, screen.top + 5, MENU_HIGHLIGHT))
        screen.click(90, screen.top + 15)
        screen.check('editor-launched-from-quick',
                     (second_task + 148, screen.top + 5, MENU_HIGHLIGHT))

        # The next account must get its own preference, and returning to the
        # first account restores its shortcuts without restarting the guest.
        screen.menu()
        screen.click(35, screen.main + 2 * ROW + 14)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 2)
        other = Launcher(guest)
        other.see('alice-has-no-quick-launch', lambda im: not artwork(
            im, 78, other.top + 3, ICONS['editor']))
        other.menu()
        other.click(35, other.main + 2 * ROW + 14)
        sign_in(guest, *FIXTURE_ACCOUNTS[0], 1000, 3)
        screen = Launcher(guest)
        screen.quick([ICONS['editor'], ICONS['terminal']], 'quick-launch-survives-login')
        screen.move(90, screen.top + 15)
        mouse(guest, button(True, 'right'))
        mouse(guest, button(False, 'right'))
        screen.move(19, screen.top + 15)
        screen.quick([ICONS['terminal']], 'right-click-unpins')
        assert 'USER_FAULT' not in guest.text()
        assert 'compositor: launch failed' not in guest.text()


def corrective_fixture(disk, output):
    partition = layout(disk).parts[2]
    data = output / 'enrolled.img'
    acl = (output / 'corrections-acl').resolve()
    ext4(data, f'ea_get -f {acl} /local/m34a/override trusted.gultall.acl')
    descriptor = output / 'corrections-descriptor'
    entries = [(f'z-notes-{i:02d}', f'Z Notes {i:02d}', '/bin/editor') for i in range(28)]
    entries.append(('broken-launch', 'Broken Launch', '/usr/local/m34a/bad.png'))
    for identifier, name, executable in entries:
        descriptor.write_text(json.dumps({'name': name, 'executable': executable}))
        path = f'/local/launcher/{identifier}.jsonc'
        ext4(data, f'write {descriptor.resolve()} {path}')
        ext4(data, f'ea_set -f {acl} {path} trusted.gultall.acl')

    ext4(data, 'mkdir /home/root/etc')
    link = '/home/root/etc/launcher.jsonc'
    ext4(data, f'symlink {link} launcher.jsonc')
    original = ext4(data, f'stat {link}')
    assert 'Type: symlink' in original and 'Fast link dest: "launcher.jsonc"' in original
    replace_partition(disk, partition, data)
    return link, original


def corrected(system, enrolled, output, terminal, accel):
    output.mkdir()
    disk = boot_image(system, seed(enrolled, output, terminal), output, installed_mode=True)
    link, original = corrective_fixture(disk, output)
    with screen_guest(disk, output, 'corrected', accel) as guest:
        boot(guest)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = Launcher(guest)
        _, (x, y), _ = welcome(guest, 'alice-welcome')
        screen.click(x + 414, y - 13)
        screen.see('alice-welcome-closed', lambda im: content_origin(im) is None)

        y = screen.search('editor', ICONS['editor'])
        screen.click(428, y + 14)
        screen.quick([ICONS['editor']])
        screen.close_menu()
        screen.click(90, screen.top + 15)

        def task_count(frame):
            return sum(pixel(frame, x, screen.top + 5) == TASK_EDGE
                       for x in range(76 + 28, screen.width))

        screen.see('one-paced-editor-click', lambda im: task_count(im) == 1)
        for _ in range(6):
            mouse(guest, button(True), button(False))
        screen.see('seven-editor-tasks', lambda im: task_count(im) == 7
                   and pixel(im, 63, screen.top + 14) == CHARCOAL)

        screen.menu()
        row_y = screen.main + ROW + 14
        top = screen.list_y((screen.top - 4) // ROW, programs=True)
        screen.move(40, row_y)
        screen.see('hover-cascade', lambda im: artwork(im, 227, top + 3, ICONS['amber-demo']))
        screen.move(222, row_y)
        screen.move(275, top + 14)
        screen.check('pointer-enters-cascade', (400, top + 14, MENU_HIGHLIGHT))
        screen.move(40, row_y)
        screen.key('right')
        for _ in range(30):
            screen.key('down')
        screen.see('programs-scrolled', lambda im: artwork(im, 227, top + 3, ICONS['editor']))
        screen.key('left')
        screen.key('right')
        screen.see('programs-reentered-first-selected', lambda im: (
            artwork(im, 227, top + 3, ICONS['amber-demo'])
            and pixel(im, 400, top + 14) == MENU_HIGHLIGHT))
        screen.key('ret')
        screen.see('visible-first-program-launched', lambda im: (
            task_count(im) == 8 and any(pixel(im, x, y) in AMBER
                                       for x, y in [(55, 91), (111, 147), (167, 203)])))

        notice_x = screen.width - 398
        screen.search('broken launch', ICONS['generic'])
        screen.key('ret')
        guest.wait('compositor: launch failed -13')
        screen.check('named-launch-failure', (notice_x, 10, NOTICE_EDGE),
                     (63, screen.top + 14, CHARCOAL))
        screen.menu()
        screen.check('menu-usable-with-notice', (notice_x, 10, NOTICE_EDGE))
        screen.see('launch-failure-expired', lambda im: pixel(im, notice_x, 10) != NOTICE_EDGE
                   and screen.is_open(im))

        screen.click(35, screen.main + 2 * ROW + 14)
        sign_in(guest, *FIXTURE_ACCOUNTS[0], 1000, 2)
        guest.wait('compositor: Quick Launch preferences unavailable -40')
        screen = Launcher(guest)
        _, (x, y), _ = welcome(guest, 'root-welcome')
        screen.click(x + 414, y - 13)
        screen.see('root-welcome-closed', lambda im: content_origin(im) is None)
        # Both catalog surfaces must work in a fresh session with the loop.
        screen.menu()
        screen.move(40, screen.main + ROW + 14)
        screen.see('programs-with-preference-loop', lambda im: (
            artwork(im, 227, top + 3, ICONS['amber-demo'])))
        screen.close_menu()
        y = screen.search('terminal', ICONS['terminal'], 'search-with-preference-loop')
        screen.click(428, y + 14)
        guest.wait('compositor: Quick Launch save failed -40')
        screen.check('pin-failure-with-menu-usable', (notice_x, 10, NOTICE_EDGE),
                     (63, screen.top + 14, MENU_HIGHLIGHT))
        screen.key('ret')
        origin = (A[0] + 56, A[1] + 56)
        screen.see('terminal-launched-with-preference-loop', lambda im: (
            not screen.is_open(im)
            and bar(im, origin, len('gultall:/data/home/root $ '), 2, GRAY)))
        assert 'USER_FAULT' not in guest.text()
    data = disk_layout.extract_partition(disk, layout(disk).parts[2], output / 'post-run-data.ext4')
    assert ext4(data, f'stat {link}') == original, 'failed shortcut mutation changed the link'


def shortcut_intent(system, enrolled, output, accel):
    output.mkdir()
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with screen_guest(disk, output, 'shortcut-intent', accel) as guest:
        boot(guest)
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = Launcher(guest)
        _, (x, y), _ = welcome(guest, 'alice-welcome')
        screen.click(x + 414, y - 13)
        screen.see('alice-welcome-closed', lambda im: content_origin(im) is None)

        screen.menu()
        type_text(guest, 'demo')
        top = screen.list_y(3)
        screen.see('three-demo-results', lambda im: all(
            artwork(im, 227, top + 3 + row * ROW, ICONS[name])
            for row, name in enumerate(('amber-demo', 'font-demo', 'teal-demo'))))
        screen.key('up')
        teal_row = top + 2 * ROW + 14
        screen.check('teal-selected', (400, teal_row, MENU_HIGHLIGHT))
        screen.chord('ctrl', 'ret')
        pinned = screen.quick([ICONS['teal-demo']], 'teal-after-pin')
        retained = screen.is_open(pinned) and pixel(pinned, 400, teal_row) == MENU_HIGHLIGHT

        def demo_color(frame):
            for x, y in ((55, 91), (111, 147), (167, 203), (223, 259)):
                color = pixel(frame, x, y)
                if color in AMBER:
                    return 'Amber'
                if color in TEAL:
                    return 'Teal'
            return None

        screen.key('ret')
        launched = demo_color(screen.see('launched-after-pin', lambda im: (
            not screen.is_open(im) and demo_color(im) is not None)))

        screen.move(90, screen.top + 15)
        for down in (True, False, True, False):
            mouse(guest, button(down, 'right'))
        screen.move(19, screen.top + 15)
        # Allow both queued edits and their redraws to settle before sampling.
        time.sleep(2)
        frame = read_ppm(guest.capture('after-two-removals', display=1))
        still_visible = artwork(frame, 78, screen.top + 3, ICONS['teal-demo'])
        assert 'USER_FAULT' not in guest.text()
        assert 'compositor: Quick Launch save failed' not in guest.text()

    data = disk_layout.extract_partition(disk, layout(disk).parts[2], output / 'post-run-data.ext4')
    pins = json.loads(ext4(data, 'cat /home/alice/etc/launcher.jsonc'))['quick_launch']
    print(f'R34A-06: selection retained={retained}, Enter launched {launched}', flush=True)
    print(f'R34A-07: shortcut visible after two removals={still_visible}, saved={pins}', flush=True)
    assert retained and launched == 'Teal' and not still_visible and pins == []


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path, help='M33 data disk with the Bitblast root and Alice fixture accounts')
    parser.add_argument('output', type=Path, help='new output directory for disposable images and captures')
    parser.add_argument('--terminal', type=Path, default=ROOT / 'build/terminal.elf')
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    phases = parser.add_mutually_exclusive_group()
    phases.add_argument('--corrections-only', action='store_true',
                        help='run the earlier installed corrective guest')
    phases.add_argument('--shortcut-intent-only', action='store_true',
                        help='run the search selection and duplicate removal regression guest')
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    if args.shortcut_intent_only:
        shortcut_intent(args.system, args.enrolled, args.output / 'shortcut-intent', args.accel)
        return
    if not args.corrections_only:
        live(args.system, args.output, args.accel)
        installed(args.system, args.enrolled, args.output, args.terminal, args.accel)
        print(f'M34a {args.accel}: live and installed launcher demonstration passed', flush=True)
    corrected(args.system, args.enrolled, args.output / 'corrections', args.terminal, args.accel)
    print(f'M34a {args.accel}: rapid clicks, hover and keyboard re-entry, timed failure notice, and preference isolation passed')
    if not args.corrections_only:
        shortcut_intent(args.system, args.enrolled, args.output / 'shortcut-intent', args.accel)


if __name__ == '__main__':
    main()
