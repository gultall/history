#!/usr/bin/env python3
"""Exercise native folder actions on a disposable installed guest."""
import boot_configuration
import argparse
import json
from pathlib import Path
import re
import struct
import subprocess
import time

from PIL import Image

from m36_launcher import launcher
from flash_gultall import OFFSET
from gultall import BUILD, C_FLAGS, ROOT, acl_value, set_limine_timeout
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import button, mouse
from qualify_m19b import type_text
from qualify_m26 import arm_flush_error, system_disk_stats
from qualify_m32a_login import boot_image
from qualify_m32b import content_origin, region, welcome
from qualify_m33 import sign_in
from qualify_m34a import replace_partition
from qualify_m34d import boot, data_snapshot, layout
from qualify_m36a import ALICE, close_welcome
from qualify_m36c import Viewer
from qualify_m37a_administrator import command, wait_file
from qualify_m39a import Manager, SIZE, launch_terminal, read_file, wait_dialog
from qualify_m39b import active_application
from qualify_m39f import secondary_fixture

BASE = '/home/alice/folder-actions'
RECORD = BASE + '/recorder'
PROBE = BASE + '-probe'
ALBUM = BASE + '/album'
PREFERENCE = '~/etc/file-manager.jsonc'
RED = bytes.fromhex('e84a3f')
BLUE = bytes.fromhex('286dde')


def manifest(name, command, args, *, default=True):
    return {'name': name, 'command': command, 'args': args, 'default': default}


def build_fixture(output, name, *defines):
    binary = output / name
    obj = binary.with_suffix('.o')
    subprocess.run(C_FLAGS + [*defines, ROOT / 'payloads/qualification/folder_action_probe.c',
                             '-o', obj], check=True)
    subprocess.run(['ld.lld', '-T', ROOT / 'payloads/link.ld', '-o', binary,
                    BUILD / 'entry.o', obj], check=True)
    return binary.read_bytes()


