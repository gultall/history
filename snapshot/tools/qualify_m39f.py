#!/usr/bin/env python3
"""Qualify M39f persistent ext4 file and directory quarantine in an installed guest."""
import argparse
from pathlib import Path
import re
import shutil
import struct
import subprocess
import time
from uuid import uuid4

import disk_layout
from m36_launcher import launcher
from gultall import BUILD, C_FLAGS, ROOT, acl_value, build_ext4
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m25b import backend
from qualify_m30a import (
    DESTRUCTIVE,
    FIXTURE_ACCOUNTS,
    STATUS_RULE,
    attach,
    confirmation,
    digest,
    installer,
    layout,
    observe,
    pixel,
)
from qualify_m32a_accounts import read as read_ext4_file
from qualify_m32a_login import boot_image
from qualify_m32a_retained import ext4 as debugfs_ext4
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import data_snapshot
from qualify_m36a import close_welcome
from qualify_m37a_administrator import command, wait_file
from qualify_m38c_installer import setup as installer_setup
from qualify_m39a import Manager, launch_terminal, read_file
from qualify_m39c_transfers import change_directory
from qualify_m39d import debugfs

PAGE = 4096


def build_fixtures(output, share):
    source = ROOT / 'payloads/qualification'
    probe_obj = output / 'quarantine-probe.o'
    subprocess.run(C_FLAGS + [source / 'quarantine_probe.c', '-o', probe_obj], check=True)
    subprocess.run(
        ['ld.lld', '-T', ROOT / 'payloads/link.ld', '-o', share / 'quarantine-probe',
         BUILD / 'entry.o', probe_obj],
        check=True,
    )

    late_ld = output / 'late.ld'
    script = (ROOT / 'payloads/link.ld').read_text()
    for section in ('text', 'rodata', 'data', 'bss'):
        script = script.replace(f' .{section}.*)', f' .{section}.* .l{section} .l{section}.*)')
    script = script.replace(' data PT_LOAD FLAGS(6);', ' data PT_LOAD FLAGS(6);\n late PT_LOAD FLAGS(4);')
    script = script.replace(
        ' .gultall.command 0',
        ' .late 0x400002000000 : { *(.late) } :late\n .gultall.command 0',
    )
    late_ld.write_text(script)
    late_obj = output / 'quarantine-late.o'
    subprocess.run(
        C_FLAGS + ['-mcmodel=large', source / 'quarantine_late.c', '-o', late_obj],
        check=True,
    )
    subprocess.run(
        ['ld.lld', '-T', late_ld, '-o', share / 'quarantine-late',
         BUILD / 'entry.o', late_obj],
        check=True,
    )
    for name in ('quarantine-probe', 'quarantine-late'):
        (share / name).chmod(0o755)
    (share / 'host-data.txt').write_text('host share file\n')
    (share / 'script.sh').write_text('#!/bin/shell\necho SCRIPT-OK\n')
    (share / 'script2.sh').write_text('#!/home/alice/qbin/my-shell\necho INTERP-OK\n')
    (share / 'script-xvol.sh').write_text('#!/mnt/sec/sec-shell\necho XVOL-OK\n')


def seed_bob_file(disk, output):
    """Add a file owned by another user in /data/shared so alice can query it but cannot mutate its mark."""
    data = output / 'enrolled.img'
    other_owner = bytes([0xbb] * 16)
    src = output / 'bob-file.txt'
    src.write_text('owned by another user\n')
    acl = output / 'bob-file.acl'
    # Owner rwxm, world rm (alice can read and inspect metadata, not mutate security metadata).
    acl.write_bytes(acl_value(False, 0o744, owner=other_owner))
    subprocess.run(
        ['debugfs', '-w', '-R', f'write "{src}" /shared/bob-file', data],
        check=True, capture_output=True,
    )
    subprocess.run(
        ['debugfs', '-w', '-R', f'ea_set -f "{acl}" /shared/bob-file trusted.gultall.acl', data],
        check=True, capture_output=True,
    )
    replace_partition(disk, layout(disk).parts[2], data)


