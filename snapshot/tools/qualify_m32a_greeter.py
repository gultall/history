#!/usr/bin/env python3
"""Sign in as both Bitblast fixture users and leave a session through the Menu."""

import argparse
from pathlib import Path
import shutil

from disk_layout import extract_partition
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m19b import A, type_text
from qualify_m19c import GRAY, bar
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_accounts import read
from qualify_m32a_login import SignedInDesktop


def wait_screen(guest, name, predicate):
    from qualify_m30a import observe
    return observe(guest, name, predicate, timeout=15)


def dialog_point(image, x, y):
    width, height = image[:2]
    scale = min(max(width * 1000 // 1672, 690),
                (width - 32) * 1000 // 938, (height - 28) * 1000 // 648)
    panel_x = (width - 938 * scale // 1000) // 2
    panel_y = (height - 648 * scale // 1000) // 2
    return panel_x + x * scale // 1000, panel_y + y * scale // 1000


def focus(image, password=False):
    x, y = dialog_point(image, 315, 366 if password else 284)
    return pixel(image, x, y) == bytes.fromhex('3acbff')


def rejected(image):
    left, top = dialog_point(image, 348, 446)
    right, bottom = dialog_point(image, 850, 488)
    return any(pixel(image, col, row) == bytes.fromhex('ff7965')
               for row in range(top, bottom)
               for col in range(left, right))


def reference_chrome(image):
    def icon(box, matches):
        left, top = dialog_point(image, *box[:2])
        right, bottom = dialog_point(image, *box[2:])
        return any(matches(*pixel(image, x, y)) for y in range(top, bottom)
                   for x in range(left, right))

    title = pixel(image, *dialog_point(image, 800, 23))
    divider = pixel(image, *dialog_point(image, 700, 256))
    return (title[2] > 100 and title[2] > 3 * title[0]
            and divider == bytes.fromhex('95a8bc')
            and icon((100, 88, 256, 231), lambda r, g, b: r > 210 and g > 160 and b < 120)
            and icon((63, 554, 105, 598), lambda r, g, b: r > 180 and g < 105 and b < 110)
            and icon((304, 556, 346, 597), lambda r, g, b: b > 170 and b > r + 95))


def key(guest, name, count=1):
    for _ in range(count):
        guest.tap(name, display=1)


def credentials(guest, username, password):
    type_text(guest, username)
    key(guest, 'tab')
    wait_screen(guest, 'password-focused', lambda image: focus(image, password=True))
    type_text(guest, password)
    key(guest, 'ret')


def mask_pixels(image):
    width = image[0]
    rgb = image[2]
    left, top = dialog_point(image, 309, 383)
    right, bottom = dialog_point(image, 444, 414)
    return b''.join(rgb[(row * width + left) * 3:(row * width + right) * 3]
                    for row in range(top, bottom))


def masked_password(guest):
    empty = mask_pixels(wait_screen(guest, 'empty-password', lambda im: focus(im, password=True)))
    type_text(guest, 'aaaa')
    first = mask_pixels(wait_screen(guest, 'first-mask', lambda im: mask_pixels(im) != empty))
    key(guest, 'backspace', 4)
    wait_screen(guest, 'erase-mask', lambda im: mask_pixels(im) == empty)
    type_text(guest, 'zzzz')
    wait_screen(guest, 'equal-mask', lambda im: mask_pixels(im) == first)
    key(guest, 'backspace', 4)
    wait_screen(guest, 'password-erased', lambda im: mask_pixels(im) == empty)


def terminal(guest, name):
    screen = SignedInDesktop(guest)
    screen.menu()
    screen.click(25, screen.app_y(0))
    prompt = f'gultall:/data/home/{name} $ '
    screen.see(f'{name}-terminal', lambda image: bar(image, A, len(prompt), 2, GRAY))
    return screen


def run_command(guest, screen, name, command):
    type_text(guest, command + '\n')
    prompt = f'gultall:/data/home/{name} $ '
    screen.see(f'{name}-next-prompt', lambda image: any(
        bar(image, A, len(prompt), row, GRAY) for row in range(3, 11)))


def check_history(disk, output):
    partition, = [part for part in layout(disk).parts if part.name == 'Gultall data']
    data = extract_partition(disk, partition, output / 'readback.ext4')
    for name, command in (('root', b'sleep 300 &'), ('alice', b'echo alice-history')):
        history = read(data, f'/home/{name}/.gultall-history-v1/0000000000000001')
        assert len(history) == 4 + len(command) and history[4:] == command


def logout(screen):
    screen.menu()
    screen.click(25, screen.height - 92)


def run(guest):
    guest.wait('BOOT 1: kernel entry', timeout=60)
    label_pixels(guest.capture('version', display=0), 'Milestone 32a', 181)
    ready = 'init: graphical sign-in ready'
    guest.wait(ready, timeout=60)
    wait_screen(guest, 'first-greeter', lambda image: focus(image) and reference_chrome(image))
    type_text(guest, 'user')
    key(guest, 'tab')
    masked_password(guest)
    type_text(guest, 'password')
    key(guest, 'ret')
    wait_screen(guest, 'live-credentials-rejected', rejected)

    guest.key('shift', True, display=1)
    key(guest, 'tab')
    guest.key('shift', False, display=1)
    key(guest, 'backspace', len('user'))
    owner, other = FIXTURE_ACCOUNTS
    credentials(guest, owner[0], 'invalid')
    wait_screen(guest, 'wrong-password-rejected', rejected)
    type_text(guest, owner[1])
    key(guest, 'ret')
    guest.wait('init: manual login admitted account=1000')
    guest.wait('init: desktop ready')
    screen = terminal(guest, owner[0])
    run_command(guest, screen, owner[0], 'sleep 300 &')
    guest.key('shift', True, display=1)
    logout(screen)

    guest.wait(ready, count=2)
    wait_screen(guest, 'second-greeter', focus)
    type_text(guest, other[0])
    guest.key('shift', False, display=1)
    key(guest, 'tab')
    wait_screen(guest, 'second-password-focused', lambda im: focus(im, password=True))
    type_text(guest, other[1])
    key(guest, 'ret')
    guest.wait('init: manual login admitted account=1001')
    guest.wait('init: desktop ready', count=2)
    screen = terminal(guest, other[0])
    run_command(guest, screen, other[0], 'echo alice-history')
    screen.chord('ctrl', 'alt', 'esc')
    guest.wait(ready, count=3)
    wait_screen(guest, 'greeter-after-compositor-exit', focus)
    assert 'init: automatic login admitted' not in guest.text()


def run_automatic(guest, name, password, account):
    guest.wait('BOOT 1: kernel entry', timeout=60)
    label_pixels(guest.capture('version', display=0), 'Milestone 32a', 181)
    automatic = f'init: automatic login admitted account={account}'
    guest.wait(automatic, timeout=60)
    guest.wait('init: desktop ready')
    logout(terminal(guest, name))
    guest.wait('init: graphical sign-in ready')
    wait_screen(guest, 'greeter-after-automatic-session',
                lambda image: focus(image) and reference_chrome(image))
    credentials(guest, name, password)
    guest.wait(f'init: manual login admitted account={account}')
    guest.wait('init: desktop ready', count=2)
    terminal(guest, name)
    assert guest.text().count(automatic) == 1
    guest.qmp('system_reset')
    guest.wait(automatic, count=2, timeout=60)
    guest.wait('init: desktop ready', count=3)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='installed system target from Bitblast')
    parser.add_argument('data', type=Path, help='data disk, or same file as SYSTEM')
    parser.add_argument('output', type=Path, help='new directory for disposable copies and captures')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--live', action='store_true', help='qualify the public live account')
    mode.add_argument('--automatic', action='store_true', help='qualify installed automatic login as Alice')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    boot = output / 'boot.img'
    shutil.copyfile(args.system, boot)
    data = None
    if not args.system.samefile(args.data):
        data = output / 'data.img'
        shutil.copyfile(args.data, data)
    automatic = args.live or args.automatic
    with Guest(4, 'guest', root=output, system_image=boot, data_image=data, accel=args.accel,
               graphics=True, ram=1024, debug_exit=False, allow_reboot=automatic) as guest:
        if args.live:
            run_automatic(guest, 'user', 'password', 1000)
        elif args.automatic:
            run_automatic(guest, *FIXTURE_ACCOUNTS[1], 1001)
        else:
            run(guest)
    if automatic:
        profile = 'live' if args.live else 'installed'
        print(f'{args.accel}: {profile} automatic login, Menu logout, manual sign-in, and reboot passed')
    else:
        check_history(data or boot, output)
        print(f'{args.accel}: installed greeter, generic rejection, two users, and Menu logout passed')


if __name__ == '__main__':
    main()