def seed(disk, output, *, album_executable='/bin/image-viewer'):
    recorder = build_fixture(output, 'arg-recorder', '-DFOLDER_ACTION_RECORDER')
    probe = build_fixture(output, 'folder-action-probe')
    for name, color in [('one.png', RED), ('two.png', BLUE)]:
        Image.new('RGB', (32, 32), tuple(color)).save(output / name)
    data = output / 'enrolled.img'
    accounts = read_file(data, '/state/accounts')
    records = struct.Struct('<IIIBB2x32sIIII16s32s16sI')
    owner, = [row[12] for row in records.iter_unpack(accounts[40:]) if row[0] == 1001]
    edits = []

    def add(path, mode, content=None):
        directory = content is None
        acl = output / f'fixture-{len(edits)}.acl'
        acl.write_bytes(acl_value(directory, mode, owner=owner))
        if directory:
            edits.append(f'mkdir "{path}"')
        else:
            payload = output / f'fixture-{len(edits)}'
            payload.write_bytes(content)
            edits.append(f'write "{payload}" "{path}"')
            edits.append(f'set_inode_field "{path}" mode {0o100000 | mode:#o}'.replace('0o', '0'))
        edits.append(f'ea_set -f "{acl}" "{path}" trusted.gultall.acl')

    def folder(path, actions, icon=None):
        add(path, 0o755)
        record = {'actions': actions}
        if icon is not None:
            record['icon'] = icon
        add(path + '/.folder.jsonc', 0o644, json.dumps(record).encode())

    add(BASE, 0o755)
    folder(ALBUM, [manifest('View album', album_executable, [{'files': True}])])
    for name in ['one.png', 'two.png', '.hidden.png']:
        add(ALBUM + '/' + name, 0o644, (output / ('one.png' if name.startswith('.') else name)).read_bytes())
    add(ALBUM + '/subfolder', 0o755)
    edits.append(f'symlink "{ALBUM}/zero.png" one.png')
    inputs = ['space here', '', '--literal', '/literal/path', {'file': 'a b'},
              {'folder': True}, {'files': True}]
    folder(RECORD, [manifest('Record arguments', 'run', inputs),
                    manifest('Absolute command', RECORD + '/run', inputs, default=False),
                    manifest('Print', '/bin/echo', ['stream inherited'], default=False)])
    add(RECORD + '/run', 0o755, recorder)
    add(PROBE, 0o755, probe)
    for arg in ('-', '-a', '-b', '-p', '-m', '-r'):
        folder(BASE + '-literal' + arg, [manifest('Record literal', RECORD + '/run', [arg])])
    add(RECORD + '/a b', 0o644, b'example')
    add(RECORD + '/.hide', 0o644, b'hidden')
    edits.append(f'symlink "{RECORD}/shortcut" "a b"')
    folder(BASE + '/duplicate', [
        manifest('First', '/bin/false', []), manifest('Second', '/bin/false', [])
    ], {'global': 'folder'})
    folder(BASE + '/no-default', [manifest('Explicit only', '/bin/false', [], default=False)])
    for name in ['duplicate', 'no-default']:
        add(BASE + f'/{name}/contents.txt', 0o644, b'For browsing')
    folder(BASE + '/empty', [manifest('Empty', RECORD + '/run', [{'files': True}])])
    folder(BASE + '/ask', [manifest('Ask', RECORD + '/run', ['original'])])
    add(BASE + '/ask/replacement', 0o644, json.dumps({
        'actions': [manifest('Ask', RECORD + '/run', ['replacement'])]
    }).encode())
    add(BASE + '-nonregular', 0o755)
    add(BASE + '-nonregular/dir-manifest', 0o755)
    add(BASE + '-nonregular/dir-manifest/.folder.jsonc', 0o755)
    add(BASE + '-nonregular/dir-manifest/alpha.txt', 0o644, b'alpha')
    add(BASE + '-nonregular/dir-manifest/beta.txt', 0o644, b'beta')
    add(BASE + '-streams', 0o755)
    folder(BASE + '-streams/test', [
        manifest('Absent check', PROBE, ['-a'], default=True),
        manifest('Read input', '/bin/cat', [], default=False),
        manifest('Background check', PROBE, ['-b'], default=False),
    ])
    add('/home/alice/change-folder-manifest', 0o644, (
        f'sleep 12\nmv {BASE}/ask/replacement {BASE}/ask/.folder.jsonc\n'
        'write ~/manifest-changed yes\n'
    ).encode())
    add('/home/alice/mark-folder-menu', 0o644, (
        f'sleep 12\nquarantine on {RECORD}\nwrite ~/folder-marked yes\n'
    ).encode())

    script = output / 'seed.debugfs'
    script.write_text('\n'.join(edits) + '\n')
    result = subprocess.run(['debugfs', '-w', '-f', script, data], check=True, capture_output=True)
    assert result.stderr.splitlines()[1:] == [], result.stderr
    replace_partition(disk, layout(disk).parts[2], data)


def witness(guest, disk, output, path, value):
    result = wait_file(guest, disk, output, path, value)
    actual = read_file(result, path)
    assert actual == value, (path, actual, value)
    (output / Path(path).name).write_bytes(actual)
    return result


def qualify_literal_arguments(guest, disk, output):
    for arg in ('-', '-a', '-b', '-p', '-m', '-r'):
        folder = BASE + '-literal' + arg
        path = folder + '/recorded'
        command(guest, f'folder-action execute --default {folder}')
        expected = arg.encode() + b'\0'
        snapshot = wait_file(guest, disk, output, path, expected)
        actual = read_file(snapshot, path)
        assert actual == expected, (path, actual)
        (output / f'recorded{arg}').write_bytes(actual)


