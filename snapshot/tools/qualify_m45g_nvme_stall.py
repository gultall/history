#!/usr/bin/env python3
"""Qualify NVMe isolation with an eight-second host write stall on a scratch disk."""
import argparse
from contextlib import ExitStack, contextmanager
import os
from pathlib import Path
import re
import subprocess
import time
from uuid import uuid4


PASS = 'M45g backing-stalled NVMe write PASS'
MARKER_OFFSET = 2048 * 512
WRITE_OFFSET = MARKER_OFFSET + 4096


def run(*args, **options):
    subprocess.run(args, check=True, **options)


def wait_for(predicate, description, seconds=120):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.1)
    raise RuntimeError(f'Timed out waiting for {description}')


@contextmanager
def service(log, *args):
    with log.open('wb') as stream, subprocess.Popen(args, stdout=stream,
                                                    stderr=subprocess.STDOUT) as process:
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    process.kill()


def await_service(process, predicate, log):
    def ready():
        if process.poll() is not None:
            raise RuntimeError(f'Service stopped. See {log}.')
        return predicate()

    wait_for(ready, str(log), seconds=15)


@contextmanager
def backing_stall(directory, allow_other):
    descriptor = directory / 'probe.vmdk'
    run('qemu-img', 'create', '-f', 'vmdk', '-o', 'subformat=monolithicFlat',
        descriptor, '64M')
    extent = directory / 'probe-flat.vmdk'
    backing = directory / 'probe.raw'
    extent.rename(backing)
    extent.touch()
    with backing.open('r+b') as stream:
        stream.seek(MARKER_OFFSET)
        stream.write(b'GULTALL M45G DISPOSABLE NVME STALL FIXTURE')
    socket = directory / 'nbd.sock'
    backend_log = directory / 'backend.log'
    with ExitStack() as stack:
        nbdkit = stack.enter_context(service(
            directory / 'nbdkit.log', 'nbdkit', '-f', '-U', socket,
            '--filter=log', '--filter=delay', 'file', backing,
            f'logfile={backend_log}', 'delay-write=8',
        ))
        await_service(nbdkit, socket.exists, backend_log)
        fuse_log = directory / 'fuse.log'
        qsd = stack.enter_context(service(
            fuse_log, 'qemu-storage-daemon', '--blockdev',
            f'driver=nbd,node-name=back,server.type=unix,server.path={socket}',
            '--export', f'type=fuse,id=delayed,node-name=back,mountpoint={extent},'
            f'writable=on,allow-other={allow_other}',
        ))
        await_service(qsd, lambda: extent.stat().st_size == 64 << 20, fuse_log)
        yield descriptor, backing


