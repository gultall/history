#!/usr/bin/env python3
"""Qualify native file mappings and Toybox file in an installed guest."""
import argparse
from pathlib import Path
import re
import shutil
import struct
import subprocess
from uuid import uuid4

from PIL import Image

import disk_layout
from m36_launcher import launcher
from gultall import BUILD, C_FLAGS, ROOT, acl_value, build_ext4
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m25b import backend
from qualify_m30a import FIXTURE_ACCOUNTS, layout
from qualify_m32a_login import boot_image
from qualify_m33 import sign_in
from qualify_m34d import data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import launch_terminal, read_file
from qualify_m39d import debugfs

PASS = b'M39E mappings, file identity, EOF, process faults and cleanup PASS\n'
INJECTED = b'M39E injected copies, resident policy, failed split, stale fills and copy fence PASS\n'
PAGE = 4096


def late_elf():
    """A relocatable object whose late section table determines stripped status."""
    header = struct.Struct('<16sHHIQQQIHHHHHH')
    section = struct.Struct('<IIQQQQIIQQ')
    sections = PAGE * 3
    image = bytearray(sections + 5 * section.size)
    header.pack_into(image, 0, b'\x7fELF\x02\x01\x01', 1, 62, 1, 0, 0, sections,
                     0, header.size, 0, 0, section.size, 5, 4)
    names = b'\0.text\0.symtab\0.strtab\0.shstrtab\0'
    image[64] = 0xc3  # ret
    image[128:130] = b'\0\0'
    image[160:160 + len(names)] = names
    for i, fields in enumerate((
        (1, 1, 6, 64, 1, 0, 0, 1, 0),
        (7, 2, 0, 80, 24, 3, 1, 8, 24),
        (15, 3, 0, 128, 2, 0, 0, 1, 0),
        (23, 3, 0, 160, len(names), 0, 0, 1, 0),
    ), 1):
        name, kind, flags, offset, size, link, info, alignment, entsize = fields
        section.pack_into(image, sections + i * section.size, name, kind, flags,
                          0, offset, size, link, info, alignment, entsize)
    return image


def fixtures(output, share):
    source = ROOT / 'payloads/qualification'
    controller = output / 'mapping-control.o'
    subprocess.run(C_FLAGS + [source / 'mapping_control.c', '-o', controller], check=True)
    subprocess.run(['ld.lld', '-T', ROOT / 'payloads/link.ld', '-o', share / 'mapping-control',
                    BUILD / 'entry.o', controller, BUILD / 'libgultall_posix.a'], check=True)
    layout = output / 'late.ld'
    script = (ROOT / 'payloads/link.ld').read_text()
    for section in ('text', 'rodata', 'data', 'bss'):
        script = script.replace(f' .{section}.*)', f' .{section}.* .l{section} .l{section}.*)')
    script = script.replace(' data PT_LOAD FLAGS(6);', ' data PT_LOAD FLAGS(6);\n late PT_LOAD FLAGS(4);')
    script = script.replace(' .gultall.command 0',
                            ' .late 0x400002000000 : { *(.late) } :late\n .gultall.command 0')
    layout.write_text(script)
    disk_controller = output / 'mapping-disk.o'
    subprocess.run(C_FLAGS + ['-mcmodel=large', source / 'mapping_control.c', '-o', disk_controller],
                   check=True)
    subprocess.run(['ld.lld', '-T', layout, '-o', share / 'mapping-disk',
                    BUILD / 'entry.o', disk_controller, BUILD / 'libgultall_posix.a'], check=True)
    rust = output / 'mapping-rust.a'
    subprocess.run([
        'rustc', '--edition=2024', '--crate-type=staticlib', '--target', 'x86_64-unknown-none',
        '-C', 'panic=abort', '-C', 'opt-level=2', '-C', 'relocation-model=static',
        '-C', 'no-redzone=yes', '--extern', f'gultall_posix={BUILD / "libgultall_posix.rlib"}',
        '--extern', f'gultall_syscall={BUILD / "libgultall_syscall.rlib"}',
        source / 'mapping_rust.rs', '-o', rust,
    ], check=True)
    subprocess.run(['ld.lld', '--gc-sections', '--strip-all', '-T', ROOT / 'payloads/link.ld',
                    '-o', share / 'mapping-rust', BUILD / 'entry.o', rust,
                    BUILD / 'libgultall_posix.a'], check=True)
    for name in ('mapping-control', 'mapping-disk', 'mapping-rust'):
        (share / name).chmod(0o755)
    (share / 'late.elf').write_bytes(late_elf())
    (share / 'plain.txt').write_text('Gultall file mapping fixture\n')
    (share / 'plain text.txt').write_text('The mountains are still.\n')
    (share / 'utf8-bom.txt').write_bytes(b'\xef\xbb\xbfMountain trail\n')
    (share / 'control.dat').write_bytes(b'abcd' + bytes(PAGE - 4) + b'XY')
    Image.new('RGB', (17, 13), (3, 8, 13)).save(share / 'image sample.png')


