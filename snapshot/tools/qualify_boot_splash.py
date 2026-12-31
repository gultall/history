#!/usr/bin/env python3
"""Exercise startup decisions and panic output on disposable system images."""
import argparse
from pathlib import Path
import shutil
import subprocess
import time

import disk_layout
from qualify_m11c import Guest
from qualify_m12c import has_console_text, wait
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m35 import escape_hint
from qualify_m45a_recovery_mount import installed_recovery
from splash_pixels import Splash


def without_init(system, output):
    disk = output / 'panic.img'
    shutil.copyfile(system, disk)
    root = layout(disk).parts[1]
    fs = disk_layout.extract_partition(disk, root, output / 'panic.ext4')
    subprocess.run(['debugfs', '-w', '-R', 'rm /bin/init', fs], check=True)
    replace_partition(disk, root, fs)
    return disk


def check_panic(guest, keyboard):
    wait(guest, 'PANIC_TRACE_END', expected_fatal=True)
    assert 'system /bin/init unavailable' in guest.text()
    # Serial diagnostics precede the final framebuffer stores.
    until = time.monotonic() + 15
    while True:
        capture = guest.capture('panic')
        try:
            if keyboard:
                panel = Splash(capture)
                panel.label('Kernel panic', 836, 505, 32)
                panel.label('system /bin/init unavailable: Invalid', 836, 563, 30)
                panel.label('Force restart using the power or reset button.', 836, 622, 30)
                assert not escape_hint(panel)
            else:
                assert has_console_text(capture, 'system /bin/init unavailable')
                assert has_console_text(capture, 'Force restart')
            return
        except AssertionError:
            if time.monotonic() >= until:
                raise
            time.sleep(.1)


def check_failure(guest, case):
    reason = 'Could not mount the data volume'
    if case == 'no-keyboard':
        guest.wait('SPLASH complete: textual console active')
        assert has_console_text(guest.capture('details'), reason)
        assert 'Startup stopped: [R]' not in guest.text()
        return
    guest.wait('Startup stopped: [R]')
    panel = Splash(guest.capture('failure'))
    panel.artwork()
    panel.label(reason, 836, 563, 30)
    panel.label('[R] Recovery shell        [X] Reboot and retry', 836, 622, 30)
    assert escape_hint(panel)
    if case == 'reboot':
        guest.tap('x')
        guest.wait('SPLASH ready:', count=2)
        return
    if case == 'details':
        guest.tap('esc')
        guest.wait('SPLASH details: Escape pressed')
        assert has_console_text(guest.capture('details'), reason)
    guest.tap('r')
    guest.wait('init: starting console recovery shell')
    guest.wait('gultall:/ $ ')
    guest.type('echo recovered\n', delay=.04)
    guest.wait('recovered', count=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    recovery = installed_recovery(args.system.resolve(), output)
    panic = without_init(args.system.resolve(), output)
    for case in ('recovery', 'details', 'reboot', 'no-keyboard', 'panic', 'panic-no-keyboard'):
        keyboard = not case.endswith('no-keyboard')
        image = panic if case.startswith('panic') else recovery
        with Guest(2, case, root=output, keyboards=int(keyboard), ram=1024, system_image=image,
                   debug_exit=False, allow_reboot=True, extra_options=['-snapshot'],
                   accel=args.accel) as guest:
            if case.startswith('panic'):
                check_panic(guest, keyboard)
            else:
                check_failure(guest, case)
        print(f'{case} passed', flush=True)


if __name__ == '__main__':
    main()
