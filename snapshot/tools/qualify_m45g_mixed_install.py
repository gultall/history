#!/usr/bin/env python3
"""Qualify Bitblast mixed-target installation and moved-NVMe boot on QEMU/KVM."""
import argparse
import json
from pathlib import Path
import re
import socket
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import boot_configuration
import disk_layout
from qualify_m11c import Guest
from qualify_m16 import pixel, read_ppm
from qualify_m19b import type_text as send_chars
from qualify_m32a_greeter import credentials


def type_text(guest, text):
    for ch in text:
        send_chars(guest, ch)
        time.sleep(0.26)


def tap(guest, key):
    guest.tap(key, display=1)
    time.sleep(0.15)


def launch_installer(guest):
    guest.key('ctrl', True, display=1)
    tap(guest, 'esc')
    guest.key('ctrl', False, display=1)
    type_text(guest, 'Installer\n')


class QmpClient:
    def __init__(self, path):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(10)
        self.sock.connect(str(path))
        self.reader = self.sock.makefile('r', encoding='utf-8', errors='replace')
        self._recv()  # greeting
        self.cmd('qmp_capabilities')

    def _recv(self):
        while True:
            line = self.reader.readline()
            if not line:
                raise RuntimeError('QMP connection closed')
            msg = json.loads(line)
            if 'event' not in msg:
                return msg

    def cmd(self, execute, arguments=None):
        payload = {'execute': execute}
        if arguments is not None:
            payload['arguments'] = arguments
        self.sock.sendall((json.dumps(payload) + '\n').encode('utf-8'))
        return self._recv()

    def hmp(self, command):
        res = self.cmd('human-monitor-command', {'command-line': command})
        return res.get('return', '')

    def close(self):
        try:
            self.reader.close()
        finally:
            self.sock.close()


def parse_xp_qword(output):
    match = re.search(r':[ \t]+0x([0-9a-fA-F]+)', output)
    return int(match.group(1), 16) if match else None


def walk_page_tables(qmp, cr3, va, out):
    phys_mask = 0x000FFFFFFFFFF000
    pml4_base = cr3 & phys_mask
    indices = [
        ('PML4', (va >> 39) & 511),
        ('PDPT', (va >> 30) & 511),
        ('PD', (va >> 21) & 511),
        ('PT', (va >> 12) & 511),
    ]
    out.append(f'=== Page table walk for VA {va:#018x} from CR3 {cr3:#018x} ===')
    table = pml4_base
    for level, index in indices:
        entry_pa = table + index * 8
        raw = qmp.hmp(f'xp /gx {entry_pa:#x}').strip()
        val = parse_xp_qword(raw)
        out.append(f'{level}[{index}] @ {entry_pa:#x} -> {raw}')
        if val is None:
            out.append('  (failed to parse entry)')
            return
        if level == 'PT':
            around = max(table, entry_pa - 32)
            out.append(f'--- 64 bytes around PT[{index}] ({around:#x}) ---')
            out.append(qmp.hmp(f'xp /8gx {around:#x}').rstrip())
            out.append(f'--- Full 4 KiB PT page @ {table:#x} ---')
            out.append(qmp.hmp(f'xp /512gx {table:#x}').rstrip())
            return
        if (val & 1) == 0:
            out.append(f'  ({level} entry not present)')
            return
        if (val & (1 << 7)) != 0:
            out.append(f'  ({level} large page PS=1)')
            return
        table = val & phys_mask


def capture_postmortem(guest, serial_text):
    out = ['=== Serial tail ===', serial_text[-4000:], '']
    try:
        qmp = QmpClient(guest.path)
    except Exception as exc:
        out.append(f'Failed to connect to QMP {guest.path}: {exc}')
        (guest.directory / 'postmortem.txt').write_text('\n'.join(out) + '\n')
        return
    try:
        regs = qmp.hmp('info registers -a')
        out.append('=== info registers -a ===')
        out.append(regs.rstrip())
        cr3s = [int(m, 16) for m in re.findall(r'CR3=([0-9a-fA-F]+)', regs)]
        cr2s = [int(m, 16) for m in re.findall(r'CR2=([0-9a-fA-F]+)', regs)]
        fault_vas = []
        for m in re.finditer(r'vector=14\b[^\n]*rip=0x([0-9a-fA-F]+)', serial_text):
            fault_vas.append(int(m.group(1), 16))
        for va in cr2s:
            if va >= 0xFFFFFFFF80000000 and va not in fault_vas:
                fault_vas.append(va)
        if cr3s and fault_vas:
            cr3 = cr3s[0]
            for va in fault_vas:
                if va >= 0xFFFFFFFF80000000:
                    walk_page_tables(qmp, cr3, va, out)
    except Exception as exc:
        out.append(f'Postmortem error: {exc}')
    finally:
        qmp.close()
    path = guest.directory / 'postmortem.txt'
    path.write_text('\n'.join(out) + '\n')
    print(f'Wrote postmortem to {path}', flush=True)


