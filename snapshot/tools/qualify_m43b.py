#!/usr/bin/env python3
"""Exercise M43b applets on a disposable installed desktop."""
import argparse
import json
from pathlib import Path
import subprocess
import time

from m36_launcher import CASCADE_LEFT, MENU_SPACING, ROW, launcher
from gultall import acl_value
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel, rel
from qualify_m18a import TIP
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32a_power import expect_reset
from qualify_m32a_settings import fixture
from qualify_m30a import layout
from qualify_m33 import GREETER, sign_in
from qualify_m34a import replace_partition
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import read_file, wait_file
from qualify_m40b_status import choose
from qualify_m43a import (APPS, BLUE, FACE, OWNER, PEER, active, click, config, decoded,
                           double_click, search, settings_menu, terminal_ready, window)

EDGE = bytes.fromhex('596980')

SYSTEM = ((17, 13, '22549b'), (5, 5, '202936'), (30, 53, '202936'))
KEYBOARD = ((6, 6, '202936'), (439, 20, '22549b'), (16, 204, '596980'))
MOUSE = KEYBOARD
APPEARANCE = ((5, 4, '182434'), (10, 30, '182434'))


def boot(disk, output, name, accel, cpus, ram):
    return Guest(cpus, name, root=output, graphics=True, system_image=disk, ram=ram,
                 debug_exit=False, accel=accel, graphics_size=(800, 600),
                 allow_reboot=True, extra_options=('-no-shutdown',))


def desktop(guest, account=OWNER, account_id=1000, attempt=1):
    sign_in(guest, *account, account_id, attempt)
    screen = launcher(guest)
    close_welcome(guest, screen, f'{account[0]}-welcome')
    return screen


# The M43a driver retains the six-entry layout and label of its accepted image.
# Keep fixture indices stable here while navigating in the grouped visual order.
PANEL_ORDER = (0, 1, 2, 7, 8, 6, 3, 5, 4)
DIRECTORY = ((5, 5, '202936'), (20, 33, '526173'), (20, 179, '526173'), (20, 325, '526173'))


def directory(screen):
    settings_menu(screen)
    return window(screen, 'control-panel', DIRECTORY)


