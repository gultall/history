#!/usr/bin/env python3
"""Qualify desktop lock state and optionally real PS/2 command ACKs in QEMU."""
import argparse
from pathlib import Path
import subprocess
import time

from qualify_m11c import Guest, framebuffer_lines
from qualify_m19b import type_text
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import sign_in
from qualify_m34a import Launcher, ICONS, replace_partition
from qualify_m34d import data_snapshot, read_file
from qualify_m36a import ALICE, close_welcome
from qualify_m36b import active
from gultall import acl_value
from qualify_m30a import layout


def terminal(screen, name, previous=None):
    row = screen.search('terminal', ICONS['terminal'], f'{name}-search')
    screen.click(260, row + 12)
    screen.move(786, screen.top - 20)
    frame = screen.see(name, lambda im: active(im) is not None and active(im) != previous)
    x, y = active(frame)
    screen.see(f'{name}-shell-ready', lambda im: sum(
        byte != 0 for byte in region(im, x + 6, y + 28, 300, 100)) > 300)
    return x, y


def wait_file(disk, output, guest, filename, expected):
    deadline = time.monotonic() + 12
    observed = None
    while time.monotonic() < deadline:
        state = data_snapshot(disk, output, 'lock-marker-snapshot.img', guest)
        observed = read_file(state, filename, missing_ok=True)
        if observed == expected:
            return
        time.sleep(.3)
    guest.capture(f'{filename}-failed', display=1)
    raise AssertionError(f'{filename} contained {observed!r}, expected {expected!r}')


def install_probe(disk, output, program):
    # The test executable makes real guest syscalls. Use a disposable root so
    # the distributed system image does not ship the qualification payload.
    fixture = output / 'root.img'
    binary = output / 'terminal-probe.elf'
    binary.write_bytes(program.read_bytes())
    directory_acl = output / 'test-directory.acl'
    directory_acl.write_bytes(acl_value(True, 0o755))
    file_acl = output / 'test-executable.acl'
    file_acl.write_bytes(acl_value(False, 0o755))
    manifest = output / 'install-probe.debugfs'
    manifest.write_text(
        'mkdir /tests\n'
        f'ea_set -f "{directory_acl}" /tests trusted.gultall.acl\n'
        f'write "{binary}" /tests/terminal_probe\n'
        'set_inode_field /tests/terminal_probe mode 0100755\n'
        f'ea_set -f "{file_acl}" /tests/terminal_probe trusted.gultall.acl\n')
    result = subprocess.run(['debugfs', '-w', '-f', manifest, fixture],
                            capture_output=True, text=True, check=True)
    assert 'Allocated inode:' in result.stdout, result
    replace_partition(disk, layout(disk).parts[1], fixture)


