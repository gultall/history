#!/usr/bin/env python3
"""Exercise native links through the stock Gultall shell on a disposable system disk."""
import argparse
from pathlib import Path
import shutil

import gultall
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m23 import debug
from qualify_m24_replay import free_blocks
from qualify_m25a import ROOT_OFFSET, extract_root
from qualify_m27_usb_root import ROOT_BOOT, USB_ROOT, boot, prepare, require_power_event

INLINE_TARGET = './' * 26 + 'pkg/run'
EXTENT_TARGET = './/' + './' * 25 + 'pkg/run'


def ready(guest, verify_pixels=False):
    guest.wait('BOOT 1: kernel entry', timeout=65)
    if verify_pixels:
        label_pixels(guest.capture('version', display=0), 'Milestone 28a', 181)
    guest.wait(USB_ROOT, timeout=65)
    guest.wait(ROOT_BOOT)
    guest.wait('gultall:/ $ ')
    assert 'OS VERSION: Milestone 28a' in guest.text()


def command(guest, line, expected=None, cwd='/'):
    before = guest.text()
    prompt = f'gultall:{cwd} $ '
    type_text(guest, line + '\n')
    guest.wait(prompt, count=before.count(prompt) + 1)
    output = guest.text()[len(before):].replace('\x18\x1b[0m\x1b[?25h', '')
    output = output.split('\n', 1)[1].removesuffix(prompt)
    if expected is not None:
        assert expected in output.splitlines(), (line, output)
    else:
        assert 'error -' not in output, (line, output)
    return output


def exercise(guest):
    def run(*args, **kwargs):
        return command(guest, *args, **kwargs)

    run('mkdir /links /links/pkg /links/aliases')
    run('cp /bin/echo /links/pkg/run')
    run('ln -s ../pkg/run /links/aliases/relative')
    run('export PATH=/links/aliases:/bin')
    run('relative relative-expanded', 'relative-expanded')
    run('rm /links/aliases/relative')
    run('/links/pkg/run target-retained', 'target-retained')

    run('ln -s /links/pkg/run /links/absolute')
    run('/links/absolute absolute-expanded', 'absolute-expanded')
    run('ln -s pkg /links/hop')
    run('ln -s hop/run /links/nested')
    run('/links/nested nested-expanded', 'nested-expanded')
    run('/links/hop/run intermediate-expanded', 'intermediate-expanded')
    run('mkdir /links/hop/created')
    run('cd /links/hop/created', cwd='/links/pkg/created')
    run('pwd', '/links/pkg/created', cwd='/links/pkg/created')
    run('cd /')
    run('rmdir /links/hop', 'rmdir: /links/hop: error -20')

    run('ln -s /tmp /links/scratch')
    run('write /links/scratch/note mount-traversed')
    run('cat /tmp/note', 'mount-traversed')
    run('cd /links/scratch/..')
    run('pwd', '/')
    run('ln -s pkg/run/ /links/slashed')
    run('cat /links/slashed', 'cat: /links/slashed: error -20')
    run('cat /links/absolute/', 'cat: /links/absolute/: error -20')

    run('ln -s missing /links/dangling')
    run('cat /links/dangling', 'cat: /links/dangling: error -2')
    run('ln -s /bin/true /links/dangling', 'ln: /links/dangling: error -17')
    run('ls /links', 'dangling')
    run('rm /links/dangling')
    run('ln -s loop2 /links/loop1')
    run('ln -s loop1 /links/loop2')
    run('cat /links/loop1', 'cat: /links/loop1: error -40')
    run('rm /links/loop1 /links/loop2')
    run('ln -s "" /links/empty', 'ln: /links/empty: error -22')
    run('ln -s /bin/true /tmp/link', 'ln: /tmp/link: error -95')
    run('ln -s /bin/true /links/trailing/', 'ln: /links/trailing/: error -22')
    assert 'usage:' in run('ln target /links/missing-option')
    run('echo $?', '2')

    # Check both sides of the inode-resident ext4 storage boundary.
    run(f'ln -s {INLINE_TARGET} /links/inline')
    run(f'ln -s {EXTENT_TARGET} /links/extent')
    run('/links/inline inline-expanded', 'inline-expanded')
    run('/links/extent extent-expanded', 'extent-expanded')
    run(f'ln -s {EXTENT_TARGET} /links/extent-remove')
    run('rm /links/extent-remove')
    assert 'Create a symbolic link on writable ext4' in run('man --plain ln')


def shutdown(guest):
    type_text(guest, 'shutdown')
    guest.key('ret', True, delay=0)
    require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')


def no_free_blocks(image, root_volume, output, accel):
    full = output / 'full.img'
    volume = full.with_suffix('.ext4')
    shutil.copyfile(image, full)
    shutil.copyfile(root_volume, volume)
    debug(volume, 'write /dev/null /links/padding', write=True)
    debug(volume, f'fallocate /links/padding 0 {free_blocks(volume) - 1}', write=True)
    assert free_blocks(volume) == 0
    with full.open('r+b') as disk, volume.open('rb') as root:
        disk.seek(ROOT_OFFSET)
        shutil.copyfileobj(root, disk)

    guest = boot(output, 'full', full, accel)
    try:
        ready(guest)
        command(guest, f'ln -s {EXTENT_TARGET} /links/no-space', 'ln: /links/no-space: error -28')
        command(guest, 'cat /links/no-space', 'cat: /links/no-space: error -2')
        command(guest, f'ln -s {INLINE_TARGET} /links/no-space')
        command(guest, '/links/no-space volume-usable', 'volume-usable')
        shutdown(guest)
    finally:
        guest.close()
    assert free_blocks(extract_root(full)) == 0
    print(f'{accel}: M28a block allocation failure leaves no link and ext4 remains usable', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'gultall-system.img')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm28a')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    image = prepare(args.image.resolve(), output)
    for rebooted, name in enumerate(('initial', 'after-shutdown')):
        guest = boot(output, name, image, args.accel)
        try:
            ready(guest, verify_pixels=not rebooted)
            if rebooted:
                command(guest, '/links/inline reboot-inline', 'reboot-inline')
                command(guest, '/links/extent reboot-extent', 'reboot-extent')
                command(guest, 'cat /links/aliases/relative',
                        'cat: /links/aliases/relative: error -2')
                command(guest, 'cat /links/extent-remove', 'cat: /links/extent-remove: error -2')
                command(guest, 'cat /links/scratch/note', 'cat: /links/scratch/note: error -2')
            else:
                exercise(guest)
            shutdown(guest)
        finally:
            guest.close()
    volume = extract_root(image)
    inline = debug(volume, 'stat /links/inline')
    extent = debug(volume, 'stat /links/extent')
    assert 'Type: symlink' in inline and 'Size: 59' in inline and 'Fast link dest:' in inline, inline
    assert 'Type: symlink' in extent and 'Size: 60' in extent and 'EXTENTS:' in extent, extent
    print(f'{args.accel}: M28a shell, ext4 link formats, shutdown, persistence and e2fsck PASS', flush=True)
    no_free_blocks(image, volume, output, args.accel)


if __name__ == '__main__':
    main()