@contextmanager
def vmware(directory, release, probe):
    disk = directory / 'release.vmdk'
    run('qemu-img', 'convert', '-f', 'raw', '-O', 'vmdk', release, disk)
    config = directory / 'stall.vmx'
    settings = {
        'config.version': '8', 'virtualHW.version': '21',
        'displayName': 'Gultall M45g NVMe stall', 'guestOS': 'other-64',
        'firmware': 'efi', 'uefi.secureBoot.enabled': 'FALSE',
        'numvcpus': '2', 'memsize': '1024',
        'floppy0.present': 'FALSE', 'usb.present': 'FALSE', 'sound.present': 'FALSE',
        'ethernet0.present': 'FALSE', 'mks.enable3d': 'FALSE',
        'nvme0.present': 'TRUE', 'nvme0:0.present': 'TRUE', 'nvme0:0.fileName': disk.name,
        'nvme1.present': 'TRUE', 'nvme1:0.present': 'TRUE', 'nvme1:0.fileName': probe.name,
        'nvme0.pciSlotNumber': '224', 'nvme1.pciSlotNumber': '256',
        'serial0.present': 'TRUE', 'serial0.fileType': 'file',
        'serial0.fileName': 'serial.log', 'serial0.startConnected': 'TRUE',
        'pciBridge0.present': 'TRUE', 'pciBridge0.pciSlotNumber': '17',
    }
    for bridge in range(4, 8):
        settings.update({
            f'pciBridge{bridge}.present': 'TRUE', f'pciBridge{bridge}.virtualDev': 'pcieRootPort',
            f'pciBridge{bridge}.functions': '8', f'pciBridge{bridge}.pciSlotNumber': str(17 + bridge),
        })
    config.write_text(''.join(f'{key} = "{value}"\n' for key, value in settings.items()))
    try:
        run('vmrun', '-T', 'ws', 'start', config, 'nogui', timeout=45)
        yield
    finally:
        subprocess.run(['vmrun', '-T', 'ws', 'stop', config, 'hard'], timeout=30,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


@contextmanager
def virtualbox(directory, release, probe):
    env = {**os.environ, 'VBOX_USER_HOME': str(directory / 'config')}
    name = f'M45g-stall-{uuid4().hex[:8]}'
    disk = directory / 'release.vdi'
    run('qemu-img', 'convert', '-f', 'raw', '-O', 'vdi', release, disk)

    def vbox(*args):
        run('VBoxManage', *args, env=env, timeout=45)

    vbox('createvm', '--name', name, '--basefolder', directory, '--ostype', 'Other_64',
         '--register')
    try:
        vbox('modifyvm', name, '--chipset', 'ich9', '--firmware', 'efi',
             '--memory', '1024', '--cpus', '2', '--graphicscontroller', 'vmsvga',
             '--paravirtprovider', 'minimal', '--ioapic', 'on',
             '--nic1', 'none', '--uart1', '0x3f8', '4', '--uartmode1', 'file',
             directory / 'serial.log')
        for controller, image, bootable in (('Release', disk, 'on'), ('Scratch', probe, 'off')):
            vbox('storagectl', name, '--name', controller, '--add', 'pcie', '--controller',
                 'NVMe', '--portcount', '1', '--hostiocache', 'on', '--bootable', bootable)
            vbox('storageattach', name, '--storagectl', controller, '--port', '0', '--device',
                 '0', '--type', 'hdd', '--medium', image)
        vbox('startvm', name, '--type', 'headless')
        yield
    finally:
        subprocess.run(['VBoxManage', 'controlvm', name, 'poweroff'], env=env,
                       timeout=30, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(['VBoxManage', 'unregistervm', name], env=env,
                       timeout=30, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def qualify(hypervisor, release, directory):
    directory.mkdir()
    serial = directory / 'serial.log'

    def expected_isolation(log):
        if 'using direct DMA' in log:
            return 'lost completion, DMA isolation Err(Unsupported)'
        return 'lost completion, DMA isolation Ok(())'

    def desktop_after_timeout():
        if not serial.exists():
            return False
        log = serial.read_text(errors='replace')
        if 'FATAL' in log:
            raise RuntimeError(f'Guest panicked. See {serial}.')
        isolation = expected_isolation(log)
        return (PASS in log and 'bus_master=0' in log and isolation in log
                and 'init: desktop ready' in log
                and log.index(PASS) < log.index('init: desktop ready'))

    with backing_stall(directory, 'on' if hypervisor is vmware else 'off') as (probe, backing):
        with hypervisor(directory, release, probe):
            wait_for(desktop_after_timeout, f'timeout isolation and desktop in {serial}',
                     seconds=240)
            with backing.open('rb', buffering=0) as raw:
                def write_reached_backing():
                    raw.seek(WRITE_OFFSET)
                    return raw.read(4096) == b'\x3b' * 4096

                wait_for(write_reached_backing, 'the one delayed write reaching the host backing file',
                         seconds=20)
                assert raw.read(4096) == bytes(4096), 'a request after retirement reached backing'
    log = (directory / 'backend.log').read_text()
    writes = re.findall(r'\bWrite\b.*?offset=0x([0-9a-f]+).*?count=0x([0-9a-f]+)', log)
    assert [(int(offset, 16), int(count, 16)) for offset, count in writes] == [
        (WRITE_OFFSET, 4096)
    ], log
    serial_lines = serial.read_text(errors='replace').splitlines()
    print(next(line for line in serial_lines if 'lost completion, DMA isolation' in line))
    print(next(line for line in serial_lines if PASS in line))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('hypervisor', choices=('vmware', 'virtualbox'))
    parser.add_argument('release', type=Path, help='release image built with GULTALL_M45F_NVME_TESTS=1')
    parser.add_argument('directory', type=Path, help='new directory for disposable disks and logs')
    args = parser.parse_args()
    qualify({'vmware': vmware, 'virtualbox': virtualbox}[args.hypervisor],
            args.release.resolve(strict=True), args.directory.resolve())


if __name__ == '__main__':
    main()