def open_entry(screen, panel, index, pointer):
    position = PANEL_ORDER.index(index)
    if pointer:
        double_click(screen, panel, 127 + position % 3 * 214, 64 + position // 3 * 146)
    else:
        screen.key('home')
        for _ in range(position):
            screen.key('right')
        screen.key('ret')


def applet(screen, index, name, samples, *, pointer=False):
    panel = directory(screen)
    open_entry(screen, panel, index, pointer)
    return window(screen, name, samples, behind=panel)


def check_icon(frame, x, y, name):
    from PIL import Image
    from qualify_m34a import artwork

    with Image.open(Path(__file__).resolve().parents[1] / 'config/icons/large' / f'{name}.png') as source:
        assert source.size == (48, 48)
        rgba = source.convert('RGBA')
        points = tuple(
            (i, j, bytes(c[:3])) for j in range(48) for i in range(48)
            if (c := rgba.getpixel((i, j)))[3] == 255
        )
    assert points and artwork(frame, x, y, points), name


def panel(guest, screen, disk, out):
    entries = (*APPS, ('system-properties', SYSTEM), ('keyboard', KEYBOARD), ('mouse', MOUSE))
    x, y = origin = directory(screen)
    screen.move(12, 12)
    frame = screen.see('panel-groups', lambda im: active(im, DIRECTORY) == origin)
    # Verify the actual application artwork, free background and selection
    # restricted to the first caption.
    for position, index in enumerate(PANEL_ORDER):
        name = entries[index][0]
        if name == 'automatic-login-settings':
            name = 'automatic-login'
        cx, top = x + 127 + position % 3 * 214, y + 40 + position // 3 * 146
        check_icon(frame, cx - 24, top, name)
        assert pixel(frame, cx - 99, top + 6) == FACE
        assert pixel(frame, cx, top + 53) == (BLUE if position == 0 else FACE)
    for pointer in (False, True):
        for index in PANEL_ORDER:
            name, samples = entries[index]
            open_entry(screen, origin, index, pointer)
            window(screen, f'{name}-{"pointer" if pointer else "keyboard"}', samples, behind=origin)
            screen.chord('alt', 'f4')
            screen.see('panel-retained', lambda im: active(im, DIRECTORY) == origin)

    # A two-column directory wraps the third item of each group. Moving to
    # the last item scrolls its group into view. Home restores the first page.
    screen.key('home')
    screen.drag(x + 684, y + 120, x + 482, y + 120)
    screen.see('panel-narrow', lambda im: pixel(im, x + 475, y + 4) == EDGE
               and pixel(im, x + 130, y + 93) == BLUE)
    screen.key('end')
    screen.see('panel-last', lambda im: pixel(im, x + 475, y + 433) == EDGE
               and pixel(im, x + 130, y + 385) == BLUE)
    screen.key('home')
    screen.key('down')
    screen.key('ret')
    window(screen, 'panel-wrapped-font-viewer', APPS[2][1], behind=origin)


def hardware(guest, screen, disk, out):
    from qualify_m32b import region
    from qualify_m36d import reads

    x, y = applet(screen, 6, 'hardware-system', SYSTEM)
    click(screen, (x, y), 320, 23)
    ink = bytes.fromhex('f2f5f9')
    inset = bytes.fromhex('141e2c')

    def tree(image):
        # Exclude the disclosure column and pointer from content comparisons.
        return region(image, x + 48, y + 52, 508, 364)

    def selected(image, row):
        return pixel(image, x + 20, y + 78 + row * 52) == BLUE

    def second_row(image):
        return pixel(image, x + 30, y + 130)

    initial = screen.see('hardware-expanded', lambda im:
                         selected(im, 0) and second_row(im) == inset)
    check_icon(initial, x + 43, y + 54, "display")
    check_icon(initial, x + 76, y + 106, "display")
    # The fixture has a generic VGA function missing from pci.ids and
    # a named virtio GPU. Check the guest's numeric column and the full
    # model shown under the tree when each of those rows is selected.
    for row, device, name in ((1, '1234:1111', 'Display controller'),
                              (2, '1af4:1050', 'Virtio 1.0 GPU')):
        assert reads(initial, x + 134, y + 92 + row * 52, device, threshold=68), device
        screen.key('down')
        frame = screen.see(f'hardware-{device}', lambda im: selected(im, row))
        assert reads(frame, x + 18, y + 449, name, threshold=68), name
    click(screen, (x, y), 30, 78)
    collapsed = screen.see('hardware-collapsed', lambda im:
                           second_row(im) == ink and tree(im) != tree(initial))
    screen.key('ret')
    screen.see('hardware-reopened', lambda im: tree(im) == tree(initial))
    screen.key('spc')
    screen.see('hardware-space', lambda im: tree(im) == tree(collapsed))
    click(screen, (x, y), 30, 78)
    screen.see('hardware-restored', lambda im: tree(im) == tree(initial))

    screen.key('end')
    screen.see('hardware-end', lambda im: selected(im, 6) and tree(im) != tree(initial))
    screen.key('home')
    screen.see('hardware-home', lambda im: tree(im) == tree(initial))
    # Select an interior row so scrolling one notch in either direction
    # keeps selection visible and the restored frame compares exactly.
    screen.key('down')
    before = screen.see('hardware-selected', lambda im: selected(im, 1))
    screen.move(x + 24, y + 146)
    mouse(guest, button(True, 'wheel-down'), button(False, 'wheel-down'))
    screen.see('hardware-wheel-down', lambda im: selected(im, 0) and tree(im) != tree(before))
    mouse(guest, button(True, 'wheel-up'), button(False, 'wheel-up'))
    screen.see('hardware-wheel-up', lambda im: tree(im) == tree(before))


def lspci(guest, screen, disk, out, missing=False):
    from qualify_m36d import reads

    search(screen, 'terminal')
    terminal_ready(screen, 'pci-terminal')
    command(guest, 'lspci > ~/names && lspci -n > ~/numbers && lspci -nn > ~/both '
                   '&& lspci --help > ~/usage && man lspci > ~/manual '
                   '&& ls /sys/pci > ~/addresses && write ~/pciready yes')
    home = f'/home/{OWNER[0]}'
    snapshot = wait_file(guest, disk, out, f'{home}/pciready', b'yes')
    data = {}
    for key in ('names', 'numbers', 'both', 'usage', 'manual', 'addresses'):
        data[key] = read_file(snapshot, f'{home}/{key}')
        (out / f'{key}.txt').write_bytes(data[key])
    addresses = sorted(entry for entry in data['addresses'].split() if b':' in entry)
    assert addresses
    for key in ('names', 'numbers', 'both'):
        assert sorted(row.split()[0] for row in data[key].splitlines()) == addresses, key
    assert b'Usage: lspci' in data['usage'] and b'-nn' in data['manual']
    assert b'0380: 1af4:1050' in data['numbers']
    assert b'[1af4:1050]' in data['both'] and b'1234:1111' in data['names']
    for key in ('names', 'both'):
        assert (b'Red Hat, Inc. Virtio 1.0 GPU' in data[key]) == (not missing), key
    if missing:
        assert b'1af4:1050' in data['names']
        screen.chord('alt', 'f4')
        x, y = applet(screen, 6, 'fallback-system', SYSTEM)
        click(screen, (x, y), 320, 23)
        screen.key('down')
        screen.key('down')
        screen.see('hardware-fallback', lambda im: reads(
            im, x + 18, y + 449, 'Virtio graphics adapter', threshold=68))


def system(screen, origin):
    for i, name in enumerate(('computer', 'hardware', 'advanced'), 1):
        click(screen, origin, 39 + i * 140, 23)
        screen.see(name, lambda im: pixel(im, origin[0] + 17 + i * 140, origin[1] + 13) == BLUE)
    click(screen, origin, 89, 116)
    window(screen, 'resource-monitor', ((1, 1, '282f3a'), (5, 6, '282f3a')), behind=origin)
    screen.chord('alt', 'f4')
    screen.chord('alt', 'f4')


def summary(guest, screen, disk, out, cpus, ram):
    search(screen, 'terminal')
    terminal_ready(screen, 'system-terminal')
    command(guest, 'cat /sys/summary > ~/m43b-summary && cat /sys/cpu/summary > ~/m43b-cpu '
                   '&& ls /sys/pci > ~/m43b-pci && ls /dev > ~/m43b-dev '
                   '&& fetch > ~/m43b-fetch && write ~/m43b-ready ready')
    home = f'/home/{OWNER[0]}'
    snapshot = wait_file(guest, disk, out, f'{home}/m43b-ready', b'ready')
    values = {name: read_file(snapshot, f'{home}/m43b-{name}')
              for name in ('summary', 'cpu', 'pci', 'dev', 'fetch')}
    for name, data in values.items():
        (out / f'{name}.txt').write_bytes(data)
    report, cpu = json.loads(values['summary']), json.loads(values['cpu'])
    assert report['kernel_release'] == '0.43.2' and b'0.43.2' in values['fetch'], values
    assert cpu['online_cpus'] == cpus and (ram - 128) * 1024**2 < report['memory_total_bytes'] < ram * 1024**2
    assert f'CPUs: {cpus}'.encode() in values['fetch'] and b'keyboard' in values['dev']
    assert values['pci'].strip() and report['firmware_type'] == 'UEFI (64-bit)'
    return report['memory_total_bytes']


def hold(guest, screen, name, seconds):
    type_text(guest, f'write ~/{name} ')
    guest.key('a', True, display=1, delay=0)
    time.sleep(seconds)
    guest.key('a', False, display=1, delay=0)
    screen.key('ret')


def repeat_rearm(guest, screen, disk, out):
    """An earlier repeat must interrupt the old wait after a live policy change."""
    search(screen, 'terminal')
    terminal_ready(screen, 'repeat-rearm-terminal')
    command(guest, 'cd ~')
    command(guest, """write ~/etc/input.jsonc '{"repeat_delay_ms":1500}'""")
    time.sleep(.6)
    type_text(guest, """write ~/etc/input.jsonc '{"repeat_delay_ms":100}""")
    # Let previous waits expire. The closing quote arms a fresh long wait,
    # and Return commits the shorter delay. Allow a maintenance refresh.
    time.sleep(1.7)
    start = time.monotonic()
    type_text(guest, "'\n")
    time.sleep(.4)
    guest.type('write early ', display=1, delay=.01)
    guest.key('a', True, display=1, delay=0)
    time.sleep(.42)
    guest.key('a', False, display=1, delay=0)
    elapsed = time.monotonic() - start
    assert elapsed < 1.5, f'hold missed the old wait window ({elapsed:.3f}s)'
    # Leave the line open across the obsolete deadline to catch a stale repeat.
    time.sleep(.6)
    screen.key('ret')
    command(guest, 'write ~/repeat-ready yes')
    home = f'/home/{OWNER[0]}'
    snapshot = wait_file(guest, disk, out, f'{home}/repeat-ready', b'yes')
    typed = read_file(snapshot, f'{home}/early').strip()
    (out / 'repeat-rearm.txt').write_text(f'hold ended at {elapsed:.3f}s, text {typed!r}\n')
    assert 7 <= len(typed) <= 12 and set(typed) == {ord('a')}, typed


def primary(screen, x, y, button_name):
    screen.move(x, y)
    mouse(screen.guest, button(True, button_name), display=1)
    mouse(screen.guest, button(False, button_name), display=1)


def preferences(guest, screen, disk, out):
    origin = applet(screen, 7, 'keyboard', KEYBOARD)
    # Change repeat delay and interval and exercise the local typing preview.
    click(screen, origin, 450, 63)
    click(screen, origin, 450, 96)
    click(screen, origin, 55, 221)
    guest.key('a', True, display=1, delay=0)
    time.sleep(.68)
    guest.key('a', False, display=1, delay=0)
    screen.see('typing-test', lambda im: pixel(im, origin[0] + 17, origin[1] + 205) == BLUE)
    click(screen, origin, 500, 302)
    raw = config(guest, disk, out, OWNER[0], 'input', lambda raw:
                 decoded(raw) == {'repeat_delay_ms': 425, 'repeat_interval_ms': 40})
    assert raw
    screen.chord('alt', 'f4')
    search(screen, 'terminal')
    terminal_ready(screen, 'repeat-timing-terminal')
    hold(guest, screen, 'm43b-repeat-short', .33)
    hold(guest, screen, 'm43b-repeat-long', .67)
    command(guest, 'write ~/m43b-repeat-ready yes')
    home = f'/home/{OWNER[0]}'
    snapshot = wait_file(guest, disk, out, f'{home}/m43b-repeat-ready', b'yes')
    short = read_file(snapshot, f'{home}/m43b-repeat-short').strip()
    long = read_file(snapshot, f'{home}/m43b-repeat-long').strip()
    assert short == b'a' and 5 <= len(long) <= 9 and set(long) == {ord('a')}, (short, long)
    (out / 'repeat-timing.txt').write_text(f'{len(short)} press(es) at 330 ms, {len(long)} at 670 ms\n')
    screen.chord('alt', 'f4')
    origin = applet(screen, 7, 'keyboard-reopened', KEYBOARD)
    click(screen, origin, 332, 29)
    click(screen, origin, 500, 302)
    config(guest, disk, out, OWNER[0], 'input', lambda raw: decoded(raw).get('repeat') is False)
    click(screen, origin, 478, 63)
    click(screen, origin, 388, 302)
    config(guest, disk, out, OWNER[0], 'input', lambda raw: decoded(raw).get('repeat_delay_ms') == 425)

    search(screen, 'terminal')
    terminal_ready(screen, 'repeat-disabled-terminal')
    hold(guest, screen, 'm43b-repeat', .7)
    wait_file(guest, disk, out, f'/home/{OWNER[0]}/m43b-repeat', b'a')
    screen.chord('alt', 'f4')

    origin = applet(screen, 8, 'mouse', MOUSE)
    click(screen, origin, 450, 129)
    double_click(screen, origin, 52, 221)
    screen.see('mouse-test', lambda im: pixel(im, origin[0] + 17, origin[1] + 205) == BLUE)
    click(screen, origin, 500, 302)
    config(guest, disk, out, OWNER[0], 'input', lambda raw: decoded(raw).get('double_click_ms') == 525)
    click(screen, origin, 451, 29)
    click(screen, origin, 500, 302)
    config(guest, disk, out, OWNER[0], 'input', lambda raw: decoded(raw).get('primary_right') is True)
    time.sleep(.4)
    primary(screen, origin[0] + 52, origin[1] + 221, 'right')
    primary(screen, origin[0] + 52, origin[1] + 221, 'right')
    screen.see('right-button-double-click', lambda im: pixel(im, origin[0] + 25, origin[1] + 216)
               == bytes.fromhex('ffd882'))
    primary(screen, origin[0] + 478, origin[1] + 29, 'right')
    primary(screen, origin[0] + 500, origin[1] + 302, 'right')
    config(guest, disk, out, OWNER[0], 'input', lambda raw: 'primary_right' not in decoded(raw))
    time.sleep(.4)

    click(screen, origin, 450, 64)
    click(screen, origin, 500, 302)
    config(guest, disk, out, OWNER[0], 'input', lambda raw: decoded(raw).get('speed_percent') == 105)
    time.sleep(.4)
    mouse(guest, rel('x', -80), display=1)
    screen.x -= 84
    screen.check('scaled-pointer', (screen.x, screen.y, TIP))
    # The current pointer is still scaled. Send relative motion into the
    # speed Inherit and Apply controls before the policy returns to 100%.
    mouse(guest, rel('x', 59), rel('y', -227), display=1)
    mouse(guest, button(True), display=1)
    mouse(guest, button(False), display=1)
    mouse(guest, rel('x', 21), rel('y', 227), display=1)
    mouse(guest, button(True), display=1)
    mouse(guest, button(False), display=1)
    screen.x = origin[0] + 500
    screen.y = origin[1] + 302
    config(guest, disk, out, OWNER[0], 'input', lambda raw: 'speed_percent' not in decoded(raw))
    screen.chord('alt', 'f4')

    app = applet(screen, 0, 'appearance', APPEARANCE)
    wallpaper = '/usr/images/launcher/screenshot.png'
    click(screen, app, 48, 102)
    click(screen, app, 205, 135)
    screen.chord('ctrl', 'a')
    type_text(guest, wallpaper)
    click(screen, app, 456, 333)
    config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
           decoded(raw).get('desktopAppearance', {}).get('wallpaper') == wallpaper)
    screen.see('wallpaper-live', lambda im: pixel(im, 75, 350) == bytes.fromhex('2d4059'))
    click(screen, app, 79, 333)
    click(screen, app, 456, 333)
    config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
           'wallpaper' not in decoded(raw).get('desktopAppearance', {}))
    click(screen, app, 181, 24)
    click(screen, app, 256, 65)
    screen.chord('ctrl', 'a')
    type_text(guest, 'M43b')
    click(screen, app, 456, 333)
    config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
           decoded(raw).get('desktopAppearance', {}).get('launcherText') == 'M43b')
    click(screen, app, 438, 24)
    click(screen, app, 44, 70)
    click(screen, app, 456, 333)
    config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
           decoded(raw).get('desktopAppearance', {}).get('showTrash') is False)
    screen.chord('alt', 'f4')

    choose(screen, 1)
    peer = desktop(guest, PEER, 1001, 2)
    applet(peer, 7, 'peer-keyboard-inherited', KEYBOARD)
    config(guest, disk, out, PEER[0], 'input', lambda raw: raw is None)
    choose(peer, 3)
    expect_reset(guest, GREETER, 3)
    owner = desktop(guest, OWNER, 1000, 3)
    applet(owner, 7, 'owner-keyboard-after-reboot', KEYBOARD)
    config(guest, disk, out, OWNER[0], 'input', lambda raw:
           decoded(raw).get('repeat') is False and decoded(raw).get('repeat_delay_ms') == 425)
    config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
           decoded(raw).get('desktopAppearance', {}) == {'launcherText': 'M43b', 'showTrash': False})


