#!/usr/bin/env python3
"""Drive Appearance and verify guest scanout and per-account persistence."""
import argparse
import json
from pathlib import Path
import subprocess
import time

from PIL import Image, ImageDraw

from gultall import ROOT
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from m36_launcher import (ACTIVE, BLUE, CASCADE_LEFT, MENU_SPACING, ModernLauncher,
                          PANEL_RIM, ROW, SELECTION_RIM, TEAL)
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import ICONS, artwork, opaque_points
from qualify_m34d import boot, click_action, data_snapshot, open_actions
from qualify_m36a import ALICE, OWNER, close_welcome
from qualify_m36h import deny_home, extract, names

SOLID = bytes.fromhex('784427')
INACTIVE = bytes.fromhex('424c5d')
PINE = bytes.fromhex('66ba52')
LANDSCAPE = '/usr/share/wallpapers/granite-lake.jpg'
ICON = '/usr/images/launcher/screenshot.png'
SMALL = '/usr/images/launcher/screenshot.png'
APPEARANCE_SIZE = (522, 308)
APPEARANCE_FACE = bytes.fromhex('182434')
ACTIVE_TASK_RIM = bytes.fromhex('4675c1')
MINIMIZED_TASK_RIM = bytes.fromhex('384558')
CUSTOM_ART = opaque_points(ROOT / 'config/icons/screenshot.png')
SMALL_ART = opaque_points(ROOT / 'config/icons/screenshot.png')


class AppearanceDesktop(ModernLauncher):
    def __init__(self, guest, background):
        super().__init__(guest, background)
        self.appearance_at = None

    def search(self, app):
        self.menu()
        type_text(self.guest, app)
        self.see(f'{app}-result', lambda im: artwork(
            im, CASCADE_LEFT + 11, self.main + MENU_SPACING + 8, ICONS[app]))

    def launch(self, app, x, y):
        self.search(app)
        self.key('ret')
        self.move(790, self.top - 15)
        self.see(f'{app}-active', lambda im: (
            pixel(im, x + 100, y - 24) == ACTIVE and not self.menu_open(im)))

    def appearance_origin(self, im):
        candidates = [(37 + offset, min(36 + offset, self.top - 29) + 29)
                      for offset in range(0, 6 * 56, 56)]
        return next(((x, y) for x, y in candidates
                     if y + 6 < self.top and pixel(im, x + 45, y + 2) == APPEARANCE_FACE
                     and pixel(im, x + 200, y + 5) == APPEARANCE_FACE), None)

    def editor_open(self, im):
        x, y = self.appearance_at or (37, 65)
        return pixel(im, x + 45, y + 2) == APPEARANCE_FACE

    def editor(self, keyboard=False):
        self.menu()
        if keyboard:
            for key in ('down', 'down', 'right', 'ret'):
                self.key(key)
        else:
            y = self.main + 2 * MENU_SPACING + 2 * ROW + ROW // 2
            self.move(148, y)
            self.see('settings-cascade', lambda im: pixel(im, 8, y) == SELECTION_RIM)
            self.click(285, y)
        image = self.see('appearance-launched', lambda im: self.appearance_origin(im) is not None)
        x, y = self.appearance_origin(image)
        self.appearance_at = (37, 65)
        if (x, y) != self.appearance_at:
            self.drag(x + 32, y - 13, 69, 52)
        self.move(self.width - 10, self.top - 22)
        self.see('appearance-open', self.editor_open)

    def appearance_click(self, x, y):
        left, top = self.appearance_at
        self.click(left + x, top + y)

    def field(self, index, value):
        row = (4, 5, 2, 6)[index]
        gap = 54 if row >= 6 else 27 if row >= 4 else 0
        self.appearance_click(65 if index == 2 else 180, 30 + 24 * row + gap)
        self.chord('ctrl', 'a')
        if value:
            type_text(self.guest, value)
        else:
            self.key('backspace')

    def picker_open(self, image):
        x, y = self.appearance_at
        # The base panel and expanded panel have different top edges.
        return any(pixel(image, x + 200, y + offset) == bytes.fromhex('214881')
                   for offset in (69, 53))

    def open_picker(self):
        self.appearance_click(220, 31)
        self.see('color-picker-open', self.picker_open)

    def color(self, hex_value, *, opened=False):
        if not opened:
            self.open_picker()
        self.appearance_click(122, 223)
        for x, start in [(105, 0), (225, 2), (350, 4)]:
            self.appearance_click(x, 212)
            type_text(self.guest, str(int(hex_value[start:start + 2], 16)))
        self.appearance_click(340, 239)
        self.see('custom-color-accepted', lambda im: not self.picker_open(im))

    def mode(self, index):
        self.appearance_click(40, 54 if index else 30)
        if index:
            self.appearance_click(330, 102)
            self.appearance_click(225, 126 + (index - 1) * 24)

    def font(self, index):
        self.appearance_click(482, 230)
        self.appearance_click(230, 132 + index * 24)

    def apply(self):
        self.appearance_click(75, APPEARANCE_SIZE[1] - 20)

    def restore(self):
        self.appearance_click(245, APPEARANCE_SIZE[1] - 20)

    def close_editor(self):
        self.key('esc')
        self.see('appearance-closed', lambda im: not self.editor_open(im))

    def logout(self):
        open_actions(self)
        click_action(self, 1)


