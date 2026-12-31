#!/usr/bin/env python3
"""Exercise committed AML preparation with an emulated M27 USB root."""
import argparse
from pathlib import Path
import struct
import subprocess
import time

from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m25a import extract_root
from qualify_m27_usb_root import command, prepare, require_power_event, shell_ready


def make_ecdt(path):
    body = (struct.pack('<BBBBQ', 1, 8, 0, 1, 0x66)
            + struct.pack('<BBBBQ', 1, 8, 0, 1, 0x62)
            + struct.pack('<IB', 0, 0x6e) + b'\\_SB.PC00.LPCB.EC\0')
    table = bytearray(struct.pack('<4sIBB6s8sI4sI', b'ECDT', 36 + len(body),
                                  1, 0, b'GULTALL ', b'M27S5   ', 1, b'PGOS', 1) + body)
    table[9] = -sum(table) & 255
    path.write_bytes(table)


def exercise(image, root, ecdt, ssdt, scenario):
    guest = Guest(4, scenario, root=root, system_image=image,
                  ram=1024, accel='kvm', debug_exit=False, text_profile=True,
                  system_usb=True,
                  extra_options=('-acpitable', f'file={ecdt}',
                                 '-acpitable', f'file={ssdt}', '-no-shutdown'))
    try:
        shell_ready(guest)
        assert 'ACPI power: S5=true reset=true' in guest.text()
        if scenario == 'debug-ram':
            assert 'ACPI debug buffer unavailable: Invalid' in guest.text()
        command(guest, 'write /m27-s5-note before-aml')
        started = time.monotonic()
        type_text(guest, 'shutdown')
        guest.key('ret', True, delay=0)
        guest.wait('power: services retired and native storage flushed')
        if scenario != 'normal':
            status = {'gpio-denied': '0x1009', 'gpio-readonly': '0x1009',
                      'ecam-denied': '0xf', 'debug-denied': '0x1009',
                      'debug-ram': '0x1009'}.get(scenario, '0x11')
            guest.wait(f'Power transition firmware preparation failed: ACPICA status {status}',
                       timeout=21)
            assert time.monotonic() - started < 22 and not guest.power_events
            assert 'power: firmware prepared S5' not in guest.text()
            if scenario == 'ec-timeout':
                assert 'S5 AML access failed: space=0x3 address=0x0 width=8' in guest.text()
            if scenario == 'gpio-denied':
                assert 'S5 AML access failed: space=0x0 address=0xf7001000 width=8' in guest.text()
            if scenario == 'gpio-readonly':
                assert 'S5 AML access failed: space=0x0 address=0xf7002000 width=8' in guest.text()
            if scenario == 'ecam-denied':
                assert 'S5 AML access failed: space=0x2 address=0xe0000000 width=16' in guest.text()
            if scenario == 'debug-denied':
                assert 'S5 AML access failed: space=0x0 address=0xf7020000 width=8' in guest.text()
            if scenario == 'debug-ram':
                assert 'S5 AML access failed: space=0x0 address=0x100001f width=8' in guest.text()
        else:
            guest.wait('power: firmware prepared S5')
            require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')
    finally:
        guest.close()
    volume = extract_root(image)
    contents = subprocess.check_output(['debugfs', '-R', 'cat /m27-s5-note', volume],
                                       stderr=subprocess.DEVNULL)
    assert contents == b'before-aml'
    print(f'KVM: committed S5 {scenario} and durable file PASS')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, required=True,
                        help='system image built with GULTALL_M27_S5_TESTS=1')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--iasl', default='iasl')
    args = parser.parse_args()
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=False)
    ecdt = root / 'ecdt.bin'
    make_ecdt(ecdt)
    source = Path(__file__).with_name('fixtures') / 'm27-s5.asl'
    for scenario, define in (('normal', None), ('aml-timeout', 'GULTALL_STALL'),
                             ('ec-timeout', 'GULTALL_EC_TIMEOUT'),
                             ('gpio-denied', 'GULTALL_GPIO_DENIED'),
                             ('gpio-readonly', 'GULTALL_GPIO_READONLY'),
                             ('ecam-denied', 'GULTALL_ECAM_DENIED'),
                             ('debug-denied', 'GULTALL_DEBUG_DENIED'),
                             ('debug-ram', 'GULTALL_DEBUG_RAM')):
        mode = root / scenario
        image = prepare(args.image, mode)
        prefix = mode / 's5'
        defines = ['-D', define] if define else []
        subprocess.run([args.iasl, *defines, '-p', prefix, source], check=True)
        exercise(image, mode, ecdt, prefix.with_suffix('.aml'), scenario)
