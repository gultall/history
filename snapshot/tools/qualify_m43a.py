#!/usr/bin/env python3
"""Exercise the installed Control Panel and personal settings on a disposable guest."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import time

from m36_launcher import ACTIVE, CASCADE_LEFT, MENU_SPACING, ROW, launcher
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19b import type_text
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_login import boot_image
from qualify_m32a_settings import fixture
from qualify_m32a_power import expect_reset
from qualify_m32b import content_origin, no_welcome, region, welcome
from qualify_m33 import GREETER, READY, sign_in
from qualify_m34a import artwork, opaque_points, replace_partition
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m39a import editor_origin, output_data, read_file, wait_file
from qualify_m39b import active_application, locate
from qualify_m40b_clock_settings import TARGET, authorize, date_fields, open_settings
from qualify_m40b_status import choose
from qualify_m32a_greeter import credentials, focus, wait_screen

FACE = bytes.fromhex('202936')
BLUE = bytes.fromhex('22549b')
INSET = bytes.fromhex('141e2c')
BORDER = bytes.fromhex('25364c')
FONT = '/usr/fonts/JetBrainsMonoNL-Italic.ttf'
OWNER, PEER = FIXTURE_ACCOUNTS

# Identify a top-level app by its active chrome and distinctive client areas.
# The active title's border is independent of cascade and initial fit.
APPS = (
    ('appearance', ((5, 4, '182434'), (10, 30, '182434'))),
    ('file-associations', ((1, 1, '202936'), (1, 10, '202936'))),
    ('font-viewer', ((1, 1, '282f3a'), (9, 103, '242e3d'))),
    ('date-time-settings', ((9, 38, '1b2431'), (106, 55, '141e2c'))),
    ('user-manager', ((1, 1, '282f3a'),)),
    ('automatic-login-settings', ((5, 5, '202936'), (16, 72, '596980'), (17, 72, '596980'))),
)
DIRECTORY = ((5, 5, '202936'), (20, 20, '22549b'), (245, 20, '141e2c'))


def active(image, samples):
    colors = tuple((x, y, bytes.fromhex(color)) for x, y, color in samples)
    width, height, raw = image
    for header in range(24, height - 25):
        row = raw[header * width * 3:(header + 1) * width * 3]
        for at in range(0, len(row) - 303, 3):
            if row[at:at + 3] != BORDER or row[at + 303:at + 306] != ACTIVE:
                continue
            x, y = at // 3 + 1, header + 24
            if all(x + dx < width and y + dy < height
                   and pixel(image, x + dx, y + dy) == color for dx, dy, color in colors):
                return x, y
    return None


def window(screen, label, samples, *, behind=None):
    def visible(image):
        result = active(image, samples)
        return result if result != behind else None
    return visible(screen.see(label, lambda im: visible(im) is not None))


def click(screen, origin, x, y):
    screen.click(origin[0] + x, origin[1] + y)


def double_click(screen, origin, x, y):
    screen.move(origin[0] + x, origin[1] + y)
    for _ in range(2):
        mouse(screen.guest, button(True), display=1)
        mouse(screen.guest, button(False), display=1)
        time.sleep(.04)



def search(screen, name):
    screen.menu()
    type_text(screen.guest, name)
    screen.key('ret')

def settings_menu(screen, column=0):
    screen.menu()
    y = screen.main + 2 * MENU_SPACING + 2 * ROW + ROW // 2
    screen.move(145, y)
    screen.see('settings-cascade', lambda im: pixel(im, CASCADE_LEFT, y) == bytes.fromhex('657995'))
    screen.click(CASCADE_LEFT + 60, y + column * ROW)


def directory(screen):
    settings_menu(screen)
    return window(screen, 'control-panel', DIRECTORY)


def terminal_ready(screen, label):
    origin = active_application(screen, (512, 288), label)
    x, y = origin
    screen.see(label + '-prompt', lambda im: sum(pixel(im, col, row) == bytes.fromhex('55ff55')
                                                 for col in range(x + 8, x + 115)
                                                 for row in range(y + 29, y + 154)) > 30)
    return origin


def tiles(screen, origin):
    for pointer in (False, True):
        for index, (name, samples) in enumerate(APPS):
            if pointer:
                double_click(screen, origin, 55 + index % 3 * 216, 37 + index // 3 * 125)
            else:
                screen.key('home')
                for _ in range(index):
                    screen.key('right')
                screen.key('ret')
            window(screen, f'{name}-{"pointer" if pointer else "keyboard"}', samples, behind=origin)
            screen.chord('alt', 'f4')
            screen.see('directory-still-open', lambda im: active(im, ((5, 5, '202936'),)) == origin)



def independent_windows(screen, origin):
    click(screen, origin, 55, 37)
    screen.key('ret')
    first = window(screen, 'appearance-behind-directory', APPS[0][1], behind=origin)
    click(screen, origin, 55, -13)  # Activate the directory by its title.
    screen.key('home')
    screen.key('down')
    screen.key('ret')
    second = window(screen, 'clock-behind-directory', APPS[3][1], behind=origin)
    click(screen, origin, 55, -13)
    screen.chord('alt', 'f4')
    screen.see('clock-survived-directory-close', lambda im: active(im, APPS[3][1]) == second)
    click(screen, second, 155, 21)
    screen.see('surviving-clock-usable', lambda im: pixel(im, second[0] + 15, second[1] + 260) == INSET)
    screen.chord('alt', 'f4')
    screen.see('appearance-survived-directory-close', lambda im: active(im, APPS[0][1]) == first)
    click(screen, first, 205, 153)
    type_text(screen.guest, 'A')
    screen.key('esc')
    for name, samples in (APPS[1], APPS[2], APPS[4], APPS[5]):
        search(screen, name.replace('-settings', '').replace('-', ' '))
        window(screen, f'{name}-direct', samples)
        screen.chord('alt', 'f4')



def launcher_icons(screen):
    icons = Path(__file__).resolve().parents[1] / 'config/icons'
    for index, (name, query, samples) in enumerate((
        ('control-panel', 'control panel', DIRECTORY),
        ('automatic-login', 'automatic login', APPS[5][1]),
    )):
        icon = opaque_points(icons / f'{name}.png')
        screen.search(query, icon, f'{name}-search-icon')
        screen.key('down')
        screen.chord('ctrl', 'ret')
        x = 115 + index * 34
        screen.see(f'{name}-quick-launch-icon', lambda im: artwork(im, x, screen.top + 10, icon))
        screen.key('esc')
        screen.click(x + 12, screen.top + 20)
        window(screen, f'{name}-quick-launch', samples)
        screen.chord('alt', 'f4')

def failed_launch(disk, output, accel):
    root = output / 'root.img'
    result = subprocess.run(['debugfs', '-w', '-R', 'rm /bin/file-associations', root],
                            check=True, capture_output=True)
    assert len(result.stderr.splitlines()) == 1, result.stderr
    replace_partition(disk, layout(disk).parts[1], root)
    with boot(disk, output, 'failed-launch', accel) as guest:
        sign_in(guest, *OWNER, 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome')
        origin = directory(screen)
        screen.key('right')
        screen.key('ret')
        x, y = origin
        screen.see('launch-failure-reported', lambda im: any(
            pixel(im, col, row) == bytes.fromhex('ffaaaa')
            for col in range(x + 16, x + 350) for row in range(y + 275, y + 300)))
        screen.key('left')
        screen.key('ret')
        window(screen, 'directory-usable-after-failure', APPS[0][1], behind=origin)

def config(guest, disk, output, user, name, predicate):
    path = f'/home/{user}/etc/{name}.jsonc'
    deadline = time.monotonic() + 20
    raw = None
    while time.monotonic() < deadline:
        snapshot = output_data(disk, output, guest, 'settings')
        try:
            raw = read_file(snapshot, path, missing_ok=True)
        except AssertionError as error:
            if b'bitmap checksum does not match bitmap' not in error.args[0]:
                raise
        else:
            if predicate(raw):
                return raw
        time.sleep(.15)
    raise AssertionError((path, raw))


def decoded(raw):
    return {} if raw is None else json.loads(re.sub(rb'(?m)^\s*//[^\n]*|/\*[^*]*\*/', b'', raw))


def field(screen, origin, x, y, text):
    click(screen, origin, x, y)
    screen.chord('ctrl', 'a')
    type_text(screen.guest, text)


def editor_settings(screen, editor, label):
    screen.chord('alt', 'a')
    screen.key('ret')
    return locate(screen, editor, (512, 288), label, (490, 206))


def editor_and_terminal(screen, disk, out, user):
    guest = screen.guest
    search(screen, "terminal")
    terminal = terminal_ready(screen, 'terminal')
    command(guest, """write ~/etc/editor.jsonc '/* preserve editor comment */ {"custom":42}'""")
    command(guest, """write ~/etc/terminal.jsonc '/* preserve terminal comment */ {"bold_font":"/usr/fonts/JetBrainsMonoNL-Bold.ttf"}'""")
    command(guest, 'cat /sys/summary > ~/m43a-summary && fetch > ~/m43a-fetch && write ~/m43a-ready ready')
    snapshot = wait_file(guest, disk, out, f'/home/{user}/m43a-ready', b'ready')
    for name in ('summary', 'fetch'):
        content = read_file(snapshot, f'/home/{user}/m43a-{name}')
        assert b'0.43.1' in content, content
        (out / f'{name}.txt').write_bytes(content)

    command(guest, 'editor')
    editor = editor_origin(screen.see('editor', editor_origin))
    form = editor_settings(screen, editor, 'editor-settings')
    default_width = region(screen.see('editor-default-width', lambda im: True),
                           form[0] + 130, form[1] + 15, 53, 23)
    field(screen, form, 145, 27, '8')
    field(screen, form, 160, 95, '/missing.ttf')
    click(screen, form, 348, 181)  # Apply must retain both drafts on failure.
    screen.see('invalid-font', lambda im: any(pixel(im, form[0] + x, form[1] + y) == bytes.fromhex('ffaaaa')
                                               for x in range(16, 385) for y in range(141, 161)))
    config(guest, disk, out, user, 'editor', lambda raw: raw is not None and b'"custom"' in raw and 'tab_width' not in decoded(raw))
    field(screen, form, 160, 95, FONT)
    click(screen, form, 348, 181)
    saved = config(guest, disk, out, user, 'editor', lambda raw: decoded(raw) == {
        'tab_width': 8, 'font': FONT, 'custom': 42,
    })
    assert b'/* preserve editor comment */' in saved
    field(screen, form, 145, 27, '12')
    screen.key('esc')
    config(guest, disk, out, user, 'editor', lambda raw: saved == raw)
    screen.chord('alt', 'f4')
    screen.see('terminal-returned', lambda im: pixel(im, terminal[0] + 100, terminal[1] - 24) == ACTIVE)
    command(guest, 'editor')
    editor = editor_origin(screen.see('editor-reopened', editor_origin))
    form = editor_settings(screen, editor, 'editor-effective-after-reopen')
    saved_font = region(screen.see('editor-saved-font', lambda im: True),
                        form[0] + 24, form[1] + 83, 301, 23)
    click(screen, form, 396, 26)  # Restore only tab width.
    click(screen, form, 348, 181)
    config(guest, disk, out, user, 'editor', lambda raw: decoded(raw) == {'font': FONT, 'custom': 42})
    screen.key('esc')
    screen.chord('alt', 'f4')
    screen.see('terminal-returned-again', lambda im: pixel(im, terminal[0] + 100, terminal[1] - 24) == ACTIVE)
    command(guest, 'editor')
    editor = editor_origin(screen.see('editor-reopened-after-inheritance', editor_origin))
    form = editor_settings(screen, editor, 'editor-inherited-width-on-reopen')
    screen.see('editor-inheritance-independent', lambda im:
               region(im, form[0] + 130, form[1] + 15, 53, 23) == default_width
               and region(im, form[0] + 24, form[1] + 83, 301, 23) == saved_font)
    screen.key('esc')
    screen.chord('alt', 'f4')
    screen.see('terminal-returned-after-inheritance', lambda im:
               pixel(im, terminal[0] + 100, terminal[1] - 24) == ACTIVE)

    screen.chord('alt', 'a')
    screen.key('ret')
    form = locate(screen, terminal, (512, 288), 'terminal-settings', (488, 218))
    default_font = region(screen.see('terminal-default-font', lambda im: True),
                          form[0] + 24, form[1] + 94, 292, 23)
    field(screen, form, 140, 106, FONT)
    click(screen, form, 344, 190)
    terminal_font = config(guest, disk, out, user, 'terminal', lambda raw: decoded(raw).get('font') == FONT)
    assert decoded(terminal_font)['bold_font'].endswith('Bold.ttf') and b'/* preserve terminal comment */' in terminal_font
    screen.key('esc')
    screen.see('terminal-settings-dismissed', lambda im:
               pixel(im, terminal[0] + 100, terminal[1] - 24) == ACTIVE)
    screen.chord('alt', 'f4')
    screen.see('terminal-closed-before-reopen', lambda im:
               pixel(im, terminal[0] + 100, terminal[1] - 24) != ACTIVE)
    search(screen, 'terminal')
    terminal = terminal_ready(screen, 'terminal-reopened')
    screen.chord('alt', 'a')
    screen.key('ret')
    form = locate(screen, terminal, (512, 288), 'terminal-effective-after-reopen', (488, 218))
    click(screen, form, 399, 105)
    click(screen, form, 344, 190)
    config(guest, disk, out, user, 'terminal', lambda raw: decoded(raw) == {
        'bold_font': '/usr/fonts/JetBrainsMonoNL-Bold.ttf',
    })
    screen.key('esc')

    screen.see('restored-terminal-settings-dismissed', lambda im:
               pixel(im, terminal[0] + 100, terminal[1] - 24) == ACTIVE)
    screen.chord('alt', 'f4')
    screen.see('restored-terminal-closed', lambda im:
               pixel(im, terminal[0] + 100, terminal[1] - 24) != ACTIVE)
    search(screen, 'terminal')
    terminal = terminal_ready(screen, 'inherited-terminal-reopened')
    screen.chord('alt', 'a')
    screen.key('ret')
    form = locate(screen, terminal, (512, 288), 'terminal-inherited-font-on-reopen', (488, 218))
    screen.see('terminal-font-restored-on-reopen', lambda im:
               region(im, form[0] + 24, form[1] + 94, 292, 23) == default_font)
    screen.key('esc')



def automatic(screen):
    search(screen, 'automatic login')
    return window(screen, 'automatic-login-direct', APPS[5][1])


def persisted(disk, output, guest, name, check):
    deadline = time.monotonic() + 15
    value = None
    while time.monotonic() < deadline:
        try:
            value = read_file(output_data(disk, output, guest, 'machine'), f'/state/{name}', missing_ok=True)
        except AssertionError as error:
            if b'bitmap checksum does not match bitmap' not in error.args[0]:
                raise
        else:
            if check(value):
                return
        time.sleep(.15)
    raise AssertionError((name, value))


def automatic_phase(disk, out, accel):
    with boot(disk, out, 'automatic', accel) as guest:
        sign_in(guest, *PEER, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'peer-welcome')
        origin = automatic(screen)
        screen.see('peer-cannot-apply', lambda im: pixel(im, origin[0] + 352, origin[1] + 321) == INSET)
        screen.key('esc')
        search(screen, 'terminal')
        terminal_ready(screen, 'peer-terminal')
        command(guest, f'automatic-login set {PEER[0]} 2> ~/denied')
        command(guest, 'write ~/m43a-denied $?')
        snapshot = wait_file(guest, disk, out, f'/home/{PEER[0]}/m43a-denied', b'1')
        assert b'-13' in read_file(snapshot, f'/home/{PEER[0]}/denied')
        choose(screen, 1)
        guest.wait(GREETER, count=2)
        sign_in(guest, *OWNER, 1000, 2)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome')
        origin = automatic(screen)
        screen.see('off-initially-selected', lambda im: pixel(im, origin[0] + 110, origin[1] + 80) == BLUE)
        click(screen, origin, 88, 106)   # Alice, the first ordinary eligible account.
        click(screen, origin, 330, 314)  # Apply and stay open.
        persisted(disk, out, guest, 'automatic-login.json', lambda value: value is not None
                  and decoded(value) == {'version': 1, 'account_id': 1001})
        screen.see('applied-automatic-login', lambda im: active(im, APPS[5][1]) == origin)
        screen.key('esc')
        choose(screen, 3)
        expect_reset(guest, READY, 3)
        guest.wait('init: automatic login admitted account=1001', timeout=60)
        screen = launcher(guest)
        close_welcome(guest, screen, 'automatic-welcome')
        choose(screen, 1)
        guest.wait(GREETER, count=3)
        wait_screen(guest, 'manual-after-auto', focus)
        assert guest.text().count('init: automatic login admitted') == 1
        credentials(guest, *OWNER)
        guest.wait('init: manual login admitted account=1000', count=2)
        guest.wait(READY, count=4)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-return')
        origin = automatic(screen)
        click(screen, origin, 78, 84)
        click(screen, origin, 245, 314)
        persisted(disk, out, guest, 'automatic-login.json', lambda value: value is None)
        choose(screen, 3)
        expect_reset(guest, GREETER, 4)
        assert guest.text().count('init: automatic login admitted') == 1

    fixture(disk, out, {'/state/automatic-login.json': '{"version":1,"account_id":1}\n'})
    with boot(disk, out, 'unavailable', accel) as guest:
        sign_in(guest, *OWNER, 1000, 1)
        assert 'init: automatic login admitted' not in guest.text()
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome-with-unavailable-target')
        origin = automatic(screen)
        # Fourth row is the unavailable target. Off remains separately selectable.
        screen.see('unavailable-target-stays-selected', lambda im:
                   pixel(im, origin[0] + 320, origin[1] + 152) == BLUE)
        click(screen, origin, 80, 84)
        click(screen, origin, 245, 314)
        persisted(disk, out, guest, 'automatic-login.json', lambda value: value is None)


def clock_and_appearance(disk, out, accel):
    with boot(disk, out, 'personal', accel) as guest:
        sign_in(guest, *OWNER, 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome')
        pos = open_settings(screen)  # Existing taskbar flyout route.
        click(screen, pos, 155, 21)
        click(screen, pos, 95, 143)  # Show seconds.
        click(screen, pos, 474, 337)
        baseline = config(guest, disk, out, OWNER[0], 'clock',
                          lambda raw: decoded(raw).get('taskbarClock', {}).get('showSeconds') is True)
        click(screen, pos, 94, 65)   # Hide date in the draft.
        click(screen, pos, 390, 337) # Cancel.
        config(guest, disk, out, OWNER[0], 'clock', lambda raw: raw == baseline)
        search(screen, "appearance")
        app = window(screen, 'appearance-direct', APPS[0][1])
        field(screen, app, 240, 152, 'M43a')
        click(screen, app, 90, 333)
        appearance = config(guest, disk, out, OWNER[0], 'desktop', lambda raw:
                            decoded(raw).get('desktopAppearance', {}).get('launcherText') == 'M43a')
        field(screen, app, 240, 152, 'Discard this')
        screen.key('esc')
        config(guest, disk, out, OWNER[0], 'desktop', lambda raw: raw == appearance)
        choose(screen, 1)
        guest.wait(GREETER, count=2)

        sign_in(guest, *PEER, 1001, 2)
        screen = launcher(guest)
        close_welcome(guest, screen, 'peer-welcome')
        assert config(guest, disk, out, PEER[0], 'clock', lambda raw: raw is None) is None
        assert 'desktopAppearance' not in decoded(config(guest, disk, out, PEER[0], 'desktop', lambda raw: True))
        choose(screen, 1)
        guest.wait(GREETER, count=3)

        sign_in(guest, *OWNER, 1000, 3)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome-return')
        config(guest, disk, out, OWNER[0], 'clock', lambda raw: raw == baseline)
        config(guest, disk, out, OWNER[0], 'desktop', lambda raw: raw == appearance)
        pos = open_settings(screen)
        click(screen, pos, 155, 21)
        click(screen, pos, 414, 199)
        click(screen, pos, 474, 337)
        config(guest, disk, out, OWNER[0], 'clock', lambda raw: 'taskbarClock' not in decoded(raw))
        screen.key('esc')
        search(screen, "appearance")
        app = window(screen, 'appearance-direct-return', APPS[0][1])
        click(screen, app, 252, 333)
        config(guest, disk, out, OWNER[0], 'desktop', lambda raw: 'desktopAppearance' not in decoded(raw))
        screen.key('esc')
        search(screen, 'terminal')
        terminal_ready(screen, 'clock-failure-terminal')
        command(guest, "write ~/etc/clock.jsonc '{' && write ~/clock-broken ready")
        wait_file(guest, disk, out, f'/home/{OWNER[0]}/clock-broken', b'ready')
        pos = open_settings(screen)
        click(screen, pos, 155, 21)
        click(screen, pos, 94, 143)
        click(screen, pos, 306, 337)  # Failed OK leaves the dialog open.
        screen.see('clock-save-failed', lambda im: pixel(im, pos[0] + 14, pos[1] + 260) == INSET)
        config(guest, disk, out, OWNER[0], 'clock', lambda raw: raw == b'{')



def machine_clock(disk, out, accel):
    value = (2028, 2, 29, 12, 34, 0)
    with boot(disk, out, 'machine-clock', accel) as guest:
        sign_in(guest, *PEER, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'peer-welcome')
        pos = open_settings(screen)
        date_fields(screen, pos, value)
        click(screen, pos, 474, 337)
        authorize(screen, pos, PEER[1])
        assert 'WALL_CLOCK UTC set' not in guest.text()
        screen.key('esc')
        choose(screen, 1)

        sign_in(guest, *OWNER, 1000, 2)
        screen = launcher(guest)
        close_welcome(guest, screen, 'owner-welcome')
        pos = open_settings(screen)
        date_fields(screen, pos, value)
        click(screen, pos, 474, 337)
        authorize(screen, pos, OWNER[1])
        guest.wait(f'WALL_CLOCK UTC set seconds={TARGET} source=CMOS')

def welcome_phase(disk, out, accel):
    with boot(disk, out, 'welcome', accel) as guest:
        sign_in(guest, *OWNER, 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'baseline-welcome')
        search(screen, 'terminal')
        terminal_ready(screen, 'welcome-terminal')
        tips = Path(__file__).resolve().parents[1] / 'config/welcome-tips.txt'
        count = sum(bool(line.strip()) for line in tips.read_text().splitlines())
        command(guest, """write ~/etc/welcome.jsonc '{"suppress":false}'""")
        command(guest, f"""write ~/etc/welcome-position.jsonc '{{"next_tip":{count - 1}}}'""")
        config(guest, disk, out, OWNER[0], 'welcome-position',
               lambda raw: decoded(raw) == {'next_tip': count - 1})
        choose(screen, 1)

        sign_in(guest, *OWNER, 1000, 2)
        screen = launcher(guest)
        _, _, last_tip = welcome(guest, 'legacy-last-tip')
        close_welcome(guest, screen, 'legacy-welcome-closed')
        config(guest, disk, out, OWNER[0], 'welcome',
               lambda raw: decoded(raw) == {'next_tip': 0, 'suppress': False})
        search(screen, 'terminal')
        terminal_ready(screen, 'overlap-terminal')
        command(guest, '/etc/login.d/welcome | /etc/login.d/welcome &')
        _, _, first_tip = welcome(guest, 'overlapping-welcome')
        assert first_tip != last_tip
        frame = screen.see('two-welcome-windows', lambda im: im[2].count(bytes.fromhex('fffce2')) > 43000)
        x, y = content_origin(frame)
        before = config(guest, disk, out, OWNER[0], 'welcome',
                        lambda raw: decoded(raw).get('next_tip') in (1, 2))
        click(screen, (x, y), 16, 178)
        config(guest, disk, out, OWNER[0], 'welcome', lambda raw:
               decoded(raw).get('suppress') is True
               and decoded(raw).get('next_tip') >= decoded(before)['next_tip'])
        choose(screen, 1)

        sign_in(guest, *PEER, 1001, 3)
        screen = launcher(guest)
        close_welcome(guest, screen, 'peer-baseline-welcome')
        search(screen, 'terminal')
        terminal_ready(screen, 'peer-clean-welcome-terminal')
        command(guest, 'rm ~/etc/welcome.jsonc ~/etc/welcome-position.jsonc')
        command(guest, '/etc/login.d/welcome')
        _, (x, y), _ = welcome(guest, 'fresh-unified-welcome')
        click(screen, (x, y), 16, 178)
        config(guest, disk, out, PEER[0], 'welcome', lambda raw: decoded(raw) ==
               {'next_tip': 1, 'suppress': True})
        assert read_file(output_data(disk, out, guest, 'welcome-fresh'), f'/home/{PEER[0]}/etc/welcome-position.jsonc', missing_ok=True) is None
        choose(screen, 1)

        sign_in(guest, *OWNER, 1000, 4)
        no_welcome(guest, 'welcome-suppressed-after-login')

def run(system, enrolled, output, accel, phase):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    if phase == 'automatic':
        automatic_phase(disk, output, accel)
    elif phase == 'personal':
        clock_and_appearance(disk, output, accel)
    elif phase == 'welcome':
        welcome_phase(disk, output, accel)
    elif phase == 'failure':
        failed_launch(disk, output, accel)
    elif phase == 'rtc':
        machine_clock(disk, output, accel)
    else:
        with boot(disk, output, 'desktop', accel) as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            label_pixels(guest.capture('version', display=0), 'Milestone 43a', 181)
            sign_in(guest, *OWNER, 1000, 1)
            screen = launcher(guest)
            close_welcome(guest, screen, 'owner-welcome')
            if phase == 'launches':
                origin = directory(screen)
                tiles(screen, origin)
                independent_windows(screen, origin)
            elif phase == 'icons':
                launcher_icons(screen)
            else:
                editor_and_terminal(screen, disk, output, OWNER[0])
                choose(screen, 1)
                sign_in(guest, *PEER, 1001, 2)
                screen = launcher(guest)
                close_welcome(guest, screen, 'peer-welcome')
                snapshot = output_data(disk, output, guest, 'peer-preferences')
                for app in ('editor', 'terminal'):
                    assert read_file(snapshot, f'/home/{PEER[0]}/etc/{app}.jsonc', missing_ok=True) is None
    print(f'{accel}: installed M43a {phase} passed')

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('system', 'enrolled', 'output'):
        parser.add_argument(arg, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--phase', choices=('launches', 'apps', 'automatic', 'personal', 'welcome', 'failure', 'icons', 'rtc'), required=True)
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel, args.phase)


if __name__ == '__main__':
    main()
