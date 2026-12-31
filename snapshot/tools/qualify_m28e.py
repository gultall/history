#!/usr/bin/env python3
"""Qualify layered Editor and shell preferences plus init discovery on production disks."""
import argparse
import json
from contextlib import contextmanager
from pathlib import Path
import shutil
import subprocess

import disk_layout
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text as console_keys
from qualify_m16 import pixel
from qualify_m18a import ACTIVE, DESKTOP, Desktop
from qualify_m19b import A, CELL_H, CELL_W, INK, PAD, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m21 import thumb
from qualify_m22 import normal_letters
from qualify_m23 import debug as debug_write
from qualify_m24_replay import free_blocks
from qualify_m25a import digest
from qualify_m28a import command as console_command
from qualify_m28b import ROOT_READY, debug, names
from qualify_m28c import shutdown
from qualify_m28d import DESKTOP_READY, SHELL_START

VERSION = 'Milestone 28e'
DOCUMENT = '/home/root/m28e-tabs'
MACHINE_PROMPT = 'machine>  '
PERSONAL_PROMPT = 'personal> '
LOCAL = 'init service=m28e-local file=/data/etc/init/services/m28e-local.jsonc'
DESKTOP_OVERRIDE = 'init service=desktop file=/data/etc/init/services/desktop.jsonc'
SHELL_OVERRIDE = 'init service=shell file=/data/etc/init/services/shell.jsonc'


def graphical_shell(guest, screen, prompt):
    screen.menu()
    screen.click(25, screen.app_y(0))
    screen.see('terminal', lambda im: bar(im, A, len(prompt), 2, GRAY))
    screen.move(720, 450)
    letters = normal_letters(guest, screen, punctuation='>:/$._-{},"')

    def rows(image):
        return read_rows(image, letters, A, 48, 11)

    def run(label, command, expected=None, status=None):
        type_text(guest, 'clear\n')
        screen.see(f'{label}-ready', lambda im: bar(im, A, len(prompt), 1, GRAY))
        type_text(guest, command + '\n')
        screen.see(label, lambda im: any(
            bar(im, A, len(prompt), row, GRAY) for row in range(2, 11)
        ) and (prompt == PROMPT or prompt.rstrip() in rows(im)) and
            (expected is None or any(expected in row for row in rows(im))))

        if status is not None:
            # clear itself is a command, so sample the status first.
            type_text(guest, 'echo status-$?\n')
            screen.see(label + '-status', lambda im: f'status-{status}' in rows(im))

    def checked(label, command):
        run(label, command, status=0)

    return run, checked


def editor(guest, screen, slot, label, width, create=False):
    screen.menu()
    screen.click(25, screen.app_y(1))
    x, y = origin = (A[0] + slot * 56, A[1] + slot * 56)
    screen.move(720, 450)
    ready = screen.see(f'{label}-editor', lambda im: thumb(im, origin, 216))

    def status_line(image):
        stride, _, rgb = image
        return b''.join(rgb[3 * (stride * row + x):3 * (stride * row + x + 360)]
                        for row in range(y + 216, y + 238))

    status = status_line(ready)

    def path(action):
        screen.chord('ctrl', action)
        screen.see(f'{label}-{action}-dialog', lambda im: status_line(im) != status)
        type_text(guest, DOCUMENT + '\n')
        screen.see(f'{label}-{action}-finished', lambda im: status_line(im) == status)

    if create:
        type_text(guest, 'X\nabc')
        screen.key('tab')
        type_text(guest, 'X')
        screen.key('tab')
        type_text(guest, 'X')
    else:
        path('o')

    def occupied(image, row):
        return {column for column in range(19) if any(
            pixel(image, px, py) == INK
            for px in range(x + PAD + column * CELL_W, x + PAD + (column + 1) * CELL_W)
            for py in range(y + row * CELL_H, y + (row + 1) * CELL_H)
        )}

    screen.see(label, lambda im: occupied(im, 0) == {0}
               and occupied(im, 1) == {0, 1, 2, width, 2 * width})
    if create:
        path('s')
    screen.click(x + 504, y - 15)
    screen.check(f'{label}-closed', (x + 470, y + 100, DESKTOP))
    screen.check(f'{label}-terminal', (43, 45, ACTIVE))


@contextmanager
def boot(output, name, system, data, accel, cpus=4):
    with Guest(cpus, name, root=output, system_image=system, data_image=data,
               graphics=True, ram=1024, accel=accel, debug_exit=False,
               extra_options=('-no-shutdown',)) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=65)
        guest.wait(f'OS VERSION: {VERSION}')
        (guest.directory / 'qemu.json').write_text(json.dumps(guest.command, indent=2) + '\n')
        guest.wait(ROOT_READY)
        yield guest


