#!/usr/bin/env python3
"""Boot the normal kernel and exercise USB-root trust and persistence in QEMU."""
import boot_configuration
import argparse
from pathlib import Path
import re
import shutil
import subprocess
import time

import gultall
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m13a import type_text
from qualify_m25a import ROOT_OFFSET, digest, extract_root
from qualify_m26 import STORAGE_READY, arm_flush_error, once_flush_error, system_disk_stats

PROMPT = 'gultall:/ $ '
ROOT_BOOT = 'BOOT: starting /boot/init from system root'
USB_ROOT = 'USB: restricted VT-d block device ready'


def prepare(production, output, wrong_identity=False):
    output.mkdir(parents=True, exist_ok=False)
    image = output / 'system.img'
    shutil.copyfile(production, image)
    with image.open('rb') as stream:
        stream.seek(440)
        identity = int.from_bytes(stream.read(4), 'little')
    if not identity:
        raise ValueError('system image has no nonzero MBR identity')
    config = output / 'limine.conf'
    esp = f'{image}@@{OFFSET}'
    boot_configuration.extract_text(esp, config)
    original = config.read_text()
    setting = f'system-mbr-id={identity:08x}'
    if 'system-disk=auto' not in original or original.count(setting) != 1:
        raise ValueError('system image lacks its automatic root selector or matching identity')
    updated = gultall.set_limine_timeout(original, 0)
    if wrong_identity:
        different = 2 if identity == 1 else 1
        updated = updated.replace(setting, f'system-mbr-id={different:08x}', 1)
    config.write_text(updated)
    boot_configuration.store_text(esp, config)
    return image


def boot(root, name, image, accel, port=1, devices=(), superspeed_ports=4, blkdebug=None):
    options = ['-no-shutdown']
    for number, path in devices:
        drive = f'candidate{number}'
        options.extend(('-drive', f'if=none,id={drive},format=raw,file={path}',
                        '-device', f'usb-storage,bus=xhci.0,port={number},drive={drive}'))
    return Guest(4, name, root=root, system_image=image, ram=1024, accel=accel,
                 debug_exit=False, text_profile=True, system_usb=True, allow_reboot=True,
                 system_usb_port=port, system_usb_superspeed_ports=superspeed_ports,
                 system_blkdebug=blkdebug, extra_options=options)


def wait_for_log(guest, needle, timeout=60):
    # This check intentionally permits the expected boot panic.
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if needle in guest.text():
            return
        if guest.proc.poll() is not None:
            break
        time.sleep(.025)
    raise AssertionError(guest.text()[-2000:])


def command(guest, line, prompt=PROMPT):
    before = guest.text()
    type_text(guest, line + '\n')
    guest.wait(prompt, count=before.count(prompt) + 1)
    return guest.text()[len(before):].replace('\x18\x1b[0m\x1b[?25h', '')


def shell_ready(guest, count=1, prompts=1):
    guest.wait(USB_ROOT, count=count, timeout=65)
    guest.wait(ROOT_BOOT, count=count)
    guest.wait(PROMPT, count=prompts)
    assert 'OS VERSION: Milestone 27' in guest.text()


def require_power_event(guest, event, state):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if guest.qmp('query-status')['status'] == state and event in guest.power_events:
            return
        time.sleep(.05)
    raise AssertionError(f'Expected {event!r}, observed {guest.power_events!r}')


