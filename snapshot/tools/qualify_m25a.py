#!/usr/bin/env python3
"""Boot the partitioned system image, save in Editor, and exercise sector tears."""
import boot_configuration
import argparse
from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import shutil
import subprocess

import gultall
from flash_gultall import IMAGE_SIZE as ROOT_OFFSET, OFFSET as ESP_OFFSET
from qualify_m11c import Guest
from qualify_m12c import has_console_text, label_pixels, wait
from qualify_m13a import type_text as type_console
from qualify_m18a import ACTIVE, Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m21 import EDITOR, editor_pixels, thumb
from qualify_m22 import normal_letters
from qualify_m23 import debug, run

ROOT = gultall.BUILD / 'm25a'
CONTENTS = 'disk root saved in editor'
NOTE = '/note.txt'
MARKER = 'ext4: restored primary superblock'
JOURNAL = 'ext4: replayed committed transaction'
INVALID_SELECTOR = 'invalid system-disk setting'


def digest(path, start=0):
    with path.open('rb') as stream:
        stream.seek(start)
        return hashlib.file_digest(stream, 'sha256').hexdigest()


@contextmanager
def boot(name, disk, cpus=4, version=False):
    guest = Guest(cpus, name, root=ROOT, system_image=disk, ram=1024,
                  graphics=True, debug_exit=False)
    try:
        guest.wait('BOOT 1: kernel entry', timeout=60)
        if version:
            label_pixels(guest.capture('version', display=0), 'Milestone 25a', 181)
        guest.wait('BLOCK PCI 003800 blocks=264192 bytes=512', timeout=75)
        guest.wait('BOOT: starting /bin/init from system root', timeout=75)
        guest.wait('init service=desktop file=/etc/init/services/desktop.jsonc: configured')
        guest.wait('init: desktop ready', timeout=75)
        assert 'VFS ELF seed' not in guest.text()
        yield guest, Desktop(guest)
    finally:
        guest.close()


def terminal(screen):
    screen.menu()
    screen.click(25, screen.app_y(0))
    screen.see('terminal', lambda image: bar(image, A, len(PROMPT), 2, GRAY))


def desktop_readback(guest, screen, rebooted=False):
    letters = normal_letters(guest, screen)

    def see(name, value):
        screen.see(name, lambda image: value in read_rows(image, letters, A, 48, 11))

    def type_at_prompt(name, command):
        screen.see(f'{name}-prompt', lambda image: any(
            bar(image, A, len(PROMPT), row, GRAY) for row in range(11)))
        type_text(guest, command)
        screen.see(f'{name}-input', lambda image: any(
            bar(image, A, len(PROMPT) + len(command), row, GRAY) for row in range(11)))
        type_text(guest, '\n')

    type_text(guest, 'cd /etc\nls\n')
    see('disk-etc', 'version.jsonc')
    type_text(guest, 'cd /\nls\n')
    see('disk-root', 'note.txt')
    type_text(guest, '/bin/cat ' + NOTE + '\n')
    see('terminal-readback', CONTENTS)
    if not rebooted:
        type_at_prompt('write-temp', 'write /tmp/volatile transient')
        type_at_prompt('write-disk', 'write /mount/persistent durable')
        type_at_prompt('list-temp', 'ls /tmp')
        see('tmp-writable', 'volatile')
    else:
        type_at_prompt('read-temp', 'cat /tmp/volatile')
        screen.see('tmp-file-discarded', lambda image: any(
            'error -2' in row for row in read_rows(image, letters, A, 48, 11)))
    type_at_prompt('list-disk', 'ls /mount')
    see('disk-mount-directory', 'persistent')