def run(system, enrolled, output, accel, led_trace, host_probe):
    output.mkdir(parents=True, exist_ok=False)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    if host_probe:
        install_probe(disk, output, host_probe.resolve())
    with Guest(4, 'desktop', root=output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=accel, graphics_size=(800, 600), ps2_only=True) as guest:
        sign_in(guest, *ALICE, 1001, 1)
        screen = Launcher(guest, find_row=True)
        close_welcome(guest, screen, 'welcome')
        first = terminal(screen, 'first-terminal')
        if led_trace:
            guest.wait('I8042 LED ACK mask=0')
        type_text(guest, 'write /home/alice/m36b-lock-first ')
        guest.key('caps_lock', True)
        if led_trace:
            guest.wait('I8042 LED ACK mask=2')
            before = guest.text().count('I8042 LED ACK')
        for _ in range(4):
            guest.key('caps_lock', True, delay=.08)
        if led_trace:
            assert guest.text().count('I8042 LED ACK') == before
        guest.key('caps_lock', False)
        screen.key('a')
        screen.chord('shift', 'a')
        screen.key('num_lock')
        if led_trace:
            guest.wait('I8042 LED ACK mask=3')
        screen.key('kp_7')
        screen.key('ret')
        wait_file(disk, output, guest, 'm36b-lock-first', b'Aa7')

        second = terminal(screen, 'second-terminal', first)
        # Shift + a letter with Caps Lock on supplies lower-case command bytes.
        type_text(guest, 'WRITE /HOME/ALICE/M36B-LOCK-SECOND ')
        screen.key('b')
        screen.key('kp_8')
        screen.key('ret')
        wait_file(disk, output, guest, 'm36b-lock-second', b'B8')

        screen.chord('alt', 'tab')
        screen.see('first-terminal-restored', lambda im: active(im) == first)
        screen.key('caps_lock')
        if led_trace:
            guest.wait('I8042 LED ACK mask=1')
        type_text(guest, 'write /home/alice/m36b-lock-return ')
        screen.key('c')
        screen.key('kp_9')
        screen.key('ret')
        wait_file(disk, output, guest, 'm36b-lock-return', b'c9')
        screen.key('num_lock')
        if led_trace:
            guest.wait('I8042 LED ACK mask=0', count=2)

        screen.chord('alt', 'tab')
        screen.see('second-terminal-restored', lambda im: active(im) == second)
        type_text(guest, 'write /home/alice/m36b-lock-off ')
        screen.key('d')
        screen.key('kp_7')  # Inactive numeric lock must not type a digit.
        screen.key('ret')
        wait_file(disk, output, guest, 'm36b-lock-off', b'd')

        if host_probe:
            type_text(guest, '/tests/terminal_probe host && write /home/alice/m36b-host-pass passed\n')
            wait_file(disk, output, guest, 'm36b-host-pass', b'passed')
        if led_trace:
            masks = [line.rsplit('=', 1)[1] for line in guest.text().splitlines()
                     if 'I8042 LED ACK mask=' in line]
            assert masks[-4:] == ['2', '3', '1', '0'], masks
            assert 'I8042 LED commands disabled' not in guest.text()
            print('i8042 acknowledged Caps, both locks, Num, and both off.')
    print(f'{accel}: two Terminal windows shared Caps and Num state across focus and new sessions.')


def text_console(system, enrolled, output, accel):
    output.mkdir(parents=True, exist_ok=False)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with Guest(4, 'text', root=output, graphics=False, ps2_only=True,
               system_image=disk, ram=1024, debug_exit=False, accel=accel) as guest:
        guest.wait('ready (US ASCII; observed state only)', timeout=45)
        guest.wait('I8042 LED ACK mask=0')
        type_text(guest, 'echo ', display=0)
        guest.key('caps_lock', True)
        guest.wait('I8042 LED ACK mask=2')
        for _ in range(4):
            guest.key('caps_lock', True)
        guest.key('caps_lock', False)
        guest.tap('a')
        guest.key('shift', True)
        guest.tap('a')
        guest.key('shift', False)
        guest.tap('num_lock')
        guest.wait('I8042 LED ACK mask=3')
        guest.tap('kp_7')
        guest.tap('ret')
        guest.wait('Aa7')
        guest.tap('caps_lock')
        guest.wait('I8042 LED ACK mask=1')
        guest.tap('num_lock')
        guest.wait('I8042 LED ACK mask=0', count=2)
        assert 'LED commands disabled' not in guest.text()
        assert 'Aa7' in framebuffer_lines(guest.capture('text-locks'))
    print(f'{accel}: text fallback preserved case, keypad, repeat policy and PS/2 LED output.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--led-trace', action='store_true')
    parser.add_argument('--host-probe', type=Path, help='built terminal_probe.elf to add to the guest fixture')
    parser.add_argument('--text', action='store_true', help='test installed text fallback using LED trace')
    args = parser.parse_args()
    paths = (args.system.resolve(), args.enrolled.resolve(), args.output.resolve())
    if args.text:
        text_console(*paths, args.accel)
    else:
        run(*paths, args.accel, args.led_trace, args.host_probe)


if __name__ == '__main__':
    main()