def rgb(image):
    return Image.frombytes('RGB', image[:2], image[2])


def compare(image, out):
    capture = rgb(image)
    capture.save(out / 'desktop.png', optimize=True)
    reference = Image.open(ROOT / 'gui_mockups/dark_style_modern_ref.png').convert('RGB')
    reference.thumbnail((800, 600), Image.Resampling.LANCZOS)
    side_by_side = Image.new('RGB', (1624, 632), '#202734')
    labels = ImageDraw.Draw(side_by_side)
    labels.text((8, 9), 'Supplied reference', fill='white')
    labels.text((820, 9), 'Installed M36g guest', fill='white')
    side_by_side.paste(reference, (8, 24))
    side_by_side.paste(capture, (816, 24))
    side_by_side.save(out / 'comparison.jpg', quality=92, optimize=True)


def read_preferences(disk, out, guest, username):
    data = data_snapshot(disk, out, 'appearance-readback.ext4', guest)
    try:
        p = subprocess.run(['debugfs', '-R', f'cat /home/{username}/etc/desktop.jsonc', data],
                           check=True, capture_output=True, text=True)
        if len(p.stderr.splitlines()) == 2 and 'File not found' in p.stderr:
            return {}
        assert len(p.stderr.splitlines()) == 1, p.stderr
        return json.loads(p.stdout)
    finally:
        data.unlink()


def has_small(image, x, y):
    return artwork(image, x, y, SMALL_ART)


def custom_icon(image):
    return artwork(image, 9, 566, CUSTOM_ART)


def pine(image):
    return pixel(image, 21, 566) == PINE


