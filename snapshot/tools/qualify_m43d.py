#!/usr/bin/env python3
"""Check SMBIOS reports and consumers on an enrolled QEMU desktop."""
import argparse
import json
from pathlib import Path
import subprocess
import time

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from m36_launcher import CASCADE_LEFT, MENU_SPACING, ROW
from qualify_m16 import button, mouse, pixel, read_ppm
from qualify_m32a_login import boot_image
from qualify_m32b import welcome
from qualify_m34a import artwork
from qualify_m37a_administrator import command
from qualify_m39a import read_file, wait_file
from qualify_m40b_clock_settings import open_settings
from qualify_m43a import APPS, BLUE, OWNER, active, click, search, terminal_ready, window
from qualify_m43b import (DIRECTORY, KEYBOARD, MOUSE, PANEL_ORDER, SYSTEM, applet, desktop,
                           directory, icons, launcher_points, open_entry)

SMBIOS = (
    '-smbios', 'type=0,vendor=Fixture Firmware,version=4.3.9,date=12/16/2026',
    '-smbios', 'type=1,manufacturer=LENOVO,product=21FAST01,version=ThinkPad Fixture,sku=FixtureSKU',
    '-smbios', 'type=3,manufacturer=Fixture',
)
EXPECTED = {
    'version': 2,
    'chassis_type': 1,
    'manufacturer': 'LENOVO',
    'product_name': '21FAST01',
    'product_version': 'ThinkPad Fixture',
    'product_sku': 'FixtureSKU',
    'firmware_vendor': 'Fixture Firmware',
    'firmware_version': '4.3.9',
    'firmware_date': '12/16/2026',
}


def fixture(guest, kernel, socket, case):
    """Change only the test VM's firmware handoff at the kernel entry breakpoint."""
    # The SysV kernel entry receives the read-only native handoff in RSI.
    # Change the handoff through the physical debug view when testing absence.
    script = guest.directory / 'fixture.gdb'
    script.write_text(f"""
set confirm off
target remote {socket}
hbreak *_start
continue
python
import gdb
vm = gdb.selected_inferior()
record = int(gdb.parse_and_eval('$rsi')) & ((1 << 64) - 1)
read = lambda address, length: bytes(vm.read_memory(address, length))
assert read(record, 8) == b'PDOSHND1'
physical = int.from_bytes(read(record + 24, 8), 'little')
entries = [int.from_bytes(read(record + offset, 8), 'little') for offset in (120, 128)]
assert any(entries)
gdb.execute('maintenance packet Qqemu.PhyMemMode:1')
if {case!r} == 'absent':
    vm.write_memory(physical + 120, bytes(16))
else:
    patched = set()
    for address, wide in zip(entries, (False, True)):
        if not address:
            continue
        prefix = read(address, 7)
        assert prefix.startswith(b'_SM3_' if wide else b'_SM_')
        header = bytearray(read(address, prefix[6 if wide else 5]))
        assert sum(header) % 256 == 0
        if {case!r} == 'truncated':
            if wide:
                header[12:16] = (3).to_bytes(4, 'little')
            else:
                header[22:24] = (3).to_bytes(2, 'little')
                header[21] = (header[21] - sum(header[16:31])) % 256
            checksum_offset = 5 if wide else 4
            header[checksum_offset] = (header[checksum_offset] - sum(header)) % 256
            vm.write_memory(address, header)
        else:
            offset, width = (16, 8) if wide else (24, 4)
            table = int.from_bytes(header[offset:offset + width], 'little')
            if table in patched:
                continue
            size_offset, size_width = (12, 4) if wide else (22, 2)
            size = int.from_bytes(header[size_offset:size_offset + size_width], 'little')
            data = read(table, size)
            cursor = 0
            while data[cursor] != 1:
                cursor = data.index(b'\\x00\\x00', cursor + data[cursor + 1]) + 2
            assert data[cursor + 1] > 6
            vm.write_memory(table + cursor + 6, bytes([255]))
            patched.add(table)
gdb.execute('maintenance packet Qqemu.PhyMemMode:0')
end
delete breakpoints
detach
""")
    with (guest.directory / 'fixture.log').open('wb') as log:
        subprocess.run(['gdb', '-nx', '-batch', '-x', script, kernel], stdout=log,
                       stderr=subprocess.STDOUT, check=True, timeout=45)


