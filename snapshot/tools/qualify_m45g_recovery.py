#!/usr/bin/env python3
"""Qualify virtio-blk deadlines, reset, and ext4 durability on disposable disks."""
import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import sys
import time
from uuid import uuid4


def nbd_callback(directory, arguments):
    """Run as nbdkit's sh plugin so faults survive the guest's device reset."""
    operation = arguments[0]
    disk = directory / 'media.img'
    if operation == 'thread_model':
        print('parallel')
    elif operation == 'open':
        print('disk')
    elif operation == 'get_size':
        print(disk.stat().st_size)
    elif operation in ('can_write', 'can_flush', 'close'):
        pass
    elif operation in ('pread', 'pwrite', 'flush'):
        trigger = directory / 'delay'
        try:
            expected, seconds = trigger.read_text().split()
            if expected == operation:
                trigger.rename(directory / 'claimed')
                time.sleep(float(seconds))
        except FileNotFoundError:
            pass
        with disk.open('r+b', buffering=0) as stream:
            if operation == 'flush':
                os.fsync(stream.fileno())
                return
            count, offset = map(int, arguments[2:4])
            if operation == 'pread':
                data = os.pread(stream.fileno(), count, offset)
                assert len(data) == count
                sys.stdout.buffer.write(data)
            else:
                data = sys.stdin.buffer.read(count)
                assert len(data) == count
                assert os.pwrite(stream.fileno(), data, offset) == count
    else:
        raise SystemExit(2)  # Callback absent.


@contextmanager
def serve(directory):
    socket = directory / 'nbd'
    env = {**os.environ, 'GULTALL_M45G_NBD': str(directory)}
    with (directory / 'backend.log').open('wb') as log:
        process = subprocess.Popen(
            ['nbdkit', '-f', '-U', socket, 'sh', Path(__file__).resolve()],
            env=env, stderr=log,
        )
        try:
            for _ in range(100):
                if socket.exists():
                    break
                if process.poll() is not None:
                    raise RuntimeError(f'nbdkit stopped, see {log.name}')
                time.sleep(.025)
            else:
                raise RuntimeError(f'nbdkit did not open {socket}')
            yield socket
        finally:
            if process.poll() is None:
                process.terminate()
            process.wait(timeout=10)