def cli(guest, screen, disk, output):
    command(guest, f'folder-action list {RECORD} > ~/folder-action-list')
    witness(guest, disk, output, '/home/alice/folder-action-list',
            b'Quarantine: clear\nRecord arguments (default)\nAbsolute command\nPrint\n')
    # R-M39g-04: ordinary foreground Terminal stdout, foreground Terminal stdin
    # with redirected stdout, piped stdin, redirected stdout, and background
    # job console-lease restrictions.
    command(guest, f'folder-action execute --name Print {RECORD}')
    command(guest, 'echo $? > ~/action-fg-stdout-status')
    witness(guest, disk, output, '/home/alice/action-fg-stdout-status', b'0\n')
    guest.capture('terminal-action-stdout', display=1)
    command(guest, f'folder-action execute --name Print {RECORD} > ~/action-stdout')
    witness(guest, disk, output, '/home/alice/action-stdout', b'stream inherited\n')
    command(guest, f"folder-action execute --name 'Read input' {BASE}-streams/test > ~/action-fg-stdin")
    time.sleep(0.5)
    type_text(guest, 'terminal stdin ok\n', display=1)
    time.sleep(0.3)
    screen.chord('ctrl', 'd')
    witness(guest, disk, output, '/home/alice/action-fg-stdin', b'terminal stdin ok\n')
    command(guest, 'echo $? > ~/action-fg-stdin-status')
    witness(guest, disk, output, '/home/alice/action-fg-stdin-status', b'0\n')
    command(guest, f"echo piped-input | folder-action execute --name 'Read input' {BASE}-streams/test > ~/action-pipe-stdin")
    witness(guest, disk, output, '/home/alice/action-pipe-stdin', b'piped-input\n')
    command(guest, f"folder-action execute --name 'Background check' {BASE}-streams/test &")
    witness(guest, disk, output, BASE + '-streams/test/bg-stream-ok', b'ok\n')
    command(guest, f'folder-action execute --default {RECORD}')
    canonical = '/data' + RECORD
    expected = b'\0'.join([
        b'space here', b'', b'--literal', b'/literal/path', (canonical + '/a b').encode(),
        canonical.encode(), (canonical + '/a b').encode(), (canonical + '/run').encode(), b''
    ])
    witness(guest, disk, output, RECORD + '/recorded', expected)
    command(guest, f'rm {RECORD}/recorded')
    command(guest, f"folder-action execute --name 'Absolute command' {RECORD}")
    witness(guest, disk, output, RECORD + '/recorded', expected)
    command(guest, f'rm {RECORD}/recorded')
    command(guest, f'{PROBE} -p {RECORD}')
    command(guest, 'echo $? > ~/guard-probe-status')
    witness(guest, disk, output, '/home/alice/guard-probe-status', b'0\n')
    command(guest, f'folder-action execute --default {BASE}/empty')
    witness(guest, disk, output, BASE + '/empty/recorded', b'')
    qualify_literal_arguments(guest, disk, output)
    command(guest, f'quarantine on {RECORD}')
    command(guest, f'folder-action execute --default {RECORD}')
    command(guest, 'echo $? > ~/marked-status')
    snapshot = witness(guest, disk, output, '/home/alice/marked-status', b'1\n')
    assert read_file(snapshot, RECORD + '/recorded', missing_ok=True) is None
    command(guest, f'quarantine off {RECORD}')
    command(guest, 'mkdir /tmp/unknown-album')
    temporary = manifest('View temporary', '/bin/image-viewer', [ALBUM + '/one.png'])
    config = json.dumps({'actions': [temporary]})
    command(guest, f"write /tmp/unknown-album/.folder.jsonc '{config}'")
    command(guest, 'write /tmp/unknown-album/contents.txt browse')
    command(guest, 'folder-action list /tmp/unknown-album > ~/unknown-list')
    witness(guest, disk, output, '/home/alice/unknown-list',
            b'Quarantine: unsupported\nView temporary (default)\n')
    command(guest, f'folder-action list {BASE}-nonregular/dir-manifest')
    command(guest, 'echo $? > ~/dir-manifest-cli-status')
    witness(guest, disk, output, '/home/alice/dir-manifest-cli-status', b'1\n')
    command(guest, 'fetch > ~/version-fetch && cat /sys/summary > ~/version-summary && write ~/version-ready yes')
    snapshot = witness(guest, disk, output, '/home/alice/version-ready', b'yes')
    fetch = read_file(snapshot, '/home/alice/version-fetch')
    summary = read_file(snapshot, '/home/alice/version-summary')
    assert b'0.39.7' in fetch and b'0.39.7' in summary
    (output / 'fetch.txt').write_bytes(fetch)
    (output / 'summary.json').write_bytes(summary)
    return expected


def context(screen, manager, row):
    x, y = manager.row_point(row)
    screen.move(manager.x + x, manager.y + y)
    mouse(screen.guest, button(True, 'right'), display=1)
    mouse(screen.guest, button(False, 'right'), display=1)
    screen.key('down')
    screen.key('right')


