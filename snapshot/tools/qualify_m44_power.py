#!/usr/bin/env python3
"""Exercise runtime battery/AC queries and committed S5 in a KVM USB guest."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

from m36_launcher import launcher
from qualify_m11c import Guest
from qualify_m16 import pixel
from qualify_m13a import type_text
from qualify_m19b import PROMPT, type_text as desktop_text
from qualify_m27_s5 import make_ecdt
from qualify_m27_usb_root import require_power_event
from qualify_m31b import Console, recovery_copy
from qualify_m32a_greeter import credentials
from qualify_m32a_power import DESKTOP, GREETER, expect_off, expect_reset
from qualify_m34d import LOCKED, UNLOCKED, lock_visible, see_actions
from qualify_m40b_status import choose


def await_sample(console, charge, ac, critical, measure_battery=False):
    expected = dict(version=2, charge_percent=charge, ac_connected=ac,
                    battery_critical=critical, panel_brightness=None, lid_close_sequence=None)
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        for line in console.command('cat /sys/power').splitlines():
            if line.startswith('{') and json.loads(line) == expected:
                if measure_battery:
                    remaining = {75: 37500, 7: 3500, None: None}[charge]
                    for reading in console.command('cat /sys/battery').splitlines():
                        if not reading.startswith('{'):
                            continue
                        report = json.loads(reading)
                        sampled_at = report.pop('sampled_at_ns')
                        expected_battery = dict(version=1, ac_connected=ac, unit='mWh',
                                                remaining=remaining, last_full=50000,
                                                present=True, charge_percent=charge,
                                                state='charging' if ac else 'discharging',
                                                rate=5000, voltage_mv=11000)
                        if all(key in report and report[key] == value
                               for key, value in expected_battery.items()):
                            assert isinstance(sampled_at, int) and sampled_at > 0
                            return
                    continue
                return
        time.sleep(0.3)
    raise AssertionError(f'Power report did not reach {expected}')


def desktop_case(system, root, iasl, ecdt):
    image = root / 'desktop.img'
    shutil.copyfile(system, image)
    source = Path(__file__).with_name('fixtures') / 'm44-power.asl'
    prefix = root / 'm44-desktop'
    subprocess.run([iasl, '-D', 'GULTALL_M44_DESKTOP', '-p', prefix, source], check=True)
    with Guest(4, 'desktop', root=root, system_image=image, graphics=True,
               graphics_size=(800, 600), ram=1024, accel='kvm', debug_exit=False,
               allow_reboot=True, extra_options=('-acpitable', f'file={ecdt}',
                   '-acpitable', f'file={prefix.with_suffix(".aml")}', '-no-shutdown')) as guest:
        def sign_in(count):
            # The live image may admit its public test account automatically.
            deadline = time.monotonic() + 35
            while guest.text().count(DESKTOP) < count:
                if guest.text().count(GREETER) >= count:
                    credentials(guest, 'user', 'password')
                    break
                if time.monotonic() >= deadline:
                    raise AssertionError(guest.text()[-2500:])
                time.sleep(0.2)
            guest.wait(DESKTOP, count=count)
        sign_in(1)
        screen = launcher(guest)
        def colors(im, start, end):
            return (pixel(im, x, y) for x in range(screen.width + start, screen.width + end)
                    for y in range(screen.top + 5, screen.height - 5))

        def plug(im):
            return any(b > 140 and b > r + 45 and g > 95 for r, g, b in colors(im, -146, -139))

        def green(im):
            return any(g > 145 and g > r + 45 and g > b + 45 for r, g, b in colors(im, -171, -146))

        def amber(im):
            return any(r > 160 and g > 85 and r > b + 80 for r, g, b in colors(im, -171, -146))

        screen.see('ac-battery-tray', lambda im: plug(im) and green(im))
        screen.see('battery-tray', lambda im: green(im) and not plug(im))
        screen.see('low-battery-tray', lambda im: amber(im) and not plug(im))
        screen.see('unknown-charge-tray', lambda im: plug(im) and not green(im) and not amber(im))
        guest.qmp('system_powerdown')
        guest.wait('ACPI power button delivered')
        see_actions(screen, 'physical-power-button')
        screen.key('esc')
        assert guest.qmp('query-status')['running'] and not guest.power_events

        guest.qmp('system_powerdown')
        guest.wait('ACPI power button delivered', count=2)
        see_actions(screen, 'physical-power-button-after-cancel')
        screen.key('ret')
        guest.wait(LOCKED)
        screen.see('lock-before-power-button', lock_visible)
        guest.qmp('system_powerdown')
        guest.wait('ACPI power button delivered', count=3)
        screen.see('lock-after-power-button', lock_visible)
        assert UNLOCKED not in guest.text() and not guest.power_events
        desktop_text(guest, 'password\n')
        guest.wait(UNLOCKED)

        choose(screen, 3)
        expect_reset(guest, 'BOOT 1: kernel entry', 2)
        sign_in(2)
        screen = launcher(guest)
        choose(screen, 2)
        expect_off(guest)
    print('M44 graphical tray, power-button cancellation, locked session and session power PASS (KVM)')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='built with GULTALL_M27_S5_TESTS=1')
    parser.add_argument('output', type=Path)
    parser.add_argument('--iasl', default='iasl')
    parser.add_argument('--desktop', action='store_true')
    parser.add_argument('--measure-battery', action='store_true',
                        help='also check raw capacity in /sys/battery (M44c)')
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True)
    image = recovery_copy(args.system, root)
    tables = [root / 'ecdt.bin']
    make_ecdt(tables[0])
    for name in ('m27-s5', 'm44-power'):
        source = Path(__file__).with_name('fixtures') / f'{name}.asl'
        prefix = root / name
        subprocess.run([args.iasl, '-p', prefix, source], check=True)
        tables.append(prefix.with_suffix('.aml'))

    options = tuple(item for table in tables for item in ('-acpitable', f'file={table}'))
    with Guest(4, 'power', root=root, system_image=image, ram=1024,
               accel='kvm', debug_exit=False, text_profile=True,
               system_usb=True, extra_options=(*options, '-no-shutdown')) as guest:
        guest.wait('USB: device-scoped VT-d block device ready')
        guest.wait('init: starting console recovery shell')
        guest.wait(PROMPT)
        assert 'ACPI power: S5=true reset=true' in guest.text()
        shell = Console(guest)
        await_sample(shell, 75, True, False, args.measure_battery)
        assert 'ACPI runtime rejected SystemMemory write, width=8' in guest.text()
        guest.wait('ACPI SCI configured')
        guest.qmp('system_powerdown')
        guest.wait('ACPI power button delivered')
        assert guest.qmp('query-status')['running']
        await_sample(shell, 7, False, True, args.measure_battery)
        await_sample(shell, None, True, False, args.measure_battery)
        type_text(guest, 'shutdown')
        guest.key('ret', True, delay=0)
        guest.wait('power: services retired and native storage flushed')
        guest.wait('power: firmware prepared S5')
        require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')
    print('M44 guest battery, AC, SCI button and USB S5 PASS (KVM)', flush=True)
    if args.desktop:
        desktop_case(args.system, root, args.iasl, tables[0])


if __name__ == '__main__':
    main()