def check_menus(guest, screen, disk, output):
    entries = (*APPS, ('system-properties', SYSTEM), ('keyboard', KEYBOARD), ('mouse', MOUSE))
    screen.menu()
    for key in ('down', 'down', 'right'):
        screen.key(key)
    y = screen.main + 2 * MENU_SPACING + 2 * ROW + ROW // 2
    rim = bytes.fromhex('657995')
    screen.see('settings-keyboard-two-rows', lambda im:
               pixel(im, CASCADE_LEFT, y + ROW) == rim
               and pixel(im, CASCADE_LEFT, y + 2 * ROW) != rim)
    screen.key('ret')
    window(screen, 'directory-keyboard', DIRECTORY)
    screen.chord('alt', 'f4')
    origin = directory(screen)
    for index in PANEL_ORDER:
        name, samples = entries[index]
        open_entry(screen, origin, index, pointer=True)
        screen.see(f'menu-applet-{name}', lambda frame:
                   active(frame, DIRECTORY) != origin and active(frame, samples) is not None)
        screen.chord('alt', 'f4')
        screen.see('panel-retained', lambda frame: active(frame, DIRECTORY) == origin)
    screen.chord('alt', 'f4')

    excluded = [name for name, _ in entries if name != 'automatic-login-settings']
    excluded += ['automatic-login', 'control-panel']
    excluded_icons = [launcher_points(name) for name in excluded]
    welcome_icon = launcher_points('welcome')
    screen.menu()
    y = screen.main + 2 * MENU_SPACING + ROW + ROW // 2
    screen.move(175, y)
    frame = screen.see('programs-open', lambda im: pixel(im, CASCADE_LEFT, y) == rim)
    screen.move(CASCADE_LEFT + 65, y)
    icon_x = CASCADE_LEFT + 11
    welcome_y = None
    for page in range(100):
        for points in excluded_icons:
            assert not any(artwork(frame, icon_x, row, points) for row in range(screen.top - 24))
        welcome_y = next((row for row in range(screen.top - 24)
                          if artwork(frame, icon_x, row, welcome_icon)), None)
        previous = frame
        mouse(guest, button(True, 'wheel-down'), button(False, 'wheel-down'))
        time.sleep(.25)
        frame = read_ppm(guest.capture(f'programs-{page:02}', display=1))
        if frame == previous:
            break
    else:
        raise AssertionError('Programs did not reach its final page')
    assert welcome_y is not None, 'Welcome should be in Programs'
    screen.click(icon_x + 40, welcome_y + 12)
    welcome(guest, 'welcome-from-programs')
    screen.chord('alt', 'f4')

    screen.move(300, 195)
    mouse(guest, button(True, 'right'), button(False, 'right'))
    screen.see('desktop-context', lambda frame: pixel(frame, 320, 195) == bytes.fromhex('5c7492'))
    screen.click(370, 195 + 2 + 3 * 26 + 13)
    window(screen, 'appearance-from-desktop', APPS[0][1])
    screen.chord('alt', 'f4')
    open_settings(screen)
    screen.chord('alt', 'f4')
    icons(guest, screen, disk, output)


def qualify(args, case):
    output = args.output / case
    output.mkdir(parents=True)
    disk = boot_image(args.system, args.enrolled, output, installed_mode=True)
    socket = output / 'gdb'
    debug = ('-S', '-gdb', f'unix:{socket},server=on,wait=off') if case not in ('known', 'legacy', 'menus') else ()
    options = SMBIOS + debug
    if case == 'legacy':
        options += ('-machine', 'smbios-entry-point-type=32')
    with Guest(4, 'desktop', root=output, graphics=True, system_image=disk, ram=2048,
               debug_exit=False, accel=args.accel, graphics_size=(800, 600),
               extra_options=options) as guest:
        if debug:
            fixture(guest, args.kernel, socket, case)
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 43d', 181)
        screen = desktop(guest)
        if case == 'menus':
            check_menus(guest, screen, disk, output)
            print(f'{args.accel}: menus passed', flush=True)
            return
        origin = applet(screen, 6, 'system', SYSTEM)
        click(screen, origin, 211, 26)
        x, y = origin
        screen.see('computer', lambda frame: pixel(frame, x + 159, y + 21) == BLUE)
        screen.chord('alt', 'f4')
        screen.chord('alt', 'f4')
        search(screen, 'terminal')
        terminal_ready(screen, 'terminal')
        command(guest, 'cat /sys/hardware > ~/hardware.json && cat /sys/summary > ~/summary.json'
                       ' && fetch > ~/fetch.txt && write ~/m43d-witness ready')
        home = f'/home/{OWNER[0]}'
        snapshot = wait_file(guest, disk, output, home + '/m43d-witness', b'ready')
        for name in ('hardware.json', 'summary.json', 'fetch.txt'):
            (output / name).write_bytes(read_file(snapshot, home + '/' + name))
        expected = EXPECTED.copy()
        model, firmware = 'ThinkPad Fixture', expected['firmware_version']
        if case in ('absent', 'truncated'):
            expected = dict.fromkeys(expected)
            expected['version'] = 2
            model = firmware = 'Unavailable'
        if case == 'bad-index':
            expected['product_version'] = None
            model = expected['product_name']
        assert json.loads((output / 'hardware.json').read_text()) == expected
        assert json.loads((output / 'summary.json').read_text())['kernel_release'] == '0.43.4'
        fetch = (output / 'fetch.txt').read_text().splitlines()
        assert {f'Model: {model}', f'Firmware: {firmware}', 'Kernel: 0.43.4'} <= set(fetch)
        print(f'{args.accel}: {case} passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('system', 'enrolled', 'kernel', 'output'):
        parser.add_argument(name, type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    cases = ('known', 'legacy', 'absent', 'truncated', 'bad-index', 'menus')
    parser.add_argument('--case', choices=cases)
    args = parser.parse_args()
    for case in (args.case,) if args.case else cases:
        qualify(args, case)


if __name__ == '__main__':
    main()
