#!/usr/bin/env python3
"""Check the personal crash cursor and account boundary on an M38b probe image."""
import argparse
from pathlib import Path
import shutil
import time

from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import read_ppm
from qualify_m34c import origins
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38b import HISTORY, PROBE, verify_version, wait_json
from qualify_m39a import dialog_active, launch_terminal
from qualify_m39b import active_application, terminal_focus


def check(guest, disk, out, page):
    guest.wait('BOOT 1: kernel entry', timeout=90)
    label_pixels(guest.capture('version', display=0), 'Milestone 47a', 181)
    guest.wait('init: automatic login admitted account=1000', timeout=120)
    screen = launcher(guest)
    close_welcome(guest, screen, 'welcome')
    launch_terminal(screen)
    terminal = active_application(screen, (512, 312), 'terminal')
    verify_version(guest, disk, out, '/home/user', 'Milestone 47a', '0.47.1')

    def expect(line, name, elevated=False):
        command(guest, f'{line} && write ~/{name} yes')
        if elevated:
            guest.wait('init: trusted runas prompt ready', expected_fault=True)
            command(guest, 'password')
        wait_file(guest, disk, out, '/home/user/' + name, b'yes')

    expect(f'{PROBE} empty && {PROBE} denied', 'before')
    mode, verify, vector = ('address', 'paged', 14) if page else ('fault', 'personal', 6)
    command(guest, f'{PROBE} {mode}')
    guest.wait('USER_FAULT', timeout=30, expected_fault=True)
    record, = wait_json(guest, disk, out, 'history', HISTORY, bool)
    assert record['image_path'] == PROBE and record['vector'] == vector
    assert 'registers' not in record and 'rax' not in record
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        frame = read_ppm(guest.capture('notice', display=1))
        if any(dialog_active(frame, xy, (510, 119)) for xy in origins() if xy[0]+510 < frame[0]):
            break
        time.sleep(.1)
    else:
        raise AssertionError('missing personal crash notice')
    screen.key('tab')
    screen.key('ret')
    time.sleep(1)
    guest.capture('no-debug', display=1)
    screen.key('end')
    time.sleep(.4)
    guest.capture('bottom', display=1)
    screen.key('esc')
    time.sleep(.6)
    terminal_focus(screen, terminal)
    expect(f'{PROBE} {verify}', 'cursor')
    command(guest, 'cat /data/log/crashes.jsonl > ~/copy || write ~/denied yes')
    wait_file(guest, disk, out, '/home/user/denied', b'yes')
    expect(f'runas Administrator {PROBE} empty', 'separate', elevated=True)
    expect(f'{PROBE} {verify}', 'retained')
    assert guest.text().count('USER_FAULT') == 1


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--page', action='store_true')
    args = parser.parse_args()
    out = args.output.resolve()
    out.mkdir(parents=True)
    disk = out / 'live.img'
    shutil.copyfile(args.image, disk)
    with Guest(4, 'probe', root=out, system_image=disk, graphics=True, ram=4096,
               accel=args.accel, graphics_size=(800, 600), debug_exit=False) as guest:
        check(guest, disk, out, args.page)
    print('Personal cursor, daemon grant denial, history protection and runas separation passed')