def persistence(production, root, accel):
    output = root / 'persistence'
    image = prepare(production, output)
    # Probe a wrong disk first, then release and reopen the matching slot
    # after checking the final candidate for a duplicate ID.
    devices = []
    for port in (1, 3):
        path = output / f'other-{port}.img'
        path.write_bytes(bytes(1024 * 1024))
        devices.append((port, path))
    guest = boot(output, 'initial', image, accel, port=2, devices=devices)
    try:
        shell_ready(guest)
        assert guest.text().count('USB: system image identity mismatch on root port ') == 2
        selected = re.search(r'USB: selected root port (\d+)', guest.text())
        assert selected
        wrong = re.findall(r'USB: system image identity mismatch on root port (\d+)', guest.text())
        assert [int(port) for port in wrong] == sorted(map(int, wrong))
        assert int(wrong[0]) < int(selected[1]) < int(wrong[1])
        assert guest.text().count(f'Bulk-Only Storage interface on root port {selected[1]}') == 2
        records = command(guest, 'cat /dev/klog')
        assert '\n0\n' in command(guest, 'echo $?')
        pattern = r'^\[ *([0-9]+\.[0-9]{6})\] (.+)$'
        snapshot = re.findall(pattern, records, re.MULTILINE)
        assert snapshot == re.findall(pattern, command(guest, 'dmesg'), re.MULTILINE)
        times = [float(time) for time, _ in snapshot]
        assert times and times[0] == 0 and times == sorted(times), snapshot
        messages = [message for _, message in snapshot]
        events = ('BOOT 1:', 'OS VERSION: Milestone 27', 'BOOT 7:',
                  'Boot clock initialized', USB_ROOT, 'VFS devices mounted',
                  'ext4: mounted system root', ROOT_BOOT)
        positions = [next(i for i, line in enumerate(messages) if line.startswith(event))
                     for event in events]
        assert positions == sorted(positions), snapshot
        assert not any(' physical=' in line or ' virtual=' in line or
                       line.startswith('STARTUP init') for line in messages), snapshot
        command(guest, 'write /usb-reboot before-reboot')
        assert 'before-reboot' in command(guest, 'cat /usb-reboot')
        prompts = guest.text().count(PROMPT)
        type_text(guest, 'reboot\n')
        shell_ready(guest, count=2, prompts=prompts + 1)
        require_power_event(guest, ('RESET', 'guest-reset'), 'running')
        assert 'before-reboot' in command(guest, 'cat /usb-reboot')
        command(guest, 'write /usb-shutdown before-shutdown')
        type_text(guest, 'shutdown')
        guest.key('ret', True, delay=0)
        require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')
        assert guest.text().count(STORAGE_READY) == 2
    finally:
        guest.close()
    assert all(path.read_bytes() == bytes(1024 * 1024) for _, path in devices)
    # Power back on with the same disk on a USB2-only connector.
    guest = boot(output, 'after-power-off', image, accel, port=3, superspeed_ports=1)
    try:
        shell_ready(guest)
        assert f'USB: selected root port {selected[1]}' not in guest.text()
        assert 'before-reboot' in command(guest, 'cat /usb-reboot')
        assert 'before-shutdown' in command(guest, 'cat /usb-shutdown')
    finally:
        guest.close()
    volume = extract_root(image)
    for name, expected in (('usb-reboot', b'before-reboot'), ('usb-shutdown', b'before-shutdown')):
        saved = subprocess.check_output(['debugfs', '-R', f'cat /{name}', volume],
                                        stderr=subprocess.DEVNULL)
        assert saved == expected
    print(f'{accel}: USB root, klog, reboot, shutdown and ext4 readback PASS', flush=True)


def wrong_identity(production, root, accel):
    for transport in ('usb', 'virtio'):
        output = root / f'wrong-identity-{transport}'
        image = prepare(production, output, wrong_identity=True)
        before = digest(image, ROOT_OFFSET)
        guest = (boot(output, 'rejected', image, accel) if transport == 'usb' else
                 Guest(4, 'rejected', root=output, system_image=image, ram=1024,
                       accel=accel, debug_exit=False, graphics=True))
        try:
            if transport == 'usb':
                wait_for_log(guest, 'system boot disk unavailable')
                assert 'USB: system image identity mismatch on root port' in guest.text()
            else:
                wait_for_log(guest, 'system root mount failed: Io')
                assert 'block: system image identity mismatch' in guest.text()
            assert ROOT_BOOT not in guest.text()
        finally:
            guest.close()
        assert digest(image, ROOT_OFFSET) == before
        print(f'{accel}: wrong {transport} identity rejected with ext4 bytes unchanged PASS', flush=True)