def preference(guest, value):
    command(guest, f"""write {PREFERENCE} '{{"folder_actions_on_double_click":"{value}"}}'""")


def qualify_query_fault(disk, output, accel):
    # Arm a once-only block read error after the directory, manifest and
    # submenu have been opened. The first access to this inode-table block
    # on activation is the selected directory's quarantine query.
    data = output / 'enrolled.img'
    info = subprocess.check_output(['debugfs', '-R', f'imap {RECORD}', data], text=True)
    block = int(re.search(r'located at block (\d+)', info)[1])
    with data.open('rb') as volume:
        volume.seek(1024 + 24)
        block_size = 1024 << struct.unpack('<I', volume.read(4))[0]
    sector = layout(disk).parts[2].first + block * (block_size // 512)
    config = output / 'query-fault.blkdebug'
    config.write_text(
        '[inject-error]\nevent = "pwritev_rmw_head"\niotype = "read"\n'
        f'sector = "{sector}"\nerrno = "5"\nonce = "on"\nimmediately = "on"\n'
    )
    with boot(disk, output, 'query-fault', accel, system_blkdebug=config) as guest:
        guest.wait('Graphical sign-in ready', timeout=60)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        manager = Manager(screen)
        manager.go(BASE, 6, 'query-fault-folders')
        context(screen, manager, 5)
        before = system_disk_stats(guest)['failed_rd_operations']
        arm_flush_error(guest, disk)
        screen.key('ret')
        screen.see('quarantine-query-error', lambda im: region(
            im, manager.x + 6, manager.y + SIZE[1] - 28, SIZE[0] - 12, 25
        ).count(bytes.fromhex('ffaaaa')) > 0)
        assert system_disk_stats(guest)['failed_rd_operations'] == before + 1
        snapshot = data_snapshot(disk, output, 'query-fault.img', guest)
        assert read_file(snapshot, RECORD + '/recorded', missing_ok=True) is None
        print(f'{accel}: quarantine query I/O error surfaced and no child wrote a witness.')


class FirmwareGuest(Guest):
    def qmp(self, name, arguments=None):
        if name == 'input-send-event' and arguments and 'device' in arguments:
            # USB-root takeover leaves the standard PS/2 seat. QEMU's PS/2
            # packets have a bounded delta and no per-display selector.
            events = arguments['events']
            if all(event['type'] == 'rel' for event in events):
                deltas = [event['data']['value'] for event in events]
                while any(deltas):
                    part = [min(96, max(-96, delta)) for delta in deltas]
                    super().qmp(name, {'events': [
                        {'type': 'rel', 'data': {**event['data'], 'value': delta}}
                        for event, delta in zip(events, part, strict=True)
                    ]})
                    deltas = [left - sent for left, sent in zip(deltas, part, strict=True)]
                    time.sleep(.08)
                return None
            arguments = {'events': events}
        return super().qmp(name, arguments)


def qualify_removable(disk, output, accel):
    secondary, _ = secondary_fixture(output)
    secondary_ext4 = output / 'secondary.ext4'
    executable = output / 'fixed-image-viewer'
    subprocess.run(['debugfs', '-R', f'dump /bin/image-viewer "{executable}"',
                    output / 'root.img'], check=True, capture_output=True)
    acl = output / 'secondary.acl'  # Secondary fixture's last ACL belongs to Alice.
    for operation in (f'write "{executable}" /view', 'set_inode_field /view mode 0100755',
                      f'ea_set -f "{acl}" /view trusted.gultall.acl'):
        subprocess.run(['debugfs', '-w', '-R', operation, secondary_ext4],
                       check=True, capture_output=True)
    replace_partition(secondary, layout(secondary).parts[0], secondary_ext4)
    esp = f'{disk}@@{OFFSET}'
    config = output / 'firmware.conf'
    boot_configuration.extract_text(esp, config)
    config.write_text(set_limine_timeout(config.read_text(), 0)
                      .replace('resolution: 1920x1080x32', 'resolution: 800x600x32')
                      .replace('cmdline: ', 'cmdline: firmware-desktop '))
    boot_configuration.store_text(esp, config)
    extra = ('-vga', 'none', '-device', 'VGA,id=display0,xres=800,yres=600',
             '-drive', f'if=none,id=secondary,format=raw,file={secondary}',
             '-device', 'nvme,id=fixed,drive=secondary,serial=M39G-FIXED,addr=08.0')
    with FirmwareGuest(4, 'usb', root=output, system_image=disk, ram=1024, accel=accel,
                       debug_exit=False, text_profile=True, system_usb=True, allow_reboot=True,
                       extra_options=extra) as guest:
        guest.wait('USB: device-scoped VT-d block device ready', timeout=60)
        guest.wait('INPUT registered /dev/relmouse-ps2', timeout=30)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)

        def launch_from_search(name):
            screen.chord('ctrl', 'esc')
            type_text(guest, name)
            screen.key('ret')

        welcome(guest, 'welcome')
        screen.chord('alt', 'f4')
        screen.see('welcome-closed', lambda im: content_origin(im) is None)
        launch_from_search('terminal')
        active_application(screen, (512, 288), 'terminal')
        time.sleep(1)
        command(guest, f'{PROBE} -r {RECORD}')
        command(guest, 'echo $? > ~/usb-media-status')
        witness(guest, disk, output, '/home/alice/usb-media-status', b'0\n')
        command(guest, 'disk mount /dev/nvme0p1 /mnt/sec && write /mnt/sec/.folder.jsonc "{}"')
        command(guest, f'{PROBE} -p /mnt/sec')
        command(guest, 'echo $? > ~/nvme-media-status')
        witness(guest, disk, output, '/home/alice/nvme-media-status', b'0\n')
        preference(guest, 'fixed')
        launch_from_search('file manager')
        manager = Manager(screen, launch=False)
        manager.go(BASE, 6, 'removable-folders')
        manager.double(0)
        manager.wait_rows('fixed-mode-browsed-removable', 4)
        screen.chord('alt', 'f4')
        preference(guest, 'always')
        launch_from_search('file manager')
        manager = Manager(screen, launch=False)
        manager.go(BASE, 6, 'always-mode-removable')
        manager.double(0)
        viewer = Viewer(screen)
        viewer.see('removable-action-nvme-first', lambda im: viewer.local(im, 312, 210) == RED)
        screen.chord('alt', 'right')
        viewer.see('removable-action-nvme-second', lambda im: viewer.local(im, 312, 210) == BLUE)
        assert 'FATAL' not in guest.text()
    print(f'{accel}: fixed-only browsed the USB album and always mode launched its fixed NVMe command.')


