#!/usr/bin/env python3
"""Qualify M44b panel ioctl boundaries and lid-lock prompt-completion races."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import time

import disk_layout
from qualify_m11c import Guest
from qualify_m16 import read_ppm
from qualify_m19b import type_text
from qualify_m30a import layout
from qualify_m31b import Console, recovery_copy
from qualify_m32a_greeter import focus
from qualify_m32a_login import boot_image
from qualify_m34d import LOCKED, UNLOCKED, lock_visible
from qualify_m38c_services import SERVICES, change_records
from qualify_m39a import read_file, wait_file
from qualify_m43a import OWNER


PRESENTED = 'M44B: desktop presented after handoff'
PROMPT_READY = 'init: trusted runas prompt ready'
GREETER = 'init: graphical sign-in ready'
DESKTOP = 'init: desktop ready'


def see_display0(guest, name, predicate, timeout=20):
    deadline = time.monotonic() + timeout
    while True:
        image = read_ppm(guest.capture(name, display=0))
        if predicate(image):
            return image
        if time.monotonic() >= deadline:
            raise AssertionError(f'{name}: condition not met within {timeout}s')
        time.sleep(0.15)


def sign_in_display0(guest, user, password, ordinal, count):
    guest.wait(GREETER, count=count, timeout=60)
    see_display0(guest, f'greeter-{count}', focus)
    type_text(guest, user, display=0)
    guest.tap('tab', display=0)
    see_display0(guest, f'password-focused-{count}', lambda im: focus(im, password=True))
    type_text(guest, password, display=0)
    guest.tap('ret', display=0)
    guest.wait(f'init: manual login admitted account={ordinal}', timeout=60)
    guest.wait(DESKTOP, count=count, timeout=60)


def patch_desktop_arg(image, out, arg):
    table = layout(image)
    efi, root, data = [
        disk_layout.extract_partition(image, part, out / f'{name}.img')
        for part, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
    ]
    path = f'{SERVICES}/desktop.jsonc'
    desktop = json.loads(subprocess.check_output(['debugfs', '-R', f'cat {path}', root]))
    desktop['args'].append(arg)
    change_records(root, out, {path: desktop})
    candidate = out / 'boot.img'
    disk_layout.create_image(candidate, table.identity, [
        (part.kind, part.identity, part.name, backing)
        for part, backing in zip(table.parts, (efi, root, data), strict=True)
    ])
    return candidate


def qualify_ioctls(system, out, accel):
    out.mkdir(parents=True)
    # Unsupported backend: virtio-gpu.
    virtio_dir = out / 'virtio'
    virtio_dir.mkdir()
    virtio_img = recovery_copy(system, virtio_dir)
    with Guest(4, 'virtio-ioctl', root=virtio_dir, system_image=virtio_img,
               graphics=True, graphics_size=(800, 600), accel=accel, ram=1024,
               debug_exit=False) as guest:
        guest.wait('gultall:/ $ ', timeout=60)
        match = re.search(r'GRAPHICS registered (/dev/graphics-\S+)', guest.text())
        assert match and match.group(1) != '/dev/graphics-firmware', guest.text()[-1500:]
        console = Console(guest)
        console.command(f'/tests/panel_probe unsupported {match.group(1)}',
                        'PANEL_PROBE unsupported PASS')

    # Supported backend: firmware graphics + simulated panel.
    fw_dir = out / 'firmware'
    fw_dir.mkdir()
    fw_img = recovery_copy(system, fw_dir)
    with Guest(4, 'firmware-ioctl', root=fw_dir, system_image=fw_img,
               graphics=False, accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait('DG2 backlight: M44b simulated panel active')
        guest.wait('GRAPHICS registered /dev/graphics-firmware')
        guest.wait('gultall:/ $ ', timeout=60)
        console = Console(guest)
        console.command('/tests/panel_probe supported /dev/graphics-firmware',
                        'PANEL_PROBE supported PASS')
    print(f'M44b panel ioctl boundary tests (unsupported + supported) PASS ({accel})', flush=True)


def run_prompt_case(system, enrolled, out, accel, mode, marker_log):
    (out / 'base').mkdir(parents=True)
    base_disk = boot_image(system, enrolled, out / 'base', installed_mode=True)
    disk = patch_desktop_arg(base_disk, out, mode)
    with Guest(4, mode, root=out, system_image=disk, graphics=False, keyboards=1,
               extra_devices=('virtio-mouse-pci,id=mouse,display=display0',),
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait('DG2 backlight: M44b simulated panel active')
        guest.wait('GRAPHICS registered /dev/graphics-firmware')
        sign_in_display0(guest, *OWNER, 1000, 1)
        guest.wait('desktop-shell: started', timeout=30)
        # Close Welcome if present and launch Terminal via Super search.
        time.sleep(1.0)
        guest.key('alt', True, display=0)
        guest.tap('f4', display=0)
        guest.key('alt', False, display=0)
        time.sleep(0.3)
        guest.tap('meta_l', display=0)
        time.sleep(0.4)
        type_text(guest, 'terminal\n', display=0)
        base = f'/home/{OWNER[0]}'
        time.sleep(1.0)
        type_text(guest, 'write ~/m44b-term-ready ok\n', display=0)
        wait_file(guest, disk, out, base + '/m44b-term-ready', b'ok')

        # Trigger an authorization prompt with lock_on_lid_close enabled (default).
        type_text(
            guest,
            'runas --forget && runas Administrator /bin/write /tmp/nope bad '
            '&& write ~/m44b-runas-status ran || write ~/m44b-runas-status canceled\n',
            display=0,
        )
        guest.wait(PROMPT_READY)
        if mode in ('m44b-lid-before', 'm44b-missing-baseline'):
            guest.wait(marker_log)
        # Cancel the prompt.
        guest.tap('esc', display=0)
        if mode in ('m44b-lid-after', 'm44b-lid-read-fail'):
            guest.wait(marker_log)
        guest.wait(LOCKED)
        # First visible frame after prompt completion must be the lock screen, never the desktop.
        assert guest.text().count(PRESENTED) == 0, (
            f'desktop frame presented before owner unlock in {mode}!\n' + guest.text()[-2000:]
        )
        see_display0(guest, f'{mode}-lock-first', lock_visible)

        # Send probe input while locked; it must go to the lock greeter, never the desktop Terminal.
        type_text(guest, 'write ~/m44b-leaked leaked\n', display=0)
        guest.wait('M44B: lid toggled during lock')
        time.sleep(0.4)
        type_text(guest, OWNER[1] + '\n', display=0)
        guest.wait(UNLOCKED)
        guest.wait(PRESENTED, count=1)

        # Verify completed owner unlock does not re-lock even though lid toggled during lock.
        time.sleep(0.6)
        assert guest.text().count(LOCKED) == 1
        assert guest.text().count(PRESENTED) == 1

        # Verify no pre-unlock input leaked to Terminal, and Terminal now receives input.
        type_text(
            guest,
            'test -f ~/m44b-leaked && write ~/m44b-check leaked || write ~/m44b-check clean\n',
            display=0,
        )
        data = wait_file(guest, disk, out, base + '/m44b-check', b'clean')
        assert read_file(data, base + '/m44b-runas-status') == b'canceled'

        # Now disable lock_on_lid_close and verify prompt completion resumes desktop directly.
        if mode == 'm44b-lid-before':
            type_text(
                guest,
                'write ~/etc/power.jsonc \'{"lock_on_lid_close":false}\'\n',
                display=0,
            )
            wait_file(guest, disk, out, base + '/etc/power.jsonc', b'{"lock_on_lid_close":false}')
            type_text(
                guest,
                'runas --forget && runas Administrator /bin/write /tmp/nope bad '
                '&& write ~/m44b-disabled-status ran || write ~/m44b-disabled-status canceled\n',
                display=0,
            )
            guest.wait(PROMPT_READY, count=2)
            guest.wait(marker_log, count=2)
            guest.tap('esc', display=0)
            guest.wait(PRESENTED, count=2)
            assert guest.text().count(LOCKED) == 1
            type_text(guest, 'write ~/m44b-disabled-input ok\n', display=0)
            wait_file(guest, disk, out, base + '/m44b-disabled-input', b'ok')
    print(f'M44b prompt-completion lid-lock race ({mode}) PASS ({accel})', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='built with GULTALL_M44B_PANEL_TESTS=1')
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--accel', default='kvm', choices=('kvm', 'tcg'))
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True)
    qualify_ioctls(args.system.resolve(), out / 'ioctls', args.accel)
    run_prompt_case(
        args.system.resolve(),
        args.enrolled.resolve(),
        out / 'lid-before',
        args.accel,
        'm44b-lid-before',
        'M44B: lid toggled before prompt completion',
    )
    run_prompt_case(
        args.system.resolve(),
        args.enrolled.resolve(),
        out / 'lid-after',
        args.accel,
        'm44b-lid-after',
        'M44B: lid toggled after prompt completion',
    )
    run_prompt_case(
        args.system.resolve(),
        args.enrolled.resolve(),
        out / 'lid-read-fail',
        args.accel,
        'm44b-lid-read-fail',
        'M44B: simulated final lid report failure',
    )
    run_prompt_case(
        args.system.resolve(),
        args.enrolled.resolve(),
        out / 'missing-baseline',
        args.accel,
        'm44b-missing-baseline',
        'M44B: lid toggled with missing baseline',
    )
    print(f'M44b panel ioctl and prompt-completion lid-lock qualification PASS ({args.accel})')


if __name__ == '__main__':
    main()
