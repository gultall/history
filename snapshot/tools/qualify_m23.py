#!/usr/bin/env python3
"""Qualify M23 through read-only QEMU disks and native guest filesystem calls."""
import boot_configuration
import argparse
import contextlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters

ROOT = gultall.BUILD / 'm23'
FEATURES = 'none,filetype,extent,sparse_super,large_file,extra_isize,metadata_csum'


def run(*args):
    return subprocess.check_output(args, text=True, stderr=subprocess.STDOUT)


def debug(image, command, write=False):
    return run('debugfs', *(['-w'] if write else []), '-R', command, image)


def boot_image(mode, block, selected=True):
    tag = f'{mode}-{block}-{selected}'
    image = ROOT / f'boot-{tag}.img'
    options = {'GULTALL_M23_DISK': '00:07.0' if selected else None, 'GULTALL_M23_CASE': None}
    if mode != 'desktop':
        conf = ROOT / f'init-{tag}'
        conf.mkdir(exist_ok=True)
        for name in ('desktop.jsonc', 'desktop-shell.jsonc'):
            shutil.copyfile(gultall.ROOT / 'config/init' / name, conf / name)
        service = {'version': 1, 'startup': 'completed', 'path': '/tests/m23_probe',
                   'args': ['m23_probe', mode, str(block // 1024)], 'wait': 'fatal_nonzero', 'grants': []}
        (conf / 'probe.jsonc').write_text(json.dumps(service))
        options.update(GULTALL_INIT_CONFIG=str(conf), GULTALL_M23_TESTS='1')
    else:
        options.update(GULTALL_INIT_CONFIG=None, GULTALL_M23_TESTS=None)
    old = {key: os.environ.get(key) for key in options}
    try:
        for key, value in options.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
        # Keep the storage fixtures independent of asynchronous virtio GPU
        # discovery. The shipping demonstration below uses the default GPU.
        shutil.copyfile(gultall.build(firmware_desktop=mode != 'desktop'), image)
    finally:
        for key, value in old.items():
            if value is None:
                os.environ.pop(key, None)
            else:
                os.environ[key] = value
    return image


def tree(path, block):
    if path.exists():
        shutil.rmtree(path)
    path.mkdir()
    for sub in ('left', 'right', 'kinds', 'chain', 'topic', 'enumcold', 'retry', 'badlate'):
        (path / sub).mkdir()
    (path / 'left/alias').write_bytes(b'linked file')
    os.link(path / 'left/alias', path / 'right/alias')
    (path / 'kinds/a-first').touch()
    os.mkfifo(path / 'kinds/b-fifo')
    (path / 'kinds/b-symlink').symlink_to('a-first')
    (path / 'kinds/c-last').touch()
    (path / 'kinds/long').symlink_to('./' * 28 + 'a-first')
    for i in range(41):
        (path / 'chain' / f'{i:02d}').symlink_to(f'{i + 1:02d}' if i < 40 else '../kinds/a-first')
    for sub in ('enumcold', 'retry'):
        (path / sub / 'only').write_text('one entry\n')
    (path / 'topic/readme').write_text('M23 EXT4 VERIFIED\n')
    (path / 'data').write_bytes(b'A' * 16384)
    shutil.copyfile(gultall.BUILD / 'm23_child.elf', path / 'child')
    for i in range(500):
        (path / 'badlate' / f'z{i:07d}').touch()
    for n in (64, 128, 256, 512):
        directory = path / f'scalen{n:07d}'
        directory.mkdir()
        for i in range(n):
            (directory / f'n{i * 2:07d}').touch()
    with (path / 'fragment').open('wb') as f:
        for logical in range(0, 3000, 2):
            f.seek(logical * block)
            f.write(bytes([1 + logical % 251]) * block)


def fixture(block):
    image = ROOT / f'ext4-{block}.raw'
    source = ROOT / f'tree-{block}'
    tree(source, block)
    with image.open('wb') as f:
        f.truncate(64 * 1024**2)
    assert '1.47.4' in run('mke2fs', '-V')
    run('mke2fs', '-q', '-F', '-t', 'ext4', '-b', str(block), '-I', '256',
        '-O', FEATURES, '-E', 'lazy_itable_init=0', '-d', source, image)
    debug(image, 'fallocate /fragment 3 3', write=True)
    with image.open('rb') as f:
        f.seek(1024)
        sb = f.read(1024)
    assert struct.unpack_from('<III', sb, 0x5c) == (0, 0x42, 0x443)
    assert struct.unpack_from('<H', sb, 0x3a) == (1,)
    description = run('dumpe2fs', '-h', image)
    check = run('e2fsck', '-fn', image)
    extents = debug(image, 'dump_extents /fragment')
    assert re.search(r'^\s*0/\s*2\s', extents, re.M), extents[:1000]
    assert re.search(r'^\s*1/\s*2\s', extents, re.M), extents[:1000]
    assert re.search(r'^\s*2/\s*2\s', extents, re.M), extents[:1000]
    assert 'Uninit' in extents, extents[:1000]
    (ROOT / f'profile-{block}.txt').write_text(description + check + extents)
    return image


def crc32c(data):
    value = 0xffffffff
    for byte in data:
        value ^= byte
        for _ in range(8):
            value = (value >> 1) ^ (0x82f63b78 if value & 1 else 0)
    return value


def variant(image, name):
    target = ROOT / f'{name}.raw'
    shutil.copyfile(image, target)
    return target


def change_super(image, fields):
    with image.open('r+b') as f:
        f.seek(1024)
        data = bytearray(f.read(1024))
        assert crc32c(data[:1020]) == struct.unpack_from('<I', data, 1020)[0]
        for offset, kind, value in fields:
            struct.pack_into(kind, data, offset, value)
        struct.pack_into('<I', data, 1020, crc32c(data[:1020]))
        f.seek(1024)
        f.write(data)


def flip(image, offset):
    with image.open('r+b') as f:
        f.seek(offset)
        value = f.read(1)
        assert value
        f.seek(offset)
        f.write(bytes([value[0] ^ 1]))


def mapped_block(image, path, logical):
    report = debug(image, f'bmap {path} {logical}')
    return int(report.splitlines()[-1])


def ea_inode_variant(image):
    target = variant(image, 'ea-inode')
    name = '/badlate/z0000499'
    assert re.search(r'Flags: 0x80000\b', debug(target, f'stat {name}'))
    # Add EXT4_EA_INODE_FL to the last member. debugfs updates its inode checksum
    # and leaves the superblock feature words and the directory entries intact.
    debug(target, f'set_inode_field {name} flags 0x280000', write=True)
    report = debug(target, f'stat {name}')
    assert re.search(r'Type: regular.*Flags: 0x280000\b', report), report
    assert 'Inode checksum:' in report, report
    (ROOT / 'ea-inode.txt').write_text(report)
    return target


def corruptions(image, block):
    other_feature = variant(image, 'dir-index')
    change_super(other_feature, [(0x5c, '<I', 0x20)])
    dirty = variant(image, 'dirty')
    change_super(dirty, [(0x3a, '<H', 0)])
    journal = variant(image, 'needs-recovery')
    run('tune2fs', '-j', journal)
    change_super(journal, [(0x60, '<I', 0x46)])
    bad_super = variant(image, 'bad-super')
    flip(bad_super, 1024 + 1020)
    bad_root = variant(image, 'bad-root')
    flip(bad_root, (mapped_block(image, '/', 0) + 1) * block - 4)
    bad_child = variant(image, 'bad-child')
    stat = debug(image, 'stat /badlate')
    size = int(re.search(r'\bSize:\s*(\d+)', stat)[1])
    assert size >= 2 * block and size % block == 0
    flip(bad_child, (mapped_block(image, '/badlate', size // block - 1) + 1) * block - 4)
    bad_extent = variant(image, 'bad-extent')
    extents = debug(image, 'dump_extents /fragment')
    external = int(re.search(r'^\s*0/\s*2\s+1/\s*\d+\s+0\s+-\s+\d+\s+(\d+)', extents, re.M)[1])
    with image.open('rb') as f:
        f.seek(external * block + 4)
        maximum = struct.unpack('<H', f.read(2))[0]
    flip(bad_extent, external * block + 12 + maximum * 12)
    for name, candidate in [('dir_index', other_feature), ('not clean', dirty), ('needs_recovery', journal)]:
        report = run('dumpe2fs', '-h', candidate)
        assert name in report, report
        (ROOT / f'{candidate.stem}.txt').write_text(report)
    return [other_feature, dirty, journal, bad_super, bad_root], bad_child, bad_extent


def case_image(image, case):
    clone = ROOT / f'case-{case}.img'
    config = ROOT / f'case-{case}.conf'
    shutil.copyfile(image, clone)
    boot_configuration.extract_text(gultall.esp_volume(clone), config)
    config.write_text(config.read_text().replace('m23-disk=00:07.0', f'm23-disk=00:07.0 m23-test={case}'))
    boot_configuration.store_text(gultall.esp_volume(clone), config)
    config.unlink()
    return clone


def disk_options(image, logical, address='07.0', identifier='m23'):
    return ['-drive', f'if=none,id={identifier},format=raw,readonly=on,file={image}',
            '-device', f'virtio-blk-pci,disable-legacy=on,drive={identifier},addr={address},'
            f'logical_block_size={logical},physical_block_size={logical}']


@contextlib.contextmanager
def guest(name, image, disk=None, logical=512, cpus=1, address='07.0', unrelated=False):
    options = [] if disk is None else disk_options(disk, logical, address)
    if unrelated:
        options += disk_options(disk, logical, '0f.0', 'unrelated')
    instance = Guest(cpus, name, root=ROOT, image=image, extra_options=options,
                     ram=1024, graphics=True, debug_exit=False)
    try:
        yield instance
    finally:
        instance.close()


def probe(name, image, disk=None, logical=512, cpus=1, address='07.0', unrelated=False, expect=()):
    with guest(name, image, disk, logical, cpus, address, unrelated) as g:
        g.wait('M23 probe complete PASS', timeout=45)
        g.wait('init: desktop ready')
        for marker in expect:
            g.wait(marker)
        for line in g.text().splitlines():
            if line.startswith('M23 '):
                print(f'{name} {line}', flush=True)


def desktop(image, disk):
    with guest('desktop', image, disk) as g:
        g.wait('BOOT 1: kernel entry', timeout=45)
        label_pixels(g.capture('version', display=0), 'Milestone 23', 181)
        g.wait('init: desktop ready')
        screen = Desktop(g)
        screen.menu()
        screen.click(25, screen.app_y(0))
        screen.see('shell', lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        letters = normal_letters(g, screen)
        has = lambda text: lambda im: text in read_rows(im, letters, A, 48, 11)
        type_text(g, 'cd /mount/disk/topic\n')
        type_text(g, 'ls\n')
        screen.see('list', has('readme'))
        type_text(g, 'cat readme\n')
        screen.see('read', has('M23 EXT4 VERIFIED'))
        type_text(g, 'cat /etc/version.jsonc\n')
        screen.see('ramfs', lambda im: any('Milestone 23' in row for row in read_rows(im, letters, A, 48, 11)))
        print('M23 normal image splash, Terminal navigation and ramfs PASS', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--section', choices=('full', 'storage', 'desktop', 'boot'), default='full')
    args = parser.parse_args()
    ROOT.mkdir(exist_ok=True)
    first = boot_image('full', 1024)
    image = fixture(1024)
    if args.section in ('full', 'storage'):
        probe('ext4-1024-512', first, image, cpus=4)
        for block in (2048, 4096):
            boot = boot_image('reverse', block)
            disk = fixture(block)
            probe(f'ext4-{block}-512', boot, disk)
            if block == 4096:
                probe('ext4-4096-4096', boot, disk, logical=4096)
        rejected, child, extent = corruptions(image, 1024)
        absent = boot_image('x', 1024)
        for disk in rejected:
            probe(f'reject-{disk.stem}', absent, disk)
        probe('reject-1024-4096', absent, image, logical=4096)
        probe('corrupt-child', boot_image('directory', 1024), child)
        probe('corrupt-extent', boot_image('extent', 1024), extent)
        probe('corrupt-ea-inode', boot_image('attribute', 1024), ea_inode_variant(image),
              expect=('M23 EA_INODE rejected with directory rollback PASS',))
    if args.section in ('full', 'boot'):
        absent = boot_image('x', 1024)
        light = boot_image('reverse', 1024)
        opt_out = boot_image('x', 1024, selected=False)
        probe('diskless', opt_out)
        probe('disk-unselected', opt_out, image)
        probe('wrong-function', absent, image, address='0f.0')
        for case, expected, example in (
            (1, 'selected waited and unrelated pending at init PASS', light),
            (2, 'selected early outcome and unrelated pending at init PASS', light),
            (3, 'selected failure and unrelated pending at init PASS', absent),
            (4, 'selected failure and unrelated pending at init PASS', absent),
            (5, 'boot mount atomic visibility PASS', light),
        ):
            probe(f'boot-{case}', case_image(example, case), image,
                  cpus=4 if case == 5 else 1, unrelated=case <= 4, expect=(expected,))
        for case in range(10, 19):
            probe(f'alloc-{case}', case_image(absent, case), image,
                  expect=('M23 mount failure: NoMemory', f'boot mount allocation rollback case={case} PASS'))
    if args.section in ('full', 'desktop'):
        desktop(boot_image('desktop', 1024), image)


if __name__ == '__main__':
    main()