def demo(production):
    working = ROOT / 'desktop.img'
    shutil.copyfile(production, working)
    assert digest(working) == digest(production)
    with boot('desktop-save', working, version=True) as (guest, screen):
        terminal(screen)
        screen.menu()
        screen.click(25, screen.app_y(1))
        editor = screen.see('editor-open', lambda image: thumb(image, EDITOR, 216))
        help_pixels = editor_pixels(editor, 216, 22)
        type_text(guest, CONTENTS + '\n')
        screen.chord('ctrl', 's')
        screen.see('save-dialog', lambda image: editor_pixels(image, 216, 22) != help_pixels)
        type_text(guest, NOTE + '\n')
        screen.see('editor-saved', lambda image: editor_pixels(image, 216, 22) == help_pixels)
        screen.click(68, 52)
        screen.check('terminal-refocused', (43, 45, ACTIVE))
        screen.move(700, 440)
        desktop_readback(guest, screen)
    with boot('desktop-reboot', working, cpus=1) as (guest, screen):
        terminal(screen)
        desktop_readback(guest, screen, rebooted=True)
    root = extract_root(working)
    saved = subprocess.check_output(['debugfs', '-R', 'cat ' + NOTE, root], stderr=subprocess.DEVNULL)
    assert saved == (CONTENTS + '\n').encode()
    assert '/persistent/' in debug(root, 'ls -p /mount')
    assert '/volatile/' not in debug(root, 'ls -p /tmp')
    print('M25a splash, Editor save, Terminal readback, /tmp reset, /mount persistence, and e2fsck PASS', flush=True)


def extract_root(disk):
    root = disk.with_suffix('.ext4')
    with disk.open('rb') as src, root.open('wb') as dst:
        src.seek(ROOT_OFFSET)
        shutil.copyfileobj(src, dst)
    run('e2fsck', '-fn', root)
    return root


def reject_corrupt_primary(production):
    image = ROOT / 'corrupt-primary.img'
    shutil.copyfile(production, image)
    with image.open('r+b') as stream:
        checksum = ROOT_OFFSET + 2044
        stream.seek(checksum)
        value = stream.read(1)[0]
        stream.seek(checksum)
        stream.write(bytes([value ^ 1]))
    before = digest(image, ROOT_OFFSET)
    guest = Guest(1, 'reject-corrupt-primary', root=ROOT, system_image=image,
                  ram=1024, graphics=True, debug_exit=False)
    try:
        wait(guest, 'system root mount failed', timeout=60)
        assert 'BOOT: starting /bin/init' not in guest.text()
    finally:
        guest.close()
    assert digest(image, ROOT_OFFSET) == before
    print('M25a rejects a corrupt primary and leaves the ext4 partition unchanged', flush=True)


def reject_system_options(production):
    cases = {
        'absent': '',
        'malformed': 'system-disk=00:07.x',
        'bare': 'system-disk',
        'duplicate': 'system-disk=00:07.0 system-disk=00:07.0',
        'mixed': 'system-disk=00:07.0 m24-disk=00:06.0',
        'after-invalid-data': 'm23-disk=bad system-disk=00:07.0',
    }
    for case, options in cases.items():
        name = f'reject-selector-{case}'
        image = ROOT / f'{name}.img'
        shutil.copyfile(production, image)
        config = ROOT / f'{name}.conf'
        boot_configuration.extract_text(f'{image}@@{ESP_OFFSET}', config)
        original = config.read_text()
        assert original.count('system-disk=auto') == 1
        config.write_text(original.replace('system-disk=auto', options))
        boot_configuration.store_text(f'{image}@@{ESP_OFFSET}', config)
        before = digest(image, ROOT_OFFSET)
        guest = Guest(1, name, root=ROOT, system_image=image, ram=1024,
                      graphics=True, debug_exit=False)
        try:
            expected = 'system GPT root is required' if case == 'absent' else INVALID_SELECTOR
            wait(guest, expected, timeout=60, expected_fatal=True)
            log = guest.text()
            assert 'FATAL ' in log
            for token in ('VFS ELF seed', 'BOOT: starting /bin/init', 'init: desktop ready'):
                assert token not in log
            if case == 'malformed':
                capture = guest.capture('fatal', display=0)
                assert has_console_text(capture, INVALID_SELECTOR)
        finally:
            guest.close()
        assert digest(image, ROOT_OFFSET) == before
        print(f'M25a rejects {case} system selector before init; ext4 unchanged', flush=True)


