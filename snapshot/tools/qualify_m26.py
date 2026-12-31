#!/usr/bin/env python3
"""Exercise window admission and guest-issued power transitions on the system image."""
import argparse
from contextlib import contextmanager
from pathlib import Path
import shutil
import subprocess
import time

import gultall
from check_framebuffer import read_ppm
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel
from qualify_m18a import ACTIVE, MENU_HIGHLIGHT, Desktop
from qualify_m18b import task_centers
from qualify_m19b import A, PROMPT, type_text
from qualify_m19c import GRAY, bar
from qualify_m21 import EDITOR, thumb
from qualify_m25a import ESP_OFFSET, digest, terminal
from qualify_m25b import VERSION, native_partition, shell_observer, wait_for

STORAGE_READY = 'power: services retired and native storage flushed'
DESKTOP_READY = 'init: desktop ready'
SAVE = 'orderly power persistence'
REPLY_FAULT = 'init: injected power reply send fault'


@contextmanager
def boot(output, name, image, accel, cpus, block_debug=None):
    guest = Guest(cpus, name, root=output, system_image=image, graphics=True,
                  ram=1024, debug_exit=False, accel=accel, allow_reboot=True,
                  system_blkdebug=block_debug, extra_options=('-no-shutdown',))
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), VERSION, 181)
        guest.wait(DESKTOP_READY, timeout=60)
        assert f'OS VERSION: {VERSION}' in guest.text()
        yield guest, Desktop(guest)
    finally:
        guest.close()


def system_disk_stats(guest):
    return disk_stats(guest, 'system')


def disk_stats(guest, drive):
    return next(entry['stats'] for entry in guest.qmp('query-blockstats')
                if entry.get('device') == drive)


def launch_latency(output, production, accel):
    """Measure windows and usable content on the ordinary system image."""
    image = output / 'launch.img'
    shutil.copyfile(production, image)
    with boot(output, 'launch', image, accel, 4) as (guest, screen):
        # Use a request-count gate to avoid depending on host timer jitter.
        # A ceiling of one quarter of the stock counts detects read amplification.
        for row, program, title, baseline in (
            (0, 'terminal', (43, 45), 4189),
            (1, 'editor', (99, 101), 2090),
        ):
            screen.menu()
            screen.move(25, screen.app_y(row))
            mouse(guest, button(True), display=1)
            prior = system_disk_stats(guest)
            start = time.monotonic()
            mouse(guest, button(False), display=1)
            first_window = None
            reads = None

            def visible(frame):
                nonlocal first_window, reads
                if pixel(frame, *title) != ACTIVE:
                    return False
                if first_window is None:
                    first_window = time.monotonic() - start
                    reads = system_disk_stats(guest)['rd_operations'] - prior['rd_operations']
                if program == 'terminal':
                    return bar(frame, A, len(PROMPT), 2, GRAY)
                return bool(thumb(frame, EDITOR, 216))

            screen.see(f'{program}-usable', visible)
            usable = time.monotonic() - start
            assert 0 < reads <= baseline // 4, (program, reads, baseline)
            print(f'{program}: first window {first_window*1000:.1f} ms, '
                  f'usable {usable*1000:.1f} ms, {reads} block reads PASS', flush=True)


def select_power(screen, operation):
    screen.menu()
    screen.click(70, screen.height - (67 if operation == 'shutdown' else 42))


def window_capacity(output, production, accel):
    image = output / 'capacity.img'
    shutil.copyfile(production, image)
    with boot(output, 'capacity', image, accel, 4) as (guest, screen):
        def launch(row, count, capture):
            screen.menu()
            screen.click(25, screen.app_y(row))
            return screen.see(capture, lambda frame: len(task_centers(frame)) == count)

        # These 32 Terminal surfaces alone exceed the former 16 MiB image
        # allowance (512 x 260 x 4 bytes each). Include the other app types
        # and cross the next workspace growth boundary with live clients.
        rows = [0, 1, 2, 3] + [0] * 31 + [3]
        for count, row in enumerate(rows, 1):
            frame = launch(row, count, f'windows-{count}')
        count = len(rows)
        first, *_, last = task_centers(frame)
        task_y = screen.height - 15
        screen.click(first, task_y)
        screen.check('first-terminal-active', (first, screen.height - 25, MENU_HIGHLIGHT))
        shell_observer(guest, screen)('first-terminal-usable', 'echo capacity-ready',
                                      'capacity-ready')
        screen.click(last, task_y)
        screen.check('last-demo-active', (last, screen.height - 25, MENU_HIGHLIGHT))
        screen.key('q')
        screen.see('task-removed', lambda frame: len(task_centers(frame)) == count - 1)
        launch(3, count, 'task-replaced')
        assert 'compositor: launch failed' not in guest.text()
    print(f'{count} simultaneous windows: first Terminal responsive, close and relaunch PASS',
          flush=True)