def fonts(guest, screen, disk, out):
    app = applet(screen, 0, 'appearance-fonts', APPEARANCE)
    click(screen, app, 300, 24)
    mono = '/usr/fonts/DejaVuSansMono.ttf'
    click(screen, app, 265, 135)
    screen.chord('ctrl', 'a')
    type_text(guest, mono)
    click(screen, app, 456, 333)
    config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
           decoded(raw).get('desktopAppearance', {}).get('monospaceFont') == mono)
    screen.see('saved-font-preview', lambda im: sum(
        min(pixel(im, app[0] + x, app[1] + y)) > 180
        for x in range(26, 215) for y in range(157, 181)) > 60)
    screen.chord('alt', 'f4')
    from qualify_m39a import dialog_active, editor_origin
    from qualify_m39b import locate
    from qualify_m43a import editor_settings

    search(screen, 'terminal')
    terminal = terminal_ready(screen, 'terminal-explicit-font')
    screen.chord('alt', 'a')
    screen.key('ret')
    form = locate(screen, terminal, (512, 288), 'terminal-font-override', (488, 218))
    time.sleep(.6)  # Wait for Terminal's independent clipboard-setting request.
    click(screen, form, 399, 105)
    click(screen, form, 344, 190)
    time.sleep(1.5)  # Leave both windows undisturbed past the prior session-loss window.
    screen.see('terminal-settings-after-apply', lambda im: dialog_active(im, form, (488, 218)))
    saved = config(guest, disk, out, OWNER[0], 'terminal', lambda raw:
                   decoded(raw) == {'bold_font': '/usr/fonts/JetBrainsMonoNL-Bold.ttf'})
    assert b'font fixture' in saved
    click(screen, form, 178, 105)
    screen.chord('ctrl', 'a')
    type_text(guest, 'relative.ttf')
    click(screen, form, 344, 190)
    time.sleep(.4)
    screen.see('terminal-settings-after-error', lambda im: dialog_active(im, form, (488, 218)))
    unchanged = config(guest, disk, out, OWNER[0], 'terminal', lambda raw:
                       decoded(raw) == {'bold_font': '/usr/fonts/JetBrainsMonoNL-Bold.ttf'})
    assert b'font fixture' in unchanged
    click(screen, form, 433, 190)
    screen.see('terminal-returned-live', lambda im: dialog_active(im, terminal, (512, 288)))
    click(screen, terminal, 120, 120)
    command(guest, f'write /home/{OWNER[0]}/m43b-live-shell.txt ok')
    wait_file(guest, disk, out, f'/home/{OWNER[0]}/m43b-live-shell.txt', b'ok')
    screen.chord('alt', 'f4')

    search(screen, 'terminal')
    terminal = terminal_ready(screen, 'terminal-with-shared-font')
    screen.chord('alt', 'a')
    screen.key('ret')
    locate(screen, terminal, (512, 288), 'terminal-shared-font-settings', (488, 218))
    screen.key('esc')
    search(screen, 'editor')
    editor = editor_origin(screen.see('editor-missing-font-fallback', editor_origin))
    form = editor_settings(screen, editor, 'editor-missing-explicit-font')
    click(screen, form, 399, 95)
    screen.see('editor-font-inherited', lambda im: pixel(im, form[0] + 40, form[1] + 105) == bytes.fromhex('9bc8ff'))
    click(screen, form, 348, 181)
    saved = config(guest, disk, out, OWNER[0], 'editor', lambda raw: decoded(raw) == {'tab_width': 8})
    assert b'font fixture' in saved
    screen.key('esc')
    screen.chord('alt', 'f4')
    search(screen, 'editor')
    editor = editor_origin(screen.see('editor-with-shared-font', editor_origin))
    editor_settings(screen, editor, 'editor-shared-font-settings')
    screen.key('esc')