def landscape_predicate():
    source = Image.open(ROOT / 'config/wallpapers/granite-lake.jpg').convert('RGB')
    def matches(im):
        for x, y in [(12, 12), (760, 25), (11, 213), (780, 525)]:
            expected = source.getpixel((x * source.width // im[0], y * source.height // im[1]))
            if any(abs(a - b) > 6 for a, b in zip(pixel(im, x, y), expected)):
                return False
        return True
    return matches


def screenshot_regression(screen, disk, out, guest):
    before = data_snapshot(disk, out, 'before-screen.ext4', guest)
    previous = names(before, ALICE[0])
    before.unlink()
    screen.move(790, 528)
    expected = screen.see('before-print-screen', lambda im: pixel(im, 12, 12) == SOLID)
    screen.key('print')
    screen.see('screenshot-saved', lambda im: pixel(im, 401, 2) == BLUE)
    after = data_snapshot(disk, out, 'after-screen.ext4', guest)
    name, = names(after, ALICE[0]) - previous
    actual = extract(after, ALICE[0], name, out / 'native-screenshot.png')
    after.unlink()
    assert actual.size == expected[:2]
    for point in [(12, 12), (153, 90), (520, 220), (67, 585), (610, 572)]:
        assert actual.getpixel(point) == tuple(pixel(expected, *point))


def exercise(guest, disk, out):
    sign_in(guest, *ALICE, 1001, 1)
    screen = AppearanceDesktop(guest, TEAL)
    close_welcome(guest, screen, 'alice-welcome')
    default = screen.see('teal-and-pine', pine)
    default_label = region(default, 39, 570, 50, 20)
    screen.editor(keyboard=True)
    screen.field(0, 'Summit')
    screen.field(1, ICON)
    screen.field(2, LANDSCAPE)
    screen.color('784427')
    screen.mode(1)
    screen.apply()
    landscape = landscape_predicate()
    screen.see('stretch-and-custom-launcher', lambda im: landscape(im) and custom_icon(im)
               and region(im, 39, 570, 50, 20) != default_label)
    screen.field(0, 'Menu')
    screen.field(1, '')
    screen.apply()
    screen.see('landscape-with-default-launcher', lambda im: landscape(im) and pine(im))
    screen.close_editor()
    backdrop = screen.see('unobstructed-landscape', landscape)

    # Open two ordinary apps and arrange recognizable foreground and background content.
    screen.launch('editor', 149, 177)
    screen.drag(205, 157, 149, 101)
    type_text(guest, 'M36g desktop appearance')
    screen.drag(205, 101, 248, 51)
    screen.drag(651, 358, 615, 316)
    editor_only = screen.see('rounded-editor-frame', lambda im:
                            pixel(im, 131, 42) == pixel(backdrop, 131, 42)
                            and pixel(im, 156, 42) == bytes.fromhex('839aba'))
    screen.launch('terminal', 205, 233)
    screen.drag(260, 213, 204, 157)
    def prompt(im, rows):
        # The native shell prints the prompt prefix in green.
        return sum(pixel(im, x, y)[1] > 150 and pixel(im, x, y)[0] < 130
                   for y in rows for x in range(156, 237)) > 30
    screen.see('terminal-prompt', lambda im: prompt(im, range(211, 315)))
    type_text(guest, 'clear\n')
    screen.see('terminal-cleared', lambda im: prompt(im, range(232, 251)))
    screen.drag(664, 464, 528, 422)
    screen.drag(250, 157, 509, 208)
    for ordinal, app in enumerate(('terminal', 'editor')):
        screen.search(app)
        screen.click(400, screen.main + MENU_SPACING + 6 + ROW // 2)
        screen.click(46, screen.top + 22)
        screen.see(f'{app}-quick-launch', lambda im: artwork(
            im, 115 + ordinal * 34, screen.top + 10, ICONS[app]))
    screen.move(790, 528)
    screen.see('overlapping-terminal-and-editor', lambda im:
               pixel(im, 200, 47) == INACTIVE and pixel(im, 475, 204) == ACTIVE
               and pixel(im, 156, 42) == bytes.fromhex('6b7a90')
               and pixel(im, 403, 199) == pixel(editor_only, 403, 199)
               and pixel(im, 428, 199) == bytes.fromhex('839aba'))
    screen.menu()
    programs_y = screen.main + 2 * MENU_SPACING + ROW + ROW // 2
    screen.move(175, programs_y)
    image = screen.see('landscape-with-programs', lambda im:
                       landscape(im) and pixel(im, 8, programs_y) == SELECTION_RIM
                       and pixel(im, CASCADE_LEFT, programs_y) == PANEL_RIM)
    compare(image, out)
    screen.move(CASCADE_LEFT + 60, programs_y)
    track_x, track_y = CASCADE_LEFT + 192 - 8, screen.main + 2 * MENU_SPACING + ROW + 8
    screen.see('programs-scrollbar-start', lambda im: pixel(im, track_x + 1, track_y) != bytes.fromhex('0b111d'))
    mouse(guest, button(True, 'wheel-down'), button(False, 'wheel-down'), display=1)
    screen.see('programs-scrolled', lambda im: pixel(im, track_x + 1, track_y) == bytes.fromhex('0b111d'))
    screen.click(46, screen.top + 22)
    screen.see('programs-closed', lambda im: not screen.menu_open(im))
    screen.chord('alt', 'tab')
    screen.see('switcher-activates-editor', lambda im: pixel(im, 200, 47) == ACTIVE)
    screen.chord('alt', 'tab')
    screen.see('switcher-returns-to-terminal', lambda im: pixel(im, 475, 204) == ACTIVE)
    for ordinal, app in [(1, 'editor'), (0, 'terminal')]:
        screen.move(131 + ordinal * 34, screen.top + 22)
        mouse(guest, button(True, 'middle'), display=1)
        mouse(guest, button(False, 'middle'), display=1)
        screen.move(790, 528)
        screen.see(f'{app}-unpinned', lambda im: not artwork(
            im, 115 + ordinal * 34, screen.top + 10, ICONS[app]))

    screen.editor()
    screen.field(0, 'Summit')
    screen.field(1, ICON)
    screen.field(2, SMALL)
    screen.mode(2)
    screen.apply()
    screen.see('center-color-margins', lambda im: pixel(im, 12, 12) == SOLID)
    screen.close_editor()
    # Temporarily minimize the two clients using their task buttons to expose the center.
    def task_rim(im, x):
        return pixel(im, x, screen.top + 6)
    im = screen.see('taskbar-with-active-window', lambda im: ACTIVE_TASK_RIM in (
        task_rim(im, 242), task_rim(im, 390)))
    tasks = (242, 390) if task_rim(im, 242) == ACTIVE_TASK_RIM else (390, 242)
    for x in tasks:
        screen.click(x, screen.top + 22)
        screen.move(790, 528)
        screen.see('task-minimized', lambda im: task_rim(im, x) == MINIMIZED_TASK_RIM)
    screen.move(790, 528)
    cx, cy = (800 - 24) // 2, (600 - 24) // 2
    screen.see('center-original-size', lambda im: has_small(im, cx, cy))
    screen.editor()
    screen.mode(3)
    screen.apply()
    screen.see('tile-two-repeats', lambda im: has_small(im, 0, 0) and has_small(im, 24, 0))
    screen.mode(0)
    screen.apply()
    screen.see('solid', lambda im: pixel(im, 12, 12) == SOLID
               and all(pixel(im, x, y) == SOLID for x, y in [(0, 5), (35, 30), (770, 525)]))
    screen.field(2, '/data/no-such-wallpaper.png')
    screen.mode(1)
    screen.apply()
    guest.wait('desktop-shell: Wallpaper errno=-2')
    screen.see('missing-wallpaper-fallback', lambda im: pixel(im, 12, 12) == SOLID
               and screen.editor_open(im))
    screen.close_editor()
    assert read_preferences(disk, out, guest, ALICE[0]) == {'desktopAppearance': {
        'launcherText': 'Summit', 'launcherIcon': ICON, 'wallpaper': '/data/no-such-wallpaper.png',
        'color': '#784427', 'mode': 'Stretch'}}
    screenshot_regression(screen, disk, out, guest)
    screen.logout()

    sign_in(guest, *OWNER, 1000, 2)
    screen = AppearanceDesktop(guest, TEAL)
    screen.see('other-account-defaults', pine)
    assert read_preferences(disk, out, guest, OWNER[0]) == {}
    screen.logout()

    sign_in(guest, *ALICE, 1001, 3)
    screen = AppearanceDesktop(guest, SOLID)
    screen.see('same-account-restored-on-login', custom_icon)
    screen.editor()
    screen.restore()
    screen.see('inherited-teal-and-pine', lambda im: pixel(im, 12, 12) == TEAL and pine(im)
               and region(im, 39, 570, 50, 20) == default_label)
    assert read_preferences(disk, out, guest, ALICE[0]) == {}
    screen.close_editor()
    screen.logout()

    sign_in(guest, *ALICE, 1001, 4)
    screen = AppearanceDesktop(guest, TEAL)
    screen.see('inherited-after-another-login', pine)
    print('Stretch, Center, Tile, Solid, fallback, custom launcher, separate profiles, '
          'restore and native Print Screen passed.')


def compact_or_denied(guest, disk, out, *, denied):
    sign_in(guest, *ALICE, 1001, 1)
    screen = AppearanceDesktop(guest, TEAL)
    close_welcome(guest, screen, 'alice-welcome')
    screen.editor()
    screen.color('784427')
    screen.apply()
    if denied:
        x, y = screen.appearance_at
        screen.see('denied-appearance-save', lambda im: screen.editor_open(im)
                   and pixel(im, 12, 12) == TEAL
                   and any(min(pixel(im, xx, yy)) > 150
                           for yy in range(y + 255, y + 268)
                           for xx in range(x + 17, x + 200)))
        assert read_preferences(disk, out, guest, ALICE[0]) == {}
    else:
        screen.see('compact-appearance-applied', lambda im: screen.editor_open(im)
                   and pixel(im, 12, 12) == SOLID)
        assert read_preferences(disk, out, guest, ALICE[0])['desktopAppearance']['color'] == '#784427'
    screen.close_editor()


def ui_font(guest, disk, out):
    from qualify_app_fonts import DEFAULT, SAMPLE, match

    def app_menu(im, origin):
        x, y = origin
        return region(im, x + 6, y + 2, 32, 20)

    def sample(count, label):
        sign_in(guest, *ALICE, 1001, count)
        screen = AppearanceDesktop(guest, TEAL)
        close_welcome(guest, screen, f'{label}-welcome')
        screen.menu()
        launcher = screen.see(f'{label}-launcher-font', screen.menu_open)
        search = region(launcher, 42, screen.main + 12, 150, 20)
        screen.click(46, screen.top + 22)
        screen.see('launcher-closed', lambda im: not screen.menu_open(im))

        editor_at = (93, 121)
        screen.launch('editor', *editor_at)
        type_text(guest, SAMPLE)
        captured_editor = screen.see(f'{label}-editor-fixed-cell-content',
                                     lambda im: match(im, editor_at, range(21, 32), DEFAULT, 125))
        editor_menu = app_menu(captured_editor, editor_at)

        terminal_at = (149, 177)
        screen.launch('terminal', *terminal_at)
        screen.see(f'{label}-shell-prompt', lambda im:
                   region(im, terminal_at[0] + 6, terminal_at[1] + 29, 300, 110)
                   .count(bytes.fromhex('55ff55')) > 16)
        type_text(guest, f'echo {SAMPLE}\n')
        screen.move(790, 528)
        captured_terminal = screen.see(f'{label}-terminal-fixed-cell-content',
                                       lambda im: match(im, terminal_at, range(32, 145), DEFAULT, 85))
        terminal_menu = app_menu(captured_terminal, terminal_at)
        assert terminal_menu == editor_menu
        # Save both apps with the shared UI face and independently verified mono content.
        rgb(captured_terminal).save(out / f'{label}.png')
        return screen, terminal_menu, search

    screen, default, default_search = sample(1, 'source-sans')
    screen.editor()
    path = '/usr/fonts/Inter-Regular.ttf'
    screen.font(1)
    screen.apply()
    deadline = time.monotonic() + 10
    while True:
        preferences = read_preferences(disk, out, guest, ALICE[0])
        if preferences.get('desktopAppearance', {}).get('uiFont') == path:
            break
        assert time.monotonic() < deadline, preferences
        time.sleep(.2)
    screen.see('ui-font-saved', screen.editor_open)
    screen.close_editor()
    screen.logout()

    _, overridden, override_search = sample(2, 'inter')
    assert default != overridden and default_search != override_search
    print('Shared Terminal and Editor menus, mono content, and the shell font after re-sign-in passed.')


def managed_window(guest, disk, out):
    sign_in(guest, *ALICE, 1001, 1)
    screen = AppearanceDesktop(guest, TEAL)
    close_welcome(guest, screen, 'alice-welcome')
    screen.launch('editor', 93, 121)
    screen.editor()
    screen.mode(1)
    screen.appearance_click(220, 31)
    screen.see('wallpaper-color-disabled', lambda im: not screen.picker_open(im))
    screen.mode(0)
    screen.open_picker()
    screen.appearance_click(92, 144)
    x, y = screen.appearance_at
    navy = bytes.fromhex('000080')
    rgb(screen.see('preset-previews-current-and-new', lambda im:
                   screen.picker_open(im) and pixel(im, x + 400, y + 128) == TEAL
                   and pixel(im, x + 400, y + 178) == navy
                   and pixel(im, 12, 12) == TEAL)).save(out / 'choose-color.png')
    screen.appearance_click(75, APPEARANCE_SIZE[1] - 20)
    screen.see('main-apply-blocked-by-picker', lambda im: screen.picker_open(im)
               and pixel(im, 12, 12) == TEAL)
    screen.key('esc')
    screen.see('picker-cancel-keeps-teal', lambda im: not screen.picker_open(im)
               and pixel(im, x + 220, y + 32) == TEAL)
    screen.open_picker()
    screen.appearance_click(92, 144)
    screen.appearance_click(340, 223)
    screen.see('picker-ok-updates-draft', lambda im: not screen.picker_open(im)
               and pixel(im, x + 220, y + 32) == navy
               and pixel(im, x + 400, y + 55) == navy and pixel(im, 12, 12) == TEAL)
    screen.color('784427')
    rgb(screen.see('unapplied-color', lambda im: screen.editor_open(im)
                   and pixel(im, 12, 12) == TEAL)).save(out / 'appearance.png')
    screen.chord('alt', 'tab')
    screen.see('other-window-active', lambda im: pixel(im, 192, 97) == ACTIVE
               and screen.editor_open(im))
    type_text(guest, 'Appearance is nonmodal')
    screen.see('other-window-accepts-input', lambda im: sum(
        min(pixel(im, x, y)) > 140 for x in range(110, 265) for y in range(144, 174)) > 50)
    screen.chord('alt', 'tab')
    screen.see('appearance-active-again', lambda im: pixel(im, 135, 41) == ACTIVE)
    screen.apply()
    screen.see('appearance-retains-draft-across-focus', lambda im: screen.editor_open(im)
               and pixel(im, 12, 12) == SOLID)
    screen.click(476, 52)
    screen.see('appearance-minimized', lambda im: not screen.editor_open(im))
    screen.click(310, screen.top + 22)
    screen.see('appearance-restored', screen.editor_open)
    screen.restore()
    screen.see('inherited-appearance-restored', lambda im: screen.editor_open(im)
               and pixel(im, 12, 12) == TEAL)
    assert read_preferences(disk, out, guest, ALICE[0]) == {}
    screen.close_editor()
    print('Managed Appearance, concurrent Editor input, draft retention and live settings passed.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument('--deny-home', action='store_true')
    modes.add_argument('--compact', action='store_true')
    modes.add_argument('--ui-font', action='store_true')
    modes.add_argument('--managed-window', action='store_true')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, out, installed_mode=True)
    if args.deny_home:
        deny_home(disk, out, ALICE[0])
        # A fixture may already have a writable etc directory. Replacing its
        # children requires rights on that directory as well as traversal.
        etc = f"{ALICE[0]}/etc"
        metadata = subprocess.run(['debugfs', '-R', f'stat /home/{etc}', out / 'enrolled.img'],
                                  check=True, capture_output=True, text=True)
        if 'Type: directory' in metadata.stdout:
            deny_home(disk, out, etc)
    machine = (Guest(4, 'desktop', root=out, graphics=True, system_image=disk, ram=1024,
                     debug_exit=False, accel=args.accel, graphics_size=(640, 480))
               if args.compact else boot(disk, out, 'desktop', args.accel))
    with machine as guest:
        guest.wait('SPLASH input window open', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 36g', 181)
        if args.compact or args.deny_home:
            compact_or_denied(guest, disk, out, denied=args.deny_home)
        elif args.managed_window:
            managed_window(guest, disk, out)
        elif args.ui_font:
            ui_font(guest, disk, out)
        else:
            exercise(guest, disk, out)
    print(f'{args.accel}: M36g installed guest demonstration passed.')


if __name__ == '__main__':
    main()