def transition(output, production, accel, source, operation, cpus):
    name = f'{source}-{operation}-{cpus}cpu'
    image = output / f'{name}.img'
    shutil.copyfile(production, image)
    with boot(output, name, image, accel, cpus) as (guest, screen):
        terminal(screen)
        expect = shell_observer(guest, screen)
        expect('write-before', f"write /data/power-note '{SAVE}'")
        expect('read-before', 'cat /data/power-note', SAVE)
        if source == 'shell':
            type_text(guest, operation)
            guest.key('ret', True, display=1, delay=0)
        else:
            select_power(screen, operation)
        guest.wait(STORAGE_READY)
        if operation == 'reboot':
            guest.wait(DESKTOP_READY, count=2, timeout=75)
            assert guest.qmp('query-status')['running']
            assert ('RESET', 'guest-reset') in guest.power_events
            screen = Desktop(guest)
            terminal(screen)
            shell_observer(guest, screen)('read-after', 'cat /data/power-note', SAVE)
        else:
            def powered_off():
                status = guest.qmp('query-status')
                return status['status'] == 'shutdown' and (
                    'SHUTDOWN', 'guest-shutdown') in guest.power_events

            wait_for(powered_off, 'guest ACPI shutdown')
    if operation == 'shutdown':
        with boot(output, name + '-next-boot', image, accel, cpus) as (guest, screen):
            terminal(screen)
            shell_observer(guest, screen)('read-after', 'cat /data/power-note', SAVE)
    volume, _ = native_partition(image, 2)
    saved = subprocess.check_output(['debugfs', '-R', 'cat /power-note', volume],
                                    stderr=subprocess.DEVNULL)
    assert saved == SAVE.encode()
    print(f'{name}: guest transition, native readback and e2fsck PASS', flush=True)


def once_flush_error(config):
    config.write_text('''[inject-error]
event = "pwritev_rmw_head"
iotype = "flush"
errno = "5"
once = "on"
immediately = "on"
''')


def arm_flush_error(guest, image, drive='system'):
    # The guest submits sector-aligned writes. Rewriting an identical byte
    # in the unpartitioned gap arms the once rule after boot.
    gap = ESP_OFFSET // 2 + 1
    with image.open('rb') as disk:
        disk.seek(gap)
        assert disk.read(1) == bytes(1)
    prior = disk_stats(guest, drive)['failed_flush_operations']
    stderr = guest.directory / 'stderr.log'
    writes = stderr.read_text().count('wrote 1/1 bytes')
    response = guest.qmp('human-monitor-command',
                         {'command-line': f'qemu-io {drive} "write -P 0 {gap} 1"'})
    assert not response.strip(), response
    assert stderr.read_text().count('wrote 1/1 bytes') == writes + 1
    assert disk_stats(guest, drive)['failed_flush_operations'] == prior


def flush_failure(output, production, accel, source, reply_fault=False):
    name = f'{source}-' + ('reply-failure' if reply_fault else 'flush-failure')
    image = output / f'{name}.img'
    shutil.copyfile(production, image)
    config = output / f'{name}.conf'
    once_flush_error(config)
    with boot(output, name, image, accel, 4, config) as (guest, screen):
        terminal(screen)
        expect = shell_observer(guest, screen)
        arm_flush_error(guest, production)
        error = -32 if reply_fault else -5
        if source == 'shell':
            expect('power-error', 'shutdown', f'power transition failed: error {error}')
        else:
            select_power(screen, 'reboot')
            guest.wait(f'compositor: power transition failed {error}\n')
            screen.check('power-error', (72, screen.height - 4, bytes.fromhex('a82e3b')))
        assert guest.text().count(REPLY_FAULT) == int(reply_fault)
        assert guest.qmp('query-status')['running']
        assert STORAGE_READY not in guest.text() and not guest.power_events
        assert system_disk_stats(guest)['failed_flush_operations'] == 1
        expect('write-recovery', 'write /data/after-flush-error available')
        expect('read-recovery', 'cat /data/after-flush-error', 'available')
        if reply_fault:
            if source == 'shell':
                type_text(guest, 'shutdown')
                guest.key('ret', True, display=1, delay=0)
                guest.wait(STORAGE_READY)
                wait_for(lambda: guest.qmp('query-status')['status'] == 'shutdown'
                         and ('SHUTDOWN', 'guest-shutdown') in guest.power_events,
                         'retry guest shutdown')
            else:
                select_power(screen, 'reboot')
                guest.wait(STORAGE_READY)
                guest.wait(DESKTOP_READY, count=2, timeout=75)
                assert guest.qmp('query-status')['running']
                assert ('RESET', 'guest-reset') in guest.power_events
    recovery = ', same-interface retry completed' if reply_fault else ''
    print(f'{name}: visible {error}, no initial power event, subsequent I/O{recovery} PASS',
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'gultall-system.img')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm26')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    only = parser.add_mutually_exclusive_group()
    only.add_argument('--launch-only', action='store_true', help='run the launch latency regression alone')
    only.add_argument('--capacity-only', action='store_true', help='run the crowded desktop regression alone')
    only.add_argument('--reply-fault-only', action='store_true',
                      help='run both reply-failure cases on a GULTALL_INIT_TEST=power_reply_fault image')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    production = args.image.resolve()
    print(f'{args.accel}: input disk SHA-256 {digest(production)}', flush=True)
    if args.reply_fault_only:
        for source in ('shell', 'menu'):
            flush_failure(output, production, args.accel, source, reply_fault=True)
        return
    if args.capacity_only:
        window_capacity(output, production, args.accel)
        return
    launch_latency(output, production, args.accel)
    if args.launch_only:
        return
    window_capacity(output, production, args.accel)
    transition(output, production, args.accel, 'shell', 'reboot', 4)
    transition(output, production, args.accel, 'menu', 'shutdown', 4)
    transition(output, production, args.accel, 'shell', 'shutdown', 1)
    transition(output, production, args.accel, 'menu', 'reboot', 1)
    flush_failure(output, production, args.accel, 'shell')
    flush_failure(output, production, args.accel, 'menu')


if __name__ == '__main__':
    main()
