#!/usr/bin/env python3
"""Boot Gultall with an independently generated committed ext4 transaction."""
import boot_configuration
import json
import os
import shutil

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m18a import Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m22 import normal_letters
from qualify_m23 import FEATURES, debug, run

ROOT = gultall.BUILD / 'm24-replay'
BLOCK_BYTES = 4096
CONTENTS = 'journal replay check'
MODIFIED = 'journal modify check'


def fixture():
    source = ROOT / 'tree'
    (source / 'left').mkdir(parents=True, exist_ok=True)
    (source / 'right').mkdir(exist_ok=True)
    (source / 'left/before').write_text(CONTENTS + '\n')
    (source / 'growth').write_text('seed\n')
    (source / 'padding').write_bytes(b'')
    (source / 'growthalias').unlink(missing_ok=True)
    os.link(source / 'growth', source / 'growthalias')
    (source / 'alias').unlink(missing_ok=True)
    os.link(source / 'left/before', source / 'alias')
    disk = ROOT / 'pending.raw'
    with disk.open('wb') as stream:
        stream.truncate(64 * 1024 * 1024)
    run('mke2fs', '-q', '-F', '-t', 'ext4', '-b', str(BLOCK_BYTES), '-I', '256',
        '-O', FEATURES + ',has_journal', '-E', 'lazy_itable_init=0', '-d', source, disk)
    debug(disk, 'fallocate /growth 2 4', write=True)
    changed = ROOT / 'changed.raw'
    shutil.copyfile(disk, changed)
    debug(changed, 'ln /left/before /right/after', write=True)
    debug(changed, 'unlink /left/before', write=True)
    run('e2fsck', '-fn', changed)
    blocks = [int(debug(disk, f'bmap /{directory} 0').splitlines()[-1])
              for directory in ('left', 'right')]
    payload = ROOT / 'transaction.block'
    with changed.open('rb') as stream, payload.open('wb') as transaction:
        for block in blocks:
            stream.seek(block * BLOCK_BYTES)
            transaction.write(stream.read(BLOCK_BYTES))
    commands = ROOT / 'journal.commands'
    destinations = ','.join(map(str, blocks))
    commands.write_text(
        f'journal_open -c -v 3\njournal_write -b {destinations} {payload}\njournal_close\n')
    run('debugfs', '-w', '-f', commands, disk)
    state = run('dumpe2fs', '-h', disk)
    assert 'needs_recovery' in state and 'Journal start:            1' in state
    assert '/before/' in debug(disk, 'ls -p /left')
    assert '/after/' not in debug(disk, 'ls -p /right')
    return disk


def boot(name, image, disk, *, cut_at=None, marker=None, reclaims=0, block_size=4096,
         expected=CONTENTS, read_path='/mount/disk/right/after'):
    options = ['-drive', f'if=none,id=m24,format=raw,cache=writeback,file={disk}',
               '-device', 'virtio-blk-pci,disable-legacy=on,drive=m24,addr=07.0,'
                          f'logical_block_size={block_size},physical_block_size={block_size}']
    guest = Guest(4, name, root=ROOT, image=image, extra_options=options,
                  ram=1024, graphics=True, debug_exit=False)
    try:
        if cut_at:
            guest.wait(cut_at, timeout=60)
            return
        if marker:
            guest.wait(marker, timeout=60)
            if reclaims:
                guest.wait('M24 ext4 orphan reclaimed', count=reclaims, timeout=60)
            guest.wait('init: desktop ready', timeout=60)
            return
        guest.wait('BOOT 1: kernel entry', timeout=45)
        label_pixels(guest.capture('version', display=0), 'Milestone 24', 181)
        guest.wait('init: desktop ready', timeout=60)
        if read_path is None:
            return
        screen = Desktop(guest)
        screen.menu()
        screen.click(25, screen.app_y(0))
        screen.see('shell', lambda im: bar(im, A, len(PROMPT), 2, GRAY))
        letters = normal_letters(guest, screen)
        type_text(guest, 'cat ' + read_path + '\n')
        screen.see('read-replayed-name', lambda im: expected in read_rows(im, letters, A, 48, 11))
    finally:
        guest.close()