def duplicate_identity(production, root, accel):
    output = root / 'duplicate-identity'
    image = prepare(production, output)
    duplicate = output / 'other.img'
    shutil.copyfile(image, duplicate)
    before = digest(image, ROOT_OFFSET)
    guest = boot(output, 'rejected', image, accel, port=2, devices=((1, duplicate),))
    try:
        wait_for_log(guest, 'system boot disk unavailable')
        assert 'USB: multiple devices match the system image identity' in guest.text()
        assert ROOT_BOOT not in guest.text()
    finally:
        guest.close()
    assert digest(image, ROOT_OFFSET) == digest(duplicate, ROOT_OFFSET) == before
    print(f'{accel}: duplicate USB identity rejected with both ext4 volumes unchanged PASS', flush=True)


def flush_recovery(production, root, accel):
    output = root / 'flush-recovery'
    image = prepare(production, output)
    config = output / 'inject.conf'
    once_flush_error(config)
    guest = boot(output, 'initial', image, accel, blkdebug=config)
    try:
        shell_ready(guest)
        arm_flush_error(guest, image)
        result = command(guest, 'shutdown')
        assert 'shutdown: power transition failed: error -5' in result, result
        assert guest.qmp('query-status')['running']
        assert not guest.power_events and STORAGE_READY not in guest.text()
        assert system_disk_stats(guest)['failed_flush_operations'] == 1
        result = command(guest, 'write /after-flush-error available')
        assert '\n0\n' in command(guest, 'echo $?'), result
        result = command(guest, 'cat /after-flush-error')
        assert '\navailable\n' in result, result
        assert '\n0\n' in command(guest, 'echo $?')
        type_text(guest, 'shutdown')
        guest.key('ret', True, delay=0)
        require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')
        assert guest.power_events == [('SHUTDOWN', 'guest-shutdown')]
        assert guest.text().count(STORAGE_READY) == 1
        assert system_disk_stats(guest)['failed_flush_operations'] == 1
    finally:
        guest.close()
    guest = boot(output, 'after-retry', image, accel)
    try:
        shell_ready(guest)
        assert '\navailable\n' in command(guest, 'cat /after-flush-error')
    finally:
        guest.close()
    volume = extract_root(image)
    assert subprocess.check_output(['debugfs', '-R', 'cat /after-flush-error', volume],
                                   stderr=subprocess.DEVNULL) == b'available'
    print(f'{accel}: one USB flush error, usable root, shutdown retry and ext4 readback PASS',
          flush=True)


def transport_loss(production, root, accel):
    output = root / 'transport-loss'
    image = prepare(production, output)
    guest = boot(output, 'disconnected', image, accel)
    try:
        shell_ready(guest)
        guest.qmp('device_del', {'id': 'system-usb'})
        result = command(guest, 'cat /etc/version.jsonc')
        assert 'error -5' in result, result
        assert 'USB storage transport failed:' in result, result
        assert 'controller stop: Ok(())' in result, result
        result = command(guest, 'cat /etc/version.jsonc')
        assert 'error -5' in result, result
        assert guest.text().count('USB storage transport failed') == 1
        assert guest.qmp('query-status')['running']
        assert not guest.power_events
    finally:
        guest.close()
    print(f'{accel}: USB removal fails I/O and retires the transport once PASS', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'gultall-system.img')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm27-usb-root')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--faults-only', action='store_true')
    args = parser.parse_args()
    output = args.output.resolve()
    if not args.faults_only:
        wrong_identity(args.image, output, args.accel)
        duplicate_identity(args.image, output, args.accel)
        persistence(args.image, output, args.accel)
    flush_recovery(args.image, output, args.accel)
    transport_loss(args.image, output, args.accel)