def click_pair(screen, x, y, gap):
    screen.move(x, y)
    mouse(screen.guest, button(True), display=1)
    mouse(screen.guest, button(False), display=1)
    time.sleep(gap)
    mouse(screen.guest, button(True), display=1)
    mouse(screen.guest, button(False), display=1)


def clicks(guest, screen, disk, out):
    from qualify_m39a import CurrentFind, Manager, dialog_active, editor_origin, manager_origin
    from qualify_m39b import PICKER, locate

    home = f'/home/{OWNER[0]}'
    directory_path = f'{home}/m43b-click'
    search(screen, 'terminal')
    terminal_ready(screen, 'click-policy-terminal')
    command(guest, f'mkdir {directory_path} && write {directory_path}/one.txt click-target')
    command(guest, """write ~/etc/input.jsonc '{"double_click_ms":225}'""")
    config(guest, disk, out, OWNER[0], 'input', lambda raw: decoded(raw).get('double_click_ms') == 225)
    screen.chord('alt', 'f4')
    time.sleep(.4)

    # A 320 ms pair would open under the old 500 ms policy. Extra settling
    # time before the next pair prevents reuse of the last release.
    click_pair(screen, 60, 178, .32)
    time.sleep(.38)
    screen.see('desktop-click-outside-interval', lambda im: manager_origin(im) is None)
    click_pair(screen, 60, 178, .05)
    manager = Manager(screen, launch=False)
    manager.go(directory_path, 1)
    x, y = manager.row_point(0)
    click_pair(screen, manager.x + x, manager.y + y, .32)
    time.sleep(.38)
    screen.see('manager-click-outside-interval', lambda im: manager_origin(im) == (manager.x, manager.y))
    click_pair(screen, manager.x + x, manager.y + y, .05)
    editor = editor_origin(screen.see('manager-click-inside-interval', editor_origin))
    screen.chord('ctrl', 'o')
    picker = locate(screen, editor, (512, 288), 'timed-shared-picker')
    click_pair(screen, picker[0] + 200, picker[1] + 76, .32)
    time.sleep(.38)
    screen.see('picker-click-outside-interval', lambda im: dialog_active(im, picker, PICKER))
    click_pair(screen, picker[0] + 200, picker[1] + 76, .05)
    screen.see('picker-click-inside-interval', lambda im: editor_origin(im) == editor)
    screen.chord('alt', 'f4')
    screen.chord('alt', 'f4')

    screen.menu()
    y = screen.main + 2 * MENU_SPACING + 3 * ROW + ROW // 2
    screen.move(40, y)
    screen.see('find-cascade', lambda im: pixel(im, CASCADE_LEFT, y) == bytes.fromhex('657995'))
    screen.click(CASCADE_LEFT + 43, y)
    find = CurrentFind.__new__(CurrentFind)
    find.screen = screen
    from qualify_m39a import FIND_FACE
    find.x, find.y = window(screen, 'find-idle', ((1, 1, FIND_FACE.hex()),))
    find.search(directory_path, 'one.txt', 'pattern')
    find.wait_rows('find-click-target', 1)
    click_pair(screen, find.x + 30, find.y + 120, .32)
    time.sleep(.38)
    find.front()
    click_pair(screen, find.x + 30, find.y + 120, .05)
    screen.see('find-click-inside-interval', editor_origin)


