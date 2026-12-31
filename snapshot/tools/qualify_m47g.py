"""Drive real shell task menus and verify application state on disposable disk copies."""
import argparse
from pathlib import Path
import shutil
import time

from check_framebuffer import read_ppm
from m36_launcher import launcher, PANEL_RIM
from qualify_desktop034 import launch
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38b import verify_version
from qualify_m39a import wait_dialog
from qualify_m39b import active_application, enter, locate
from qualify_m40b_tray import right_click

TERM = (512, 308)
EDITOR = (512, 284)
FILES = (704, 424)
ACTIVE, MIN, BACK = (bytes.fromhex(c) for c in ('4675c1', '384558', '5a6c87'))


def task(screen, index):
    # Fresh profile without Quick Launch pins, at most four 148px buttons.
    return 118 + 148 * index + 60, screen.top + 22


def state(screen, index, expected, label):
    x, _ = task(screen, index)
    return screen.see(label, lambda im: pixel(im, x, screen.top + 6) == expected)


def menu(screen, index, actions, name):
    x, y = task(screen, index)
    right_click(screen, (x, y))
    top = screen.top - 121 - (actions * 26 + 7 if actions else 0)

    def visible(im):
        return pixel(im, x + 40, top) == PANEL_RIM and pixel(im, x + 40, screen.top - 1) == PANEL_RIM

    screen.see(name, visible)
    return x + 40, top + 18, visible


def choose(screen, index, actions, row, name):
    x, y, visible = menu(screen, index, actions, name)
    screen.click(x, y + row * 26)
    screen.see(name + '-dismissed', lambda im: not visible(im))
    time.sleep(.35)


