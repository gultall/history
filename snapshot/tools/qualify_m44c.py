#!/usr/bin/env python3
"""Qualify M44c fs_stat v6 ABI and CPU accounting under periodic and deadline timers."""
import boot_configuration
import argparse
import json
from pathlib import Path
import subprocess
import time

import disk_layout
from qualify_m13a import PLAIN, SHIFT
from qualify_m30a import layout
from qualify_m32a_login import boot_image
from qualify_m34d import boot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import read_file
from qualify_m43a import OWNER, sign_in, terminal_ready
from m36_launcher import launcher


def slow_command(guest, line):
    for ch in line + '\n':
        shift = ch.isupper() or ch in SHIFT
        if shift:
            guest.key('shift', True, display=1)
        guest.tap(SHIFT.get(ch, PLAIN.get(ch, ch.lower())), display=1, delay=0.065)
        if shift:
            guest.key('shift', False, display=1)


def patch_cmdline(disk, out, option):
    table = layout(disk)
    efi, root, data = [
        disk_layout.extract_partition(disk, part, out / f'{name}.img')
        for part, name in zip(table.parts, ('efi', 'root', 'data'), strict=True)
    ]
    cfg = out / 'limine.conf'
    cfg.unlink(missing_ok=True)
    boot_configuration.extract_text(efi, cfg)
    lines = cfg.read_text().splitlines()
    patched = []
    found = False
    for line in lines:
        if line.strip().startswith('cmdline:'):
            patched.append(f'{line} {option}')
            found = True
        else:
            patched.append(line)
    assert found, f'no cmdline entry in limine.conf:\n{cfg.read_text()}'
    cfg.write_text('\n'.join(patched) + '\n')
    boot_configuration.store_text(efi, cfg)
    result = out / 'boot-mode.img'
    disk_layout.create_image(result, table.identity, [
        (part.kind, part.identity, part.name, backing)
        for part, backing in zip(table.parts, (efi, root, data), strict=True)
    ])
    return result


def parse_bundle(raw):
    text = raw.decode(errors='replace')
    decoder = json.JSONDecoder()
    idx = 0
    docs = []
    while idx < len(text):
        while idx < len(text) and text[idx].isspace():
            idx += 1
        if idx >= len(text):
            break
        obj, idx = decoder.raw_decode(text, idx)
        docs.append(obj)
    summary = None
    cores = {}
    awks = {}
    for doc in docs:
        if 'online_cpus' in doc:
            summary = doc
        elif 'logical_cpus' in doc:
            for cpu in doc['logical_cpus']:
                cores[cpu['cpu_id']] = (cpu['cpu_samples'], cpu['busy_samples'])
        elif 'processes' in doc:
            for row in doc['processes']:
                if row.get('name') == 'awk':
                    awks[row['pid']] = (row['cpu_samples'], row['sampled_at_ns'])
    assert summary is not None and cores, f'incomplete snapshot bundle: {docs[:2]}'
    return summary, cores, awks


def snap_cmd(tag):
    return f'snap > {tag}'


