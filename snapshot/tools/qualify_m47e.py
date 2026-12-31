"""Exercise M47e on a disposable image using desktop input and file witnesses."""
import argparse
from pathlib import Path
import shutil
import time

from check_framebuffer import read_ppm
from m36_launcher import launcher
from qualify_desktop034 import launch
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38b import verify_version
from qualify_m39a import wait_dialog
from qualify_m39b import active_application, locate, enter
from qualify_m40a_desktop import click
from qualify_m39a import dialog_active
from qualify_m34d import data_snapshot
from qualify_m32a_accounts import read
from PIL import Image
from io import BytesIO


def common(screen, name, size, top):
    launch(screen, name)
    pos = x, y = active_application(screen, size, name + '-origin')
    screen.drag(x + 110, y - 15, 147, 50)
    pos = x, y = (37, 65)
    screen.see(name + "-moved", lambda im: dialog_active(im, pos, size))
    time.sleep(.5)
    menu = ('ctrl', 'shift') if name == 'terminal' else ('ctrl',)
    bar = y + top

    def selected(im, offset):
        return pixel(im, x + offset, bar + 22) == bytes.fromhex('84c0ff')

    screen.move(16, 506)
    first = screen.see(name + '-single', lambda im: selected(im, 12))
    task = region(first, 140, 560, 480, 32)
    click(screen, (x + 210, bar + 11), count=2)
    screen.see(name + '-double', lambda im: selected(im, 151))
    click(screen, (x + 52, bar + 11), count=2)
    screen.see(name + '-existing', lambda im: selected(im, 12))
    screen.chord('ctrl', 'pgup')
    screen.see(name + '-wrap', lambda im: selected(im, 151))
    screen.chord('ctrl', 'pgdn')
    screen.see(name + '-next', lambda im: selected(im, 12))
    screen.click(x + 260, bar + 10)
    screen.move(16, 506)
    screen.see(name + '-background-close', lambda im:
               region(im, x, bar, 300, 24) == region(first, x, bar, 300, 24))
    for _ in range(8):
        screen.chord(*menu, 't')
        time.sleep(.25)
    full = screen.see(name + '-overflow', lambda im: selected(im, size[0] - 92))
    assert region(full, 140, 560, 480, 32) == task, name
    screen.chord('ctrl', 'pgdn')
    screen.see(name + '-first', lambda im: selected(im, 38))
    screen.click(x + 10, bar + 10)
    screen.see(name + '-last', lambda im: selected(im, size[0] - 92))
    screen.drag(x + size[0] + 2, y + size[1] + 2, x + 350, y + size[1] - 24)
    time.sleep(.5)
    screen.chord('ctrl', 'pgdn')
    screen.see(name + '-resized', lambda im: selected(im, 38) and
               not dialog_active(im, pos, size))
    screen.chord('ctrl', 'pgup')
    screen.see(name + '-resized-last', lambda im: selected(im, 250))
    screen.chord(*menu, 'w')
    time.sleep(.4)
    screen.chord('alt', 'f4')
    time.sleep(.6)


def close_checks(screen, pos, size, name, count):
    screen.chord('ctrl', 'w')
    locate(screen, pos, size, name + '-close-tab', (448, 112))
    screen.key('esc')
    screen.see(name + '-cancelled', lambda im: dialog_active(im, pos, size))
    screen.chord('alt', 'f4')
    for i in range(count):
        locate(screen, pos, size, name + '-close-window-' + str(i), (448, 112))
        screen.key('left')
        screen.key('ret')
        time.sleep(.35)


def editor(screen, disk, out):
    size = (512, 284)
    launch(screen, 'editor')
    pos = x, y = active_application(screen, size, 'editor-origin')
    screen.move(14, 490)

    def text(im):
        return region(im, x + 7, y + 49, 8, 15)

    blank = text(read_ppm(screen.guest.capture('empty', display=1)))
    for i, ch in enumerate('XO'):
        if i:
            screen.chord('ctrl', 't')
        type_text(screen.guest, ch)
        image = screen.see('document-' + ch, lambda im: text(im) != blank)
        if i == 0:
            first = text(image)
        else:
            second = text(image)
    assert first != second
    for key, expected in [('pgup', first), ('pgdn', second)]:
        screen.chord('ctrl', key)
        screen.see('switch-' + key, lambda im: text(im) == expected)
        screen.chord('ctrl', 'z')
        screen.see('undo-' + key, lambda im: text(im) == blank)
        type_text(screen.guest, 'M')
    close_checks(screen, pos, size, 'editor', 2)