def secondary_fixture(output):
    """Create a secondary ext4 volume owned by alice with a hard-linked binary and two orphan-test files."""
    tree = output / 'secondary'
    tree.mkdir()
    (tree / 'orphan-close').write_bytes(b'ORPH' + bytes(PAGE - 4) + b'CLOS')
    (tree / 'orphan-reboot').write_bytes(b'REBT' + bytes(PAGE - 4) + b'ORPH')
    (tree / 'empty-attr').write_bytes(b'E' * 4100)
    shutil.copyfile(BUILD / 'true.elf', tree / 'prog')
    (tree / 'prog').chmod(0o755)
    (tree / 'prog-link').hardlink_to(tree / 'prog')
    volume = output / 'secondary.ext4'
    build_ext4(tree, volume, 32)
    records = struct.Struct('<IIIBB2x32sIIII16s32s16sI')
    accounts = read_file(output / 'enrolled.img', '/state/accounts')
    alice, = [row[12] for row in records.iter_unpack(accounts[40:]) if row[0] == 1001]
    for path, directory, mode in (
        ('/', True, 0o755),
        ('/orphan-close', False, 0o600),
        ('/orphan-reboot', False, 0o600),
        ('/empty-attr', False, 0o644),
        ('/prog', False, 0o700),
    ):
        acl = output / 'secondary.acl'
        acl.write_bytes(acl_value(directory, mode, owner=alice))
        subprocess.run(
            ['debugfs', '-w', '-R', f'ea_set -f "{acl}" {path} trusted.gultall.acl', volume],
            check=True, capture_output=True,
        )
    # R-M39f-01 regression: add a valid empty inline foreign xattr (e2fsprogs
    # writes e_value_size=0 with a nonzero e_value_offs).
    empty_val = output / 'empty.xattr'
    empty_val.write_bytes(b'')
    subprocess.run(
        ['debugfs', '-w', '-R', f'ea_set -f "{empty_val}" /empty-attr user.empty', volume],
        check=True, capture_output=True,
    )
    tracked = {}
    for name in ('orphan-close', 'orphan-reboot'):
        inode = int(re.search(r'Inode: (\d+)', debugfs(volume, f'stat /{name}'))[1])
        blocks = tuple(map(int, debugfs(volume, f'blocks /{name}').split()))
        assert len(blocks) == 2, (name, blocks)
        tracked[name] = (inode, blocks)
    image = output / 'secondary.img'
    disk_layout.create_image(
        image, uuid4(), [(disk_layout.LINUX, uuid4(), 'Quarantine qualification', volume)]
    )
    return image, tracked


def verify_secondary_clean(output, image, tracked):
    part, = layout(image).parts
    volume = disk_layout.extract_partition(image, part, output / 'secondary-post.ext4')
    statements = []
    for name, (inode, blocks) in tracked.items():
        st = [debugfs(volume, f'testi <{inode}>')]
        st += [debugfs(volume, f'testb {block}') for block in blocks]
        assert all('not in use' in line for line in st), (name, st)
        statements.extend(st)
    (output / 'reclaimed.txt').write_text(''.join(statements))
    with (output / 'e2fsck.txt').open('w') as log:
        subprocess.run(['e2fsck', '-fn', volume], stdout=log, stderr=subprocess.STDOUT, check=True)


