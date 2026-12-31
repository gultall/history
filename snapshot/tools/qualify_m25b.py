#!/usr/bin/env python3
"""Drive the production guest and real virtiofsd export over QEMU."""
import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

import disk_layout
import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m18a import ACTIVE, Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m21 import EDITOR, editor_pixels, thumb
from qualify_m22 import normal_letters
from qualify_m25a import digest, terminal

VERSION = gultall.version_label((gultall.ROOT / 'config/version.jsonc').read_bytes()) or 'Version unknown'
HOST_NOTE = 'host seeded\n'
EDITOR_NOTE = 'edited ' + HOST_NOTE


def wait_for(predicate, description, seconds=15):
    end = time.monotonic() + seconds
    while not predicate():
        if time.monotonic() >= end:
            raise ValueError(f'timed out waiting for {description}')
        time.sleep(.025)


@contextmanager
def backend(executable, export, log, nofile=0):
    with tempfile.TemporaryDirectory(prefix='gultall-vfs-') as private, log.open('wb') as stderr:
        socket = Path(private) / 'vfs.sock'
        args = [executable, '--shared-dir', str(export), '--socket-path', str(socket),
                '--sandbox', 'namespace', '--cache', 'never', '--no-announce-submounts',
                '--inode-file-handles=never', '--modcaps=-dac_override:-dac_read_search:-fowner',
                '--rlimit-nofile', str(nofile), '--log-level', 'debug',
                '--uid-map', f':0:{os.getuid()}:1:', '--gid-map', f':0:{os.getgid()}:1:']
        daemon = subprocess.Popen(args, stdout=stderr, stderr=stderr)
        try:
            wait_for(lambda: socket.is_socket() or daemon.poll() is not None, 'daemon socket')
            if not socket.is_socket():
                raise ValueError(f'virtiofsd failed to start, see {log}')
            yield daemon, socket
        finally:
            if daemon.poll() is None:
                daemon.kill()
            daemon.wait()


@contextmanager
def boot(output, name, image, accel, cpus, socket=None, share_tag=None, mounted=True):
    guest = Guest(cpus, name, root=output, system_image=image, graphics=True, ram=1024,
                  debug_exit=False, accel=accel, host_share_socket=socket, share_tag=share_tag)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        label_pixels(guest.capture('version', display=0), VERSION, 181)
        guest.wait('BOOT: starting /bin/init from system root', timeout=60)
        guest.wait('init: desktop ready', timeout=60)
        assert ('virtio-fs: mounted /mnt/host' in guest.text()) == mounted
        screen = Desktop(guest)
        terminal(screen)
        yield guest, screen
    finally:
        guest.close()


def shell_observer(guest, screen):
    letters = normal_letters(guest, screen)

    def expect(name, command, text=None, *, exact=False):
        type_text(guest, 'clear\n')
        screen.see(f'{name}-clear', lambda image: bar(image, A, len(PROMPT), 1, GRAY))
        type_text(guest, command + '\n')

        def observe(image):
            if not any(bar(image, A, len(PROMPT), row, GRAY) for row in range(2, 11)):
                return False
            return text is None or any(row == text if exact else text in row
                                       for row in read_rows(image, letters, A, 48, 11))

        screen.see(name, observe)

    return expect


def edit_host_note(guest, screen, host_file):
    screen.menu()
    screen.click(25, screen.app_y(1))
    editor = screen.see('editor-open', lambda image: thumb(image, EDITOR, 216))
    help_pixels = editor_pixels(editor, 216, 22)
    screen.chord('ctrl', 'o')
    screen.see('path-open', lambda image: editor_pixels(image, 216, 22) != help_pixels)
    type_text(guest, '/mnt/host/note\n')
    screen.see('path-closed', lambda image: editor_pixels(image, 216, 22) == help_pixels)
    screen.chord('ctrl', 'home')
    type_text(guest, 'edited ')
    screen.chord('ctrl', 's')
    wait_for(lambda: host_file.read_bytes() == EDITOR_NOTE.encode(), 'Editor bytes on host')
    screen.click(68, 52)
    screen.check('terminal-refocused', (43, 45, ACTIVE))
    screen.move(700, 440)


def native_partition(image, index):
    with image.open('rb') as disk:
        layout = disk_layout.read_layout(disk)
    disk_layout.system_partitions(layout)
    part = layout.parts[index]
    volume = image.with_suffix(f'.part{index + 1}.ext4')
    disk_layout.extract_partition(image, part, volume)
    subprocess.run(['e2fsck', '-fn', volume], check=True)
    return volume, part.first * disk_layout.SECTOR


