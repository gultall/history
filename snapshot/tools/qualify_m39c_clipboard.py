#!/usr/bin/env python3
"""Exercise the installed clipboard through Editor, Font Viewer and Terminal."""
import argparse
import json
from pathlib import Path
import time

from m36_launcher import ACTIVE, CASCADE_LEFT, MENU_SPACING, PANEL_RIM, ROW, launcher
from qualify_m16 import button, mouse, pixel
from qualify_m19b import signature, type_text
from qualify_m19c import BLACK, RED, mask, styled
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34c import origins
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m36d import JUMP_Y, field, status, viewer_origin
from qualify_m37a_administrator import command
from qualify_m39a import dialog_active, editor_origin, launch_terminal, output_data, read_file, wait_file
from qualify_m39b import active_application, locate, terminal_focus
from qualify_m39c_output import seed


def edit_menu(screen, delta):
    screen.chord('alt', 'e')
    for _ in range(delta):
        screen.key('down')
    screen.key('ret')
    # Wait for the reply before switching windows in this test.
    time.sleep(.6)


def select_all(screen):
    screen.chord('ctrl', 'home')
    screen.chord('ctrl', 'shift', 'end')


def wait_settings(guest, disk, output, expected, filename='clipboard.jsonc'):
    path = '/home/alice/etc/' + filename
    deadline = time.monotonic() + 10
    actual = None
    while time.monotonic() < deadline:
        data = output_data(disk, output, guest, 'personal-settings')
        try:
            actual = read_file(data, path, missing_ok=True)
        except AssertionError:
            # A raw snapshot may overlap filesystem journal checkpointing.
            time.sleep(.15)
            continue
        if actual and json.loads(actual) == expected:
            (output / ('settings.json' if filename == 'clipboard.jsonc' else filename)).write_bytes(actual)
            return
        time.sleep(.15)
    raise AssertionError((path, actual, expected))


def clipboard_origin(image):
    return next(((x, y) for x, y in origins()
                 if pixel(image, x + 100, y - 24) == ACTIVE
                 and pixel(image, x + 10, y + 57) == bytes.fromhex('141c28')
                 and pixel(image, x + 287, y + 57) == bytes.fromhex('141c28')), None)


def open_viewer(screen):
    screen.menu()
    type_text(screen.guest, 'Clipboard Viewer')
    screen.see('clipboard-viewer-in-launcher',
               lambda im: pixel(im, CASCADE_LEFT, screen.main + MENU_SPACING + 8) == PANEL_RIM)
    screen.key('ret')
    origin = clipboard_origin(screen.see('clipboard-viewer', clipboard_origin))
    x, y = origin
    if x + 660 >= screen.width or y + 424 >= screen.top:
        screen.drag(x + 110, y - 15, 147, 50)
        screen.move(screen.width - 10, screen.top - 10)
        screen.see('clipboard-viewer-positioned', lambda im: clipboard_origin(im) == (37, 65))
        return 37, 65
    return origin