def launcher_points(icon):
    from PIL import Image

    assets = Path(__file__).resolve().parents[1] / 'config/icons'
    with Image.open(assets / f'{icon}.png') as source:
        image = source.convert('RGBA')
        points = tuple(
            (x, y, bytes(color[:3])) for y in range(24) for x in range(24)
            if (color := image.getpixel((x * image.width // 24, y * image.height // 24)))[3] == 255
        )
    assert points
    return points


def icons(guest, screen, disk, out):
    from qualify_m34a import artwork

    for index, (icon, query, samples) in enumerate((
        ('system-properties', 'system', SYSTEM),
        ('keyboard', 'keyboard', KEYBOARD),
        ('mouse', 'mouse', MOUSE),
    )):
        points = launcher_points(icon)
        screen.search(query, points, f'{icon}-search')
        screen.key('down')
        screen.chord('ctrl', 'ret')
        x = 115 + index * 34
        screen.see(f'{icon}-quick-launch', lambda im: artwork(im, x, screen.top + 10, points))
        screen.key('esc')
        screen.click(x + 12, screen.top + 20)
        window(screen, f'{icon}-quick-launch-window', samples)
        screen.chord('alt', 'f4')


def font_fixture(disk, out):
    home = f'/home/{OWNER[0]}/etc'
    files = {
        f'{home}/editor.jsonc': '/* font fixture */ {"font":"/missing-m43b.ttf","tab_width":8}',
        f'{home}/terminal.jsonc': '/* font fixture */ {"font":"/usr/fonts/JetBrainsMonoNL-Italic.ttf",'
                                 '"bold_font":"/usr/fonts/JetBrainsMonoNL-Bold.ttf"}',
    }
    fixture(disk, out, files)
    data = out / 'data.ext4'
    home_acl = out / 'font-home.acl'
    result = subprocess.run(['debugfs', '-R',
                             f'ea_get -f "{home_acl}" /home/{OWNER[0]} trusted.gultall.acl', data],
                            capture_output=True, check=True, text=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    owner = home_acl.read_bytes()[4:20]
    assert len(owner) == 16
    acl = out / 'font-owner.acl'
    acl.write_bytes(acl_value(False, 0o600, owner=owner))
    for path in files:
        result = subprocess.run(['debugfs', '-w', '-R',
                                 f'ea_set -f "{acl}" "{path}" trusted.gultall.acl', data],
                                capture_output=True, check=True, text=True)
        assert len(result.stderr.splitlines()) == 1, result.stderr
    replace_partition(disk, layout(disk).parts[-1], data)


def run(args):
    args.output.mkdir(parents=True)
    sizes = []
    configurations = ((4, 1024),) if args.phase != "desktop" else ((2, 768), (4, 1024))
    for cpus, ram in configurations:
        out = args.output / f'{cpus}-cpu-{ram}-mib'
        out.mkdir()
        disk = boot_image(args.system, args.enrolled, out, installed_mode=True)
        if args.phase == 'pci-missing':
            root = out / 'root.img'
            result = subprocess.run(['debugfs', '-w', '-R', 'rm /usr/share/hwdata/pci.bin', root],
                                    check=True, capture_output=True, text=True)
            assert len(result.stderr.splitlines()) == 1, result.stderr
            replace_partition(disk, layout(disk).parts[1], root)
        if args.phase == 'fonts':
            font_fixture(disk, out)
        with boot(disk, out, 'desktop', args.accel, cpus, ram) as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            label_pixels(guest.capture('version', display=0), 'Milestone 43b', 181)
            screen = desktop(guest)
            if args.phase in ('lspci', 'pci-missing'):
                lspci(guest, screen, disk, out, missing=args.phase == 'pci-missing')
                continue
            if args.phase != "desktop":
                {"input": preferences, "repeat": repeat_rearm, "fonts": fonts,
                 "clicks": clicks, "icons": icons, "panel": panel,
                 "hardware": hardware}[args.phase](guest, screen, disk, out)
                continue
            origin = applet(screen, 6, 'system', SYSTEM, pointer=cpus == 2)
            system(screen, origin)
            screen.chord('alt', 'f4')
            sizes.append(summary(guest, screen, disk, out, cpus, ram))
            screen.chord('alt', 'f4')
            if cpus == 2:
                # The built-in Filesystem icon is the third item in the stock grid.
                screen.move(60, 178)
                mouse(guest, button(True, 'right'), display=1)
                mouse(guest, button(False, 'right'), display=1)
                screen.click(102, 218)
                window(screen, 'system-from-filesystem-properties', SYSTEM)
                screen.chord('alt', 'f4')
            else:
                preferences(guest, screen, disk, out)
    if sizes:
        assert sizes[0] < sizes[1], sizes
    print(f'{args.accel}: M43b {args.phase} phase passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for path in ('system', 'enrolled', 'output'):
        parser.add_argument(path, type=lambda value: Path(value).resolve())
    parser.add_argument('--phase', choices=('desktop', 'input', 'repeat', 'fonts', 'clicks', 'icons', 'panel', 'hardware', 'lspci', 'pci-missing'), default='desktop')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    run(parser.parse_args())
