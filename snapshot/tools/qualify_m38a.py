#!/usr/bin/env python3
"""Exercise M38a reports, fetch, and Resource Monitor through an installed guest."""
import argparse
import json
from pathlib import Path
import re
import time

from m36_launcher import ModernLauncher, active_origin, launch_program, launcher
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse, pixel, rel
from qualify_m19b import type_text
from qualify_m32a_accounts import read
from qualify_m32a_login import boot_image
from qualify_m32b import region
from qualify_m33 import FIXTURE_ACCOUNTS, sign_in
from qualify_m34a import artwork, opaque_points
from qualify_m36a import close_welcome
from qualify_m37a_administrator import Desktop, command, wait_file
from qualify_m37a_corrections import wait_launches
from qualify_m39a import launch_terminal

USER, PASSWORD = FIXTURE_ACCOUNTS[1]
BAR = bytes.fromhex('282f3a')
BLUE = bytes.fromhex('2355a1')
GREEN = bytes.fromhex('68e977')
CYAN = bytes.fromhex('57d5ec')
WIDTH = 632
HEIGHT = 368


def boot(disk, output, cpus, ram, accel):
    return Guest(cpus, 'desktop', root=output, graphics=True, system_image=disk,
                 ram=ram, debug_exit=False, accel=accel, graphics_size=(800, 600),
                 extra_options=('-no-shutdown',))


def color_count(raw, color):
    return sum(raw[i:i+3] == color for i in range(0, len(raw), 3))


def monitor(guest, screen):
    screen.menu()
    type_text(guest, 'resource monitor')
    time.sleep(.3)
    screen.key('ret')
    screen.move(790, 540)

    def visible(image):
        pos = active_origin(image, BAR)
        return pos and pixel(image, pos[0] + 14, pos[1] + 29) == BLUE

    return active_origin(screen.see('resource-overview', visible), BAR)


def resize_processes(guest, screen, x, y):
    screen.click(x + 130, y + 37)
    screen.see('processes-before-resize', lambda im: pixel(im, x + 114, y + 29) == BLUE)

    def drag_size(width, height, dx, dy):
        screen.move(x + width + 2, y + height + 2)
        mouse(guest, button(True), display=screen.display)
        # Sustain configure churn across multiple process refreshes.
        for sweep in range(9):
            direction = 1 if sweep % 2 == 0 else -1
            step_x, step_y = direction * dx, direction * dy
            for _ in range(16):
                mouse(guest, rel('x', step_x), rel('y', step_y), display=screen.display)
                screen.x += step_x
                screen.y += step_y
                time.sleep(.012)
        mouse(guest, button(False), display=screen.display)
        screen.move(790, 540)

    def presented(image, width, height):
        return (active_origin(image, BAR) == (x, y)
                and pixel(image, x + 114, y + 29) == BLUE
                and pixel(image, x + width - 7, y + height - 18) == bytes.fromhex('293749'))

    drag_size(WIDTH, HEIGHT, -10, -3)
    screen.see('processes-shrunk', lambda im: presented(im, WIDTH - 160, HEIGHT - 48))
    drag_size(WIDTH - 160, HEIGHT - 48, 10, 3)
    screen.see('processes-expanded', lambda im: presented(im, WIDTH, HEIGHT))