def start(guest):
    guest.wait('BOOT 1: kernel entry', timeout=90)
    label_pixels(guest.capture('version', display=0), 'Milestone 47g', 181)
    guest.wait('init: automatic login admitted account=1000', timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    launch(screen, 'terminal')
    origin = active_application(screen, TERM, 'terminal')
    state(screen, 0, ACTIVE, 'first-button')
    time.sleep(.5)
    return screen, origin


def lifecycle(guest, disk, out):
    screen, _ = start(guest)
    command(guest, '/tests/task_action_probe > ~/probe')
    state(screen, 1, ACTIVE, 'probe')
    choose(screen, 1, 3, 0, 'schedule')
    x, y, visible = menu(screen, 1, 3, 'old-menu')
    # The last row occupies the same position as the replacement action.
    screen.move(x, y + 52)
    mouse(guest, button(True))
    screen.see('replaced', lambda im: not visible(im))
    mouse(guest, button(False))
    menu(screen, 1, 1, 'new-menu')
    screen.key('down')
    screen.key('ret')
    time.sleep(.5)
    choose(screen, 1, 0, 1, 'cleared-menu')
    state(screen, 1, MIN, 'unresponsive-minimized')
    _, _, visible = menu(screen, 1, 0, 'exit-menu')
    screen.see('exited', lambda im: not visible(im))
    state(screen, 0, ACTIVE, 'terminal-again')
    wait_file(guest, disk, out, '/home/user/probe',
              b'rejected duplicate and fourth\narmed\nreplaced\ncleared\nexit')


def terminals(guest, disk, out):
    screen, origin = start(guest)
    verify_version(guest, disk, out, '/home/user', 'Milestone 47g', '0.47.7')
    command(guest, 'cd /tmp')
    time.sleep(.25)
    type_text(guest, 'write ~/original yes')
    screen.click(*task(screen, 0))
    state(screen, 0, MIN, 'minimized')
    choose(screen, 0, 2, 0, 'new-terminal')
    state(screen, 1, ACTIVE, 'second-terminal')
    time.sleep(.45)
    command(guest, 'pwd > ~/normal && cd /bin')
    time.sleep(.3)
    choose(screen, 0, 2, 1, 'minimized-new-tab')
    state(screen, 0, MIN, 'still-minimized')
    screen.click(*task(screen, 0))
    state(screen, 0, ACTIVE, 'first-restored')
    command(guest, 'pwd > ~/first')
    wait_file(guest, disk, out, '/home/user/first', b'/tmp')
    screen.chord('ctrl', 'pgup')
    screen.key('ret')
    wait_file(guest, disk, out, '/home/user/original', b'yes')
    choose(screen, 1, 2, 1, 'background-new-tab')
    state(screen, 1, BACK, 'still-background')
    screen.click(*task(screen, 1))
    state(screen, 1, ACTIVE, 'second-restored')
    command(guest, 'pwd > ~/second')
    wait_file(guest, disk, out, '/home/user/second', b'/bin')
    screen.click(*task(screen, 0))
    state(screen, 0, ACTIVE, 'first-settings')
    screen.chord('alt', 'a')
    for _ in range(5):
        screen.key('down')
    screen.key('ret')
    x, y = wait_dialog(screen, origin, TERM, (488, 218), 'settings')
    screen.click(x + 22, y + 51)
    screen.click(x + 250, y + 190)
    time.sleep(.7)
    choose(screen, 1, 2, 1, 'inheritance-off')
    screen.click(*task(screen, 1))
    state(screen, 1, ACTIVE, 'no-inheritance')
    command(guest, 'pwd > ~/default && cmp ~/normal ~/default && write ~/same yes')
    wait_file(guest, disk, out, '/home/user/same', b'yes')
    print('Terminal window, minimized and background tabs, original shell and both cwd settings passed.')


def documents(guest, disk, out):
    screen, _ = start(guest)
    launch(screen, 'editor')
    state(screen, 1, ACTIVE, 'editor-button')
    x, y = active_application(screen, EDITOR, 'editor')
    type_text(guest, 'keep this unsaved draft')
    time.sleep(.3)

    def text(im):
        return region(im, x + 8, y + 48, 190, 30)

    draft = text(read_ppm(guest.capture('dirty', display=1)))
    screen.click(*task(screen, 1))
    state(screen, 1, MIN, 'editor-minimized')
    choose(screen, 1, 1, 0, 'new-document')
    screen.click(*task(screen, 1))
    state(screen, 1, ACTIVE, 'new-tab')
    screen.see('blank', lambda im: text(im) != draft)
    type_text(guest, 'second document')
    screen.chord('ctrl', 'pgup')
    screen.see('original-draft', lambda im: text(im) == draft)
    # A picker must keep its originating tab. The Editor withdraws New
    # Document until the picker returns, even when the user cancels.
    for outcome in ('cancel', 'save'):
        screen.chord('ctrl', 's')
        locate(screen, (x, y), EDITOR, outcome + '-picker')
        _, _, visible = menu(screen, 1, 0, outcome + '-standard-only')
        screen.key('esc')
        screen.see(outcome + '-dismissed', lambda im: not visible(im))
        if outcome == 'cancel':
            screen.key('esc')
            screen.see('cancelled-draft', lambda im: text(im) == draft)
        else:
            enter(screen, '~/frompicker.txt')
            wait_file(guest, disk, out, '/home/user/frompicker.txt', b'keep this unsaved draft')
    choose(screen, 1, 1, 0, 'after-save-new-document')
    screen.see('after-save-blank', lambda im: text(im) != draft)
    screen.chord('ctrl', 'pgup')
    screen.chord('ctrl', 'pgup')
    screen.see('saved-original', lambda im: text(im) == draft)
    launch(screen, 'calculator')
    state(screen, 2, ACTIVE, 'calculator')
    menu(screen, 2, 0, 'standard-only')
    screen.key('esc')
    print('New Document preserved the draft across cancellation and Save. Calculator displayed only standard commands.')


def folders(guest, disk, out):
    screen, _ = start(guest)
    command(guest, 'mkdir ~/source && write ~/source/selected hello')
    wait_file(guest, disk, out, '/home/user/source/selected', b'hello')
    launch(screen, 'file manager')
    x, y = active_application(screen, FILES, 'files')
    time.sleep(.4)

    def listing(im, x, y):
        return region(im, x + 180, y + 49, 400, 180)

    home = listing(read_ppm(guest.capture('home', display=1)), x, y)
    screen.chord('ctrl', 'l')
    type_text(guest, '/home/user/source\n')
    time.sleep(.65)
    screen.key('home')
    screen.move(20, 20)
    time.sleep(.35)
    selected = listing(read_ppm(guest.capture('selected', display=1)), x, y)
    assert selected != home and selected.count(bytes.fromhex('22549b')) > 400
    screen.click(*task(screen, 1))
    state(screen, 1, MIN, 'source-minimized')
    choose(screen, 1, 2, 0, 'open-home')
    state(screen, 2, ACTIVE, 'separate-home')
    hx, hy = active_application(screen, FILES, 'home-position')
    screen.see('home-again', lambda im: listing(im, hx, hy) == home)
    choose(screen, 1, 2, 1, 'open-trash')
    state(screen, 3, ACTIVE, 'separate-trash')
    tx, ty = active_application(screen, FILES, 'trash-position')
    assert listing(read_ppm(guest.capture('trash', display=1)), tx, ty) not in (home, selected)
    screen.click(*task(screen, 1))
    state(screen, 1, ACTIVE, 'source-restored')
    screen.see('selection-preserved', lambda im: listing(im, x, y) == selected)
    print('Separate Home and Trash windows preserved the source folder and selection.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    cases = {'terminal': terminals, 'editor': documents, 'folders': folders, 'probe': lifecycle}
    parser.add_argument('case', choices=cases)
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    disk = out / 'live.img'
    shutil.copyfile(args.image, disk)
    with Guest(4, 'actions', root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(1024, 768), debug_exit=False) as guest:
        cases[args.case](guest, disk, out)
        assert 'USER_FAULT' not in guest.text()
    print('M47g guest actions passed.')


if __name__ == '__main__':
    main()
