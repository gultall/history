#!/usr/bin/env python3
"""Exercise the M30a corrective paths in the native guest on disposable media."""
import argparse
from hashlib import sha256
from itertools import groupby
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import time
from uuid import uuid4

import disk_layout
import gultall
from qualify_m19b import type_text
from qualify_m30a import (
    ACK, INSTALL, PRIMARY, DESTRUCTIVE, GRAY, PROMPT, STATUS_RULE, Guest, attach, bar,
    complete, confirmation, digest, installer, installer_setup, is_review,
    is_setup, layout, normal_letters, observe, on_review, pixel, terminal_command, wait_for_install,
)
from qualify_m26 import arm_flush_error, once_flush_error
from qualify_m27_usb_root import command


def reviewed_without_install(guest, desktop):
    desktop.click(845, 597)
    def blocked_review(image):
        return on_review(image) and pixel(image, *ACK) == bytes.fromhex('07172d')

    screen = observe(guest, 'blocked-review', blocked_review)
    assert not is_review(screen), 'Unsafe plan exposed the Install action'
    desktop.click(853, 596)
    desktop.click(425, 546)
    desktop.key('y')
    screen = observe(guest, 'still-blocked', blocked_review)
    assert pixel(screen, *INSTALL) != PRIMARY


def install_guest(case, image, accel, targets):
    source = case / 'live.img'
    shutil.copyfile(image, source)
    return Guest(4, 'guest', root=case, system_image=source, graphics=True,
                 ram=1024, accel=accel, debug_exit=False, extra_options=attach(targets))


def mbr(case, image, accel):
    target = case / 'boot.img'
    with target.open('xb') as disk:
        disk.truncate(384 << 20)
    subprocess.run(['sfdisk', target], input='label: dos\nstart=524288,size=131072,type=83\n',
                   text=True, check=True)
    volume = case / 'existing.ext4'
    with volume.open('xb') as disk:
        disk.truncate(64 << 20)
    subprocess.run(['mke2fs', '-q', '-F', '-t', 'ext4', volume], check=True)
    with target.open('r+b') as disk, volume.open('rb') as existing:
        disk.seek(256 << 20)
        shutil.copyfileobj(existing, disk)
    before = digest(target)
    with install_guest(case, image, accel, [target]) as guest:
        desktop = installer_setup(guest)
        reviewed_without_install(guest, desktop)
        assert digest(target) == before
        desktop.click(232, 596)
        observe(guest, 'setup-again', is_setup)
        desktop.key('e')
        desktop.click(845, 597)
        observe(guest, 'explicit-map-replacement', is_review)
        complete(guest, desktop)
    assert all(part.last < 524288 for part in layout(target).parts)
    with target.open('rb') as disk:
        disk.seek(256 << 20)
        assert disk.read(64 << 20) == volume.read_bytes()
    print('R30A-01: default blocked and full disk unchanged. Explicit replacement installed.'
          ' Old ext4 bytes beyond the new partitions remained intact.', flush=True)