def boot_case(image, case):
    result = ROOT / f'case-{case}.img'
    shutil.copyfile(image, result)
    settings = ROOT / f'case-{case}.conf'
    boot_configuration.extract_text(result, settings)
    settings.write_text(settings.read_text().replace(
        'm24-disk=00:07.0', f'm24-disk=00:07.0 m23-test={case}'))
    boot_configuration.store_text(result, settings)
    return result


def free_blocks(disk):
    for line in run('dumpe2fs', '-h', disk).splitlines():
        if line.startswith('Free blocks:'):
            return int(line.split()[-1])
    raise ValueError('missing ext4 free-block count')


def orphan_head(disk):
    with disk.open('rb') as stream:
        stream.seek(1024 + 0xe8)
        return int.from_bytes(stream.read(4), 'little')


def main():
    ROOT.mkdir(parents=True, exist_ok=True)
    disk = fixture()
    os.environ['GULTALL_M24_DISK'] = '00:07.0'
    os.environ['GULTALL_M23_TESTS'] = '1'
    os.environ['GULTALL_M23_CASE'] = '20'
    cut_image = ROOT / 'cut.img'
    shutil.copyfile(gultall.build(), cut_image)
    del os.environ['GULTALL_M23_CASE']
    config = ROOT / 'init-write'
    config.mkdir(exist_ok=True)
    for name in ('desktop.jsonc', 'desktop-shell.jsonc'):
        shutil.copyfile(gultall.ROOT / 'config/init' / name, config / name)
    service = {'version': 1, 'startup': 'completed', 'path': '/tests/m23_probe',
               'args': ['m23_probe', 'write'], 'wait': 'fatal_nonzero', 'grants': []}
    (config / 'write.jsonc').write_text(json.dumps(service))
    os.environ['GULTALL_INIT_CONFIG'] = str(config)
    write_image = ROOT / 'write.img'
    shutil.copyfile(gultall.build(firmware_desktop=True), write_image)
    del os.environ['GULTALL_INIT_CONFIG']
    del os.environ['GULTALL_M23_TESTS']
    image = gultall.build()
    boot('cut', cut_image, disk,
         cut_at='M24 replay first home block stable; awaiting power cut')
    state = run('dumpe2fs', '-h', disk)
    assert 'needs_recovery' in state and 'Journal start:            1' in state
    assert '/before/' not in debug(disk, 'ls -p /left')
    assert '/after/' not in debug(disk, 'ls -p /right')
    boot('recover', image, disk)
    state = run('dumpe2fs', '-h', disk)
    assert 'needs_recovery' not in state and 'Journal start:            0' in state
    assert '/after/' in debug(disk, 'ls -p /right')
    assert '/before/' not in debug(disk, 'ls -p /left')
    run('e2fsck', '-fn', disk)

    uninterrupted = ROOT / 'uninterrupted.raw'
    shutil.copyfile(disk, uninterrupted)
    boot('write', write_image, uninterrupted,
         marker='M24 native fs_write, concurrent alias updates and readback PASS', reclaims=5)
    assert 'JKurnal modify check' in debug(uninterrupted, 'cat /right/after')
    grown = ROOT / 'grown.bin'
    grown.unlink(missing_ok=True)
    debug(uninterrupted, f'dump /growthalias {grown}')
    data = grown.read_bytes()
    assert data == b'seed\n' + bytes(21 * BLOCK_BYTES + 1 - 5)
    assert 'Blockcount: 8' in debug(uninterrupted, 'stat /growthalias')
    assert 'guest created' in debug(uninterrupted, 'cat /created/replacement')
    assert 'Size: 8192' in debug(uninterrupted, 'stat /created')
    assert '/destdir/' in debug(uninterrupted, 'ls -p /left')
    run('e2fsck', '-fn', uninterrupted)

    rename_disk = ROOT / 'rename.raw'
    shutil.copyfile(disk, rename_disk)
    boot('cut-rename', boot_case(write_image, 22), rename_disk,
         cut_at='M24 native journal start stable; awaiting power cut')
    assert '/after/' in debug(rename_disk, 'ls -p /right')
    assert '/durable/' not in debug(rename_disk, 'ls -p /right')
    boot('recover-rename', image, rename_disk, read_path='/mount/disk/right/durable')
    assert '/after/' not in debug(rename_disk, 'ls -p /right')
    run('e2fsck', '-fn', rename_disk)

    orphan_disk = ROOT / 'orphan.raw'
    shutil.copyfile(disk, orphan_disk)
    old_free = free_blocks(orphan_disk)
    boot('cut-orphan', boot_case(write_image, 23), orphan_disk,
         cut_at='M24 unlinked inode remains open; awaiting power cut')
    assert orphan_head(orphan_disk) != 0 and free_blocks(orphan_disk) == old_free
    boot('recover-orphan', image, orphan_disk, read_path=None)
    assert orphan_head(orphan_disk) == 0 and free_blocks(orphan_disk) == old_free + 1
    run('e2fsck', '-fn', orphan_disk)

    full_disk = ROOT / 'full.raw'
    shutil.copyfile(disk, full_disk)
    debug(full_disk, f'fallocate /padding 0 {free_blocks(full_disk) - 1}', write=True)
    assert free_blocks(full_disk) == 0
    boot('full', boot_case(write_image, 24), full_disk,
         marker='M24 disk-full write rolled back PASS')
    assert free_blocks(full_disk) == 0
    run('e2fsck', '-fn', full_disk)

    failed_disk = ROOT / 'failed.raw'
    shutil.copyfile(disk, failed_disk)
    boot('failed-checkpoint', boot_case(write_image, 25), failed_disk,
         marker='M24 failed checkpoint blocks cached namespace PASS')
    assert '/after/' in debug(failed_disk, 'ls -p /right')
    boot('recover-checkpoint', image, failed_disk, read_path='/mount/disk/right/recovered')
    assert '/after/' not in debug(failed_disk, 'ls -p /right')
    run('e2fsck', '-fn', failed_disk)

    funding_disk = ROOT / 'funding.raw'
    shutil.copyfile(disk, funding_disk)
    boot('pre-submission-oom', boot_case(write_image, 26), funding_disk,
         marker='M24 pre-submission ENOMEM keeps volume usable PASS')
    assert 'Xournal replay check' in debug(funding_disk, 'cat /right/after')
    run('e2fsck', '-fn', funding_disk)

    for case, checkpoint, marker in [
        (27, False, 'M24 recovery marker stable; awaiting power cut'),
        (28, True, 'M24 checkpoint stable before clearing recovery; awaiting power cut'),
    ]:
        marker_disk = ROOT / f'marker-{case}.raw'
        shutil.copyfile(disk, marker_disk)
        boot(f'cut-marker-{case}', boot_case(write_image, case), marker_disk, cut_at=marker)
        state = run('dumpe2fs', '-h', marker_disk)
        assert 'needs_recovery' in state and 'Journal start:            0' in state
        listing = debug(marker_disk, 'ls -p /right')
        assert ('/marker/' in listing) == checkpoint
        assert ('/after/' in listing) != checkpoint
        name = 'marker' if checkpoint else 'after'
        boot(f'recover-marker-{case}', image, marker_disk, read_path=f'/mount/disk/right/{name}')
        assert 'needs_recovery' not in run('dumpe2fs', '-h', marker_disk)
        run('e2fsck', '-fn', marker_disk)

    small_unit_disk = ROOT / 'unsupported-512.raw'
    shutil.copyfile(disk, small_unit_disk)
    boot('reject-512', boot_case(write_image, 29), small_unit_disk,
         marker='M24 512-byte write unit rejected PASS', block_size=512)
    assert small_unit_disk.read_bytes() == disk.read_bytes()

    boot('cut-write', boot_case(write_image, 21), disk,
         cut_at='M24 native journal start stable; awaiting power cut')
    assert 'needs_recovery' in run('dumpe2fs', '-h', disk)
    assert CONTENTS in debug(disk, 'cat /right/after')
    boot('reboot', image, disk, expected=MODIFIED)
    assert MODIFIED in debug(disk, 'cat /right/after')
    run('e2fsck', '-fn', disk)
    print('M24 power cut, replay, fs_write, reboot, splash and e2fsck PASS', flush=True)


if __name__ == '__main__':
    main()