def demonstrate(guest, screen, disk, output):
    def file(name):
        return f'/home/{USER}/{name}'

    def witness(name):
        return wait_file(guest, disk, output, file(name), b'yes')

    def report(snapshot, name):
        result = json.loads(read(snapshot, file(name)))
        assert result['version'] == 2, result
        return result

    command(guest, '/tests/m38a_probe errors && cat /sys/disk/vd0/stats > ~/disk-before'
                   ' && cat /sys/processes > ~/protected && write ~/probe-ready yes')
    before = witness('probe-ready')
    disk_before = report(before, 'disk-before')
    assert disk_before['capacity_bytes'] == disk.stat().st_size, disk_before
    services = {row['name']: row for row in report(before, 'protected')['processes']
                if row['owner_scope'] == 'system'}
    for name in ('init', 'runasd'):
        row = services[name]
        assert row['name_state'] == 'available' and row['can_terminate'] is False, row
    protected = services['init']
    command(guest, f'/tests/m38a_probe denied {protected["pid"]} && write ~/denied yes')
    witness('denied')

    x, y = monitor(guest, screen)
    screen.click(x + 130, y + 37)
    screen.click(x + 20, y + HEIGHT - 49)
    screen.see('public-service-names',
               lambda im: pixel(im, x + 16, y + HEIGHT - 55) == BLUE)
    screen.click(x + 20, y + HEIGHT - 49)
    screen.click(x + 35, y + 37)
    screen.chord('alt', 'tab')
    command(guest, '/tests/m38a_probe work m38a-blob &')
    time.sleep(1.3)
    command(guest, 'cat /sys/processes > ~/busy && cat /sys/disk/vd0/stats > ~/disk-busy'
                   ' && write ~/work-ready yes')
    busy = witness('work-ready')
    rows = report(busy, 'busy')['processes']
    workload = next(row for row in rows if row['name'] == 'm38a_probe')
    assert workload['resident_bytes'] >= 8 * 1024 * 1024, workload
    assert workload['cpu_samples'] > 0 and workload['can_terminate'], workload
    during = report(busy, 'disk-busy')
    for name in ('read_operations', 'write_operations', 'read_bytes', 'write_bytes'):
        assert during[name] > disk_before[name], (name, during, disk_before)

    screen.chord('alt', 'tab')
    chart = (x + 34, y + 96, (WIDTH - 34) // 2 - 35, HEIGHT - 312)
    screen.see('active-cpu-chart',
               lambda im: active_origin(im, BAR) == (x, y)
               and color_count(region(im, *chart), GREEN) > 10)
    screen.click(x + 228, y + 37)
    screen.move(790, 540)
    disk_side = min(185, max(112, WIDTH // 4))
    disk_plot = (x + disk_side + 48, y + 98, WIDTH - disk_side - 73, HEIGHT - 302)
    screen.see('active-disk-read-write',
               lambda im: pixel(im, x + 214, y + 29) == BLUE
               and color_count(region(im, *disk_plot), GREEN) > 6
               and color_count(region(im, *disk_plot), CYAN) > 6)

    screen.click(x + 130, y + 37)
    screen.see('live-process-list', lambda im: pixel(im, x + 114, y + 29) == BLUE)
    # Allow the last shell helper to retire and age out of the sampled rows.
    # The workload is then the newest process when sorted by descending PID.
    time.sleep(2.2)
    screen.click(x + 280, y + 75)
    screen.click(x + 280, y + 75)
    screen.click(x + 80, y + 101)
    end = (x + WIDTH - 90, y + HEIGHT - 48)
    cancel = (x + 124 + 106, y + 113 + 115)
    confirm = (x + 124 + 290, y + 113 + 120)
    red = bytes.fromhex('ff4648')

    def modal(image):
        return (pixel(image, cancel[0] + 80, cancel[1]) == BLUE
                and pixel(image, confirm[0] - 35, confirm[1]) == red)

    screen.see('end-process-button',
               lambda im: pixel(im, x + WIDTH - 130, y + HEIGHT - 48) == red)
    screen.click(*end)
    screen.see('end-process-confirmation', modal)
    screen.click(x + 34, y + 38)
    screen.see('end-process-modal-blocks-parent',
               lambda im: modal(im) and pixel(im, x + 114, y + 29) == BLUE)
    screen.key('ret')
    screen.see('end-process-default-cancel',
               lambda im: active_origin(im, BAR) == (x, y) and not modal(im))
    screen.chord('alt', 'tab')
    command(guest, 'cat /sys/processes > ~/cancelled && write ~/cancel-ready yes')
    cancelled = witness('cancel-ready')
    assert any(row['pid'] == workload['pid'] for row in report(cancelled, 'cancelled')['processes'])
    screen.chord('alt', 'tab')

    screen.click(*end)
    screen.see('end-process-reopened', modal)
    screen.click(*cancel)
    screen.see('end-process-cancel-button', lambda im: active_origin(im, BAR) == (x, y))
    screen.key('delete')
    screen.see('end-process-from-delete', modal)
    screen.click(*confirm)
    time.sleep(1.2)

    screen.chord('alt', 'tab')
    command(guest, f'/tests/m38a_probe stale {workload["pid"]}'
                   ' && cat /sys/processes > ~/ended && write ~/end-ready yes')
    ended = witness('end-ready')
    final = report(ended, 'ended')['processes']
    assert all(row['pid'] != workload['pid'] for row in final)
    assert any(row['name'] == 'resource-monitor' for row in final)
    screen.chord('alt', 'tab')
    resize_processes(guest, screen, x, y)
    screen.chord('alt', 'f4')
    screen.see('monitor-closed', lambda im: pixel(im, x + 114, y + 29) != BLUE)


def check(system, enrolled, output, cpus, ram, accel, exercise_ui):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)

    def file(name):
        return f'/home/{USER}/{name}'

    with boot(disk, output, cpus, ram, accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 38a', 181)
        sign_in(guest, USER, PASSWORD, 1001, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'fetch > ~/fetch-first && cat /sys/summary > ~/memory'
                       ' && cat /sys/uptime_ns > ~/uptime-first && write ~/first-ready yes')
        first = wait_file(guest, disk, output, file('first-ready'), b'yes')
        summary = json.loads(read(first, file('memory')))
        first_ns = json.loads(read(first, file('uptime-first')))['uptime_ns']
        first_fetch = read(first, file('fetch-first')).decode()
        assert f'{cpus} online' in first_fetch and 'Milestone 38a' in first_fetch, first_fetch
        assert summary['version'] == 2 and summary['kernel_release'] == '0.38.1', summary
        assert 'Kernel: 0.38.1' in first_fetch, first_fetch
        assert 'Available: ' in first_fetch and '\x1b' not in first_fetch, first_fetch
        (output / 'fetch-first.txt').write_text(first_fetch)
        usable = int(re.search(r'MEMORY supplied=\d+ usable=(\d+)', guest.text())[1])
        reclaimed = int(re.search(r'BOOT_RECLAIM pages=\d+ bytes=(\d+)', guest.text())[1])
        assert summary['memory_total_bytes'] == usable + reclaimed, summary
        assert 0 < summary['memory_available_bytes'] <= summary['memory_total_bytes'] < ram << 20
        time.sleep(1.1)
        command(guest, 'fetch > ~/fetch-second && cat /sys/uptime_ns > ~/uptime-second'
                       ' && write ~/second-ready yes')
        second = wait_file(guest, disk, output, file('second-ready'), b'yes')
        second_fetch = read(second, file('fetch-second')).decode()
        assert json.loads(read(second, file('uptime-second')))['uptime_ns'] > first_ns
        assert re.search(r'^Uptime: (.*)$', first_fetch, re.M)[1] != re.search(
            r'^Uptime: (.*)$', second_fetch, re.M)[1]
        if exercise_ui:
            demonstrate(guest, screen, disk, output)
        return summary['memory_total_bytes']


def compositor_termination(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    home = f'/home/{USER}'
    with boot(disk, output, 4, 1024, accel) as guest:
        sign_in(guest, USER, PASSWORD, 1001, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'ln -s /bin/sleep ~/compositor')
        command(guest, '~/compositor 90 &')
        command(guest, 'sleep 90 &')
        command(guest, 'cat /sys/processes > ~/m38c-before && write ~/m38c-started yes')
        before = wait_file(guest, disk, output, home + '/m38c-started', b'yes')
        rows = json.loads(read(before, home + '/m38c-before'))['processes']
        compositor, = [row for row in rows if row['termination_context'] == 'compositor']
        fake, = [row for row in rows if row['termination_context'] == 'ordinary'
                 and row['name'] == 'compositor']
        protected, = [row for row in rows if row['termination_context'] == 'init']
        background, = [row for row in rows if row['name'] == 'sleep']
        assert compositor['can_terminate'] and fake['can_terminate'] and not protected['can_terminate']
        command(guest, f'/tests/m38a_probe denied {protected["pid"]} && write ~/m38c-denied yes')
        wait_file(guest, disk, output, home + '/m38c-denied', b'yes')

        x, y = monitor(guest, screen)
        screen.click(x + 130, y + 37)
        command_end = x + WIDTH - 90, y + HEIGHT - 48
        cancel = x + 124 + 106, y + 113 + 115
        confirm = x + 124 + 290, y + 113 + 120
        red = bytes.fromhex('ff4648')

        def modal(image):
            return (pixel(image, cancel[0] + 80, cancel[1]) == BLUE
                    and pixel(image, confirm[0] - 35, confirm[1]) == red)

        for row, label in ((1, 'ordinary-compositor-name'), (0, 'compositor-cancel')):
            screen.click(x + 80, y + 101 + row * 24)
            screen.click(*command_end)
            screen.see(label, modal)
            screen.key('ret')
            screen.see(label + '-dismissed', lambda im: active_origin(im, BAR) == (x, y)
                       and not modal(im))

        screen.chord('alt', 'tab')
        command(guest, 'cat /sys/processes > ~/m38c-after-cancel && write ~/m38c-alive yes')
        snapshot = wait_file(guest, disk, output, home + '/m38c-alive', b'yes')
        after = json.loads(read(snapshot, home + '/m38c-after-cancel'))['processes']
        pids = {row['pid'] for row in after}
        assert {compositor['pid'], fake['pid'], background['pid']} <= pids
        screen.chord('alt', 'tab')
        screen.click(*command_end)
        screen.see('compositor-confirm', modal)
        screen.click(*confirm)
        guest.wait('init: graphical sign-in ready', count=2)
        sign_in(guest, USER, PASSWORD, 1001, 2)
        Desktop(guest).terminal()
        command(guest, 'cat /sys/processes > ~/m38c-after && write ~/m38c-relogin yes')
        snapshot = wait_file(guest, disk, output, home + '/m38c-relogin', b'yes')
        after = json.loads(read(snapshot, home + '/m38c-after'))['processes']
        assert not {compositor['pid'], fake['pid'], background['pid']} & {row['pid'] for row in after}
    print(f'{accel}: compositor cancellation kept the login, and confirmation retired the login and its jobs')


def delegation(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    with boot(disk, output, 4, 1024, accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = Desktop(guest)
        screen.terminal()
        command(guest, 'runas Administrator /bin/sleep 60')
        guest.wait('init: trusted runas prompt ready')
        command(guest, password)
        wait_launches(guest, disk, output, 1)
        screen.terminal(welcome=False)
        command(guest, 'cat /sys/processes > ~/delegated-processes && write ~/delegate-ready yes')
        snapshot = wait_file(guest, disk, output, f'{home}/delegate-ready', b'yes')
        rows = json.loads(read(snapshot, f'{home}/delegated-processes'))['processes']
        cross_user = [row for row in rows if row['owner_scope'] == 'other']
        assert len(cross_user) == 1, cross_user
        (application,) = cross_user
        assert (application['name'] is None and application['name_state'] == 'withheld'
                and application['can_terminate'] is False), application
        command(guest, f'/tests/m38a_probe denied {application["pid"]} && write ~/delegate-denied yes')
        wait_file(guest, disk, output, f'{home}/delegate-denied', b'yes')
    print(f'{accel}: ordinary owner denied control of a live delegated Administrator process')


def launcher_check(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    icon = opaque_points(Path(__file__).resolve().parents[1] / 'config/icons/resource-monitor.png')
    with boot(disk, output, 4, 1024, accel) as guest:
        sign_in(guest, USER, PASSWORD, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_program(screen, icon, 'resource-monitor-in-programs')
        screen.see('program-launched', lambda im: active_origin(im, BAR) is not None)
        screen.chord('alt', 'f4')
        screen.see('program-closed', lambda im: active_origin(im, BAR) is None)
        row = screen.search('resource monitor', icon, 'resource-monitor-in-search')
        if isinstance(screen, ModernLauncher):
            screen.key('down')
            screen.chord('ctrl', 'ret')
            screen.see('resource-monitor-quick-launch', lambda im: any(
                artwork(im, x, y, icon) for x in range(111, 124)
                for y in range(screen.top + 4, screen.top + 18)))
        else:
            screen.click(428, row + 14)
            screen.quick([icon], 'resource-monitor-quick-launch')
    print(f'{accel}: Resource Monitor icon verified in Programs, Menu search, and Quick Launch')


def hardware_json(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    owner, password = FIXTURE_ACCOUNTS[0]
    home = f'/home/{owner}'
    with boot(disk, output, 4, 1024, accel) as guest:
        sign_in(guest, owner, password, 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        command(guest, 'cat /sys/cpu/core0 > ~/cpu-core && cat /sys/cpu/ungrouped > ~/cpu-ungrouped'
                       ' && cat /sys/cpu/summary > ~/cpu-summary && write ~/cpu-ready yes')
        snap = wait_file(guest, disk, output, f'{home}/cpu-ready', b'yes')
        core, ungrouped, summary = (
            json.loads(read(snap, f'{home}/cpu-{name}'))
            for name in ('core', 'ungrouped', 'summary')
        )
        assert core['version'] == ungrouped['version'] == summary['version'] == 2
        assert core['core_id'] == 0 and core['logical_cpus'][0]['cpu_id'] == 0
        assert isinstance(core['logical_cpus'][0]['enabled'], list) and ungrouped['logical_cpus'] == []
        assert summary['online_cpus'] == 4

        command(guest, 'cat /sys/iomem /sys/ioports /sys/interrupts'
                       ' > ~/hardware-maps && write ~/maps-ready yes')
        snap = wait_file(guest, disk, output, f'{home}/maps-ready', b'yes')
        decoder = json.JSONDecoder()
        raw = read(snap, f'{home}/hardware-maps')
        (output / 'hardware-maps.jsons').write_bytes(raw)
        pending = raw.decode()
        for name, key in (('iomem', 'ranges'), ('ioports', 'ranges'), ('interrupts', 'routes')):
            document, end = decoder.raw_decode(pending.lstrip())
            pending = pending.lstrip()[end:]
            assert document['version'] == 2 and len(document[key]) > 1, document
            if key == 'ranges':
                assert document['status'] in ('available', 'incomplete'), document
                assert all(row['start'] < row['end'] for row in document[key]), document
                if name == 'iomem':
                    assert any(row['start'] == 0xfee00000 and row['end'] == 0xfee01000
                               and row.get('owner') == 'local-apic' for row in document[key]), document
            else:
                assert all('vector' in row for row in document[key]), document
                routes = [row for row in document[key] if row['type'] == 'msi-x']
                assert {'virtio-block', 'virtio-gpu', 'virtio-input'} <= {
                    row['owner'] for row in routes
                }, routes
                assert all(isinstance(row['masked'], bool) for row in routes), routes
                assert any(row['owner'] == 'virtio-block' and row['masked'] is False
                           for row in routes), routes
        assert not pending.strip(), pending
    print(f'{accel}: CPU core, ungrouped, summary and unprivileged hardware maps parse as JSON')


def validate_measurements(raw, cpus):
    marker = 'M38a CPU measurements complete\n'
    pending = raw.decode()
    assert pending.endswith(marker)
    pending = pending.removesuffix(marker)
    decoder = json.JSONDecoder()
    phases = {}
    while pending:
        label, pending = pending.split('\t', 1)
        phase, path = label.split()
        document, end = decoder.raw_decode(pending)
        phases.setdefault(phase, {})[path] = document
        pending = pending[end:].lstrip()
    memory = phases.pop('memory')['/sys/summary']
    assert 0 < memory['memory_available_bytes'] <= memory['memory_total_bytes'], memory
    for phase in ('idle', 'single', 'distributed'):
        before, after = (phases[f'{phase}-{endpoint}'] for endpoint in ('before', 'after'))

        def counts(snapshot):
            summary = snapshot['/sys/cpu/summary']
            assert summary['online_cpus'] == cpus, summary
            rows = [cpu for report in snapshot.values() for cpu in report.get('logical_cpus', [])]
            assert len(rows) == cpus == len({row['apic_id'] for row in rows}), rows
            assert {row['cpu_id'] for row in rows} == set(range(cpus)), rows
            assert all(0 <= row['busy_samples'] <= row['cpu_samples'] for row in rows), rows
            return summary, {row['cpu_id']: row for row in rows}

        old, old_rows = counts(before)
        new, new_rows = counts(after)
        total = new['cpu_samples'] - old['cpu_samples']
        busy = new['busy_samples'] - old['busy_samples']
        per_cpu = []
        for cpu, row in new_rows.items():
            samples = row['cpu_samples'] - old_rows[cpu]['cpu_samples']
            active = row['busy_samples'] - old_rows[cpu]['busy_samples']
            assert samples > 0 and 0 <= active <= samples, (phase, cpu, row)
            per_cpu.append(round(100 * active / samples, 1))
        assert 0 <= busy <= total and total > 0, (old, new)
        print(f'{phase}: {busy}/{total} busy ticks, per-CPU percent {per_cpu}', flush=True)


def corrective(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    home = f'/home/{USER}'

    with boot(disk, output, 4, 1024, accel) as guest:
        sign_in(guest, USER, PASSWORD, 1001, 1)
        Desktop(guest).terminal()
        command(guest, 'df /sys /dev > ~/mount-types && write ~/mounts-ready yes')
        snap = wait_file(guest, disk, output, f'{home}/mounts-ready', b'yes')
        mounts = read(snap, f'{home}/mount-types')
        (output / 'mount-types.txt').write_bytes(mounts)
        assert b'type=sysfs' in mounts.splitlines()[0], mounts
        assert b'type=devfs' in mounts.splitlines()[1], mounts
        command(guest, '/tests/m38a_probe errors && write ~/abi-ready yes')
        wait_file(guest, disk, output, f'{home}/abi-ready', b'yes')

        command(guest, '/tests/m38a_probe measure 4 > ~/cpu-measurements && write ~/cpu-ready yes')
        snap = wait_file(guest, disk, output, f'{home}/cpu-ready', b'yes', timeout=60)
        raw = read(snap, f'{home}/cpu-measurements')
        (output / 'cpu-measurements.txt').write_bytes(raw)
        validate_measurements(raw, 4)

        command(guest, '/tests/m38a_probe cancel-read &')
        guest.wait('M38A_REPORT parked pid=')
        pid = int(re.search(r'M38A_REPORT parked pid=(\d+) delivered=0', guest.text())[1])
        command(guest, f'/tests/m38a_probe end {pid} && write ~/cancel-accepted yes')
        guest.wait(f'M38A_REPORT cancelled pid={pid} delivered=0')
        wait_file(guest, disk, output, f'{home}/cancel-accepted', b'yes')
        command(guest, 'cat /sys/processes > ~/after-cancel && write ~/report-ready yes')
        snap = wait_file(guest, disk, output, f'{home}/report-ready', b'yes')
        raw = read(snap, f'{home}/after-cancel')
        assert all(row['pid'] != pid for row in json.loads(raw)['processes'])
        (output / 'after-cancel.json').write_bytes(raw)
        print(f'{accel}: call 50 backend probes passed, staged read cancelled and PID {pid} retired')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=['kvm', 'tcg'], default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--fetch-only', action='store_true')
    mode.add_argument('--delegation-only', action='store_true')
    mode.add_argument('--launcher-only', action='store_true')
    mode.add_argument('--resize-only', action='store_true')
    mode.add_argument('--hardware-json', action='store_true')
    mode.add_argument('--corrective', action='store_true')
    mode.add_argument('--compositor-termination', action='store_true')
    args = parser.parse_args()
    if args.compositor_termination:
        compositor_termination(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
        return
    if args.corrective:
        corrective(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
        return
    if args.hardware_json:
        hardware_json(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
        return
    if args.resize_only:
        args.output.mkdir(parents=True)
        disk = boot_image(args.system.resolve(), args.enrolled.resolve(), args.output,
                          installed_mode=True)
        with boot(disk, args.output, 4, 1024, args.accel) as guest:
            sign_in(guest, USER, PASSWORD, 1001, 1)
            screen = Desktop(guest)
            screen.terminal()
            resize_processes(guest, screen, *monitor(guest, screen))
        print(f'{args.accel}: Processes tab survives repeated window resizes')
        return
    if args.launcher_only:
        launcher_check(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
        return
    if args.delegation_only:
        delegation(args.system.resolve(), args.enrolled.resolve(), args.output.resolve(), args.accel)
        return
    totals = [
        check(args.system.resolve(), args.enrolled.resolve(), args.output.resolve() / f'{cpu}cpu',
              cpu, ram, args.accel, cpu == 4 and not args.fetch_only)
        for cpu, ram in ((4, 1024), (2, 640))
    ]
    assert totals[0] > totals[1], totals
    print(f'{args.accel}: two installed boots, splash, live fetch, uptime and managed totals {totals}')
    if not args.fetch_only:
        print('Resource Monitor CPU and disk charts, active workload, authorization and End Process passed')


if __name__ == '__main__':
    main()