def assert_trace(log):
    maps = re.findall(r'M39E MAP root=(0x[0-9a-f]+) base=(0x[0-9a-f]+) length=0x4000 '
                      r'instance=(\d+) inode=(\d+) offset=0x0', log)
    for root, base, instance, inode in maps:
        target = hex(int(base, 16) + 3 * PAGE)
        allocate = f'M39E MAP root={root} base={base} length=0x4000 instance={instance} inode={inode}'
        fill = f'M39E FILL root={root} va={target} offset=0x3000 fault=true'
        install = f'M39E INSTALLED root={root} va={target}'
        unmap = f'M39E UNMAP root={root} base={base} length=0x4000'
        extent = log[log.index(allocate):]
        if fill in extent and install in extent and unmap in extent:
            assert extent.index(fill) < extent.index(install) < extent.index(unmap)
            break
    else:
        raise AssertionError('No lifecycle of a late ELF table page was observed')
    assert len(re.findall('M39E STALE ', log)) == 3
    assert re.search(r'M39E FILL .*offset=0x1000 fault=false', log)
    first = re.search(r'M39E FIRST_COPY_LOCKED root=(0x[0-9a-f]+)', log)
    assert first
    root = first[1]
    interval = log[first.start():]
    assert interval.index(f'M39E COPY_DONE root={root} op=5') < interval.index(f'M39E MAP root={root}')
    done = re.search(r'M39E COPY_DONE root=(0x[0-9a-f]+) op=6', log)
    assert done
    root = done[1]
    witness = f'M39E WITNESS root={root} value=0x61'
    start = log.rindex(f'M39E PAUSE root={root}', 0, log.index(witness))
    events = [f'M39E DATA_FILL_RELEASE root={root}', witness,
              f'M39E COPY_DONE root={root} op=6', f'M39E UNMAP root={root}']
    order = [log.index(event, start) for event in events]
    assert order == sorted(order), events
    for reason in ('file-mapping-eof', 'file-mapping-io', 'demand-exhausted'):
        assert f'reason={reason}' in log
    assert 'M39E TABLE_OOM' in log
    assert_frame_reclamation(log)


def frame_reclamation(log):
    assert "M39E TRACE_LOST" not in log, "Frame trace is incomplete"
    pattern = re.compile(
        r'M39E FRAME_(ALLOC|RECLAIMED) root=(0x[0-9a-f]+) va=(0x[0-9a-f]+) '
        r'pa=(0x[0-9a-f]+) kind=(data|table) lifetime=(\d+) space=(\d+)'
    )
    events = list(pattern.finditer(log))
    assert len(events) == log.count("M39E FRAME_ALLOC ") + log.count("M39E FRAME_RECLAIMED ")
    outstanding = {}
    reclaimed_by_space = {}
    reclaimed_pairs = set()
    seen = set()
    for match in events:
        event, root, va, pa, kind, lifetime, space = match.groups()
        key = (root, va, pa, kind, space)
        lifetime = int(lifetime)
        if event == 'ALLOC':
            assert lifetime not in seen, f'Reused allocation lifetime: {lifetime}'
            seen.add(lifetime)
            outstanding[lifetime] = key
        else:
            assert outstanding.pop(lifetime, None) == key, f'Reclaimed untracked frame: {key}'
            reclaimed_by_space.setdefault(space, set()).add(kind)
            reclaimed_pairs.add((space, va, kind))
    assert seen, 'No watched file-mapping frame allocations observed'
    assert min(seen) == 1 and max(seen) == len(seen), 'Missing frame allocation lifetimes'
    assert not outstanding, f'Leaked watched file-mapping frames: {outstanding}'
    return len(seen), reclaimed_by_space, reclaimed_pairs


