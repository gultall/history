#!/usr/bin/env python3
"""Run static hosted C and native TLS probes in Gultall."""
import argparse
import json
from pathlib import Path

from PIL import Image

from gultall import ROOT

from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m19b import PROMPT
from qualify_m31b import Console, recovery_copy
from qualify_m32a_login import boot_image
from qualify_m34d import boot
from qualify_m36a import ALICE
from qualify_m40e import Desktop, observed_file

VERSION = 'Milestone 41a'
RELEASE = '0.41.1'


def recovery(system, output, accel):
    disk = recovery_copy(system, output)
    with Guest(4, 'recovery', root=output, system_image=disk, text_profile=True,
               accel=accel, ram=1024, debug_exit=False) as guest:
        guest.wait('init: starting console recovery shell', timeout=60)
        guest.wait(PROMPT)
        shell = Console(guest)
        shell.command('cat /etc/version.jsonc', VERSION)
        shell.command('cat /sys/summary', f'"kernel_release":"{RELEASE}"')
        shell.command('/tests/tls_probe', '\nM41A NATIVE TLS PASS\n')
        shell.status(0)
    print(f'{accel}: recovery shell release and native TLS passed', flush=True)


def installed(system, enrolled, output, accel, build_date, native_sdk):
    disk = boot_image(system, enrolled, output, installed_mode=True)
    with boot(disk, output, 'installed', accel) as guest:
        guest.wait('SPLASH input window open', timeout=60)
        splash = guest.capture('version', display=0)
        label_pixels(splash, VERSION, 181, build_date=build_date)
        with Image.open(splash) as image:
            image.save(output / 'splash-version.png')
        desktop = Desktop(guest, disk, output)
        desktop.login(ALICE, 1001, 1)

        def record(name, predicate):
            raw = observed_file(desktop, f'/home/alice/m41a-{name}', predicate)
            (output / name).write_bytes(raw)
            return raw

        desktop.shell('fetch > ~/m41a-fetch && cat /sys/summary > ~/m41a-summary')
        record('fetch', lambda raw: raw and VERSION.encode() in raw and RELEASE.encode() in raw)
        summary = record('summary', lambda raw: raw and RELEASE.encode() in raw)
        assert json.loads(summary)['kernel_release'] == RELEASE
        desktop.shell("cd ~ && M41A_WITNESS='two words' /tests/mlibc_probe -f m41a-file >m41a-probe 2>m41a-stderr")
        diagnostic = record('stderr', lambda raw: raw and raw.endswith(b'\n'))
        assert diagnostic == b'M41A HOSTED STDERR PASS\n', diagnostic
        record('probe', lambda raw: raw == b'M41A HOSTED LIBC PASS\n')
        record('file', lambda raw: raw == b'hosted 41\n')
        desktop.shell('/tests/mlibc_probe -z 2>m41a-invalid && echo failed >m41a-invalid-status || echo $? >m41a-invalid-status', focus=False)
        record('invalid-status', lambda raw: raw == b'2\n')
        desktop.shell('man --plain /tests/mlibc_probe >m41a-man', focus=False)
        record('man', lambda raw: raw and b'Check the static hosted C runtime' in raw)
        desktop.shell('man --plain /tests/mlibc_copy >m41a-copy-man', focus=False)
        record('copy-man', lambda raw: raw and b'Copy a redirected input or pipeline' in raw)

        # The packaged license exceeds the pipe's byte capacity. Use its
        # bytes as the witness for a file-to-pipe-to-file stdio transfer.
        license_path = 'vendor/mlibc/sysdeps/gultall/compiler-rt/LICENSE.TXT'
        expected = (ROOT / license_path).read_bytes()
        assert len(expected) > 4096
        desktop.shell('/tests/mlibc_copy </usr/share/licenses/mlibc/compiler-rt.LICENSE | '
                      '/tests/mlibc_copy >m41a-copied 2>m41a-copy-errors', focus=False)
        record('copied', lambda raw: raw == expected)
        record('copy-errors', lambda raw: raw == b'')

        if native_sdk:
            desktop.shell('cd /tmp && echo ab >input && echo -n >output && echo -n >diagnostic '
                          '&& echo -n >rust-output && echo ready >~/m41a-sdk-ready', focus=False)
            record('sdk-ready', lambda raw: raw == b'ready\n')
            desktop.shell('/tests/posix_probe >~/m41a-sdk-c && cat input | /tests/posix_probe_rust >~/m41a-sdk-rust', focus=False)
            record('sdk-c', lambda raw: raw == b'M31F C POSIX PASS\n')
            record('sdk-rust', lambda raw: raw == b'M31F Rust POSIX PASS\n')

    print(f'{accel}: installed Terminal, persistent VFS files, manuals and release passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('system', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--enrolled', type=Path, help='exercise an installed graphical session')
    parser.add_argument('--build-date')
    parser.add_argument('--native-sdk', action='store_true', help='also run C and Rust M31f fixtures')
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    if args.enrolled is None:
        recovery(args.system, output, args.accel)
    else:
        installed(args.system, args.enrolled, output, args.accel, args.build_date, args.native_sdk)


if __name__ == '__main__':
    main()