def run(image, directory, accelerator, scenario):
    import disk_layout
    import gultall
    from qualify_m11c import Guest
    from qualify_m13a import type_text
    from qualify_m27_usb_root import PROMPT, command, require_power_event
    from qualify_m45a_recovery_mount import installed_recovery

    directory.mkdir(parents=True)
    system = installed_recovery(image, directory)
    tree = directory / 'tree'
    tree.mkdir()
    for name in ('seen', 'unseen', 'saved', 'late-write', 'late-flush'):
        path = tree / name
        path.write_text(f'{name}-before\n' * 800)
        path.chmod(0o666)
    ext4 = directory / 'volume.ext4'
    gultall.build_ext4(tree, ext4, 64)
    identity = uuid4()
    disk = disk_layout.create_image(
        directory / 'media.img', uuid4(), [(disk_layout.LINUX, identity, 'Delay probe', ext4)]
    )

    def expect(guest, line, text):
        response = command(guest, line)
        assert text in response, (line, text, response[-1000:])

    def delayed(guest, operation, seconds, line, diagnostic):
        trigger = directory / 'delay'
        value = f'{operation} {seconds}'
        baseline = guest.text()
        trigger.write_text(value)
        type_text(guest, line + '\n')
        guest.wait(PROMPT, count=baseline.count(PROMPT) + 1, timeout=35)
        guest.wait(diagnostic, count=baseline.count(diagnostic) + 1, timeout=20)
        assert not trigger.exists() and (directory / 'claimed').read_text() == value
        return guest.text()[len(baseline):]

    with serve(directory) as socket:
        serial = '' if scenario == 'lost' else ',serial=M45G-RECOVER'
        options = (
            '-drive', f'if=none,id=probe,format=raw,cache=writeback,file.driver=nbd,'
                      f'file.server.type=unix,file.server.path={socket}',
            '-device', f'virtio-blk-pci,disable-legacy=on,drive=probe,addr=b.0{serial}',
            '-nic', 'none', '-no-shutdown',
        )

        def boot(name):
            return Guest(2, name, root=directory, system_image=system, ram=1024,
                         accel=accelerator, debug_exit=False, text_profile=True,
                         extra_options=options)

        part = '/dev/vd1p1'
        mount = f'disk mount {part} /mnt/probe'
        readonly = f'disk mount --read-only {part} /mnt/probe'
        unmount = f'disk unmount {part}'
        with boot('fault') as guest:
            guest.wait(PROMPT)
            expect(guest, mount, 'Mounted')
            response = command(guest, 'write /mnt/probe/saved acknowledged')
            assert 'error' not in response, response
            expect(guest, unmount, 'Unmounted')  # Fence the acknowledged marker before faults.
            expect(guest, mount, 'Mounted')
            expect(guest, 'cat /mnt/probe/saved', 'acknowledged')
            if scenario == 'late':
                delayed(guest, 'pwrite', .8, 'write /mnt/probe/late-write successful',
                        'late Write completion')
                delayed(guest, 'flush', .8, 'write /mnt/probe/late-flush successful',
                        'late Flush completion')
                expect(guest, 'cat /mnt/probe/late-write', 'successful')
                expect(guest, 'cat /mnt/probe/late-flush', 'successful')
                expect(guest, unmount, 'Unmounted')
                expect(guest, readonly, 'Mounted')
                delayed(guest, 'pread', .8, 'cksum /mnt/probe/seen', 'late Read completion')
                delayed(guest, 'pread', 2.4, 'cksum /mnt/probe/unseen', 'recovery resumed')
                expect(guest, 'head -n 1 /mnt/probe/unseen', 'unseen-before')
                type_text(guest, 'shutdown\n')
            elif scenario == 'lost':
                expect(guest, unmount, 'Unmounted')
                expect(guest, readonly, 'Mounted')
                delayed(guest, 'pread', 2.4, 'cksum /mnt/probe/unseen',
                        'recovery failed: Unsupported')
                expect(guest, 'cksum /mnt/probe/unseen', 'error -5')
                expect(guest, 'cat /etc/version.jsonc', '"label"')
                type_text(guest, 'shutdown --force\n')
            else:
                operation, seconds = {'write': ('pwrite', 2.4), 'flush': ('flush', 5.4)}[scenario]
                response = delayed(guest, operation, seconds,
                                   'write /mnt/probe/late-write uncertain', 'recovery resumed')
                assert 'write: /mnt/probe/late-write: error -5' in response, response
                expect(guest, 'write /mnt/probe/late-flush forbidden', 'error -5')
                type_text(guest, 'shutdown --force\n')
            require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')

        with boot('cold-boot') as guest:
            guest.wait(PROMPT)
            expect(guest, mount, 'Mounted')
            expect(guest, 'cat /mnt/probe/saved', 'acknowledged')
            type_text(guest, 'shutdown\n')
            require_power_event(guest, ('SHUTDOWN', 'guest-shutdown'), 'shutdown')

    with disk.open('rb') as stream:
        partition, = disk_layout.read_layout(stream).parts
    clean = disk_layout.extract_partition(disk, partition, directory / 'check.ext4')
    subprocess.run(['e2fsck', '-fn', clean], check=True)
    print(f'{scenario}: deadline policy, cold-boot readback and e2fsck passed', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('image', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--accel', choices=('kvm', 'tcg'), default='kvm')
    parser.add_argument('--scenario', choices=('late', 'write', 'flush', 'lost'), action='append')
    args = parser.parse_args()
    for scenario in args.scenario or ('late', 'write', 'flush', 'lost'):
        run(args.image.resolve(), args.output.resolve() / scenario, args.accel, scenario)


if __name__ == '__main__':
    if fixture := os.environ.get('GULTALL_M45G_NBD'):
        nbd_callback(Path(fixture), sys.argv[1:])
    else:
        main()