def assert_frame_reclamation(log):
    _, reclaimed_by_space, reclaimed_pairs = frame_reclamation(log)
    unmapped = set(re.findall(r'M39E UNMAP [^\n]+ space=(\d+)', log))
    table_oom = set(re.findall(r'M39E TABLE_OOM [^\n]+ space=(\d+)', log))
    eof = set(re.findall(r'M39E FILL [^\n]+ offset=0x8000 fault=true space=(\d+)', log))
    installed = set(re.findall(r'M39E INSTALLED [^\n]+ space=(\d+)', log))
    stale_targets = set(re.findall(
        r'M39E STALE root=0x[0-9a-f]+ va=(0x[0-9a-f]+) space=(\d+)', log
    ))

    assert any(reclaimed_by_space.get(space) == {'data', 'table'} for space in unmapped), (
        f'Missing data and table reclamation on unmap: {reclaimed_by_space}'
    )
    assert any(reclaimed_by_space.get(space) == {'data', 'table'} for space in table_oom), (
        f'Missing data and table reclamation on TABLE_OOM: {table_oom} {reclaimed_by_space}'
    )
    assert any('data' in reclaimed_by_space.get(space, set()) for space in eof - installed), (
        f'Missing data reclamation on EOF: {eof} {reclaimed_by_space}'
    )
    assert any(
        reclaimed_by_space.get(space) == {'data', 'table'}
        for space in installed - unmapped - table_oom
    ), f'Missing data and table reclamation on process teardown: {reclaimed_by_space}'
    assert any((space, va, 'data') in reclaimed_pairs for va, space in stale_targets), (
        f'Missing data reclamation for stale fill: {stale_targets} {reclaimed_pairs}'
    )


def secondary_fixture(output):
    """Use the same disposable NVMe partition and disk commands as M29a."""
    tree = output / 'secondary'
    tree.mkdir()
    (tree / 'source').write_bytes(b'A' + bytes(PAGE - 1) + b'B')
    volume = output / 'secondary.ext4'
    build_ext4(tree, volume, 32)
    records = struct.Struct('<IIIBB2x32sIIII16s32s16sI')
    accounts = read_file(output / 'enrolled.img', '/state/accounts')
    alice, = [row[12] for row in records.iter_unpack(accounts[40:]) if row[0] == 1001]
    for path, directory in (('/', True), ('/source', False)):
        acl = output / 'secondary.acl'
        acl.write_bytes(acl_value(directory, 0o755 if directory else 0o600, owner=alice))
        subprocess.run(['debugfs', '-w', '-R', f'ea_set -f "{acl}" {path} trusted.gultall.acl',
                        volume], check=True, capture_output=True)
    inode = int(re.search(r'Inode: (\d+)', debugfs(volume, 'stat /source'))[1])
    blocks = tuple(map(int, debugfs(volume, 'blocks /source').split()))
    assert len(blocks) == 2, blocks
    image = output / 'secondary.img'
    disk_layout.create_image(image, uuid4(),
                             [(disk_layout.LINUX, uuid4(), 'Mapping qualification', volume)])
    return image, inode, blocks


def verify_reclaimed(output, image, inode, blocks):
    part, = layout(image).parts
    volume = disk_layout.extract_partition(image, part, output / 'reclaimed.ext4')
    statements = [debugfs(volume, f'testi <{inode}>')]
    statements += [debugfs(volume, f'testb {block}') for block in blocks]
    assert all('not in use' in line for line in statements), statements
    (output / 'reclaimed.txt').write_text(''.join(statements))
    with (output / 'reclaimed-fsck.txt').open('w') as log:
        subprocess.run(['e2fsck', '-fn', volume], stdout=log, stderr=subprocess.STDOUT, check=True)