def run_mode(system, enrolled, out, accel, mode, run_stat_v6):
    out.mkdir(parents=True)
    base_dir = out / 'base'
    base_dir.mkdir()
    base_disk = boot_image(system, enrolled, base_dir, installed_mode=True)
    option = 'idle-deadline=on' if mode == 'deadline' else 'idle-deadline=off'
    disk = patch_cmdline(base_disk, out, option)
    home = f'/home/{OWNER[0]}'

    with boot(disk, out, f'm44c-{mode}', accel) as guest:
        if mode == 'deadline':
            guest.wait('M44c timer: BSP one-shot deadline service', timeout=60)
        sign_in(guest, *OWNER, 1000, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, f'{mode}-welcome')
        screen.menu()
        command(guest, 'terminal')
        terminal_ready(screen, f'{mode}-terminal')

        if run_stat_v6:
            command(guest, f'/tests/stat_v6_probe /tmp /data{home} && write stat-v6.done ok')
            wait_file(guest, disk, out, home + '/stat-v6.done', b'ok', timeout=30)
            print(f'[{mode}] fs_stat v6 probe (ramfs + ext4): PASS', flush=True)

        command(
            guest,
            "alias snap='cat /sys/cpu/summary /sys/cpu/core0 /sys/cpu/core1 "
            "/sys/cpu/core2 /sys/cpu/core3 /sys/processes'",
        )
        time.sleep(0.3)

        # Quiet interval (3 s)
        command(guest, f'{snap_cmd("q0")} && sleep 3 && {snap_cmd("q1")} && write q.done ok')
        wait_file(guest, disk, out, home + '/q.done', b'ok', timeout=45)

        # Single-thread continuous AWK load (2 s observation window while running)
        slow_command(guest, "awk 'BEGIN{for(i=0;i<500000000;i++)s+=i}' &")
        time.sleep(0.8)
        slow_command(guest, f'{snap_cmd("s0")} && sleep 2 && {snap_cmd("s1")} && write s.done ok')
        wait_file(guest, disk, out, home + '/s.done', b'ok', timeout=60)
        slow_command(guest, 'wait %1 && write w.done ok')
        wait_file(guest, disk, out, home + '/w.done', b'ok', timeout=60)

        # Parallel continuous load (4 concurrent AWK processes, 2 s window)
        awk_par = "awk 'BEGIN{for(i=0;i<1400000000;i++)s+=i}' &"
        for _ in range(4):
            slow_command(guest, awk_par)
            time.sleep(0.8)
        slow_command(guest, f'{snap_cmd("p0")} && sleep 2 && {snap_cmd("p1")} && write p.done ok')
        data = wait_file(guest, disk, out, home + '/p.done', b'ok', timeout=60)

    def load_pair(tag):
        c0, cores0, procs0 = parse_bundle(read_file(data, f'{home}/{tag}0'))
        c1, cores1, procs1 = parse_bundle(read_file(data, f'{home}/{tag}1'))
        dt_ns = c1['sampled_at_ns'] - c0['sampled_at_ns']
        d_total = c1['cpu_samples'] - c0['cpu_samples']
        d_busy = c1['busy_samples'] - c0['busy_samples']
        pct = 100.0 * d_busy / d_total if d_total > 0 else 0.0
        core_deltas = {
            cid: (cores1[cid][0] - cores0[cid][0], cores1[cid][1] - cores0[cid][1])
            for cid in sorted(cores0)
        }
        proc_pcts = {}
        period = c1['cpu_sample_period_ns']
        for pid in sorted(set(procs0) & set(procs1)):
            ds = procs1[pid][0] - procs0[pid][0]
            dt = procs1[pid][1] - procs0[pid][1]
            if dt > 0:
                proc_pcts[pid] = 100.0 * ds * period / dt
        return {
            'dt_s': dt_ns / 1e9,
            'd_total': d_total,
            'd_busy': d_busy,
            'pct': pct,
            'online': c1['online_cpus'],
            'cores': core_deltas,
            'procs': proc_pcts,
        }

    quiet = load_pair('q')
    single = load_pair('s')
    parallel = load_pair('p')

    summary = {'mode': mode, 'quiet': quiet, 'single': single, 'parallel': parallel}
    (out / 'cpu-accounting.json').write_text(json.dumps(summary, indent=2) + '\n')

    print(
        f'[{mode}] quiet={quiet["d_busy"]}/{quiet["d_total"]} ({quiet["pct"]:.1f}% in {quiet["dt_s"]:.2f}s) '
        f'single={single["d_busy"]}/{single["d_total"]} ({single["pct"]:.1f}% in {single["dt_s"]:.2f}s, '
        f'awk={list(round(v, 1) for v in single["procs"].values())}) '
        f'parallel={parallel["d_busy"]}/{parallel["d_total"]} ({parallel["pct"]:.1f}% in {parallel["dt_s"]:.2f}s, '
        f'awks={list(round(v, 1) for v in parallel["procs"].values())})',
        flush=True,
    )

    # Verify quiet interval: low utilization, full sample denominator (~100/vCPU/s).
    assert quiet['online'] == 4, quiet
    assert quiet['d_total'] >= int(quiet['dt_s'] * 4 * 60), f'quiet denominator too small: {quiet}'
    assert quiet['pct'] < 20.0, f'quiet CPU too high: {quiet}'
    assert len(quiet['cores']) == 4, quiet
    for cid, (ct, cb) in quiet['cores'].items():
        assert ct >= int(quiet['dt_s'] * 60), f'core {cid} quiet samples too low: {quiet["cores"]}'
        assert cb <= ct, f'core {cid} busy > total: {quiet["cores"]}'

    # Verify single-thread continuous load: ~1 of 4 vCPUs busy, per-core & per-process consistent.
    assert single['d_total'] >= int(single['dt_s'] * 4 * 60), f'single denominator too small: {single}'
    assert 15.0 <= single['pct'] <= 45.0, f'single-thread CPU out of range: {single}'
    assert len(single['procs']) >= 1, f'awk process missing during single load: {single}'
    assert max(single['procs'].values()) >= 50.0, f'awk per-process CPU too low: {single}'
    core_busy_sum = sum(cb for _, cb in single['cores'].values())
    core_total_sum = sum(ct for ct, _ in single['cores'].values())
    assert abs(core_busy_sum - single['d_busy']) <= 80, (
        f'core busy sum {core_busy_sum} diverged from summary {single["d_busy"]}'
    )
    assert abs(core_total_sum - single['d_total']) <= 120, (
        f'core total sum {core_total_sum} diverged from summary {single["d_total"]}'
    )

    # Verify parallel load (4 threads): higher than single-thread, per-core & per-process consistent.
    assert parallel['d_total'] >= int(parallel['dt_s'] * 4 * 60), f'parallel denominator too small: {parallel}'
    assert parallel['pct'] >= 45.0 and parallel['pct'] > single['pct'] + 10.0, (
        f'parallel CPU not above single-thread: {parallel} vs {single}'
    )
    assert len(parallel['procs']) >= 4, f'expected 4 awk processes during parallel load: {parallel}'
    assert sum(parallel['procs'].values()) >= 170.0, f'parallel per-process CPU too low: {parallel}'
    p_busy_sum = sum(cb for _, cb in parallel['cores'].values())
    p_total_sum = sum(ct for ct, _ in parallel['cores'].values())
    assert abs(p_busy_sum - parallel['d_busy']) <= 80, (
        f'parallel core busy sum {p_busy_sum} diverged from summary {parallel["d_busy"]}'
    )
    assert abs(p_total_sum - parallel['d_total']) <= 120, (
        f'parallel core total sum {p_total_sum} diverged from summary {parallel["d_total"]}'
    )
    print(f'[{mode}] CPU accounting (quiet + single + parallel + per-core + per-process): PASS', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='system image (with GULTALL_M44C_STAT_TESTS=1 for stat_v6)')
    parser.add_argument('enrolled', type=Path, help='enrolled data disk')
    parser.add_argument('output', type=Path, help='new output directory')
    parser.add_argument('--accel', default='kvm', choices=('kvm', 'tcg'))
    parser.add_argument('--skip-stat-v6', action='store_true')
    args = parser.parse_args()

    out = args.output.resolve()
    out.mkdir(parents=True)
    run_mode(args.system.resolve(), args.enrolled.resolve(), out / 'periodic',
             args.accel, 'periodic', not args.skip_stat_v6)
    run_mode(args.system.resolve(), args.enrolled.resolve(), out / 'deadline',
             args.accel, 'deadline', False)
    print(f'M44c qualification PASS ({args.accel})', flush=True)


if __name__ == '__main__':
    main()