def run(system, enrolled, output, accel):
    output.mkdir(parents=True)
    disk = boot_image(system, enrolled, output, installed_mode=True)
    seed_bob_file(disk, output)
    secondary, tracked = secondary_fixture(output)
    export = output / 'share'
    export.mkdir()
    build_fixtures(output, export)

    # Phase 1 script: CLI, launch denial, rename/hardlink, ordering+M39d, scripts/interpreters,
    # directory scope, denied mutations, unsupported storage, cp/mv transfer, tree prep.
    phase1 = [
        'man --plain quarantine > ~/m39f-man',
        'fetch > ~/m39f-fetch && cat /sys/summary > ~/m39f-summary',
        '/mnt/host/quarantine-probe api ~/m39f-api-ext /tmp/m39f-api-ram > ~/m39f-api',
        'disk mount /dev/vd1p1 /mnt/sec > ~/m39f-mount1',
        'mkdir ~/qbin',
        # Mark hard-linked binary on secondary ext4, rename it, verify both paths marked & denied
        'quarantine on /mnt/sec/prog',
        'quarantine on /mnt/sec/prog',
        'mv /mnt/sec/prog /mnt/sec/prog-renamed',
        'quarantine list /mnt/sec/prog-renamed /mnt/sec/prog-link > ~/m39f-links-list',
        '/mnt/sec/prog-renamed > ~/m39f-run-renamed 2> ~/m39f-run-renamed-err',
        'write ~/m39f-run-renamed-st $?',
        '/mnt/sec/prog-link > ~/m39f-run-link 2> ~/m39f-run-link-err',
        'write ~/m39f-run-link-st $?',
        # Reading marked file as data remains permitted
        'wc -c /mnt/sec/prog-renamed > ~/m39f-read-marked',
        # Also mark a binary on primary /data for reboot persistence check
        'cp /bin/true ~/qbin/persist-prog && acl set ~/qbin/persist-prog --owner rwxm --world none',
        'quarantine on ~/qbin/persist-prog',
        # Ordering + M39d page fault + eager sparse ext4 launch denial
        'cp /mnt/host/quarantine-late ~/qbin/late && acl set ~/qbin/late --owner rwxm --world none',
        '/mnt/host/quarantine-probe order ~/qbin/late /tmp/m39f-r /tmp/m39f-g /tmp/m39f-o > ~/m39f-order',
        'cp /bin/true ~/qbin/sparse-prog && acl set ~/qbin/sparse-prog --owner rwxm --world none',
        '/mnt/host/quarantine-probe sparse ~/qbin/sparse-prog > ~/m39f-sparse',
        # Scripts and interpreters
        'cp /mnt/host/script.sh ~/qbin/script.sh && acl set ~/qbin/script.sh --owner rwxm --world none',
        'quarantine on ~/qbin/script.sh',
        '~/qbin/script.sh > ~/m39f-script-marked 2> ~/m39f-script-marked-err',
        'write ~/m39f-script-marked-st $?',
        'quarantine off ~/qbin/script.sh',
        'quarantine off ~/qbin/script.sh',
        '~/qbin/script.sh > ~/m39f-script-clean',
        # Marked interpreter (same volume and cross-volume)
        'cp /bin/shell ~/qbin/my-shell && acl set ~/qbin/my-shell --owner rwxm --world none',
        'cp /mnt/host/script2.sh ~/qbin/script2.sh && acl set ~/qbin/script2.sh --owner rwxm --world none',
        'quarantine on ~/qbin/my-shell',
        '~/qbin/script2.sh > ~/m39f-interp-marked 2> ~/m39f-interp-marked-err',
        'write ~/m39f-interp-marked-st $?',
        'quarantine off ~/qbin/my-shell',
        '~/qbin/script2.sh > ~/m39f-interp-clean',
        'cp /bin/shell /mnt/sec/sec-shell && acl set /mnt/sec/sec-shell --owner rwxm --world none',
        'cp /mnt/host/script-xvol.sh ~/qbin/script-xvol.sh && acl set ~/qbin/script-xvol.sh --owner rwxm --world none',
        '~/qbin/script-xvol.sh > ~/m39f-xvol-clean1',
        'quarantine on /mnt/sec/sec-shell',
        '~/qbin/script-xvol.sh > ~/m39f-xvol-interp 2> ~/m39f-xvol-interp-err',
        'write ~/m39f-xvol-interp-st $?',
        'quarantine off /mnt/sec/sec-shell',
        'quarantine on ~/qbin/script-xvol.sh',
        '~/qbin/script-xvol.sh > ~/m39f-xvol-script 2> ~/m39f-xvol-script-err',
        'write ~/m39f-xvol-script-st $?',
        'quarantine off ~/qbin/script-xvol.sh',
        '~/qbin/script-xvol.sh > ~/m39f-xvol-clean2',
        'rm /mnt/sec/sec-shell',
        # R-M39f-01 regression: ordinary access and foreign-xattr edit protection
        'wc -c /mnt/sec/empty-attr > ~/m39f-empty-wc',
        'stat /mnt/sec/empty-attr > ~/m39f-empty-stat',
        'write ~/m39f-empty-stat-st $?',
        'quarantine list /mnt/sec/empty-attr > ~/m39f-empty-list',
        'quarantine on /mnt/sec/empty-attr 2> ~/m39f-empty-on-err',
        'write ~/m39f-empty-on-st $?',
        # Directory scope
        'mkdir ~/qdir',
        'cp /bin/true ~/qdir/child-prog && acl set ~/qdir/child-prog --owner rwxm --world none',
        'write ~/qdir/note.txt hello',
        'quarantine on ~/qdir',
        'quarantine list ~/qdir ~/qdir/child-prog > ~/m39f-dir-scope',
        'ls ~/qdir > ~/m39f-dir-ls',
        '~/qdir/child-prog',
        'write ~/m39f-dir-child-st $?',
        # Distinct reporting: marked, unmarked, unsupported (ramfs + virtio-fs), missing
        'write /tmp/ram-item ram',
        'quarantine list /mnt/sec/prog-renamed ~/qbin/script.sh /tmp/ram-item /mnt/host/host-data.txt /no/such/path > ~/m39f-list-all 2> ~/m39f-list-err',
        'write ~/m39f-list-st $?',
        'quarantine on /tmp/ram-item 2> ~/m39f-ram-on-err',
        'write ~/m39f-ram-on-st $?',
        'quarantine off /tmp/ram-item 2> ~/m39f-ram-off-err',
        'write ~/m39f-ram-off-st $?',
        'quarantine on /bin/true 2> ~/m39f-ro-on-err',
        'write ~/m39f-ro-on-st $?',
        # Denied mutations on another user's file
        'quarantine list /data/shared/bob-file > ~/m39f-bob-list',
        'quarantine on /data/shared/bob-file 2> ~/m39f-bob-on-err',
        'write ~/m39f-bob-on-st $?',
        'quarantine off /data/shared/bob-file 2> ~/m39f-bob-off-err',
        'write ~/m39f-bob-off-st $?',
        # cp & mv transfer semantics
        'cp ~/qbin/persist-prog /mnt/sec/cp-marked && quarantine list /mnt/sec/cp-marked > ~/m39f-cp-ext',
        'cp ~/qbin/persist-prog /tmp/cp-fail 2> ~/m39f-cp-ram-err',
        'write ~/m39f-cp-ram-st $?',
        'stat /tmp/cp-fail 2> ~/m39f-cp-ram-stat',
        'write ~/m39f-cp-ram-exists $?',
        'write ~/qbin/mv-src keepme && quarantine on ~/qbin/mv-src',
        'mv ~/qbin/mv-src /tmp/mv-fail 2> ~/m39f-mv-ram-err',
        'write ~/m39f-mv-ram-st $?',
        'stat /tmp/mv-fail 2> ~/m39f-mv-ram-stat',
        'write ~/m39f-mv-ram-exists $?',
        'cat ~/qbin/mv-src > ~/m39f-mv-src-data && quarantine list ~/qbin/mv-src > ~/m39f-mv-src-q',
        # Prepare marked tree for File Manager copy to /mnt/sec
        'mkdir ~/qtree-parent && mkdir ~/qtree-parent/qtree && mkdir ~/qtree-parent/qtree/sub',
        'write ~/qtree-parent/qtree/sub/m.txt marked && write ~/qtree-parent/qtree/clean.txt clean',
        'quarantine on ~/qtree-parent/qtree ~/qtree-parent/qtree/sub ~/qtree-parent/qtree/sub/m.txt',
        'write ~/m39f-phase1-done 0',
    ]
    (export / 'phase1').write_text('\n'.join(phase1) + '\n')

    # Phase 2 script (runs after File Manager copies qtree to /mnt/sec):
    # Verify copied tree marks, give orphan-close & orphan-reboot tag ACLs + quarantine
    # (forcing external xattr blocks!), test unlink-open-close + fsck, then unlink-hold.
    tag_rules = ' '.join(f'--tag {i:032x} r:none' for i in range(1, 6))
    phase2 = [
        'quarantine list /mnt/sec/qtree /mnt/sec/qtree/sub /mnt/sec/qtree/sub/m.txt /mnt/sec/qtree/clean.txt > ~/m39f-tree-copied',
        f'acl edit /mnt/sec/orphan-close {tag_rules}',
        'quarantine on /mnt/sec/orphan-close',
        f'acl edit /mnt/sec/orphan-reboot {tag_rules}',
        'quarantine on /mnt/sec/orphan-reboot',
        '/mnt/host/quarantine-probe unlink-close /mnt/sec/orphan-close > ~/m39f-unlink-close',
        'sleep 1',
        'disk unmount /dev/vd1p1 > ~/m39f-unmount1',
        'fsck check /dev/vd1p1 > ~/m39f-fsck1',
        'disk mount /dev/vd1p1 /mnt/sec > ~/m39f-mount2',
        '/mnt/host/quarantine-probe unlink-hold /mnt/sec/orphan-reboot /home/alice/m39f-held',
    ]
    (export / 'phase2').write_text('\n'.join(phase2) + '\n')

    # Phase 3 script (runs after reboot on the SAME disks):
    # Verify persistence of ~/qbin/persist-prog, clear & launch, mount/unmount /dev/vd1p1 for orphan recovery, fsck check.
    phase3 = [
        'quarantine list ~/qbin/persist-prog > ~/m39f-reboot-list',
        '~/qbin/persist-prog > ~/m39f-reboot-denied 2> ~/m39f-reboot-denied-err',
        'write ~/m39f-reboot-denied-st $?',
        'quarantine off ~/qbin/persist-prog',
        '~/qbin/persist-prog',
        'write ~/m39f-reboot-ok-st $?',
        'disk mount /dev/vd1p1 /mnt/sec > ~/m39f-mount3',
        'quarantine list /mnt/sec/prog-renamed /mnt/sec/prog-link > ~/m39f-reboot-sec-list',
        'quarantine off /mnt/sec/prog-renamed',
        '/mnt/sec/prog-link',
        'write ~/m39f-reboot-link-ok-st $?',
        'disk unmount /dev/vd1p1 > ~/m39f-unmount3',
        'fsck check /dev/vd1p1 > ~/m39f-fsck2',
        'write ~/m39f-phase3-done 0',
    ]
    (export / 'phase3').write_text('\n'.join(phase3) + '\n')

    daemon = shutil.which('virtiofsd') or '/usr/libexec/virtiofsd'
    sec_file = str(secondary).replace(',', ',,')
    options = (
        '-drive', f'if=none,id=secondary,format=raw,cache=writeback,file={sec_file}',
        '-device', 'virtio-blk-pci,disable-legacy=on,drive=secondary,addr=0b.0',
    )

    # --- BOOT 1 ---
    with backend(daemon, export, output / 'virtiofsd1.log') as (_, socket):
        with Guest(4, 'boot1', root=output, graphics=True, system_image=disk, ram=1024,
                   debug_exit=False, accel=accel, graphics_size=(800, 600),
                   host_share_socket=socket, extra_options=options) as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            label_pixels(guest.capture('version', display=0), 'Milestone 39f', 181)
            guest.wait('virtio-fs: mounted /mnt/host', timeout=60)
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            screen = launcher(guest)
            close_welcome(guest, screen, 'welcome')
            launch_terminal(screen)
            command(guest, '/bin/shell /mnt/host/phase1 > ~/m39f-p1-out 2> ~/m39f-p1-err')
            wait_file(guest, disk, output, '/home/alice/m39f-phase1-done', b'0', timeout=90)

            # Use real File Manager to copy marked directory tree ~/qtree-parent/qtree to /mnt/sec
            command(guest, 'file-manager ~/qtree-parent &')
            manager = Manager(screen, launch=False)
            manager.wait_rows('qtree-source', 1)
            manager.row(0)
            screen.chord('ctrl', 'c')
            time.sleep(0.5)
            change_directory(screen, '/mnt/sec')
            manager.wait_rows('sec-before-paste', 7)
            screen.chord('ctrl', 'v')
            manager.wait_rows('sec-after-paste', 8)
            # Close File Manager (Alt+F4) to return focus to Terminal
            screen.chord('alt', 'f4')
            time.sleep(0.5)

            command(guest, '/bin/shell /mnt/host/phase2 > ~/m39f-p2-out 2> ~/m39f-p2-err')
            wait_file(guest, disk, output, '/home/alice/m39f-held', b'held\n', timeout=60)
            # Simulate reboot before close by exiting Boot 1 context while orphan-reboot is held open!

    # --- BOOT 2 (persistence + orphan recovery) ---
    with backend(daemon, export, output / 'virtiofsd2.log') as (_, socket):
        with Guest(4, 'boot2', root=output, graphics=True, system_image=disk, ram=1024,
                   debug_exit=False, accel=accel, graphics_size=(800, 600),
                   host_share_socket=socket, extra_options=options) as guest:
            guest.wait('BOOT 1: kernel entry', timeout=60)
            guest.wait('virtio-fs: mounted /mnt/host', timeout=60)
            sign_in(guest, *FIXTURE_ACCOUNTS[1], 1001, 1)
            screen = launcher(guest)
            close_welcome(guest, screen, 'welcome2')
            launch_terminal(screen)
            command(guest, '/bin/shell /mnt/host/phase3 > ~/m39f-p3-out 2> ~/m39f-p3-err')
            snapshot = wait_file(guest, disk, output, '/home/alice/m39f-phase3-done', b'0', timeout=75)

            def get(name):
                val = read_file(snapshot, f'/home/alice/m39f-{name}')
                (output / f'{name}.txt').write_bytes(val)
                return val

            # Version and manual checks
            assert b'0.39.6' in get('fetch')
            assert b'0.39.6' in get('summary')
            assert b'security.quarantine' in get('man')

            # Native API & ordering + M39d page fault + eager sparse ext4 launch denial
            assert get('api') == b'M39F native API PASS\n'
            assert get('order') == b'M39F ordering and M39d page fault PASS\n'
            assert get('sparse') == b'M39F eager sparse launch PASS\n'

            # Rename & hard link launch denial + read-as-data allowed
            links_list = get('links-list')
            assert b'prog-renamed: marked\n' in links_list and b'prog-link: marked\n' in links_list, links_list
            assert get('run-renamed-st') != b'0'
            assert get('run-link-st') != b'0'
            assert get('read-marked').strip().split()[0].isdigit()

            # Scripts & interpreters (same-volume and cross-volume)
            assert get('script-marked-st') != b'0'
            assert get('script-clean') == b'SCRIPT-OK\n'
            assert get('interp-marked-st') != b'0'
            assert get('interp-clean') == b'INTERP-OK\n'
            assert get('xvol-clean1') == b'XVOL-OK\n'
            assert get('xvol-interp-st') != b'0'
            assert get('xvol-script-st') != b'0'
            assert get('xvol-clean2') == b'XVOL-OK\n'

            # R-M39f-01: empty inline foreign xattr compatibility & edit protection
            assert get('empty-wc').strip().split()[0] == b'4100'
            assert get('empty-stat-st') == b'0'
            assert b'/mnt/sec/empty-attr: unmarked\n' in get('empty-list')
            assert get('empty-on-st') == b'1' and b'unsupported' in get('empty-on-err')

            # Directory scope
            dir_scope = get('dir-scope')
            assert b'qdir: marked\n' in dir_scope and b'child-prog: unmarked\n' in dir_scope, dir_scope
            assert b'note.txt' in get('dir-ls')
            assert get('dir-child-st') == b'0'

            # Distinct reporting & unsupported & read-only
            list_all = get('list-all')
            assert b'prog-renamed: marked\n' in list_all
            assert b'script.sh: unmarked\n' in list_all
            assert b'/tmp/ram-item: unsupported\n' in list_all
            assert b'/mnt/host/host-data.txt: unsupported\n' in list_all
            assert b'/no/such/path' in get('list-err')
            assert get('list-st') == b'1'
            assert get('ram-on-st') == b'1' and b'unsupported' in get('ram-on-err')
            assert get('ram-off-st') == b'1' and b'unsupported' in get('ram-off-err')
            assert get('ro-on-st') == b'1' and b'-30' in get('ro-on-err')

            # Denied mutations on bob's file
            assert b'/data/shared/bob-file: unmarked\n' in get('bob-list')
            assert get('bob-on-st') == b'1' and b'-13' in get('bob-on-err')
            assert get('bob-off-st') == b'1' and b'-13' in get('bob-off-err')

            # cp & mv transfer semantics
            assert b'/mnt/sec/cp-marked: marked\n' in get('cp-ext')
            assert get('cp-ram-st') == b'1' and b'-95' in get('cp-ram-err')
            assert get('cp-ram-exists') == b'1'
            assert get('mv-ram-st') == b'1' and b'-95' in get('mv-ram-err')
            assert get('mv-ram-exists') == b'1'
            assert get('mv-src-data') == b'keepme'
            assert b'mv-src: marked\n' in get('mv-src-q')

            # File Manager copied tree marks
            tree_copied = get('tree-copied')
            assert b'/mnt/sec/qtree: marked\n' in tree_copied, tree_copied
            assert b'/mnt/sec/qtree/sub: marked\n' in tree_copied, tree_copied
            assert b'/mnt/sec/qtree/sub/m.txt: marked\n' in tree_copied, tree_copied
            assert b'/mnt/sec/qtree/clean.txt: unmarked\n' in tree_copied, tree_copied

            # Unlink-open-close + fsck1
            assert get('unlink-close') == b'M39F unlink-open-close PASS\n'
            assert b'Safe to mount.' in get('fsck1')

            # Reboot persistence + clear + launch + orphan recovery + fsck2
            assert b'persist-prog: marked\n' in get('reboot-list')
            assert get('reboot-denied-st') != b'0'
            assert get('reboot-ok-st') == b'0'
            sec_list = get('reboot-sec-list')
            assert b'prog-renamed: marked\n' in sec_list and b'prog-link: marked\n' in sec_list, sec_list
            assert get('reboot-link-ok-st') == b'0'
            assert b'Safe to mount.' in get('fsck2')

    # Host debugfs + e2fsck verification on secondary.img
    verify_secondary_clean(output, secondary, tracked)
    print('M39f file and directory quarantine qualification PASS', flush=True)