def run(system, enrolled, host_toybox, output, accel, inject):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    export = output / 'share'
    export.mkdir()
    fixtures(output, export)
    names = ('late.elf', 'plain text.txt', 'utf8-bom.txt', 'image sample.png')
    version = subprocess.check_output([host_toybox, '--version'], text=True).strip()
    assert version == 'toybox 0.8.12', version
    expected = subprocess.check_output([host_toybox, 'file', '-b', *names], cwd=export)
    expected_stdin = subprocess.check_output([host_toybox, 'file', '-b', '-'],
                                             input=(export / 'utf8-bom.txt').read_bytes())
    assert b'not stripped' in expected and b'UTF-8 text' in expected and b'PNG image data' in expected, expected
    assert expected_stdin == b'UTF-8 text\n', expected_stdin
    (output / 'host-file.txt').write_bytes(expected)
    lines = [
        'mkdir ~/m39e-fixtures && cd ~/m39e-fixtures',
        'cp /mnt/host/late.elf . && cp "/mnt/host/plain text.txt" . && cp /mnt/host/utf8-bom.txt .',
        'cp "/mnt/host/image sample.png" . && cp /mnt/host/control.dat .',
        'cp /mnt/host/control.dat /tmp/m39e-rust.dat',
        "file -b late.elf 'plain text.txt' utf8-bom.txt 'image sample.png' > ~/m39e-parity",
        'cat utf8-bom.txt | file -b - > ~/m39e-bom-stdin',
        "file -b /mnt/host/late.elf 'plain text.txt' > ~/m39e-refusal 2> ~/m39e-error",
        'write ~/m39e-refusal-status $?',
        'man --plain file > ~/m39e-man && fetch > ~/m39e-fetch && cat /sys/summary > ~/m39e-summary',
        '/mnt/host/mapping-rust control.dat > ~/m39e-rust-ext',
        '/mnt/host/mapping-rust /tmp/m39e-rust.dat > ~/m39e-rust-ram',
        '/mnt/host/mapping-control basic /tmp/m39e-a /tmp/m39e-b > ~/m39e-ram',
    ]
    if inject:
        lines += ['cp /mnt/host/mapping-disk ./mapping-disk && '
                  'acl set ./mapping-disk --owner rwxm --world none && '
                  './mapping-disk triple control.dat > ~/m39e-triple',
                  '/mnt/host/mapping-control mount /dev/vd1p1 > ~/m39e-mount 2> ~/m39e-mount-err']
    mode = 'inject' if inject else 'basic'
    lines += [f'/mnt/host/mapping-control {mode} source other > ~/m39e-ext',
              'write ~/m39e-result $?']
    (export / 'qualify').write_text('\n'.join(lines) + '\n')
    daemon = shutil.which('virtiofsd') or '/usr/libexec/virtiofsd'
    options = ()
    if inject:
        secondary, inode, blocks = secondary_fixture(output)
        filename = str(secondary).replace(',', ',,')
        options = ('-drive', f'if=none,id=secondary,format=raw,cache=writeback,file={filename}',
                   '-device', 'virtio-blk-pci,disable-legacy=on,drive=secondary,addr=0b.0')
    with backend(daemon, export, output / 'virtiofsd.log') as (_, socket):
        with Guest(4, 'mapping', root=output, graphics=True, system_image=disk, ram=1024,
                   debug_exit=False, accel=accel, graphics_size=(800, 600),
                   host_share_socket=socket, extra_options=options) as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            label_pixels(guest.capture('version', display=0), 'Milestone 39e', 181)
            guest.wait('virtio-fs: mounted /mnt/host', timeout=60)
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            screen = launcher(guest)
            close_welcome(guest, screen, 'welcome')
            launch_terminal(screen)
            command(guest, '/bin/shell /mnt/host/qualify > ~/m39e-script-out 2> ~/m39e-script-error')
            try:
                snapshot = wait_file(guest, disk, output, '/home/alice/m39e-result', b'0', timeout=75)
            except AssertionError:
                guest.capture('failure', display=1)
                snapshot = data_snapshot(disk, output, 'incomplete.ext4', guest)
                for name in ('rust-ext', 'rust-ram', 'ram', 'ext', 'result', 'script-error', 'triple', 'mount'):
                    print(name, read_file(snapshot, f'/home/alice/m39e-{name}', missing_ok=True))
                raise
            reports = {}
            for name in ('parity', 'bom-stdin', 'refusal', 'error', 'refusal-status', 'man', 'fetch',
                         'summary', 'rust-ext', 'rust-ram', 'ram', 'ext'):
                reports[name] = read_file(snapshot, f'/home/alice/m39e-{name}')
                (output / f'{name}.txt').write_bytes(reports[name])
            assert reports['parity'] == expected, (reports['parity'], expected)
            assert reports['bom-stdin'] == expected_stdin, (reports['bom-stdin'], expected_stdin)
            assert reports['refusal-status'] == b'1'
            assert reports['refusal'].endswith(b'ASCII text\n') and b'stripped' not in reports['refusal']
            assert b'/mnt/host/late.elf: error -95' in reports['error']
            assert b'Toybox 0.8.12' in reports['man']
            assert all(b'0.39.5' in reports[name] for name in ('fetch', 'summary'))
            assert reports['ram'] == PASS
            assert reports['ext'] == (INJECTED if inject else b'') + PASS
            assert all(reports[name] == b'M39E Rust mapping PASS\n' for name in ('rust-ram', 'rust-ext'))
            if inject:
                triple = read_file(snapshot, '/home/alice/m39e-triple')
                (output / 'triple.txt').write_bytes(triple)
                assert triple == b'M39E disk ELF copy, data fill and unmap fence order PASS\n'
                mount = read_file(snapshot, '/home/alice/m39e-mount')
                mount_err = read_file(snapshot, '/home/alice/m39e-mount-err')
                (output / 'mount.txt').write_bytes(mount)
                (output / 'mount-err.txt').write_bytes(mount_err)
                assert (mount + mount_err).count(b'Volume is busy.') == 2
                assert mount.count(b'Unmounted /dev/vd1p1') == 2
                assert mount.endswith(b'M39E mount pin, paused fill pin and remount PASS\n')
                assert_trace(guest.text(raw=True))
    if inject:
        verify_reclaimed(output, secondary, inode, blocks)
    print('M39e installed file mappings and Toybox parity PASS', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('host_toybox', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--inject', action='store_true')
    args = parser.parse_args()
    run(args.system.resolve(), args.enrolled.resolve(), args.host_toybox.resolve(),
        args.output.resolve(), args.accel, args.inject)


if __name__ == '__main__':
    main()