def inject_probe(image, production):
    # Keep the opt-in probe on the native disk and exercise share launch separately.
    shutil.copyfile(production, image)
    gultall.c_payload('m25b_probe', 'm25b_probe')
    root, offset = native_partition(image, 1)
    subprocess.run(['debugfs', '-w', '-R', 'mkdir /tests', root], check=True)
    subprocess.run(['debugfs', '-w', '-R',
                    f'write {gultall.BUILD / "m25b_probe.elf"} /tests/m25b_probe', root], check=True)
    subprocess.run(['e2fsck', '-fn', root], check=True)
    with root.open('rb') as source, image.open('r+b') as target:
        target.seek(offset)
        shutil.copyfileobj(source, target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--image', type=Path, default=gultall.BUILD / 'gultall-system.img')
    parser.add_argument('--output', type=Path, default=gultall.BUILD / 'm25b')
    parser.add_argument('--virtiofsd', default=shutil.which('virtiofsd') or '/usr/libexec/virtiofsd')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    production = args.image.resolve()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    os.chdir(gultall.ROOT)
    snapshot = output / 'production.img'
    shutil.copyfile(production, snapshot)
    sha256 = digest(production)
    assert digest(snapshot) == sha256
    system = output / 'system.img'
    shutil.copyfile(snapshot, system)
    assert digest(system) == sha256
    print(f'Production image SHA-256 {sha256}', flush=True)

    export = output / 'export'
    export.mkdir()
    note = export / 'note'
    note.write_text(HOST_NOTE)
    (export / 'host-delete').write_text('host removes this')
    with backend(args.virtiofsd, export, output / 'daemon-desktop.log') as (daemon, socket):
        with boot(output, 'desktop', system, args.accel, 4, socket) as (guest, screen):
            expect = shell_observer(guest, screen)
            expect('host-read', 'cat /mnt/host/note', 'host seeded')
            edit_host_note(guest, screen, note)
            expect('editor-readback', 'cat /mnt/host/note', 'edited host seeded')
            note.rename(export / 'persisted')
            (export / 'host-delete').unlink()
            expect('host-rename-new', 'cat /mnt/host/persisted', 'edited host seeded')
            expect('host-rename-old', 'cat /mnt/host/note', 'error -2')
            expect('host-delete', 'cat /mnt/host/host-delete', 'error -2')
            expect('guest-create', 'write /mnt/host/guest guest-created')
            wait_for(lambda: (export / 'guest').exists(), 'guest-created file')
            wait_for(lambda: (export / 'guest').read_bytes() == b'guest-created', 'guest-created bytes')
            daemon.kill()
            daemon.wait()
            expect('disconnect', 'cat /mnt/host/persisted', 'error -5')
            expect('native-write', 'write /data/native native-after-disconnect')
            expect('native-after-disconnect', 'cat /data/native', 'native-after-disconnect')
    print('M25b production Editor, bidirectional visibility and daemon disconnect PASS', flush=True)

    with backend(args.virtiofsd, export, output / 'daemon-reboot.log') as (_, socket):
        with boot(output, 'reboot', system, args.accel, 1, socket) as (guest, screen):
            expect = shell_observer(guest, screen)
            expect('persisted-host', 'cat /mnt/host/persisted', 'edited host seeded')
            expect('persisted-guest', 'cat /mnt/host/guest', 'guest-created')
            expect('persisted-native', 'cat /data/native', 'native-after-disconnect')
    print('M25b share and native data survive QEMU restart PASS', flush=True)

    with backend(args.virtiofsd, export, output / 'daemon-wrong-tag.log') as (_, socket):
        with boot(output, 'wrong-tag', system, args.accel, 1, socket,
                  share_tag='wrong-tag', mounted=False) as (guest, screen):
            expect = shell_observer(guest, screen)
            expect('no-export', 'cat /mnt/host/persisted', 'error -2')
            expect('native-wrong-tag', 'cat /data/native', 'native-after-disconnect')
    with boot(output, 'no-device', system, args.accel, 1, mounted=False) as (guest, screen):
        expect = shell_observer(guest, screen)
        expect('optional-device', 'cat /data/native', 'native-after-disconnect')
        expect('tmp-write', 'write /tmp/transient memory')
        expect('tmp-read', 'cat /tmp/transient', 'memory')
    native_partition(system, 2)
    print('M25b wrong-tag and absent-device boots and native ext4 consistency PASS', flush=True)

    probe = output / 'probe.img'
    inject_probe(probe, snapshot)
    (export / 'escape').symlink_to('/etc/passwd')
    (export / 'deny').write_bytes(b'private')
    (export / 'deny').chmod(0)
    (export / 'for-guest').write_bytes(b'rename this')
    (export / 'remove-by-guest').write_bytes(b'delete this')
    with backend(args.virtiofsd, export, output / 'daemon-probe.log') as (_, socket):
        with boot(output, 'native-probe', probe, args.accel, 4, socket) as (guest, screen):
            expect = shell_observer(guest, screen)
            expect('native-abi', '/tests/m25b_probe', 'M25B NATIVE ABI PASS')
            expect('copy-elf', 'cp /bin/echo /mnt/host/elf')
            expect('shared-exec', '/mnt/host/elf shared executable', 'shared executable', exact=True)
            assert not (export / 'for-guest').exists()
            assert not (export / 'remove-by-guest').exists()
            assert (export / 'renamed-by-guest').read_bytes() == b'rename this'
    print('M25b native payload and host rename/unlink readback PASS', flush=True)

    for n in range(150):
        (export / f'pressure-{n:03}').touch()
    with backend(args.virtiofsd, export, output / 'daemon-pressure.log', nofile=660) as (_, socket):
        with boot(output, 'fd-pressure', probe, args.accel, 4, socket) as (guest, screen):
            expect = shell_observer(guest, screen)
            expect('fd-pressure', '/tests/m25b_probe pressure', 'M25B FD PRESSURE PASS')
            assert (export / 'pressure-created').read_bytes() == b''
            for name in ('pressure-mkdir', 'pressure-open-directory'):
                directory = export / name
                assert directory.is_dir() and not any(directory.iterdir())
    print('M25b daemon exhaustion, file and directory create errors and lookup recovery PASS',
          flush=True)


if __name__ == '__main__':
    main()