def data_snapshot(image, output, label):
    with image.open('rb') as stream:
        volume, = disk_layout.read_layout(stream).parts
    return disk_layout.extract_partition(image, volume, output / f'{label}.ext4')


def install(output, system, data, accel):
    with boot(output, 'stock', system, data, accel) as guest:
        label_pixels(guest.capture('version', display=0), VERSION, 181)
        guest.wait(DESKTOP_READY)
        screen = Desktop(guest)
        shell, checked = graphical_shell(guest, screen, PROMPT)
        shell('version-file', 'cat /etc/version.jsonc', VERSION)
        editor(guest, screen, 1, 'shipped-four', 4, create=True)
        checked('machine-width-six', """write /data/etc/editor.jsonc '{"tab_width":6}'""")
        editor(guest, screen, 2, 'machine-six', 6)
        shell('invalid-preference', 'editor --set-tab-width 0', 'tab width must be between', status=2)
        shell('exclusive-preferences', 'editor --set-tab-width 4 --inherit-tab-width', 'usage:', status=2)
        checked('pin-inherited-six', 'editor --set-tab-width 6')
        checked('machine-width-eight', """write /data/etc/editor.jsonc '{"tab_width":8}'""")
        checked('machine-prompt',
                f"""write /data/etc/shell.jsonc '{{"prompt":[{{"text":"{MACHINE_PROMPT}"}}]}}'""")
        checked('local-service', """write /data/etc/init/services/m28e-local.jsonc '{"version":1,"path":"/bin/echo","args":["echo","local-run"],"wait":"once","grants":[]}'""")
        checked('bad-service', """write /data/etc/init/services/m28e-bad.jsonc '{"enabled":true}'""")
        checked('override-service', """write /data/etc/init/services/shell.jsonc '{"override":true,"path":"/bin/echo","args":["echo","override-run"],"wait":"respawn","grants":[],"restart_delay_ms":3600000}'""")
        checked('personal-init-dir', 'mkdir ~/etc/init')
        checked('personal-init', """write ~/etc/init/desktop.jsonc '{"enabled":false}'""")
        shutdown(guest, graphical=True)

    snapshot = data_snapshot(data, output, 'pinned')
    assert debug(snapshot, 'cat /home/root/etc/editor.jsonc') == '{"tab_width":6}'
    assert debug(snapshot, 'cat /home/root/m28e-tabs') == 'X\nabc\tX\tX'
    assert not any(name.startswith('.gultall-settings-') for name in names(snapshot, '/home/root/etc'))
    print('stock and machine Editor tab stops, literal bytes, preference pin and persistence PASS', flush=True)

def verify(output, system, data, accel):
    with boot(output, 'overrides', system, data, accel) as guest:
        guest.wait(DESKTOP_READY)
        guest.wait(f'{LOCAL}: launched handle=')
        guest.wait(f'{SHELL_OVERRIDE}: starting')
        guest.wait('local-run')
        guest.wait('override-run')
        log = guest.text()
        bad = 'init service=m28e-bad file=/data/etc/init/services/m28e-bad.jsonc: ERROR'
        desktop = 'file=/etc/init/services/desktop.jsonc: configured'
        assert log.index(desktop) < log.index(bad) < log.index(f'{LOCAL}: configured')
        assert log.index(f'{LOCAL}: configured') < log.index(f'{SHELL_OVERRIDE}: configured')
        assert 'm28e-bad.jsonc: starting' not in log
        assert log.count(f'{LOCAL}: configured') == 1
        assert guest.text().count(f'{SHELL_OVERRIDE}: configured') == 1
        assert 'file=/etc/init/services/shell.jsonc: configured' not in guest.text()
        screen = Desktop(guest)
        _, checked = graphical_shell(guest, screen, MACHINE_PROMPT)
        editor(guest, screen, 1, 'pinned-six', 6)
        checked('remove-pin', 'editor --inherit-tab-width')
        editor(guest, screen, 2, 'inherited-eight', 8)
        checked('personal-prompt',
                f"""write ~/etc/shell.jsonc '{{"version":2,"prompt":[{{"text":"{PERSONAL_PROMPT}"}}]}}'""")
        checked('restore-shell', 'rm /data/etc/init/services/shell.jsonc')
        checked('disable-desktop', """write /data/etc/init/services/desktop.jsonc '{"override":true,"enabled":false}'""")
        shutdown(guest, graphical=True)

    with boot(output, 'disabled', system, data, accel) as guest:
        guest.wait(f'{DESKTOP_OVERRIDE}: disabled')
        guest.wait(SHELL_START)
        guest.wait(PERSONAL_PROMPT)
        assert DESKTOP_READY not in guest.text() and f'{DESKTOP_OVERRIDE}: starting' not in guest.text()
        console_keys(guest, 'rm /data/etc/init/services/desktop.jsonc\n')
        guest.wait(PERSONAL_PROMPT, count=2)
        shutdown(guest)

    with boot(output, 'restored', system, data, accel) as guest:
        guest.wait(DESKTOP_READY)
        guest.wait(f'{LOCAL}: launched handle=')
        assert 'file=/etc/init/services/desktop.jsonc: configured' in guest.text()
        screen = Desktop(guest)
        graphical_shell(guest, screen, PERSONAL_PROMPT)
        shutdown(guest, graphical=True)

    with boot(output, 'recovery', system, None, accel, cpus=1) as guest:
        guest.wait('device: selected function absent')
        guest.wait('init: starting console recovery shell')
        guest.wait(SHELL_START)
        guest.wait(PROMPT)
        assert DESKTOP_READY not in guest.text() and LOCAL not in guest.text()
        console_command(guest, 'echo recovery-available', 'recovery-available')
        shutdown(guest)

    snapshot = data_snapshot(data, output, 'final-data')
    assert debug(snapshot, 'cat /home/root/etc/editor.jsonc') == '{}'
    assert debug(snapshot, 'cat /home/root/m28e-tabs') == 'X\nabc\tX\tX'
    assert debug(snapshot, 'cat /home/root/etc/init/services/desktop.jsonc') == '{"enabled":false}'
    subprocess.run(['e2fsck', '-fn', snapshot], check=True)
    print('pinned value after machine change, inheritance, C shell array replacement, '
          'local service, shipped override/disable/restore and recovery PASS', flush=True)