def preferences(screen, terminal, disk, output):
    guest = screen.guest
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    screen.menu()
    top = screen.main + 2 * MENU_SPACING + 2 * ROW
    screen.move(175, top + ROW // 2)
    screen.see('clipboard-preferences-cascade',
               lambda im: pixel(im, CASCADE_LEFT, top + ROW // 2) == PANEL_RIM)
    screen.click(CASCADE_LEFT + 48, top + MENU_SPACING - 2 + ROW + ROW // 2)
    x, y = active_application(screen, (376, 120), 'clipboard-preferences')
    screen.see('clipboard-count-ready', lambda im: pixel(im, x + 146, y + 19) == bytes.fromhex('22549b'))
    screen.key('2')
    screen.click(x + 300, y + 25)
    wait_settings(guest, disk, output, {'history_entries': 2})
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)

    x, y = open_viewer(screen)
    screen.click(x + 38, y + 64)
    screen.see('clipboard-text-preview', lambda im: sum(
        pixel(im, u, v) != bytes.fromhex('141c28')
        for u in range(x + 289, x + 322) for v in range(y + 59, y + 77)
    ) > 3)
    menu_x, menu_y = x + 42, y + 64
    screen.move(menu_x, menu_y)
    mouse(guest, button(True, 'right'), button(False, 'right'), display=screen.display)
    screen.see('clipboard-delete-menu',
               lambda im: pixel(im, menu_x + 110, menu_y) == bytes.fromhex('52647b'))
    screen.click(menu_x + 24, menu_y + 14)
    # The two text entries each occupy one main row and one MIME row.
    screen.see('clipboard-deleted-entry', lambda im: all(
        pixel(im, u, v) == bytes.fromhex('141c28')
        for u in range(x + 16, x + 125) for v in range(y + 103, y + 121)
    ))
    screen.move(x + 190, y + 140)
    screen.chord('ctrl', 'shift', 'k')
    screen.see('clipboard-cleared', lambda im: all(
        pixel(im, u, v) == bytes.fromhex('141c28')
        for u in range(x + 16, x + 140) for v in range(y + 82, y + 99)
    ))
    screen.chord('alt', 'f4')
    terminal_focus(screen, terminal)
    terminal_settings(screen, terminal, disk, output)
    command(guest, 'editor ~/clip-target &')
    screen.see('editor-after-clear', editor_origin)
    select_all(screen)
    screen.chord('ctrl', 'v')
    time.sleep(.8)
    screen.chord('ctrl', 's')
    wait_file(guest, disk, output, '/home/alice/clip-target', 'Ω'.encode())


def terminal_settings(screen, terminal, disk, output):
    dialog_size = (400, 132)
    ink = bytes.fromhex('edf1f5')
    inset = bytes.fromhex('121720')

    def open_settings(label, value):
        screen.chord('alt', 'a')
        screen.key('ret')
        x, y = locate(screen, terminal, (512, 288), label, dialog_size)
        screen.see(label + '-ready', lambda im: (
            pixel(im, x + 223, y + 95) == bytes.fromhex('22549b')
            and pixel(im, x + 25, y + 22) == value
        ))
        return x, y

    x, y = open_settings('terminal-settings-default', inset)
    screen.key('spc')
    screen.see('terminal-settings-checked', lambda im: pixel(im, x + 25, y + 22) == ink)
    screen.key('ret')
    terminal_focus(screen, terminal)
    expected = {'history_entries': 2, 'allow_command_like_pastes': True}
    wait_settings(screen.guest, disk, output, expected)

    x, y = open_settings('terminal-settings-reopened', ink)
    screen.click(x + 22, y + 25)
    screen.see('terminal-settings-draft', lambda im: pixel(im, x + 25, y + 22) == inset)
    screen.key('esc')
    terminal_focus(screen, terminal)
    wait_settings(screen.guest, disk, output, expected)
    open_settings('terminal-settings-cancelled', ink)
    screen.key('esc')
    terminal_focus(screen, terminal)


def run(args):
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    seed(disk, output)
    with boot(disk, output, 'desktop', args.accel) as guest:
        sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, (512, 288), 'terminal-active')
        grid = (terminal[0], terminal[1] + 24)
        command(guest, 'cat /data/unicode-first /data/unicode-second')
        output_glyph = screen.see('omega-reference', lambda im: styled(im, grid, 0, 0, BLACK, RED))
        omega = mask(signature(output_glyph, grid, 0, 0), BLACK)
        screen.chord('alt', 't')
        screen.key('ret')
        command(guest, 'write ~/clip-source alpha && write ~/clip-target beta')
        wait_file(guest, disk, output, '/home/alice/clip-target', b'beta')
        command(guest, 'editor ~/clip-source &')
        source = editor_origin(screen.see('source-editor', editor_origin))
        assert source != terminal
        select_all(screen)
        edit_menu(screen, 1)
        screen.chord('alt', 'tab')
        terminal_focus(screen, terminal)
        command(guest, 'editor ~/clip-target &')
        target = editor_origin(screen.see('target-editor', editor_origin))
        assert target != source
        select_all(screen)
        edit_menu(screen, 2)
        screen.chord('ctrl', 's')
        wait_file(guest, disk, output, '/home/alice/clip-target', b'alpha')
        screen.chord('alt', 'f4')
        terminal_focus(screen, terminal)
        screen.chord('alt', 'tab')
        assert editor_origin(screen.see('source-again', editor_origin)) == source
        screen.chord('ctrl', 'home')
        type_text(guest, 'cut-')
        select_all(screen)
        edit_menu(screen, 0)
        screen.chord('ctrl', 's')
        wait_file(guest, disk, output, '/home/alice/clip-source', b'')
        screen.chord('alt', 'f4')
        terminal_focus(screen, terminal)
        command(guest, 'editor ~/clip-target &')
        screen.see('target-for-cut', editor_origin)
        select_all(screen)
        edit_menu(screen, 2)
        screen.chord('ctrl', 's')
        wait_file(guest, disk, output, '/home/alice/clip-target', b'cut-alpha')
        screen.chord('alt', 'f4')
        terminal_focus(screen, terminal)
        command(guest, 'font-viewer')
        image = screen.see("font-viewer", viewer_origin)
        origin = viewer_origin(image)
        if origin != (37, 65):
            x, y = origin
            screen.drag(x + 110, y - 15, 147, 50)
            screen.move(790, screen.top - 10)
            screen.see('font-viewer-positioned', lambda im: viewer_origin(im) == (37, 65))
            origin = (37, 65)
        field(screen, origin, JUMP_Y, 'U+03A9')
        screen.key('ret')
        screen.see('omega-mapped', lambda im: status(im, origin, 'U+03A9  Mapped'))
        edit_menu(screen, 0)
        screen.chord('alt', 'f4')
        terminal_focus(screen, terminal)
        command(guest, 'cat')
        time.sleep(.75)
        def has_omega(image):
            return any(mask(signature(image, grid, col, row), BLACK) == omega
                       for row in range(11) for col in range(48))

        before_echo = screen.see(
            'terminal-for-echo', lambda im: dialog_active(im, terminal, (512, 288))
        )
        assert not has_omega(before_echo)
        screen.chord('ctrl', 'v')
        screen.see('omega-echo', has_omega)
        screen.chord('ctrl', 'd')
        terminal_focus(screen, terminal)
        command(guest, 'cat > ~/clip-cat')
        time.sleep(.5)
        screen.chord('ctrl', 'v')
        time.sleep(.75)
        screen.chord('ctrl', 'd')
        wait_file(guest, disk, output, '/home/alice/clip-cat', 'Ω'.encode())
        terminal_focus(screen, terminal)
        command(guest, 'editor ~/clip-target &')
        screen.see('editor-for-omega', editor_origin)
        select_all(screen)
        screen.chord('ctrl', 'v')
        time.sleep(.6)
        screen.chord('ctrl', 's')
        wait_file(guest, disk, output, '/home/alice/clip-target', 'Ω'.encode())
        if args.preferences:
            preferences(screen, terminal, disk, output)
    print(f'M39c clipboard checks passed ({args.accel})')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--preferences', action='store_true')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    run(parser.parse_args())