def install_production_esp(disk, production):
    with production.open('rb') as src, disk.open('r+b') as dst:
        # The production boot entry names its own MBR identity. Keep the
        # interrupted root partition but match the transplanted boot entry.
        src.seek(440)
        dst.seek(440)
        dst.write(src.read(4))
        src.seek(ESP_OFFSET)
        dst.seek(ESP_OFFSET)
        for _ in range((ROOT_OFFSET - ESP_OFFSET) // (1024 * 1024)):
            dst.write(src.read(1024 * 1024))


def verify_replay_log(name, disk, expected_count):
    guest = Guest(1, name, root=ROOT, system_image=disk, ram=1024,
                  debug_exit=False, text_profile=True)
    try:
        guest.wait(PROMPT, timeout=75)
        boot_log = guest.text()
        assert boot_log.count(MARKER) == 1
        assert boot_log.count(JOURNAL) == expected_count
        for command in ('cat /dev/klog', 'dmesg'):
            before = guest.text()
            type_console(guest, command + '\n')
            guest.wait(PROMPT, count=before.count(PROMPT) + 1)
            records = guest.text()[len(before):]
            assert records.count(MARKER) == 1, records
            assert records.count(JOURNAL) == expected_count, records
    finally:
        guest.close()


def interrupted(production, instrumented, phase, sector):
    name = f'cut-{phase}-{sector}'
    working = ROOT / f'{name}.img'
    shutil.copyfile(instrumented, working)
    config = ROOT / f'{name}.conf'
    esp = gultall.esp_volume(working)
    boot_configuration.extract_text(esp, config)
    config.write_text(config.read_text().replace(
        'system-disk=auto', f'system-disk=auto m23-test={30 + 2 * phase + sector}'))
    boot_configuration.store_text(esp, config)
    with boot(name, working, cpus=1) as (guest, screen):
        terminal(screen)
        type_text(guest, 'mkdir /cut\n')
        guest.wait(f'M25a superblock phase={phase} sector={sector} stable; awaiting power cut')
    with working.open('rb') as stream:
        stream.seek(ROOT_OFFSET)
        backup, current = stream.read(1024), stream.read(1024)
    # A published checkpoint uses the journal's new image as its backup.
    assert (current[:512] == backup[:512]) == (sector == (0 if phase == 1 else 1))
    assert (current[512:] == backup[512:]) == (sector == (1 if phase == 1 else 0))
    install_production_esp(working, production)
    verify_replay_log(f'recover-{phase}-{sector}', working, int(phase == 1))
    root = extract_root(working)
    assert ('/cut/' in debug(root, 'ls -p /')) == (phase != 0)
    print(f'M25a interrupted phase {phase}, sector {sector}, recovery and e2fsck PASS', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    scenario = parser.add_mutually_exclusive_group()
    scenario.add_argument('--demo-only', action='store_true')
    scenario.add_argument('--faults-only', action='store_true')
    scenario.add_argument('--boot-options-only', action='store_true')
    parser.add_argument('--production', type=Path, help='use this existing production image')
    parser.add_argument('--output', type=Path, default=ROOT, help='qualification artifact directory')
    args = parser.parse_args()
    ROOT = args.output.resolve()
    ROOT.mkdir(parents=True, exist_ok=True)
    production = ROOT / 'production.img'
    shutil.copyfile(args.production or gultall.build(system=True), production)
    print(f'M25a source image SHA-256 {digest(production)}', flush=True)
    if not (args.demo_only or args.faults_only):
        reject_system_options(production)
    if not (args.faults_only or args.boot_options_only):
        demo(production)
        reject_corrupt_primary(production)
    if not (args.demo_only or args.boot_options_only):
        instrumented = ROOT / 'instrumented.img'
        os.environ['GULTALL_M23_TESTS'] = '1'
        try:
            gultall.build(system=True, system_output=instrumented)
        finally:
            del os.environ['GULTALL_M23_TESTS']
        for phase in range(3):
            for sector in range(2):
                interrupted(production, instrumented, phase, sector)
