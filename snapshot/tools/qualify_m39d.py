#!/usr/bin/env python3
"""Exercise lazy executable paging under ordinary spawn in an installed guest."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess

from m36_launcher import launcher
from gultall import BUILD, C_FLAGS, ROOT
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m25b import backend
from qualify_m30a import FIXTURE_ACCOUNTS
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command
from qualify_m34d import data_snapshot
from qualify_m38b import HISTORY, wait_json
from qualify_m39a import launch_terminal, read_file, wait_file


def fixtures(directory, ext4=False):
    script = (ROOT / 'payloads/link.ld').read_text()
    for name in ('text', 'rodata', 'data', 'bss'):
        script = script.replace(f' .{name}.*)', f' .{name}.* .l{name} .l{name}.*)')
    script = script.replace(
        ' data PT_LOAD FLAGS(6);',
        ' data PT_LOAD FLAGS(6);\n late PT_LOAD FLAGS(4);\n fail PT_LOAD FLAGS(4);\n'
        ' disk_io PT_LOAD FLAGS(4);\n cancel PT_LOAD FLAGS(5);',
    ).replace(
        ' .gultall.command 0',
        ' .late 0x400002000000 : { *(.late) } :late\n'
        ' .fail 0x410002000000 : { *(.fail) } :fail\n'
        ' .disk_io 0x420002000000 : { *(.disk_io) } :disk_io\n'
        ' .cancel 0x430002000000 : { *(.cancel) } :cancel\n'
        ' .gultall.command 0',
    )
    layout = directory / 'paging.ld'
    layout.write_text(script)
    for name, source, flags, link in (
        ('paging-old', 'paging_image', ['-mcmodel=large', '-DIMAGE_VALUE=17'], layout),
        ('paging-new', 'paging_image', ['-mcmodel=large', '-DIMAGE_VALUE=23'], layout),
        ('paging-control', 'paging_control', ['-DPAGING_EXT4'] if ext4 else [], ROOT / 'payloads/link.ld'),
    ):
        binary = directory / name
        obj = directory.parent / (name + '.o')
        subprocess.run(C_FLAGS + [
            '-I', ROOT / 'payloads/lib', *flags,
            ROOT / f'payloads/qualification/{source}.c', '-o', obj,
        ], check=True)
        subprocess.run(['ld.lld', '-T', link, '-o', binary, BUILD / 'entry.o', obj], check=True)
        binary.chmod(0o755)
    layout.unlink()


def verify_fault_trace(log, ext4=False):
    fills = re.findall(r'M39D PAGE_IN root=(0x[0-9a-f]+) va=0x400002000000 fault=true', log)
    # Old, replacement, OOM, and the two-thread case on ext4.
    assert len(fills) == 3 + int(ext4), fills
    failure, = re.findall(r'M39D PAGE_IN_OOM root=(0x[0-9a-f]+) va=0x410002000000', log)
    assert failure == fills[-1], (failure, fills)
    events = [
        f'M39D PAGE_IN_OOM root={failure}',
        f'M39D TABLE_ROLLBACK root={failure}',
        'reason=demand-exhausted',
        f'M39D MAPPINGS_RETIRED root={failure}',
    ]
    if ext4:
        io, = re.findall(r'M39D DISK_PAGE_IO root=(0x[0-9a-f]+) va=0x420002000000', log)
        reads = re.findall(r'M39D DISK_PAGE_READ root=(0x[0-9a-f]+) va=0x400002000000', log)
        assert reads == fills, (reads, fills)
        assert 'reason=executable-io' in log
        assert f'M39D MAPPINGS_RETIRED root={io}' in log
        delay_start = re.search(r'M39D CRASH_DIGEST_DELAY_START id=(\d+)', log)
        delay_end = re.search(r'M39D CRASH_DIGEST_DELAY_END id=(\d+) retired=(\d+)', log)
        assert delay_start and delay_end, (delay_start, delay_end)
        assert delay_start.end() < delay_end.start(), (delay_start[0], delay_end[0])
        assert delay_start[1] == delay_end[1] and int(delay_end[2]) >= 2, (delay_start[0], delay_end[0])
        window = log[delay_start.end():delay_end.start()]
        retired = re.findall(r'M39D REAPER_RETIRED_DURING_DIGEST root=(0x[0-9a-f]+)', window)
        distinct = list(dict.fromkeys(retired))
        assert len(distinct) >= 2, retired
        first, second = distinct[0], distinct[1]
        first_done = f'M39D REAPER_RETIRED_DURING_DIGEST root={first}'
        second_retired = f'M39D MAPPINGS_RETIRED root={second}'
        second_done = f'M39D REAPER_RETIRED_DURING_DIGEST root={second}'
        assert log.index(f'M39D MAPPINGS_RETIRED root={first}') < log.index(first_done), (first, retired)
        assert window.index(first_done) < window.index(second_retired) < window.index(second_done), (
            first, second, window,
        )
    after = log[log.index(events[0]):]
    positions = [after.index(event) for event in events]
    assert positions == sorted(positions), events


def verify_cancelled_page_in(log, proof):
    (root, thread), = re.findall(
        r'M40A EXEC_PAGE_IN_CANCEL root=(0x[0-9a-f]+) va=0x430002000000 tid=(\d+)', log,
    )
    # The fill lock is held at cancellation. Wait completion and mapping
    # retirement show that the cancelled continuation unwound it.
    after_cancel = log[log.index('M40A EXEC_PAGE_IN_CANCEL'):]
    assert f'M39D MAPPINGS_RETIRED root={root}' in after_cancel, after_cancel
    assert not re.search(rf'USER_FAULT id={thread}\b', log), log
    assert b'M40A executable page-in cancelled with termination completion\n' in proof, proof


def debugfs(image, request):
    return subprocess.check_output(['debugfs', '-R', request, image], text=True,
                                   stderr=subprocess.DEVNULL)


def recover_orphan(disk, output, accel, inode):
    with Guest(4, 'recovery', root=output, graphics=True, system_image=disk, ram=1024,
               debug_exit=False, accel=accel, graphics_size=(800, 600)) as guest:
        guest.wait('init: graphical sign-in ready', timeout=60)
        snapshot = data_snapshot(disk, output, 'recovered.ext4', guest)
        released = debugfs(snapshot, f'testi <{inode}>')
        assert 'not in use' in released, released
        current = debugfs(snapshot, 'stat /home/alice/paging-dir/image')
        assert re.search(r'Inode: (\d+)\b', current)[1] != str(inode), current
        (output / 'orphan-released.txt').write_text(released + current)


def hold_orphan(guest, disk, output, prepared):
    initial = debugfs(prepared, 'stat /home/alice/paging-dir/image')
    inode = int(re.search(r'Inode: (\d+)\b', initial)[1])
    command(guest, '/mnt/host/paging-control cut > ~/paging-result')
    pending = wait_file(
        guest, disk, output, '/home/alice/paging-result',
        b'M39D old images ready before source mutation\n'
        b'M39D ext4 denies truncate, overwrite and append while mapped\n'
        b'M39D changed and replaced source before releasing child\n',
    )
    held = debugfs(pending, f'testi <{inode}>')
    stat = debugfs(pending, f'stat <{inode}>')
    assert 'is marked in use' in held and 'Links: 0' in stat, (held, stat)
    (output / 'orphan-held.txt').write_text(held + stat)
    return inode


def run(system, enrolled, output, accel, inject, ext4=False, recovery=False,
        cancel_page_in=False):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    export = output / 'share'
    export.mkdir()
    fixtures(export, ext4)
    daemon = shutil.which('virtiofsd') or '/usr/libexec/virtiofsd'
    with backend(daemon, export, output / 'virtiofsd.log') as (_, socket):
        with Guest(4, 'paging', root=output, graphics=True, system_image=disk, ram=1024,
                   debug_exit=False, accel=accel, graphics_size=(800, 600),
                   host_share_socket=socket) as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            label = 'Milestone 40a' if cancel_page_in else 'Milestone 39d'
            label_pixels(guest.capture('version', display=0), label, 181)
            guest.wait('virtio-fs: mounted /mnt/host', timeout=60)
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            screen = launcher(guest)
            close_welcome(guest, screen, 'welcome')
            launch_terminal(screen)
            if ext4:
                image = '/data/home/alice/paging-dir/image'
                command(guest, 'mkdir ~/paging-dir && '
                        'cp /mnt/host/paging-old ~/paging-dir/image && '
                        'cp /mnt/host/paging-new ~/paging-dir/new && '
                        'acl set ~/paging-dir/image --owner rwxm --world none && '
                        'acl set ~/paging-dir/new --owner rwxm --world none && '
                        'write ~/paging-prepared yes')
            else:
                image = '/tmp/m39d/image'
                command(guest, 'mkdir /tmp/m39d && '
                        'acl default-file /tmp/m39d --owner rwxm --world none && '
                        'cp /mnt/host/paging-old /tmp/m39d/image && '
                        'acl set /tmp/m39d/image --owner rwxm --world none && '
                        'write ~/paging-prepared yes')
            prepared = wait_file(guest, disk, output, '/home/alice/paging-prepared', b'yes')
            if recovery:
                inode = hold_orphan(guest, disk, output, prepared)
            else:
                mode = 'verify-cancel' if cancel_page_in else 'fail' if inject else 'normal'
                command(guest, '/mnt/host/paging-control ' + mode
                        + ' > ~/paging-result && write ~/paging-done yes')
                try:
                    snapshot = wait_file(guest, disk, output, '/home/alice/paging-done', b'yes')
                except AssertionError:
                    guest.capture('paging-command-failed', display=1)
                    snapshot = data_snapshot(disk, output, 'incomplete.ext4', guest)
                    proof = read_file(snapshot, '/home/alice/paging-result', missing_ok=True)
                    raise AssertionError(proof) from None
                proof = read_file(snapshot, '/home/alice/paging-result')
                (output / 'result.txt').write_bytes(proof)
                assert proof.endswith(b'M39D permissions, cleanup, and virtio-fs execution PASS\n'), proof
                expected = 3 + int(inject) * (2 if ext4 else 1)
                rows = wait_json(guest, disk, output, 'crashes', HISTORY,
                                 lambda rows: sum(row['image_path'] == image
                                                  for row in rows) >= expected)
                crashes = [row for row in rows if row['image_path'] == image]
                old, new = [hashlib.sha256((export / f'paging-{version}').read_bytes()).hexdigest()
                            for version in ('old', 'new')]
                causes = ['exception'] * 3 + (['demand-exhaustion'] if inject else [])
                if ext4 and inject:
                    causes.append('exception')
                assert [row['reason'] for row in crashes] == causes, crashes
                assert [row['sha256'] for row in crashes] == [old] + [new] * (expected - 1), crashes
                assert all(row['vector'] == 14 for row in crashes), crashes
                if inject:
                    verify_fault_trace(guest.text(), ext4)
                if cancel_page_in:
                    verify_cancelled_page_in(guest.text(), proof)
                command(guest, 'fetch > ~/paging-fetch && cat /sys/summary > ~/paging-summary && '
                        'write ~/paging-version yes')
                snapshot = wait_file(guest, disk, output, '/home/alice/paging-version', b'yes')
                fetch = read_file(snapshot, '/home/alice/paging-fetch')
                summary = read_file(snapshot, '/home/alice/paging-summary')
                release = '0.40.1' if cancel_page_in else '0.39.4'
                assert f'Kernel: {release}'.encode() in fetch
                assert json.loads(summary)['kernel_release'] == release
                (output / 'fetch.txt').write_bytes(fetch)
                (output / 'sys-summary.json').write_bytes(summary)
    if recovery:
        recover_orphan(disk, output, accel, inode)
        print(f'M39d ext4 recovered an orphan held by executable mappings ({accel})')
        return
    print(f'M39d installed paging and virtio-fs passed ({accel}, ext4={ext4}, injection={inject})')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--inject', action='store_true', help='guest kernel built with M39d fault injection')
    parser.add_argument('--ext4', action='store_true', help='execute from writable ext4 and check replacement')
    parser.add_argument('--orphan-recovery', action='store_true',
                        help='cut guest power while the unlinked inode is pinned and check recovery')
    parser.add_argument('--cancel-page-in', action='store_true',
                        help='check M40a retirement during an ext4 executable page-in')
    args = parser.parse_args()
    if args.orphan_recovery and (not args.ext4 or args.inject):
        parser.error('--orphan-recovery requires --ext4 without --inject')
    if args.cancel_page_in and not (args.ext4 and args.inject):
        parser.error('--cancel-page-in requires --ext4 and --inject')
    run(args.system, args.enrolled, args.output.resolve(), args.accel, args.inject,
        args.ext4, args.orphan_recovery, args.cancel_page_in)