def paint(screen, disk, out):
    size = (640, 420)
    launch(screen, 'paint')
    pos = x, y = active_application(screen, size, 'paint-origin')
    red, white = bytes.fromhex('bf2328'), bytes.fromhex('ffffff')

    def check(name, a, b):
        screen.check(name, (x + 82, y + 175, a), (x + 82, y + 206, b))

    def draw(dy):
        screen.click(x + 50, y + 66)
        screen.drag(x + 28, y + dy, x + 140, y + dy)
        screen.move(17, 493)

    draw(175)
    check('draw-1', red, white)
    screen.chord('ctrl', 't')
    check('blank-2', white, white)
    draw(206)
    check('draw-2', white, red)
    screen.chord('ctrl', 'pgup')
    check('first', red, white)
    screen.chord('ctrl', 'z')
    check('undo-first', white, white)
    draw(175)
    screen.chord('ctrl', 'pgdn')
    check('other', white, red)
    screen.chord('ctrl', 'z')
    check('undo-second', white, white)
    draw(206)
    screen.chord('ctrl', 's')
    locate(screen, pos, size, 'paint-save')
    enter(screen, '~/drawing.png')
    check('saved', white, red)
    time.sleep(.6)
    snapshot = data_snapshot(disk, out, 'saved.img', screen.guest)
    png = Image.open(BytesIO(read(snapshot, '/home/user/drawing.png'))).convert('RGB')
    assert png.getpixel((74, 58)) == tuple(red) and png.getpixel((74, 27)) == tuple(white)
    screen.chord('alt', 'f4')
    locate(screen, pos, size, 'only-background-dirty', (448, 112))
    screen.key('esc')
    screen.chord('ctrl', 'pgup')
    check('unchanged', red, white)
    close_checks(screen, pos, size, 'paint', 1)


def files(screen, disk, out):
    launch(screen, 'file manager')
    size = (704, 424)
    x, y = active_application(screen, size, 'manager')
    screen.move(18, 517)

    def go(path):
        screen.chord('ctrl', 'l')
        enter(screen, path)
        time.sleep(.7)

    def contents(im):
        return region(im, x + 190, y + 127, 220, 245)

    go('/bin')
    screen.key('end')
    time.sleep(1)
    first = contents(read_ppm(screen.guest.capture('selected-end', display=1)))
    screen.chord('ctrl', 't')
    time.sleep(1)
    second = contents(read_ppm(screen.guest.capture('same-folder', display=1)))
    assert first != second
    go('/usr')
    screen.chord('alt', 'left')
    screen.see('back', lambda im: contents(im) == second)
    screen.chord('alt', 'right')
    screen.see('forward', lambda im: contents(im) != second)
    screen.chord('ctrl', 'pgup')
    screen.see('selection-and-scroll', lambda im: contents(im) == first)
    screen.chord('alt', 'right')
    time.sleep(.4)
    screen.see('no-forward', lambda im: contents(im) == first)
    screen.chord('alt', 'f4')



def terminal(screen, disk, out):
    guest = screen.guest
    launch(screen, 'terminal')
    size = (512, 308)
    origin = active_application(screen, size, 'terminal-origin')
    time.sleep(.5)
    verify_version(guest, disk, out, '/home/user', 'Milestone 47e', '0.47.5')

    def child(name, expected):
        screen.chord('ctrl', 'shift', 't')
        time.sleep(.65)
        command(guest, 'pwd > ~/' + name)
        time.sleep(.3)
        guest.capture(name, display=1)
        wait_file(guest, disk, out, '/home/user/' + name, expected)

    command(guest, 'sleep 3 && write ~/continued yes')
    screen.chord('ctrl', 'shift', 't')
    time.sleep(.7)
    screen.chord('ctrl', 'shift', 'w')
    wait_file(guest, disk, out, '/home/user/continued', b'yes')
    command(guest, 'cd /bin')
    child('from-bin', b'/bin')
    command(guest, 'cd /usr')
    child('from-usr', b'/usr')
    screen.chord('ctrl', 'pgup')
    screen.chord('ctrl', 'pgup')
    child('first-again', b'/bin')
    command(guest, 'mkdir /tmp/gone && cd /tmp/gone && rmdir /tmp/gone')
    child('detached', b'/data/home/user')
    screen.chord('alt', 'a')
    for _ in range(5):
        screen.key('down')
    screen.key('ret')
    x, y = wait_dialog(screen, origin, size, (488, 218), 'inherit-setting')
    screen.click(x + 24, y + 52)
    screen.key('ret')
    time.sleep(.5)
    command(guest, 'cd /usr')
    child('disabled', b'/data/home/user')
    screen.chord('alt', 'f4')
    time.sleep(.5)
    launch(screen, 'terminal')
    active_application(screen, size, 'terminal-reopen')
    time.sleep(.6)
    command(guest, 'cd /bin')
    child('persisted', b'/data/home/user')
    screen.chord('alt', 'f4')


def run(args):
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / 'live.img'
    shutil.copyfile(args.image, disk)
    with boot(disk, out, 'guest', args.accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=90)
        label_pixels(guest.capture('version', display=0), 'Milestone 47e', 181)
        guest.wait('init: automatic login admitted account=1000', timeout=120)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        if args.trial == 'common':
            for name, size, top in [('editor', (512, 284), 24), ('terminal', (512, 308), 24),
                                    ('paint', (640, 420), 124), ('file manager', (704, 424), 75)]:
                common(screen, name, size, top)
        else:
            globals()[args.trial](screen, disk, out)
        print(args.trial, 'passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('trial', choices=['common', 'editor', 'terminal', 'paint', 'files'])
    parser.add_argument('--accel', default='kvm')
    run(parser.parse_args())
