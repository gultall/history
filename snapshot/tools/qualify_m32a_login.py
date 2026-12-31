#!/usr/bin/env python3
"""Exercise session admission against data provisioned by the Bitblast fixture."""
import boot_configuration
import argparse
from pathlib import Path
import shutil
import subprocess

import disk_layout
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m16 import pixel
from qualify_m18a import DESKTOP, Desktop
from qualify_m19b import A, PROMPT, read_rows, type_text
from qualify_m19c import GRAY, bar
from qualify_m21 import EDITOR, thumb
from qualify_m22 import normal_letters
from qualify_m30a import layout, terminal_command


class SignedInDesktop(Desktop):
    def app_y(self, index):
        return super().app_y(index) - 25


def boot_image(system, enrolled, output, *, installed_mode=False):
    """Keep the enrolled filesystem bytes and GPT identity in a disposable disk."""
    system_layout = layout(system)
    efi, root, old_data = system_layout.parts
    data, = [part for part in layout(enrolled).parts if part.name == 'Gultall data']
    parts = (efi, root, data)
    files = [disk_layout.extract_partition(source, part, output / name)
             for source, part, name in ((system, efi, 'efi.img'), (system, root, 'root.img'),
                                        (enrolled, data, 'enrolled.img'))]
    if installed_mode:
        # With enrolled data the ACL tests also need the installed account
        # administrator. Removing the installer marker selects that init mode.
        result = subprocess.run(['debugfs', '-w', '-R', 'rm /gultall.install', files[1]],
                                check=True, capture_output=True, text=True)
        assert len(result.stderr.splitlines()) == 1, result.stderr
    config = output / 'limine.conf'
    config.unlink(missing_ok=True)
    boot_configuration.extract_text(files[0], config)
    raw = config.read_text()
    assert f'data-partuuid={old_data.identity}' in raw
    config.write_text(raw.replace(f'data-partuuid={old_data.identity}',
                                  f'data-partuuid={data.identity}'))
    boot_configuration.store_text(files[0], config)
    image = output / 'boot.img'
    disk_layout.create_image(image, system_layout.identity,
                             [(part.kind, part.identity, part.name, path)
                              for part, path in zip(parts, files, strict=True)])
    return image


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path, help='qualification system image, or the Bitblast target with --installed')
    parser.add_argument('enrolled', type=Path, help='disk with the two Bitblast fixture accounts and Alice auto-login')
    parser.add_argument('output', type=Path, help='new output directory for disposable disk and captures')
    parser.add_argument('--installed', action='store_true',
                        help='boot independent copies of real Bitblast targets (repeat SYSTEM for same-disk)')
    parser.add_argument('--native-only', action='store_true',
                        help='check the native login and file-binding markers on an opt-in image')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    if args.installed and args.native_only:
        parser.error('--native-only requires the opt-in qualification system image')
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    data = None
    if args.installed:
        image = output / 'boot.img'
        shutil.copyfile(args.system, image)
        if not args.system.samefile(args.enrolled):
            data = output / 'data.img'
            shutil.copyfile(args.enrolled, data)
    else:
        image = boot_image(args.system, args.enrolled, output)
    with Guest(4, 'guest', root=output, system_image=image, data_image=data, graphics=True, accel=args.accel,
               ram=1024, debug_exit=False) as guest:
        guest.wait('BOOT 1: kernel entry', timeout=75)
        if not args.native_only:
            label_pixels(guest.capture('version', display=0), 'Milestone 32a', 181)
        if not args.installed:
            guest.wait('M32a native login authentication and descendant retirement PASS', timeout=90)
            guest.wait('M32a native file acquisition and cross-account access PASS')
        if args.native_only:
            print(f'{args.accel}: native login, descendant retirement and file-binding checks passed')
            return
        for token in ('init: automatic login admitted account=1001', 'init: desktop ready'):
            guest.wait(token, timeout=90)
        desktop = SignedInDesktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        prompt = 'gultall:/data/home/alice $ '
        desktop.see('terminal', lambda im: bar(im, A, len(prompt), 2, GRAY))
        desktop.move(700, 440)
        type_text(guest, 'cd /\n')
        desktop.see('terminal-root', lambda im: bar(im, A, len(PROMPT), 3, GRAY))
        letters = normal_letters(guest, desktop, punctuation='.:[]-/~$_')
        terminal_command(guest, desktop, letters, 'cd')
        terminal_command(guest, desktop, letters, 'pwd', '/data/home/alice')
        desktop.see('alice-home', lambda im: '/data/home/alice' in read_rows(im, letters, A, 48, 11))
        type_text(guest, 'editor\n')
        desktop.see('editor-from-terminal', lambda im: thumb(im, EDITOR, 216))
        desktop.click(EDITOR[0] + 499, EDITOR[1] - 15)
        desktop.see('terminal-after-editor',
                    lambda im: any(bar(im, A, len(prompt), row, GRAY) for row in range(11)))

        desktop.menu()
        desktop.click(25, desktop.app_y(1))
        next_editor = (EDITOR[0] + 56, EDITOR[1] + 56)
        desktop.see('editor-from-menu', lambda im: thumb(im, next_editor, 216))
        desktop.click(A[0] + 30, A[1] - 15)
        type_text(guest, 'terminal\n')
        child = (A[0] + 168, A[1] + 168)
        desktop.see('terminal-from-terminal', lambda im: bar(im, child, len(prompt), 2, GRAY))
        desktop.click(child[0] + 499, child[1] - 15)
        desktop.click(A[0] + 499, A[1] - 15)
        desktop.see('terminal-closed-editor-survives',
                    lambda im: pixel(im, 48, 75) == DESKTOP and thumb(im, next_editor, 216))
    report = 'detached installed boot' if args.installed else 'native login retirement'
    print(f'{args.accel}: M32a version, {report}, and both application launch paths passed')


if __name__ == '__main__':
    main()