def gui(guest, screen, disk, output, expected):
    manager = Manager(screen)
    manager.go(BASE, 6, 'action-fixture-folders')
    manager.double(0)
    manager.wait_rows('never-opened-contents', 4)
    screen.chord('alt', 'f4')

    preference(guest, 'fixed')
    manager = Manager(screen)
    manager.go(BASE, 6, 'fixed-action-folders')
    manager.double(0)
    viewer = Viewer(screen)
    color = lambda image: viewer.local(image, 312, 210)
    viewer.see('album-first', lambda image: color(image) == RED)
    screen.chord('alt', 'right')
    viewer.see('album-second', lambda image: color(image) == BLUE)
    screen.chord('alt', 'f4')

    # Select an explicit action from the existing context menu and submenu.
    context(screen, manager, 5)
    screen.key('ret')
    witness(guest, disk, output, RECORD + '/recorded', expected)
    manager.double(2)
    manager.wait_rows('duplicate-default-browsed', 1)
    manager.go(BASE, 6, 'return-to-action-folders')
    manager.double(4)
    manager.wait_rows('no-default-browsed', 1)
    manager.go('/tmp', 1, 'unknown-mount-folder')
    manager.double(0)
    manager.wait_rows('fixed-mode-browsed-unknown', 1)
    screen.chord('alt', 'f4')

    preference(guest, 'always')
    manager = Manager(screen)
    manager.go(BASE + '-nonregular', 1, 'always-dir-manifest-parent')
    manager.double(0)
    manager.wait_rows('dir-manifest-browsed-always', 2)
    manager.go(BASE + '-nonregular', 1, 'always-dir-manifest-context')
    x, y = manager.row_point(0)
    screen.move(manager.x + x, manager.y + y)
    mouse(screen.guest, button(True, 'right'), display=1)
    mouse(screen.guest, button(False, 'right'), display=1)
    screen.key('ret')
    manager.wait_rows('dir-manifest-open-contents', 2)
    manager.go(BASE + '-streams', 1, 'always-absent-streams-parent')
    manager.double(0)
    witness(guest, disk, output, BASE + '-streams/test/absent-stream-ok', b'ok\n')
    manager.go('/tmp', 1, 'always-mode-unknown')
    manager.double(0)
    viewer = Viewer(screen)
    viewer.see('always-mode-started-on-unknown', lambda image: viewer.local(image, 312, 210) == RED)
    screen.chord('alt', 'f4')
    screen.chord('alt', 'f4')

    command(guest, f'rm {RECORD}/recorded')
    preference(guest, 'ask')
    command(guest, 'shell ~/change-folder-manifest &')
    manager = Manager(screen)
    manager.go(BASE, 6, 'ask-action-folders')
    manager.double(1)
    origin = (manager.x, manager.y)
    wait_dialog(screen, origin, SIZE, (560, 296), 'old-manifest-confirmation')
    witness(guest, disk, output, '/home/alice/manifest-changed', b'yes')
    screen.key('tab')  # Cancel is the safe initial choice. Tab selects Run.
    screen.key('ret')
    manager.wait_rows('stale-confirmation-dismissed', 6)
    snapshot = data_snapshot(disk, output, 'stale-confirmation.img', guest)
    assert read_file(snapshot, BASE + '/ask/recorded', missing_ok=True) is None
    manager.double(1)
    wait_dialog(screen, origin, SIZE, (560, 296), 'fresh-manifest-confirmation')
    screen.key('tab')
    screen.key('ret')
    witness(guest, disk, output, BASE + '/ask/recorded', b'replacement\0')
    screen.chord('alt', 'f4')

    command(guest, 'shell ~/mark-folder-menu &')
    manager = Manager(screen)
    manager.go(BASE, 6, 'late-mark-action-folders')
    context(screen, manager, 5)
    witness(guest, disk, output, '/home/alice/folder-marked', b'yes')
    screen.key('ret')
    manager.wait_rows('late-mark-denied-from-menu', 6)
    snapshot = data_snapshot(disk, output, 'late-mark.img', guest)
    assert read_file(snapshot, RECORD + '/recorded', missing_ok=True) is None
    manager.double(5)
    manager.wait_rows('marked-folder-browsed', 3)
    screen.chord('alt', 'f4')