def run_qualification(source, root, data_mode, iommu, cpus, install_only, install_timeout):
    root.mkdir(parents=True, exist_ok=False)
    system = root / 'system.img'
    data = root / 'data.img'
    with system.open('xb') as f:
        # Fit the toolchain root, EFI and same-disk data partitions.
        f.truncate(512 << 20)
    devices = [
        '-drive', f'if=none,id=target,format=raw,file={system}',
        '-device', 'nvme,drive=target,serial=M45G-MIXED,addr=b.0',
    ]
    if data_mode != 'same':
        with data.open('xb') as f:
            f.truncate(260 << 20)
        devices += ['-drive', f'if=none,id=separate,format=raw,file={data}']
        if data_mode == 'virtio':
            devices += ['-device', 'virtio-blk-pci,disable-legacy=on,drive=separate,addr=c.0']
        elif data_mode == 'nvme':
            devices += ['-device', 'nvme,drive=separate,serial=M45G-DATA,addr=c.0']
    if iommu:
        devices += ['-device', 'intel-iommu,intremap=off']
    devices += ['-nic', 'none', '-no-shutdown']

    def disable_sata(args):
        args[args.index('-machine') + 1] += ',sata=off'

    with Guest(
        cpus, 'installer', root=root, graphics=True, ram=1024, accel='kvm',
        system_image=source, debug_exit=False, extra_options=devices,
        command_transform=disable_sata,
    ) as guest:
        guest.wait('init: desktop ready', timeout=60)
        time.sleep(1)
        launch_installer(guest)
        time.sleep(14)
        tap(guest, 'ret')
        guest.capture('layout', display=1)
        layout_keys = ('e', 'r') if data_mode == 'same' else ('e', 'd', 't', 'r')
        for key in layout_keys:
            tap(guest, key)
        time.sleep(0.8)
        type_text(guest, '384')
        guest.capture('size-edit', display=1)
        tap(guest, 'ret')
        time.sleep(0.6)
        guest.capture('sized', display=1)
        tap(guest, 'ret')
        type_text(guest, 'tester')
        tap(guest, 'tab')
        type_text(guest, 'Test 45g!')
        tap(guest, 'tab')
        type_text(guest, 'Test 45g!')
        tap(guest, 'ret')
        time.sleep(1)
        tap(guest, 'ret')
        guest.capture('review', display=1)
        tap(guest, 'spc')
        tap(guest, 'y')
        deadline = time.monotonic() + install_timeout
        while time.monotonic() < deadline:
            text = guest.text()
            if 'FATAL' in text:
                capture_postmortem(guest, text)
                raise AssertionError(f'Guest FATAL during install:\n{text[-2600:]}')
            screenshot = read_ppm(guest.capture('installing', display=1))
            if pixel(screenshot, 970, 245) == bytes.fromhex('43c93c'):
                break
            time.sleep(2)
        else:
            text = guest.text()
            if 'FATAL' in text:
                capture_postmortem(guest, text)
            raise AssertionError(f'No completed guest install. Inspect {guest.directory}.')
        guest.capture('complete', display=1)

    with system.open('rb') as disk:
        sys_layout = disk_layout.read_layout(disk)
    if data_mode == 'same':
        efi, root_part, data_part = sys_layout.parts
        expected = (
            'system-disk=auto',
            f'system-gpt-id={sys_layout.identity}',
            f'system-partuuid={root_part.identity}',
            'data-disk=same',
            f'data-partuuid={data_part.identity}',
        )
    else:
        with data.open('rb') as disk:
            data_layout = disk_layout.read_layout(disk)
        efi, root_part = sys_layout.parts
        data_part, = data_layout.parts
        expected = (
            'system-disk=auto',
            f'system-gpt-id={sys_layout.identity}',
            f'system-partuuid={root_part.identity}',
            'data-disk=gpt',
            f'data-gpt-id={data_layout.identity}',
            f'data-partuuid={data_part.identity}',
        )
    raw = boot_configuration.native(f'{system}@@{efi.first * 512}')
    raw.check_returncode()
    for selector in expected:
        assert selector in raw.stdout, (selector, raw.stdout)
    print(f'GPT identities ({data_mode}) match Bitblast EFI options.', flush=True)

    if install_only:
        return

    def native_root(args):
        at = next(
            i for i, v in enumerate(args)
            if v.startswith('virtio-blk-pci,') and 'drive=system,' in v
        )
        args[at] = 'nvme,drive=system,serial=M45G-MOVED,addr=d.0,bootindex=1'
        args[args.index('-machine') + 1] += ',sata=off'

    boot_extra = ['-nic', 'none', '-no-shutdown']
    boot_data_image = None
    if data_mode == 'virtio':
        boot_data_image = data
    elif data_mode == 'nvme':
        boot_extra = [
            '-drive', f'if=none,id=separate,format=raw,file={data}',
            '-device', 'nvme,drive=separate,serial=M45G-DATA,addr=c.0',
        ] + boot_extra
    if iommu:
        boot_extra = ['-device', 'intel-iommu,intremap=off'] + boot_extra

    with Guest(
        cpus, 'installed', root=root, graphics=True, ram=1024, accel='kvm',
        system_image=system, data_image=boot_data_image, debug_exit=False,
        command_transform=native_root, extra_options=tuple(boot_extra),
    ) as guest:
        guest.wait(f'ext4: mounted /data PARTUUID {data_part.identity} read-write', timeout=30)
        guest.wait('init: graphical sign-in ready', timeout=30)
        credentials(guest, 'tester', 'Test 45g!')
        guest.wait('init: desktop ready', timeout=30)
        guest.capture('desktop', display=1)
        print(
            f'Detached release medium, moved NVMe, resolved {data_mode} data and signed in.',
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source_image', type=Path)
    parser.add_argument('directory', type=Path)
    parser.add_argument('--data', choices=('virtio', 'nvme', 'same'), default='virtio')
    parser.add_argument('--iommu', action='store_true')
    parser.add_argument('--cpus', type=int, default=2)
    parser.add_argument('--install-only', action='store_true')
    # Match the split-disk installer test now that both copy the full toolchain.
    parser.add_argument('--install-timeout', type=int, default=1200)
    args = parser.parse_args()
    run_qualification(
        args.source_image.resolve(strict=True),
        args.directory.resolve(),
        args.data,
        args.iommu,
        args.cpus,
        args.install_only,
        args.install_timeout,
    )


if __name__ == '__main__':
    main()
