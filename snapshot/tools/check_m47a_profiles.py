#!/usr/bin/env python3
"""Check owned profile errors and recovery on an installed M47a guest."""
import argparse
import json
from pathlib import Path
import time

from check_m47a_errors import TERMINAL
from check_m47a_input_errors import alert_at
from m36_launcher import launcher
from qualify_m19a import region
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import dialog_active, launch_terminal
from qualify_m39b import active_application
from qualify_m43a import config, decoded

ASSOCIATIONS = (650, 412)
WELCOME = (426, 202)
PROFILE = 'file-associations'
EXCEPTION = 'file-association-bmp'
LEGACY_DEFAULT = 'mime-association-image=bmp'
FACE = bytes.fromhex('202936')
SELECTED = bytes.fromhex('22549b')


def association_origin(image):
    return next(((x, y) for y in range(25, image[1] - ASSOCIATIONS[1])
                 for x in range(1, image[0] - ASSOCIATIONS[0])
                 if dialog_active(image, (x, y), ASSOCIATIONS)), None)


def dismiss(screen, name, size, origin):
    image = screen.see(name + '-error', lambda im: alert_at(im) is not None)
    child = alert_at(image)
    screen.key('esc')
    parent = origin(name + '-dismissed')
    assert abs(child[0] + 224 - (parent[0] + size[0] // 2)) <= 4, (child, parent)
    return parent


def exercise(guest, screen, terminal, disk, out):
    def put(name, raw):
        line = f"write ~/etc/{name}.jsonc '{raw}'"
        for start in range(0, len(line), 12):
            type_text(guest, line[start:start + 12])
            time.sleep(.15)
        screen.key('ret')
        wait_file(guest, disk, out, f'/home/user/etc/{name}.jsonc', raw.encode())

    def read(name, predicate):
        return config(guest, disk, out, 'user', name, predicate)

    def associations(name):
        return association_origin(screen.see(name, lambda im: association_origin(im) is not None))

    def close_parent(name):
        screen.key('esc')
        screen.see(name, lambda im: dialog_active(im, terminal, TERMINAL))
        time.sleep(1)

    def default_detail(image):
        return region(image, x + 12, y + 351, ASSOCIATIONS[0] - 24, 20)

    def blank_detail(name):
        screen.move(x + 4, y + 310)
        frame = screen.see(name, lambda im: dialog_active(im, (x, y), ASSOCIATIONS))
        assert default_detail(frame) == FACE * ((ASSOCIATIONS[0] - 24) * 20), 'unexpected default detail'
        return frame

    def selected(frame, row):
        assert region(frame, x + 225, y + 40 + 24 * row, 1, 1) == SELECTED

    put(LEGACY_DEFAULT, 'broken')
    put(EXCEPTION, 'wrong')
    command(guest, 'file-associations')
    x, y = dismiss(screen, 'unreadable-mime-default', ASSOCIATIONS, associations)
    selected(blank_detail('mime-selection-preserved'), 0)
    screen.key('home')
    selected(blank_detail('mime-repaint'), 0)
    read(LEGACY_DEFAULT, lambda raw: raw in (b'broken', b'broken\n'))
    screen.click(x + 445, y + 387)
    read(PROFILE, lambda raw: raw is not None and decoded(raw).get('defaults') == {'image/bmp': None})

    screen.click(x + 50, y + 40)
    screen.key('end')
    assert dismiss(screen, 'unreadable-extension', ASSOCIATIONS, associations) == (x, y)
    selected(blank_detail('extension-selection-preserved'), 11)
    screen.key('end')
    selected(blank_detail('extension-repaint'), 11)
    read(EXCEPTION, lambda raw: raw in (b'wrong', b'wrong\n'))
    screen.click(x + 445, y + 387)
    read(EXCEPTION, lambda raw: raw is None)
    associations('individual-resets-complete')
    close_parent('individual-defaults-closed')

    put(PROFILE, 'broken')
    broken_profile = read(PROFILE, lambda raw: raw in (b'broken', b'broken\n'))
    put(EXCEPTION, '{"handler":"ask"}')
    command(guest, 'file-associations')
    x, y = dismiss(screen, 'malformed-profile', ASSOCIATIONS, associations)

    blank_detail('malformed-profile-no-inline-error')
    for button, center in [('add', 70), ('edit', 185), ('set', 310), ('reset', 445)]:
        screen.click(x + center, y + 387)
        blank_detail(f'malformed-profile-{button}-inactive')
    screen.key('down')
    blank_detail('another-type-no-inline-error')

    # An extension exception has its own file and remains independently editable.
    screen.key('end')
    screen.see('extension-selected', lambda im: dialog_active(im, (x, y), ASSOCIATIONS)
               and default_detail(im) != FACE * ((ASSOCIATIONS[0] - 24) * 20))
    screen.click(x + 445, y + 387)
    read(EXCEPTION, lambda raw: raw is None)
    blank_detail('malformed-profile-after-exception-reset')
    raw = read(PROFILE, lambda raw: raw == broken_profile)
    (out / 'malformed-profile.txt').write_bytes(raw)
    close_parent('associations-closed')

    original = {'defaults': {'image/bmp': 'ask', 'text/plain': 'ask'}}
    put(PROFILE, json.dumps(original))
    command(guest, 'file-associations')
    x, y = associations('valid-profile')
    screen.click(x + 445, y + 387)
    raw = read(PROFILE, lambda raw: decoded(raw).get('defaults') ==
               {'image/bmp': None, 'text/plain': 'ask'})
    (out / 'reset-profile.json').write_bytes(raw)
    close_parent('valid-profile-closed')

    put('welcome', 'broken')
    broken_welcome = read('welcome', lambda raw: raw in (b'broken', b'broken\n'))
    command(guest, '/etc/login.d/welcome')
    dismiss(screen, 'malformed-welcome', WELCOME,
            lambda name: active_application(screen, WELCOME, name))
    raw = read('welcome', lambda raw: raw == broken_welcome)
    (out / 'malformed-welcome.txt').write_bytes(raw)
    close_parent('fallback-welcome-closed')

    put('welcome', '{"next_tip":0}')
    command(guest, '/etc/login.d/welcome')
    active_application(screen, WELCOME, 'valid-welcome')
    raw = read('welcome', lambda raw: decoded(raw).get('next_tip') == 1)
    (out / 'advanced-welcome.json').write_bytes(raw)
    close_parent('valid-welcome-closed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, out, installed_mode=True)
    with boot(disk, out, 'guest', args.accel) as guest:
        sign_in(guest, 'user', 'password', 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        terminal = active_application(screen, TERMINAL, 'terminal')
        time.sleep(.6)
        exercise(guest, screen, terminal, disk, out)
    print(f'{args.accel}: owned profile errors, independent resets, and Welcome tip advance passed')


if __name__ == '__main__':
    main()