def qualify(args):
    output = args.output.resolve()
    output.mkdir(parents=True)
    disk = boot_image(args.system.resolve(), args.enrolled.resolve(), output, installed_mode=True)
    seed(disk, output, album_executable='/mnt/sec/view' if args.removable else '/bin/image-viewer')
    if args.removable:
        qualify_removable(disk, output, args.accel)
        return
    if args.query_fault:
        qualify_query_fault(disk, output, args.accel)
        return
    with boot(disk, output, 'folder-actions', args.accel) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), 'Milestone 39g', 181)
        sign_in(guest, *ALICE, 1001, 1)
        screen = launcher(guest)
        close_welcome(guest, screen, 'welcome')
        launch_terminal(screen)
        expected = cli(guest, screen, disk, output)
        gui(guest, screen, disk, output, expected)
        command(guest, f'quarantine off {RECORD}')
        command(guest, f'{PROBE} -m {RECORD}')
        command(guest, 'echo $? > ~/memory-probe-status')
        witness(guest, disk, output, '/home/alice/memory-probe-status', b'0\n')
        assert not any(line in guest.text() for line in ('FATAL', 'USER_FAULT'))
    print(f'{args.accel}: installed folder action CLI, directory admission, and graphical album passed.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('enrolled', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--query-fault', action='store_true',
                      help='inject one directory quarantine read error after opening the submenu')
    mode.add_argument('--removable', action='store_true',
                      help='use USB and NVMe; requires a GULTALL_TRACKPOINT_TESTS=1 image')
    qualify(parser.parse_args())
