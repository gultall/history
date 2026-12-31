"""Exercise the signed-in session dialog and personal settings on disposable images."""
import argparse
from pathlib import Path
import shutil
import time

from m36_launcher import launcher
from qualify_desktop034 import launch
from qualify_m16 import button, mouse, pixel, rel
from qualify_m37a_administrator import command, wait_file
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m34d import boot, lock_visible, data_snapshot
from qualify_m32a_accounts import read
from qualify_m32a_greeter import rejected
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m43a import config, decoded
from qualify_m46f import desktop
from qualify_m12c import label_pixels
from qualify_m38b import verify_version
from check_framebuffer import read_ppm
from qualify_m32a_power import expect_off, expect_reset
from qualify_m36a import close_welcome
from qualify_m39a import dialog_active, wait_dialog
from qualify_m39b import active_application


def defaults(screen, icons, hidden, *, cancel=False, parent=None):
    if parent is not None:
        screen.chord('alt', 'a')
        screen.key('down')
        time.sleep(.3)
        screen.guest.capture('app-settings', display=1)
        screen.key('ret')
    else:
        parent = active_application(screen, (704, 424), 'settings-parent')
        screen.chord('ctrl', 'comma')
    x, y = wait_dialog(screen, parent, (704, 424), (380, 262), 'defaults')
    screen.click(x + (246 if icons else 68), y + 70)
    screen.click(x + (246 if hidden else 68), y + 142)
    time.sleep(.3)
    screen.guest.capture(f'choices-{icons}-{hidden}', display=1)
    screen.click(x + (307 if cancel else 209), y + 229)
    time.sleep(.8)


def profiles(guest, disk, output):
    sign_in(guest, 'user', 'password', 1000, 1)
    screen = desktop(guest)
    launch(screen, 'terminal')
    active_application(screen, (512, 312), 'enroll')
    time.sleep(.6)
    command(guest, 'useradd bob && write ~/bob-added yes', 'bobpassword', 'bobpassword')
    wait_file(guest, disk, output, '/home/user/bob-added', b'yes')

    def preference(user, expected):
        config(guest, disk, output, user, 'file-manager',
               lambda raw: decoded(raw).get('show_hidden_files') is expected
               and decoded(raw).get('icon_view') is expected)

    def logout(screen):
        screen.menu()
        screen.click(70, 532)
        screen.see('logout-dialog', lambda im: pixel(im, 236, 164) == bytes.fromhex('1e4d99'))
        screen.key('down')
        screen.key('down')
        screen.key('ret')

    for step, (user, previous) in enumerate([('user', False), ('bob', False), ('user', True),
                                           ('bob', True), ('user', False)], 1):
        if step > 1:
            sign_in(guest, user, 'password' if user == 'user' else 'bobpassword',
                    1000 if user == 'user' else 1001, step)
            screen = desktop(guest)
        locked = user == 'user'
        if step <= 2:
            set_power(screen, locked)
        config(guest, disk, output, user, 'power', lambda raw: (
            decoded(raw).get('screen_saver_minutes') == (2 if locked else 1)
            and decoded(raw).get('lock_on_screen_saver', False) is locked
            and decoded(raw).get('screen_saver_flurry', False) is locked))
        launch(screen, 'file manager')
        active_application(screen, (704, 424), f'profile-{step}')
        time.sleep(.5)
        screen.chord('alt', 'v')
        time.sleep(.3)
        guest.capture(f'{step}-{user}-{previous}', display=1)
        screen.key('esc')
        defaults(screen, not previous, not previous)
        preference(user, not previous)
        if step != 5:
            logout(screen)