def verify_exhaustion(output, system, pristine_data, accel):
    # Build the fault fixture offline. The preference update and its error
    # both go through the ordinary guest Editor executable.
    data = output / 'full-data.img'
    shutil.copyfile(pristine_data, data)
    volume = data_snapshot(data, output, 'full-fixture')
    original = '{"tab_width":5}'
    preference = output / 'original.jsonc'
    preference.write_text(original)
    debug_write(volume, f'write {preference} /home/root/etc/editor.jsonc', write=True)
    debug_write(volume, 'write /dev/null /padding', write=True)
    debug_write(volume, f'fallocate /padding 0 {free_blocks(volume) - 1}', write=True)
    assert free_blocks(volume) == 0
    with data.open('r+b') as disk, volume.open('rb') as source:
        partition, = disk_layout.read_layout(disk).parts
        disk.seek(partition.first * disk_layout.SECTOR)
        shutil.copyfileobj(source, disk)

    with boot(output, 'full', system, data, accel) as guest:
        guest.wait(DESKTOP_READY)
        screen = Desktop(guest)
        shell, _ = graphical_shell(guest, screen, PROMPT)
        shell('save-fails', 'editor --set-tab-width 7', 'error -28', status=1)
        shutdown(guest, graphical=True)

    volume = data_snapshot(data, output, 'full-after')
    assert debug(volume, 'cat /home/root/etc/editor.jsonc') == original
    assert names(volume, '/home/root/etc') == {'.', '..', 'editor.jsonc'}
    assert free_blocks(volume) == 0
    subprocess.run(['e2fsck', '-fn', volume], check=True)
    print('Editor preference ENOSPC preserved the old file and retired the temporary file PASS',
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--split', type=Path, required=True)
    parser.add_argument('--data', type=Path, required=True)
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm28e')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--check-full', action='store_true',
                        help='also test Editor preference publication on a full data volume')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    system, data = output / 'system.img', output / 'data.img'
    shutil.copyfile(args.split, system)
    shutil.copyfile(args.data, data)
    install(output, system, data, args.accel)
    verify(output, system, data, args.accel)
    if args.check_full:
        verify_exhaustion(output, system, args.data, args.accel)
    result = dict(status='passed', version=VERSION, accel=args.accel,
                  checked_full=args.check_full,
                  dirty=bool(subprocess.check_output(['git', 'status', '--porcelain'],
                                                    cwd=gultall.ROOT, text=True)),
                  commit=subprocess.check_output(['git', 'rev-parse', 'HEAD'],
                                                 cwd=gultall.ROOT, text=True).strip(),
                  system_sha256=digest(args.split), data_sha256=digest(args.data))
    (output / 'result.json').write_text(json.dumps(result, indent=2) + '\n')


if __name__ == '__main__':
    main()