def write_gpt(path, table):
    size = 384 << 20
    front, back = table.tables(size // 512)
    with path.open('xb') as disk:
        disk.write(front)
        disk.seek(size - len(back))
        disk.write(back)


def clones(case, image, accel):
    boot, data = case / 'boot.img', case / 'data.img'
    table = disk_layout.Layout(uuid4(), (
        disk_layout.Partition(disk_layout.LINUX, uuid4(), 2048, 2048, 'Existing volume'),
    ))
    for path in (boot, data):
        write_gpt(path, table)
    before = (digest(boot), digest(data))
    with install_guest(case, image, accel, [boot, data]) as guest:
        desktop = installer_setup(guest, split=True)
        reviewed_without_install(guest, desktop)
    assert (digest(boot), digest(data)) == before
    print('R30A-02: split layout with cloned GPT GUIDs blocked. Both disks unchanged.',
          flush=True)


def changed(case, image, accel, *, during_install=False):
    target = case / 'boot.img'
    write_gpt(target, disk_layout.Layout(uuid4(), (
        disk_layout.Partition(disk_layout.LINUX, uuid4(), 2048, 2048, 'Existing volume'),
    )))
    before = digest(target)
    with install_guest(case, image, accel, [target]) as guest:
        desktop = installer(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        origin = (93, 121)
        desktop.see('terminal', lambda im: bar(im, origin, len(PROMPT), 2, GRAY))
        letters = normal_letters(guest, desktop, punctuation='.:[]-/~$_', origin=origin)
        terminal_command(guest, desktop, letters, 'remount-root',
                         'writable until reboot', origin=origin)
        artifact = '/gultall.install'
        if during_install:
            artifact = '/usr/lib/bitblast/esp.img'
            desktop.click(71, 51)
            confirmation(guest, desktop)
            desktop.click(853, 596)
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                try:
                    if len(layout(target).parts) == 4:
                        break
                except ValueError:
                    pass  # A GPT commit can be between its two table writes.
                time.sleep(.1)
            else:
                raise AssertionError('Target GPT was not committed after confirmation')
            desktop.click(240, desktop.height - 15)
        terminal_command(guest, desktop, letters, f'write {artifact} invalid', origin=origin)
        terminal_command(guest, desktop, letters, f'wc -c {artifact}', f'7 {artifact}', origin=origin)
        desktop.click(71, 51)
        if during_install:
            wait_for_install(guest)
            print('R30A-03: changing the live ESP source after target writes began'
                  ' left the installation and ESP readback successful.', flush=True)
            return
        confirmation(guest, desktop)
        desktop.click(853, 596)
        observe(guest, 'invalid-release-stopped', lambda im: pixel(im, *STATUS_RULE) == DESTRUCTIVE,
                timeout=180)
        assert digest(target) == before, 'Installer wrote the target after release validation expired'
    print('R30A-03: corruption after review stopped the installation.'
          ' Entire target unchanged.', flush=True)


def file_abi(case, image, accel):
    payload = case / 'install_file_probe'
    obj = payload.with_suffix('.o')
    entry = case / 'entry.o'
    gultall.call(gultall.C_FLAGS + ['payloads/entry.c', '-o', entry])
    gultall.call(gultall.C_FLAGS + ['payloads/install_file_probe.c', '-o', obj])
    gultall.call(['ld.lld', '-T', 'payloads/link.ld', '-o', payload, entry, obj])
    source = case / 'live.img'
    shutil.copyfile(image, source)
    data = layout(source).parts[2]
    fs = disk_layout.extract_partition(source, data, case / 'data.ext4')
    for line in (f'write {payload} /install_file_probe',
                 'set_inode_field /install_file_probe mode 0100755'):
        subprocess.run(['debugfs', '-w', '-R', line, fs], check=True)
    with source.open('r+b') as disk, fs.open('rb') as copied:
        disk.seek(data.first * 512)
        shutil.copyfileobj(copied, disk)
    target = case / 'scratch.img'
    write_gpt(target, disk_layout.Layout(uuid4(), (
        disk_layout.Partition(disk_layout.LINUX, uuid4(), 2048, 131072, 'Probe data'),
        disk_layout.Partition(disk_layout.ESP, uuid4(), 133120, 4096, 'Probe ESP'),
    )))
    with Guest(4, 'guest', root=case, system_image=source, text_profile=True,
               ram=1024, accel=accel, debug_exit=False, extra_options=attach([target])) as guest:
        guest.wait(PROMPT, timeout=75)
        result = command(guest, '/data/install_file_probe')
        print(result, flush=True)
        assert 'M30a installation file lengths and ESP alignment PASS' in result
    print('R30A-04: native C exercised path and symlink boundaries and ESP alignment.',
          flush=True)


def assert_unwritten(path, partition):
    with path.open('rb') as disk:
        disk.seek(partition.first * 512)
        remaining = partition.blocks * 512
        while remaining:
            size = min(remaining, 1 << 20)
            assert disk.read(size) == bytes(size), f'Wrote to {path}, {partition.name}'
            remaining -= size


def check_archive(path, partition, archive, output):
    volume = disk_layout.extract_partition(path, partition, output)
    subprocess.run(['e2fsck', '-fn', volume], check=True)
    with tarfile.open(archive) as release:
        for entry in release:
            name = '/' + entry.name
            info = subprocess.check_output(['debugfs', '-R', f'stat {name}', volume],
                                           stderr=subprocess.DEVNULL, text=True)
            assert int(re.search(r'Mode:\s+(\d+)', info)[1], 8) == entry.mode, info
            if entry.isfile():
                assert 'Type: regular' in info, info
                data = subprocess.check_output(['debugfs', '-R', f'cat {name}', volume],
                                               stderr=subprocess.DEVNULL)
                assert data == release.extractfile(entry).read(), name
            elif entry.issym():
                assert f'Fast link dest: "{entry.linkname}"' in info, info
            else:
                assert entry.isdir() and 'Type: directory' in info, info
    print(f'{output.name}: release archive entries match offline', flush=True)


def screen_region(image, left, top, columns, rows):
    width, _, rgb = image
    offsets = ((width * y + left) * 3 for y in range(top, top + rows))
    return b''.join(rgb[offset:offset + columns * 3] for offset in offsets)


def assert_screen_region(image, left, top, columns, rows, expected, description):
    actual = sha256(screen_region(image, left, top, columns, rows)).hexdigest()
    assert actual == expected, f'Unexpected guest text: {description}'


def setup_controls(case, image, accel):
    target = case / 'boot.img'
    with target.open('xb') as disk:
        disk.truncate(384 << 20)
    before = digest(target)
    with install_guest(case, image, accel, [target]) as guest:
        desktop = installer_setup(guest)
        assert desktop.installer_rail

        def storage(im):
            return pixel(im, 42, 122) == PRIMARY

        def custom(im):
            return storage(im) and pixel(im, 200, 586) == PRIMARY

        def accounts(im):
            return pixel(im, 42, 162) == PRIMARY and pixel(im, 188, 393) == bytes.fromhex('1c3858')

        desktop.key('e')
        desktop.click(348, 597)
        fresh_custom = observe(guest, 'custom-storage', custom)
        custom_label = (198, 587, 128, 21)
        assert_screen_region(fresh_custom, *custom_label,
                             '027d1016a071b1806ba09329b6378ce6280976426c94ac9680a700f3b8f9b436',
                             'Set up accounts on custom storage')
        desktop.key('e')
        desktop.key('ret')
        desktop.key('1')
        for role in ('2', '3'):
            desktop.key('a')
            type_text(guest, '64MiB')
            desktop.key('ret')
            desktop.key(role)
        desktop.click(263, 597)
        observe(guest, 'accounts-from-custom', accounts)
        desktop.key('esc')
        suggested = observe(guest, 'suggested-storage', lambda im: storage(im) and is_setup(im))
        assert_screen_region(suggested, 777, 587, 145, 21,
                             'f52bdedb50d7a7791e0a1048aa37dcb8ae132320d9ab422bbec9536f65cd5dfb',
                             'Set up accounts on suggested storage')
        desktop.click(845, 597)
        observe(guest, 'accounts-from-suggested', accounts)

        password_regions = ((714, 222, 180, 17), (714, 256, 180, 17))

        def mask_dots(im, region):
            x, y, width, _ = region
            row = screen_region(im, x, y + 8, width, 1)
            ink = bytes.fromhex('eef4fb')
            return sum(on for on, _ in groupby(row[k:k + 3] == ink for k in range(0, len(row), 3)))

        for i, (login, password) in enumerate((('root', 'Fixture 1!'), ('alice', 'Second 2!'))):
            type_text(guest, login)
            desktop.key('tab')
            type_text(guest, password)
            desktop.key('tab')
            type_text(guest, password)
            desktop.move(980, 500)
            masked = observe(guest, f'draft-{login}-masked', lambda im: (
                accounts(im) and all(mask_dots(im, region) == len(password) for region in password_regions)))
            if i == 0:
                for field, (region, eye_y) in enumerate(zip(password_regions, (229, 263))):
                    other = password_regions[1 - field]
                    desktop.click(920, eye_y)
                    shown = observe(guest, f'password-revealed-{field}', lambda im: (
                        accounts(im) and screen_region(im, *region) != screen_region(masked, *region)))
                    assert screen_region(shown, *other) == screen_region(masked, *other)
                    desktop.click(920, eye_y)
                    observe(guest, f'password-remasked-{field}', lambda im: (
                        accounts(im) and screen_region(im, *region) == screen_region(masked, *region)))
            desktop.click(642, 348)
            role = bytes.fromhex('3271a5' if i == 0 else '304761')
            observe(guest, f'added-{login}', lambda im: (
                accounts(im) and pixel(im, 442, 187 + i * 31) == role))

        desktop.click(215, 429)
        desktop.click(345, 460)
        desktop.click(246, 224)
        observe(guest, 'automatic-login-selected', lambda im: accounts(im) and pixel(im, 201, 425) == PRIMARY)
        desktop.click(246, 224)
        observe(guest, 'selected-for-deletion', lambda im: accounts(im) and pixel(im, 200, 223) == PRIMARY)
        desktop.click(248, 348)
        observe(guest, 'deleted-automatic-login-account', lambda im: (
            accounts(im) and pixel(im, 442, 187) == bytes.fromhex('3271a5') and
            pixel(im, 442, 218) != bytes.fromhex('304761') and pixel(im, 201, 425) != PRIMARY))
        desktop.click(850, 597)
        observe(guest, 'review-after-deletion', is_review)
        desktop.key('p')
        approved_custom = observe(guest, 'custom-from-review', custom)
        assert screen_region(approved_custom, *custom_label) != screen_region(fresh_custom, *custom_label)
        desktop.click(263, 597)
        observe(guest, 'returned-to-review', is_review)
    assert digest(target) == before
    print('Bitblast storage, draft visibility, enrollment and deletion controls passed', flush=True)


def safe_stop(case, image, accel, *, split):
    boot, data = case / 'boot.img', case / 'data.img'
    targets = [boot, data] if split else [boot]
    for target in targets:
        with target.open('xb') as disk:
            disk.truncate(384 << 20)
    # Check the device subtitle above the selected checklist row. These small
    # reference crops omit live percentages, the pointer and generated GUIDs.
    def active(row):
        return lambda im: pixel(im, 202, 65 + 160 + row * 36 + 6) == bytes.fromhex('124689')

    with install_guest(case, image, accel, targets) as guest:
        desktop = installer(guest, split=split, initialize=True)
        confirmation(guest, desktop)
        desktop.click(853, 596)
        if split:
            data_screen = observe(guest, 'active-data', active(4), timeout=180)
            assert_screen_region(data_screen, 190, 105, 235, 16,
                                 '5503b851971b080505b74cac06c9df3273e070d45d50d173ec41e3753f287bab',
                                 'split data on /dev/vd2')
        root_screen = observe(guest, 'active-root', active(5 if split else 4), timeout=180)
        desktop.click(265, 596)
        stopped = observe(guest, 'stopped', lambda im: pixel(im, *STATUS_RULE) == DESTRUCTIVE,
                          timeout=180)
        # Operator request, GPT and data completion, verified root, and pending EFI.
        report = ('875b2cf329488f6a1ff9e6fa76817673d46f7c25e098bad009e30b22900e875a' if split else
                  'ec1465b34ddf1ef176ad0f8425790febd4c2788c2da4fc7f4479fe3d98be9439')
        assert_screen_region(stopped, 202, 149, 620, 25 * (6 if split else 5),
                             report, 'operator stop with verified root and pending EFI write')
        assert_screen_region(root_screen, 190, 105, 235, 16,
                             'a6b4cd4fc4c70e088d2d56f1ec9851268e1eaf8b6299619fa52e18e19a9959ed',
                             'root on /dev/vd1')
    parts = layout(boot).parts
    assert_unwritten(boot, parts[0])
    live_root = disk_layout.extract_partition(image, layout(image).parts[1], case / 'live.ext4')
    for target, part, archive_path, name in (
        (boot, parts[1], '/gultall.install', 'root'),
        (data if split else boot, layout(data).parts[0] if split else parts[2],
         '/usr/lib/bitblast/data.tar', 'data'),
    ):
        archive = case / f'{name}.tar'
        subprocess.run(['debugfs', '-R', f'dump {archive_path} {archive}', live_root], check=True)
        check_archive(target, part, archive, case / f'{name}.ext4')
    print(f'R30A-05/06 ({case.name}): stopped after verified root. EFI span is zero.', flush=True)


def write_failure(case, image, accel, *, stage):
    boot, data, source = (case / name for name in ('boot.img', 'data.img', 'live.img'))
    for target in (boot, data):
        with target.open('xb') as disk:
            disk.truncate(256 << 20)
    shutil.copyfile(image, source)
    config = case / 'blkdebug.conf'
    root_fault = stage == 'root'
    if stage == 'gpt':
        once_flush_error(config)
    else:
        # Default split layout, in the file allocation region of the selected
        # filesystem. The root sector matches the reviewed journal record.
        sector = 87280 if root_fault else 11328
        config.write_text('[inject-error]\nevent = "write_aio"\niotype = "write"\n'
                          f'sector = "{sector}"\nerrno = "5"\nonce = "on"\nimmediately = "on"\n')
    options = attach([boot, data])
    target, device = (boot, 'target8') if root_fault else (data, 'target9')
    drive = next(i for i, option in enumerate(options) if option.startswith(f'if=none,id={device},'))
    options[drive] = options[drive].replace(
        f'file={target}', f'file.driver=blkdebug,file.align=512,file.config={config},'
        f'file.image.driver=file,file.image.filename={target}')
    with Guest(4, 'guest', root=case, system_image=source, graphics=True, ram=1024,
               accel=accel, debug_exit=False, extra_options=options) as guest:
        desktop = installer(guest, split=True, initialize=True)
        confirmation(guest, desktop)
        if stage == 'gpt':
            arm_flush_error(guest, data, device)
        desktop.click(853, 596)
        failed = observe(guest, 'failed', lambda im: pixel(im, *STATUS_RULE) == DESTRUCTIVE,
                         timeout=180)
        if root_fault:
            guest.wait('Bitblast file write:', timeout=10)
            assert re.search(r'Bitblast file write: offset=\d+ bytes=4096 error=Io', guest.text())
        else:
            report = ('d5f084483781c28999972104b78403da1593a286d4ebba694627fdfe91f53ef2' if stage == 'gpt'
                      else '0a10ac82ed7292cee5c3b1927043b72b0641dd3b83cc5005ce8cd138a2aba1eb')
            assert_screen_region(failed, 202, 149, 620, 50, report, f'{stage} on /dev/vd2, error -5')
    parts = layout(boot).parts
    assert len(parts) == 2
    assert_unwritten(boot, parts[0])
    if not root_fault:
        assert_unwritten(boot, parts[1])
    print(f'{case.name}: real EIO reported. EFI span is zero.', flush=True)


def main():
    cases = {
        'mbr': mbr, 'clones': clones, 'changed-release': changed,
        'changed-during-install': lambda *args: changed(*args, during_install=True),
        'file-abi': file_abi,
        'stop-same': lambda *args: safe_stop(*args, split=False),
        'stop-split': lambda *args: safe_stop(*args, split=True),
        'gpt-failure': lambda *args: write_failure(*args, stage='gpt'),
        'data-failure': lambda *args: write_failure(*args, stage='data'),
        'root-failure': lambda *args: write_failure(*args, stage='root'),
        'setup-controls': setup_controls,
    }
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--case', choices=cases, action='append')
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for name in args.case or (name for name in cases if name not in ('root-failure', 'setup-controls')):
        case = args.output.resolve() / name
        case.mkdir()
        cases[name](case, args.image.resolve(), args.accel)


if __name__ == '__main__':
    main()