def exercise(guest, trial, disk, output):
    if trial == 7:
        profiles(guest, disk, output)
        return
    guest.wait('BOOT 1: kernel entry', timeout=90)
    label_pixels(guest.capture('version', display=0), 'Milestone 47d', 181)
    guest.wait('init: automatic login admitted account=1000', timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    if trial in (5, 6):
        saver(screen, trial == 6)
        return
    if trial == 4:
        files(screen, disk, output)
        return
    launch(screen, 'editor')
    editor = active_application(screen, (512, 284), 'open-work')

    def dialog():
        screen.menu()
        screen.click(70, 532)
        screen.see('shutdown', lambda im: pixel(im, 236, 164) == bytes.fromhex('1e4d99'))

    for cancel in (lambda: screen.key('esc'), lambda: screen.click(513, 368),
                   lambda: screen.click(557, 172)):
        dialog()
        screen.click(300, 321)
        cancel()
        screen.see('cancelled', lambda im: dialog_active(im, editor, (512, 284))
                   and pixel(im, 236, 164) != bytes.fromhex('1e4d99'))
    dialog()
    for _ in range((3, 2, 0, 1)[trial]):
        screen.key('down')
    guest.capture('selected', display=1)
    if trial == 2:
        screen.click(425, 368)
    else:
        screen.key('ret')
    if trial == 0:
        guest.wait('init: session lock screen ready')
    elif trial == 1:
        guest.wait('init: graphical sign-in ready')
    else:
        if trial == 2:
            expect_off(guest)
        else:
            expect_reset(guest, 'BOOT 1: kernel entry', 2)


def set_power(screen, locked):
    launch(screen, 'power')
    x, y = active_application(screen, (398, 356), 'power')
    if locked:
        screen.click(x + 247, y + 240)
        screen.click(x + 32, y + 316)
        screen.click(x + 353, y + 278)
    screen.click(x + 353, y + 278)
    time.sleep(.8)
    screen.guest.capture('settings', display=1)
    screen.chord('alt', 'f4')
    time.sleep(.5)


def saver(screen, locked):
    guest = screen.guest
    set_power(screen, locked)
    launch(screen, 'editor')
    editor = active_application(screen, (512, 284), 'document')
    type_text(guest, 'Unsaved work')
    time.sleep(.5)
    before = read_ppm(guest.capture('draft', display=1))

    def draft(im):
        area = (editor[0] + 8, editor[1] + 29, 64, 16)
        return dialog_active(im, editor, (512, 284)) and region(im, *area) == region(before, *area)

    time.sleep(8)
    if locked:
        screen.move(354, 421)
    else:
        screen.key('left')
    start = time.monotonic()
    interval = 120 if locked else 60
    time.sleep(interval - 3)
    assert draft(read_ppm(guest.capture('before-deadline', display=1)))

    def active(im):
        return (im[:2] == (800, 600) and im[2].count(bytes(3)) > 336000
                and len(im[2]) - im[2].count(0) > 4000)

    first = screen.see('saver', active)
    print('Saver observed after', time.monotonic() - start, flush=True)
    time.sleep(1 if locked else 6)
    second = screen.see('moving', active)
    assert first != second
    if locked:
        guest.wait('init: session lock screen ready')
        screen.key('spc')
        screen.see('wake', lock_visible)
        type_text(guest, 'incorrect\n')
        screen.see('rejected', rejected)
        assert 'init: current graphical session unlocked' not in guest.text()
        time.sleep(2)
        type_text(guest, 'password\n')
        guest.wait('init: current graphical session unlocked')
    else:
        mouse(guest, rel('x', 5))
        assert 'init: session lock screen ready' not in guest.text()
    screen.see('restored', draft)


def files(screen, disk, output):
    guest = screen.guest
    launch(screen, 'terminal')
    active_application(screen, (512, 312), 'term')
    time.sleep(.5)
    verify_version(guest, disk, output, '/home/user', 'Milestone 47d', '0.47.4')
    command(guest, 'cd ~ && mkdir sample && mkdir sample/.folder && write sample/visible hello '
                   '&& write sample/.hidden secret')
    wait_file(guest, disk, output, '/home/user/sample/.hidden', b'secret')
    command(guest, 'mkdir ~/labels && write ~/labels/this-is-a-long-name-that-needs-an-ellipsis-on-line-three.txt hello')
    wait_file(guest, disk, output, '/home/user/labels/this-is-a-long-name-that-needs-an-ellipsis-on-line-three.txt', b'hello')
    launch(screen, 'file manager')
    first = active_application(screen, (704, 424), 'files')
    screen.chord('ctrl', 'l')
    type_text(guest, '/home/user/sample\n')
    time.sleep(1)
    guest.capture('list', display=1)
    screen.chord('ctrl', 'n')
    time.sleep(1)
    x, y = active_application(screen, (704, 424), 'second')
    screen.drag(x + 110, y - 15, 147, 50)
    x, y = 37, 65
    screen.see('moved', lambda im: dialog_active(im, (x, y), (704, 424)))
    defaults(screen, False, True, parent=(x, y))
    time.sleep(1)
    guest.capture('hidden', display=1)
    screen.chord('ctrl', '2')
    time.sleep(.6)
    screen.key('home')
    screen.key('right')
    blue = bytes.fromhex('22549b')
    screen.see('icons', lambda im: pixel(im, x + 252, y + 115) == blue)
    screen.move(x + 193, y + 126)
    mouse(guest, button(True))
    time.sleep(.2)
    screen.move(x + 215, y + 160)
    time.sleep(.3)
    screen.move(x + 471, y + 286)
    time.sleep(.4)
    mouse(guest, button(False))
    screen.see('placed', lambda im: pixel(im, x + 436, y + 278) == blue)
    time.sleep(.5)
    snapshot = data_snapshot(disk, output, 'after-drag.img', guest)
    for path, body in [('visible', b'hello'), ('.hidden', b'secret')]:
        assert read(snapshot, '/home/user/sample/' + path).strip() == body

    def folder(point, view):
        screen.move(*point)
        mouse(guest, button(True, 'right'), button(False, 'right'))
        time.sleep(.3)
        guest.capture(view + '-menu', display=1)
        screen.key('esc')
        time.sleep(.3)
        for _ in range(2):
            mouse(guest, button(True), button(False))
            time.sleep(.06)
        time.sleep(.8)
        guest.capture(view + '-opened', display=1)
        screen.key('backspace')
        time.sleep(.8)
        guest.capture(view + '-back', display=1)

    folder((x + 471, y + 286), 'icons')
    screen.drag(x + 706, y + 426, x + 500, y + 316)
    time.sleep(.6)
    screen.key('home')
    time.sleep(.4)
    guest.capture('resized', display=1)
    screen.chord('ctrl', '1')
    time.sleep(.4)
    folder((x + 235, y + 119), 'list')
    screen.chord('alt', 'f4')
    screen.see('first-updated', lambda im: pixel(im, first[0], first[1] - 24) == bytes.fromhex('305fa6')
               and pixel(im, first[0] + 142, first[1] + 140) == bytes.fromhex('192433'))
    screen.chord('ctrl', 'h')
    screen.see('hidden-again', lambda im:
               pixel(im, first[0] + 142, first[1] + 140) == bytes.fromhex('202936'))
    wait_file(guest, disk, output, '/home/user/sample/.hidden', b'secret')
    defaults(screen, True, False, cancel=True)
    config(guest, disk, output, 'user', 'file-manager', lambda raw:
           decoded(raw).get('show_hidden_files') and not decoded(raw).get('icon_view'))
    screen.chord('ctrl', 'n')
    time.sleep(1)
    x, y = active_application(screen, (704, 424), 'inherited')
    screen.see('new-shows-hidden', lambda im:
               pixel(im, x + 142, y + 140) == bytes.fromhex('192433'))
    defaults(screen, True, True)
    screen.chord('alt', 'f4')
    time.sleep(1)
    guest.capture('first-keeps-local-hide', display=1)
    screen.chord('ctrl', '1')
    screen.chord('ctrl', 'n')
    time.sleep(1)
    x, y = active_application(screen, (704, 424), 'new-inherits-icons')
    screen.drag(x + 110, y - 15, 147, 50)
    x, y = 37, 65
    screen.see('defaults-moved', lambda im: dialog_active(im, (x, y), (704, 424)))
    def artwork(im, index):
        # Centered 48px art inside a 100px tile, five per row.
        return region(im, x + 168 + index % 5 * 106, y + 108 + index // 5 * 112, 48, 48)

    def distinct(im):
        return {artwork(im, i) for i in range(10)}

    captures = []
    for path, name in [('/bin', 'programs'), ('/usr/launcher', 'launchers')]:
        screen.chord('ctrl', 'l')
        type_text(guest, path + '\n')
        time.sleep(2)
        captures.append(read_ppm(guest.capture(name, display=1)))
    programs, launchers = captures
    assert len(distinct(programs)) >= 3 and len(distinct(launchers)) >= 8
    # Automatic Login's registered icon matches its executable in /bin.
    assert artwork(launchers, 0) in distinct(programs)
    assert artwork(launchers, 0) != artwork(programs, 0)

    for path, name, count, lines in [('/usr/share/editor/grammars', 'grammars', 3, 2),
                                      ('/home/user/labels', 'ellipsis', 1, 3)]:
        screen.chord('ctrl', 'l')
        type_text(guest, path + '\n')
        time.sleep(1)
        im = read_ppm(guest.capture(name, display=1))
        for item in range(count):
            for line in range(lines):
                strip = region(im, x + 142 + item * 106, y + 158 + line * 18, 100, 18)
                assert max(strip) > 180, (name, item, line)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('trial', type=int, choices=range(8), help=(
        '0 lock, 1 log out, 2 shut down, 3 restart, 4 files, 5 clock, 6 Flurry, 7 profiles'))
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = output / 'live.img'
    if args.trial == 7:
        disk = boot_image(args.image.resolve(), args.image.resolve(), output, installed_mode=True)
    else:
        shutil.copyfile(args.image, disk)
    with boot(disk, output, 'guest', 'kvm') as machine:
        exercise(machine, args.trial, disk, output)