def verify_retained_policy(system, fixture, output, accel):
    """Verify Bitblast keep-data reinstall accepts both marked and unmarked /state/runas.jsonc."""
    for case in ('marked', 'unmarked'):
        case_dir = output / f'retain-{case}'
        case_dir.mkdir(parents=True)
        disks = [case_dir / name for name in ('target.img', 'data.img')]
        for disk in disks:
            shutil.copyfile(fixture / disk.name, disk)
        part, = layout(disks[1]).parts
        volume = disk_layout.extract_partition(disks[1], part, case_dir / 'data.ext4')
        orig = read_ext4_file(volume, '/state/runas.jsonc')
        if case == 'marked':
            empty = case_dir / 'empty'
            empty.touch()
            debugfs_ext4(volume, f'ea_set -f {empty} /state/runas.jsonc security.quarantine')
            assert read_ext4_file(volume, '/state/runas.jsonc') == orig
            ea_list = debugfs_ext4(volume, 'ea_list /state/runas.jsonc')
            assert 'security.quarantine' in ea_list, ea_list
            replace_partition(disks[1], part, volume)
        before = list(map(digest, disks))
        boot = case_dir / 'boot.img'
        shutil.copyfile(system, boot)
        with Guest(
            4,
            'live',
            root=case_dir,
            system_image=boot,
            graphics=True,
            ram=1024,
            debug_exit=False,
            accel=accel,
            extra_options=attach(disks),
        ) as guest:
            desktop = installer(guest, reinstall=True, setup=installer_setup)
            confirmation(guest, desktop)
            desktop.click(853, 596)

            def transferring(image):
                if pixel(image, *STATUS_RULE) == DESTRUCTIVE:
                    raise AssertionError(
                        f'Retained-policy check failed for {case}. See {guest.directory / "installing.ppm"}'
                    )
                return pixel(image, 207, 187) == bytes.fromhex('43c93c')

            observe(guest, 'installing', transferring, timeout=90)
        after = list(map(digest, disks))
        assert before[0] != after[0], (case, 'expected system disk formatting/write to start')
        assert before[1] == after[1], (case, 'retained data disk must remain untouched')
        post_volume = disk_layout.extract_partition(disks[1], part, case_dir / 'data-post.ext4')
        with (case_dir / 'e2fsck.txt').open('w') as log:
            subprocess.run(['e2fsck', '-fn', post_volume], stdout=log, stderr=subprocess.STDOUT, check=True)
        print(f'M39f retained-policy reinstall ({case}) PASS', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--system', type=Path, default=BUILD / 'gultall-system.img')
    parser.add_argument('--enrolled', type=Path, default=BUILD / 'm33-data.img')
    parser.add_argument('--output', type=Path, default=BUILD / 'm39f-qualify')
    parser.add_argument('--retain-fixture', type=Path, default=None)
    parser.add_argument('--retain-only', action='store_true')
    parser.add_argument('--accel', default='kvm')
    args = parser.parse_args()
    args.system = args.system.resolve()
    args.enrolled = args.enrolled.resolve()
    args.output = args.output.resolve()
    if args.retain_fixture is not None:
        args.retain_fixture = args.retain_fixture.resolve()
    if args.output.exists():
        shutil.rmtree(args.output)
    if not args.retain_only:
        run(args.system, args.enrolled, args.output, args.accel)
    if args.retain_fixture is not None:
        verify_retained_policy(args.system, args.retain_fixture, args.output, args.accel)


if __name__ == '__main__':
    main()
